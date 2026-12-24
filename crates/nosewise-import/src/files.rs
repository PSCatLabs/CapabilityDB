//! Reading a folder that may be hostile.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use nosewise_core::collection::{Content, MAX_CONTENT_BYTES, sha256_hex, valid_path};

use crate::{Provenance, Warnings};

#[derive(Debug, Clone)]
pub struct Limits {
    pub file_bytes: u64,
    /// Longer text is not read as text, only named by hash and URL.
    pub text_bytes: usize,
    pub total_bytes: u64,
    /// Files and folders together.
    pub entries: usize,
    pub depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            file_bytes: 16 * 1024 * 1024,
            text_bytes: MAX_CONTENT_BYTES,
            total_bytes: 256 * 1024 * 1024,
            entries: 20_000,
            depth: 16,
        }
    }
}

/// A folder and the files in it that may be read.
#[derive(Debug)]
pub struct Tree {
    root: PathBuf,
    limits: Limits,
    /// Relative, `/` separated, sorted.
    pub files: Vec<String>,
    listed: usize,
    read: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bytes {
    Text(String),
    Binary(Vec<u8>),
}

impl Tree {
    /// Lists regular files. Hidden names (which covers `.git`, `.hg` and
    /// `.svn`) and `CVS` are left out; symlinks are reported, never followed.
    /// Files that usually hold secrets are reported and left out.
    pub fn open(root: &Path, limits: Limits, warnings: &mut Warnings) -> Result<Self> {
        let root = fs::canonicalize(root).with_context(|| format!("{}", root.display()))?;
        ensure!(root.is_dir(), "{} is not a folder", root.display());
        let mut tree = Tree {
            root,
            limits,
            files: Vec::new(),
            listed: 0,
            read: 0,
        };
        tree.list("", 1, warnings);
        tree.files.sort();
        Ok(tree)
    }

    /// Name of the folder itself.
    pub fn name(&self) -> String {
        let name = self.root.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    fn list(&mut self, folder: &str, depth: usize, warnings: &mut Warnings) {
        let shown = if folder.is_empty() { "." } else { folder };
        let mut entries = match fs::read_dir(self.root.join(folder)) {
            Ok(entries) => entries.filter_map(Result::ok).collect::<Vec<_>>(),
            Err(e) => return warnings.add(format!("{shown}: cannot list: {e}")),
        };
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if self.listed > self.limits.entries {
                return;
            }
            let name = entry.file_name();
            let name = match name.to_str() {
                Some(n) if secret_name(n) => {
                    warnings.add(format!("{shown}: skipped {n:?}, it may hold secrets"));
                    continue;
                }
                Some(n) if n.starts_with('.') || n == "CVS" => continue,
                Some(n) if valid_path(n) => n,
                _ => {
                    warnings.add(format!("{shown}: skipped a name we cannot store: {name:?}"));
                    continue;
                }
            };
            let path = match folder {
                "" => name.to_owned(),
                _ => format!("{folder}/{name}"),
            };
            self.listed += 1;
            if self.listed > self.limits.entries {
                let max = self.limits.entries;
                return warnings.add(format!("{path}: stopped here, more than {max} entries"));
            }
            // `file_type` does not follow symlinks.
            let Ok(kind) = entry.file_type() else {
                warnings.add(format!("{path}: skipped, cannot tell what it is"));
                continue;
            };
            if kind.is_symlink() {
                warnings.add(format!("{path}: skipped, symlinks are not followed"));
            } else if kind.is_dir() && depth >= self.limits.depth {
                warnings.add(format!("{path}: skipped, too many nested folders"));
            } else if kind.is_dir() {
                self.list(&path, depth + 1, warnings);
            } else if !kind.is_file() || !valid_path(&path) {
                warnings.add(format!("{path}: skipped, not a regular file"));
            } else {
                self.files.push(path);
            }
        }
    }

