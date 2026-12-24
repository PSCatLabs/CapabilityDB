//! Reads Markdown folders and Agent Skills into a collection.
//!
//! Everything read is untrusted. Nothing is executed, symlinks are not
//! followed, and what cannot be read safely is reported and left out.

pub mod documents;
pub mod files;
pub mod frontmatter;
pub mod markdown;
pub mod output;
pub mod skills;
pub mod text;

use nosewise_core::collection::{Header, MAX_LABEL_BYTES, Source};

/// Problems to show the user. Reading goes on after each of them.
#[derive(Debug, Default)]
pub struct Warnings(pub Vec<String>);

impl Warnings {
    /// Control characters from file names and errors are escaped, so that
    /// imported text cannot drive the terminal.
    pub fn add(&mut self, message: impl AsRef<str>) {
        let clean = message
            .as_ref()
            .chars()
            .map(|c| match c.is_control() {
                true => c.escape_default().to_string(),
                false => c.to_string(),
            })
            .collect();
        self.0.push(clean);
    }
}

/// What the caller states about the folder being read.
#[derive(Debug, Clone, Default)]
pub struct Provenance {
    pub url: Option<String>,
    pub revision: Option<String>,
    /// Where the folder sits below `url`, `/` separated.
    pub base: String,
}

impl Provenance {
    /// Path of a file below `url`.
    pub fn path(&self, relative: &str) -> String {
        match self.base.trim_matches('/') {
            "" => relative.to_owned(),
            base if relative.is_empty() => base.to_owned(),
            base => format!("{base}/{relative}"),
        }
    }

    pub fn source(&self, relative: &str) -> Option<Source> {
        let path = self.path(relative);
        Some(Source {
            url: self.url.clone()?,
            revision: self.revision.clone(),
            path: (!path.is_empty()).then_some(path),
        })
    }

    /// Address of the file's bytes. GitHub repositories get a pinned link;
    /// for anything else the path is joined to the URL. `None` if there is no
    /// URL or the result is too long to store.
    pub fn file_url(&self, relative: &str) -> Option<String> {
        let url = self.url.as_deref()?.trim_end_matches('/');
        let path = percent_encode(&self.path(relative));
        let url = match url.strip_prefix("https://github.com/") {
            Some(repo) if repo.split('/').count() == 2 => {
                let revision = self.revision.as_deref().unwrap_or("HEAD");
                let repo = repo.trim_end_matches(".git");
                format!("https://github.com/{repo}/raw/{revision}/{path}")
            }
            _ => format!("{url}/{path}"),
        };
        (url.len() <= MAX_LABEL_BYTES).then_some(url)
    }

    pub fn header(&self, id: &str, title: &str) -> Header {
        Header {
            format: nosewise_core::collection::FORMAT.into(),
            id: id.into(),
            title: title.into(),
            source: self.source(""),
            ..Default::default()
        }
    }
}

/// Files are fetched from this address later, so only web addresses are taken.
pub fn check_url(url: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        url.starts_with("https://") || url.starts_with("http://"),
        "the source URL must start with https:// or http://, not {url:?}"
    );
    Ok(())
}

fn percent_encode(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'_' | b'-' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A licence statement, if it is a valid SPDX expression.
pub fn spdx(text: &str) -> Option<String> {
    let text = text.trim();
    spdx::Expression::parse(text).ok()?;
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_pinned_on_github_and_escaped() {
        let mut p = Provenance {
            url: Some("https://github.com/o/r".into()),
            revision: Some("abc".into()),
            base: "docs".into(),
        };
        assert_eq!(
            p.file_url("a b.png").unwrap(),
            "https://github.com/o/r/raw/abc/docs/a%20b.png"
        );
        p.url = Some("https://example.org/x/".into());
        assert_eq!(p.file_url("c").unwrap(), "https://example.org/x/docs/c");
        p.url = None;
        assert_eq!(p.file_url("c"), None);
    }

    #[test]
    fn only_spdx_counts_as_a_licence() {
        assert!(spdx("MIT OR Apache-2.0").is_some());
        assert!(spdx("Complete terms in LICENSE.txt").is_none());
    }

    #[test]
    fn warnings_cannot_carry_terminal_escapes() {
        let mut w = Warnings::default();
        w.add("a\u{1b}[31mb");
        assert_eq!(w.0, ["a\\u{1b}[31mb"]);
    }
}