    /// Reads a file that `files` lists. `None` means it was reported.
    pub fn read(&mut self, path: &str, warnings: &mut Warnings) -> Option<Bytes> {
        debug_assert!(self.files.iter().any(|f| f == path));
        let max = self.limits.file_bytes;
        let mut bytes = Vec::new();
        // The limit is on what is read, since a size can change or lie.
        let read =
            File::open(self.root.join(path)).and_then(|f| f.take(max + 1).read_to_end(&mut bytes));
        if let Err(e) = read {
            warnings.add(format!("{path}: cannot read: {e}"));
            return None;
        }
        if bytes.len() as u64 > max {
            warnings.add(format!("{path}: skipped, larger than {max} bytes"));
            return None;
        }
        self.read += bytes.len() as u64;
        if self.read > self.limits.total_bytes {
            warnings.add(format!(
                "{path}: skipped, more than {} bytes read in all",
                self.limits.total_bytes
            ));
            return None;
        }
        match String::from_utf8(bytes) {
            Ok(text) if text.contains('\0') => Some(Bytes::Binary(text.into_bytes())),
            Ok(text) if has_private_key(&text) => {
                warnings.add(format!("{path}: skipped, it holds a private key"));
                None
            }
            Ok(text) if text.len() > self.limits.text_bytes => {
                Some(Bytes::Binary(text.into_bytes()))
            }
            Ok(text) => Some(Bytes::Text(text)),
            Err(e) => Some(Bytes::Binary(e.into_bytes())),
        }
    }

    pub fn read_text(&mut self, path: &str, warnings: &mut Warnings) -> Option<String> {
        match self.read(path, warnings)? {
            Bytes::Text(text) => Some(text),
            Bytes::Binary(_) => {
                let max = self.limits.text_bytes;
                warnings.add(format!(
                    "{path}: skipped, not UTF-8 text of at most {max} bytes"
                ));
                None
            }
        }
    }
}

/// Names under which keys and passwords are usually kept.
fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    name.starts_with(".env.")
        || matches!(
            extension,
            "env" | "pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "kdbx"
        )
        || matches!(
            &*name,
            ".npmrc" | ".netrc" | ".pypirc" | ".pgpass" | ".git-credentials" | "credentials.json"
        )
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].contains(&&*name)
}

/// A PEM header with key data under it. Text that only shows the header is
/// not a key.
fn has_private_key(text: &str) -> bool {
    text.match_indices("PRIVATE KEY-----").any(|(at, end)| {
        let begins = text[..at].rsplit('\n').next().unwrap_or_default();
        let mut data = text[at + end.len()..].split_whitespace();
        let base64 = |w: &str| {
            w.len() >= 40
                && w.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        };
        begins.contains("-----BEGIN ") && data.next().is_some_and(base64)
    })
}

/// Stores text inline and anything else by hash and URL. `stored` is the path
/// inside the resource, `file` the path the provenance knows.
pub fn content(
    resource: &str,
    stored: &str,
    file: &str,
    bytes: Bytes,
    from: &Provenance,
    warnings: &mut Warnings,
) -> Option<Content> {
    match bytes {
        Bytes::Text(text) => Some(Content::from_text(
            resource,
            stored,
            media_type(stored, true),
            text,
        )),
        Bytes::Binary(bytes) => {
            let Some(url) = from.file_url(file) else {
                warnings.add(format!(
                    "{file}: skipped, it can only be stored by its URL, and it has none"
                ));
                return None;
            };
            Some(Content {
                resource: resource.into(),
                path: stored.into(),
                media_type: media_type(stored, false).into(),
                sha256: sha256_hex(&bytes),
                bytes: bytes.len() as u64,
                text: None,
                url: Some(url),
            })
        }
    }
}

fn media_type(path: &str, text: bool) -> &'static str {
    let extension = path.rsplit('/').next().and_then(|n| n.rsplit_once('.'));
    let extension = extension.map(|(_, e)| e.to_ascii_lowercase());
    match extension.as_deref().unwrap_or("") {
        "md" | "markdown" => "text/markdown",
        "ps" | "eps" => "application/postscript",
        "json" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "toml" => "application/toml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        "csv" => "text/csv",
        "svg" => "image/svg+xml",
        _ if text => "text/plain",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub fn is_markdown(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}
