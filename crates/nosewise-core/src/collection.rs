//! The `nosewise-collection/1` file format: one JSON object per line.
//!
//! The first line is the [`Header`]. The rest are resources, records,
//! content and edges in any order. See `docs/collection-format.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, Write};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "nosewise-collection/1";

// Limits. Input is untrusted. Any valid collection can be written and read
// back: JSON escaping makes text at most 6 times longer, so a content line of
// `MAX_CONTENT_BYTES` stays under `MAX_CONTENT_LINE_BYTES`.
/// Longest line of any type but content.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
pub const MAX_CONTENT_LINE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_LINES: usize = 2_000_000;
/// Longest file stored as text. Larger files need a `url`.
pub const MAX_CONTENT_BYTES: usize = 2 * 1024 * 1024;
/// Longest summary, usage line or record text.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Longest title, kind, role, name, tag, version or similar.
pub const MAX_LABEL_BYTES: usize = 1024;
/// Most entries in one list, such as `names` or `requires`.
pub const MAX_ITEMS: usize = 256;
pub const MAX_EXT_BYTES: usize = 64 * 1024;
pub const MAX_TOTAL_EXT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ID_BYTES: usize = 200;

/// Fields the format does not define. Stored and returned, never interpreted.
pub type Ext = BTreeMap<String, serde_json::Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Line {
    Collection(Header),
    Resource(Resource),
    Record(Record),
    Content(Content),
    Edge(Edge),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// Always [`FORMAT`].
    pub format: String,
    /// Collection id: lowercase letters, digits, `.`, `_`, `-`.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Where the material was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Ext::is_empty")]
    pub ext: Ext,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub url: String,
    /// Commit, tag or digest that pins `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Something an agent can acquire and use, or a plain document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    /// Stable identity, unique in the collection and free of version.
    pub id: String,
    /// Open vocabulary, for example `skill`, `document`, `library`, `mcp-tool`.
    pub kind: String,
    pub title: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// SPDX expression. Absent means the source states none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// What must be present to use the resource. All must hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<Requirement>,
    /// Lines of guidance shown by `describe`, for example how to load it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage: Vec<String>,
    #[serde(default, skip_serializing_if = "Ext::is_empty")]
    pub ext: Ext,
}

/// A runtime and the versions of it that work, as a semver requirement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub runtime: String,
    /// For example `>=0.7.1`. `*` means any version.
    pub version: String,
}

/// One searchable passage about a resource. Only records are embedded.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Unique in the collection.
    pub id: String,
    /// Id of the resource this describes.
    pub resource: String,
    /// Open vocabulary, for example `summary`, `section`, `api`, `example`.
    pub role: String,
    pub title: String,
    pub text: String,
    /// Exact names that should find this record, for example `pkwash`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// Where to read more: a content path of the resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentRef>,
    #[serde(default, skip_serializing_if = "Ext::is_empty")]
    pub ext: Ext,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentRef {
    pub path: String,
    /// 1-based first and last line, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<(u32, u32)>,
}

/// A file belonging to a resource, stored whole and never executed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub resource: String,
    /// Relative path inside the resource, `/` separated.
    pub path: String,
    pub media_type: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
    pub bytes: u64,
    /// The file itself, when it is UTF-8 text. Otherwise fetch it from `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub from: String,
    /// A resource id here, or `collection:id` in another collection.
    pub to: String,
    pub relation: Relation,
    pub origin: Origin,
    /// Why the edge exists: a file and line, a manifest key, a method.
    pub evidence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    DependsOn,
    Extends,
    Implements,
    Complements,
    AlternativeTo,
    DerivedFrom,
    CompatibleWith,
    /// `from` is a worked example that uses `to`.
    ExampleOf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Stated by the source.
    Declared,
    /// Worked out by an importer or model.
    Inferred,
}

/// A whole, validated collection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Collection {
    pub header: Header,
    pub resources: Vec<Resource>,
    pub records: Vec<Record>,
    pub contents: Vec<Content>,
    pub edges: Vec<Edge>,
}

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// [`Content`] with its tag, for long lines. Going through [`Line`] would first
/// build the whole line as a tree, about 35 times its size for hostile input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentLine {
    #[serde(rename = "type")]
    _type: ContentTag,
    resource: String,
    path: String,
    media_type: String,
    sha256: String,
    bytes: u64,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ContentTag {
    Content,
}

fn parse_line(buf: &[u8]) -> Result<Line, serde_json::Error> {
    if buf.len() <= MAX_LINE_BYTES {
        return serde_json::from_slice(buf);
    }
    let c: ContentLine = serde_json::from_slice(buf)?;
    Ok(Line::Content(Content {
        resource: c.resource,
        path: c.path,
        media_type: c.media_type,
        sha256: c.sha256,
        bytes: c.bytes,
        text: c.text,
        url: c.url,
    }))
}

impl Collection {
    pub fn read(mut input: impl BufRead) -> Result<Self, FormatError> {
        let mut out = Collection::default();
        let mut buf = Vec::new();
        let mut number = 0;
        let mut total = 0u64;
        let mut ext_total = 0;
        let mut have_header = false;
        loop {
            buf.clear();
            let mut limited = std::io::Read::take(&mut input, MAX_CONTENT_LINE_BYTES as u64 + 1);
            if limited.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            number += 1;
            total += buf.len() as u64;
            let fail = |message: String| FormatError::Line {
                line: number,
                message,
            };
            if buf.len() > MAX_CONTENT_LINE_BYTES {
                return Err(fail(format!("longer than {MAX_CONTENT_LINE_BYTES} bytes")));
            }
            if total > MAX_TOTAL_BYTES || number > MAX_LINES {
                return Err(fail(format!(
                    "collection is over {MAX_TOTAL_BYTES} bytes or {MAX_LINES} lines"
                )));
            }
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let long = buf.len() > MAX_LINE_BYTES;
            let line = parse_line(&buf).map_err(|e| {
                let hint = if long {
                    format!(" (only content lines may pass {MAX_LINE_BYTES} bytes)")
                } else {
                    String::new()
                };
                fail(format!("{}{hint}", cut(&e.to_string())))
            })?;
            let ext = match &line {
                Line::Collection(v) => &v.ext,
                Line::Resource(v) => &v.ext,
                Line::Record(v) => &v.ext,
                Line::Content(_) | Line::Edge(_) => &Ext::new(),
            };
            // Checked here too, before more lines are held in memory.
            ext_total += ext_bytes(ext).map_err(|e| fail(e.to_string()))?;
            if ext_total > MAX_TOTAL_EXT_BYTES {
                return Err(fail(format!(
                    "ext adds up to over {MAX_TOTAL_EXT_BYTES} bytes"
                )));
            }
            match line {
                Line::Collection(_) if have_header => {
                    return Err(fail("second collection header".into()));
                }
                Line::Collection(header) => {
                    out.header = header;
                    have_header = true;
                }
                _ if !have_header => {
                    return Err(fail("the first line must be the collection header".into()));
                }
                Line::Resource(v) => out.resources.push(v),
                Line::Record(v) => out.records.push(v),
                Line::Content(v) => out.contents.push(v),
                Line::Edge(v) => out.edges.push(v),
            }
        }
        out.validate()?;
        Ok(out)
    }

    /// Validates, then writes in a canonical order so equal input gives equal bytes.
    pub fn write(&self, mut output: impl Write) -> Result<(), FormatError> {
        self.validate()?;
        let mut sorted = self.clone();
        sorted.resources.sort_by(|a, b| a.id.cmp(&b.id));
        sorted.records.sort_by(|a, b| a.id.cmp(&b.id));
        sorted
            .contents
            .sort_by(|a, b| (&a.resource, &a.path).cmp(&(&b.resource, &b.path)));
        sorted.edges.sort_by(|a, b| {
            (&a.from, &a.to, a.relation as u8).cmp(&(&b.from, &b.to, b.relation as u8))
        });
        let lines = std::iter::once(Line::Collection(sorted.header))
            .chain(sorted.resources.into_iter().map(Line::Resource))
            .chain(sorted.records.into_iter().map(Line::Record))
            .chain(sorted.contents.into_iter().map(Line::Content))
            .chain(sorted.edges.into_iter().map(Line::Edge));
        for line in lines {
            serde_json::to_writer(&mut output, &line).map_err(std::io::Error::from)?;
            output.write_all(b"\n")?;
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), FormatError> {
        let count =
            1 + self.resources.len() + self.records.len() + self.contents.len() + self.edges.len();
        check(count <= MAX_LINES, || format!("over {MAX_LINES} lines"))?;
        let mut ext_total = self.validate_header()?;

        let mut resources = HashSet::new();
        for r in &self.resources {
            let at = || format!("resource {}", show(&r.id));
            check(valid_id(&r.id), || {
                format!("invalid resource id {}", show(&r.id))
            })?;
            check(resources.insert(r.id.as_str()), || {
                format!("duplicate {}", at())
            })?;
            r.validate().map_err(|e| e.within(at()))?;
            ext_total += ext_bytes(&r.ext).map_err(|e| e.within(at()))?;
        }

        let mut lines = HashMap::new();
        let mut folded = HashSet::new();
        for c in &self.contents {
            let at = || format!("content {} in {}", show(&c.path), show(&c.resource));
            check(resources.contains(c.resource.as_str()), || {
                format!("{}: unknown resource", at())
            })?;
            c.validate().map_err(|e| e.within(at()))?;
            check(
                folded.insert((c.resource.as_str(), c.path.to_lowercase())),
                || format!("duplicate {}, ignoring case", at()),
            )?;
            let total = c.text.as_ref().map(|t| t.lines().count().max(1) as u32);
            lines.insert((c.resource.as_str(), c.path.as_str()), total);
        }
        for c in &self.contents {
            let path = c.path.to_lowercase();
            for (i, _) in path.match_indices('/') {
                let clash = folded.contains(&(c.resource.as_str(), path[..i].to_owned()));
                check(!clash, || {
                    format!(
                        "{} in {} is both a file and a folder",
                        show(&path[..i]),
                        show(&c.resource)
                    )
                })?;
            }
        }

        let mut records = HashSet::new();
        for r in &self.records {
            let at = || format!("record {}", show(&r.id));
            check(valid_id(&r.id), || {
                format!("invalid record id {}", show(&r.id))
            })?;
            check(records.insert(r.id.as_str()), || {
                format!("duplicate {}", at())
            })?;
            check(resources.contains(r.resource.as_str()), || {
                format!("{}: unknown resource {}", at(), show(&r.resource))
            })?;
            r.validate().map_err(|e| e.within(at()))?;
            ext_total += ext_bytes(&r.ext).map_err(|e| e.within(at()))?;
            if let Some(c) = &r.content {
                let total = lines.get(&(r.resource.as_str(), c.path.as_str()));
                check(total.is_some(), || {
                    format!("{}: missing content {}", at(), show(&c.path))
                })?;
                if let Some((first, last)) = c.lines {
                    let end = total.copied().flatten().unwrap_or(u32::MAX);
                    check(first >= 1 && first <= last && last <= end, || {
                        format!("{}: bad line range {first}-{last}", at())
                    })?;
                }
            }
        }
        check(ext_total <= MAX_TOTAL_EXT_BYTES, || {
            format!("ext adds up to over {MAX_TOTAL_EXT_BYTES} bytes")
        })?;

        for e in &self.edges {
            let at = || format!("edge {} to {}", show(&e.from), show(&e.to));
            check(resources.contains(e.from.as_str()), || {
                format!("{}: unknown resource", at())
            })?;
            let known = match e.to.split_once(':') {
                Some((own, id)) if own == self.header.id => resources.contains(id),
                Some((other, id)) => valid_collection_id(other) && valid_id(id),
                None => resources.contains(e.to.as_str()),
            };
            check(known, || format!("{}: unknown resource", at()))?;
            text("evidence", &e.evidence).map_err(|e| e.within(at()))?;
            check(!e.evidence.trim().is_empty(), || {
                format!("{}: needs evidence", at())
            })?;
        }
        Ok(())
    }

    /// Returns the size of `ext`.
    fn validate_header(&self) -> Result<usize, FormatError> {
        let h = &self.header;
        check(h.format == FORMAT, || {
            format!(
                "unsupported format {}, expected {FORMAT:?}",
                show(&h.format)
            )
        })?;
        check(valid_collection_id(&h.id), || {
            format!("invalid collection id {}", show(&h.id))
        })?;
        label("title", &h.title)?;
        text("description", &h.description)?;
        if let Some(s) = &h.source {
            s.validate()?;
        }
        ext_bytes(&h.ext)
    }
}

impl FormatError {
    fn within(self, place: String) -> Self {
        FormatError::Invalid(format!("{place}: {self}"))
    }
}

fn check(ok: bool, message: impl FnOnce() -> String) -> Result<(), FormatError> {
    if ok {
        Ok(())
    } else {
        Err(FormatError::Invalid(message()))
    }
}

/// Start of a value, for error messages.
fn cut(s: &str) -> String {
    match s.char_indices().nth(200) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s.to_owned(),
    }
}

fn show(s: &str) -> String {
    format!("{:?}", cut(s))
}

/// One line that has to say something.
fn label(field: &str, s: &str) -> Result<(), FormatError> {
    check(!s.trim().is_empty(), || format!("{field} is empty"))?;
    check(s.len() <= MAX_LABEL_BYTES, || {
        format!("{field} is over {MAX_LABEL_BYTES} bytes")
    })?;
    check(!s.chars().any(char::is_control), || {
        format!("{field} has a control character or line break")
    })
}

/// Text that may be empty and may have line breaks and tabs.
fn text(field: &str, s: &str) -> Result<(), FormatError> {
    check(s.len() <= MAX_TEXT_BYTES, || {
        format!("{field} is over {MAX_TEXT_BYTES} bytes")
    })?;
    check(clean_text(s) == s, || {
        format!("{field} has a control character")
    })
}

fn list(field: &str, items: &[String]) -> Result<(), FormatError> {
    check(items.len() <= MAX_ITEMS, || {
        format!("over {MAX_ITEMS} {field}")
    })?;
    items.iter().try_for_each(|s| label(field, s))
}

fn web_url(url: &str) -> Result<(), FormatError> {
    label("url", url)?;
    check(
        url.starts_with("https://") || url.starts_with("http://"),
        || "url must be http or https".into(),
    )
}

fn ext_bytes(ext: &Ext) -> Result<usize, FormatError> {
    if ext.is_empty() {
        return Ok(0);
    }
    let size = serde_json::to_vec(ext).map_or(usize::MAX, |v| v.len());
    check(size <= MAX_EXT_BYTES, || {
        format!("ext is over {MAX_EXT_BYTES} bytes")
    })?;
    Ok(size)
}

/// Removes control characters other than line breaks and tabs, which could
/// drive a terminal. Importers use it on text taken from files.
pub fn clean_text(s: &str) -> std::borrow::Cow<'_, str> {
    let bad = |c: char| c.is_control() && c != '\n' && c != '\t';
    if s.contains(bad) {
        s.replace(bad, "").into()
    } else {
        s.into()
    }
}

/// Replaces characters that can drive a terminal or reorder a line, except
/// line breaks and tabs. Programs use it on what they show to a person.
pub fn printable(s: &str) -> String {
    let drives = |c: char| {
        c.is_control() && !matches!(c, '\n' | '\t')
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    s.replace("\r\n", "\n").replace(drives, "\u{fffd}")
}

impl Source {
    fn validate(&self) -> Result<(), FormatError> {
        web_url(&self.url)?;
        for (field, v) in [("revision", &self.revision), ("path", &self.path)] {
            if let Some(v) = v {
                label(field, v)?;
            }
        }
        Ok(())
    }
}

impl Resource {
    fn validate(&self) -> Result<(), FormatError> {
        label("kind", &self.kind)?;
        label("title", &self.title)?;
        text("summary", &self.summary)?;
        for (field, v) in [("version", &self.version), ("license", &self.license)] {
            if let Some(v) = v {
                label(field, v)?;
            }
        }
        list("tags", &self.tags)?;
        check(self.usage.len() <= MAX_ITEMS, || {
            format!("over {MAX_ITEMS} usage")
        })?;
        for line in &self.usage {
            text("usage", line)?;
        }
        if let Some(s) = &self.source {
            s.validate()?;
        }
        check(self.requires.len() <= MAX_ITEMS, || {
            format!("over {MAX_ITEMS} requires")
        })?;
        for q in &self.requires {
            label("runtime", &q.runtime)?;
            check(semver::VersionReq::parse(&q.version).is_ok(), || {
                format!(
                    "bad version requirement {} for {}",
                    show(&q.version),
                    show(&q.runtime)
                )
            })?;
        }
        Ok(())
    }
}

impl Record {
    fn validate(&self) -> Result<(), FormatError> {
        label("role", &self.role)?;
        if !self.title.is_empty() {
            label("title", &self.title)?;
        }
        text("text", &self.text)?;
        list("names", &self.names)?;
        check(!self.embedding_text().trim().is_empty(), || {
            "has no text".into()
        })
    }

    /// The exact text that is embedded.
    pub fn embedding_text(&self) -> String {
        let (title, text) = (self.title.trim(), self.text.trim());
        match (title.is_empty(), text.is_empty()) {
            (true, _) => text.to_owned(),
            (_, true) => title.to_owned(),
            _ => format!("{title}\n{text}"),
        }
    }

    /// Identifies the embedded text, so unchanged records are not embedded again.
    pub fn text_hash(&self) -> String {
        sha256_hex(self.embedding_text().as_bytes())
    }
}

impl Content {
    fn validate(&self) -> Result<(), FormatError> {
        check(valid_path(&self.path), || "invalid path".into())?;
        label("media_type", &self.media_type)?;
        check(
            self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            || "sha256 must be 64 lowercase hex digits".into(),
        )?;
        if let Some(url) = &self.url {
            web_url(url)?;
        }
        match &self.text {
            Some(text) => {
                check(text.len() <= MAX_CONTENT_BYTES, || {
                    format!("text is over {MAX_CONTENT_BYTES} bytes, give a url instead")
                })?;
                check(
                    text.len() as u64 == self.bytes && sha256_hex(text.as_bytes()) == self.sha256,
                    || "does not match its size or sha256".into(),
                )
            }
            None => check(self.url.is_some(), || "has neither text nor url".into()),
        }
    }

    pub fn from_text(resource: &str, path: &str, media_type: &str, text: String) -> Self {
        Content {
            resource: resource.into(),
            path: path.into(),
            media_type: media_type.into(),
            sha256: sha256_hex(text.as_bytes()),
            bytes: text.len() as u64,
            text: Some(text),
            url: None,
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn valid_collection_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// Resource and record ids: ASCII letters, digits and `. _ - / # + @`, with no
/// empty, `.` or `..` part between slashes. ASCII only, so that two ids that
/// look the same are the same.
pub fn valid_id(id: &str) -> bool {
    id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/#+@".contains(&b))
        && id.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

/// Relative, `/` separated, with no empty, `.` or `..` component.
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path
            .chars()
            .any(|c| c.is_control() || c == '\\' || c == ':')
        && path.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example that the guide to writing a collection shows.
    #[test]
    fn the_fonts_example_is_valid() {
        let text = include_str!("../../../examples/collections/fonts.jsonl");
        let fonts = Collection::read(text.as_bytes()).unwrap();
        assert_eq!((fonts.resources.len(), fonts.records.len()), (9, 9));
    }

    fn sample() -> Collection {
        Collection {
            header: Header {
                format: FORMAT.into(),
                id: "kitchen".into(),
                title: "Kitchen".into(),
                ..Default::default()
            },
            resources: vec![Resource {
                id: "bread".into(),
                kind: "document".into(),
                title: "Bread".into(),
                summary: "How to bake bread".into(),
                ..Default::default()
            }],
            records: vec![Record {
                id: "bread#1".into(),
                resource: "bread".into(),
                role: "section".into(),
                title: "Proving".into(),
                text: "Let the dough rise".into(),
                content: Some(ContentRef {
                    path: "bread.md".into(),
                    lines: Some((1, 1)),
                }),
                ..Default::default()
            }],
            contents: vec![Content::from_text(
                "bread",
                "bread.md",
                "text/markdown",
                "Let the dough rise".into(),
            )],
            edges: vec![],
        }
    }

    fn error_of(c: Collection) -> String {
        c.validate().unwrap_err().to_string()
    }

    #[test]
    fn round_trips() {
        let mut bytes = Vec::new();
        sample().write(&mut bytes).unwrap();
        assert_eq!(Collection::read(&bytes[..]).unwrap(), sample());
    }

    #[test]
    fn rejects_paths_that_escape() {
        for p in ["../x", "/etc/passwd", "a/../b", "a//b", "c:\\x", "", "."] {
            assert!(!valid_path(p), "{p}");
        }
        assert!(valid_path("references/paint.md"));
    }

    #[test]
    fn rejects_tampered_content() {
        let mut c = sample();
        c.contents[0].text = Some("Let the dough fall".into());
        assert!(error_of(c).contains("sha256"));
    }

    #[test]
    fn rejects_dangling_references() {
        let mut c = sample();
        c.records[0].resource = "cake".into();
        assert!(error_of(c).contains("unknown resource"));
        let mut c = sample();
        c.records[0].content.as_mut().unwrap().path = "cake.md".into();
        assert!(error_of(c).contains("missing content"));
    }

    #[test]
    fn rejects_duplicates_and_bad_requirements() {
        let mut c = sample();
        c.resources.push(c.resources[0].clone());
        assert!(error_of(c).contains("duplicate resource"));
        let mut c = sample();
        c.resources[0].requires.push(Requirement {
            runtime: "oven".into(),
            version: "hot".into(),
        });
        assert!(error_of(c).contains("bad version requirement"));
    }

    #[test]
    fn whatever_is_written_can_be_read() {
        let mut c = sample();
        // The worst case for JSON escaping: 6 bytes for each byte of text.
        let text = "\u{1}".repeat(MAX_CONTENT_BYTES);
        c.contents = vec![Content::from_text("bread", "bread.md", "text/plain", text)];
        let mut bytes = Vec::new();
        c.write(&mut bytes).unwrap();
        assert!(bytes.len() > MAX_LINE_BYTES);
        assert_eq!(Collection::read(&bytes[..]).unwrap(), c);
        c.contents[0] = Content::from_text(
            "bread",
            "bread.md",
            "text/plain",
            "x".repeat(MAX_CONTENT_BYTES + 1),
        );
        assert!(c.write(Vec::new()).is_err());
    }

    #[test]
    fn long_lines_must_be_content() {
        let header = r#"{"type":"collection","format":"nosewise-collection/1","id":"a","title":"A","ext":{"x":["#;
        let line = format!("{header}{}0]}}}}", "0,".repeat(MAX_LINE_BYTES));
        let err = Collection::read(line.as_bytes()).unwrap_err().to_string();
        assert!(err.contains("only content lines"), "{err}");
    }

    #[test]
    fn ext_is_limited() {
        let mut c = sample();
        let big = serde_json::Value::from("x".repeat(MAX_EXT_BYTES));
        c.resources[0].ext.insert("big".into(), big);
        assert!(error_of(c).contains("ext is over"));
    }

    #[test]
    fn ids_cannot_be_paths_out_or_look_alikes() {
        for id in [
            "../../x",
            "/etc/passwd",
            "a//b",
            "a/.",
            "br\u{435}ad",
            "a b",
            "a:b",
            "",
        ] {
            assert!(!valid_id(id), "{id}");
        }
        assert!(!valid_id(&"a".repeat(MAX_ID_BYTES + 1)));
        assert!(valid_id("library/fonts/neon#Neon"));
    }

    #[test]
    fn content_metadata_is_checked() {
        let with = |change: fn(&mut Content)| {
            let mut c = sample();
            change(&mut c.contents[0]);
            error_of(c)
        };
        assert!(with(|c| c.sha256 = "zz".into()).contains("hex"));
        assert!(with(|c| c.url = Some("file:///etc/passwd".into())).contains("http"));
        assert!(with(|c| c.text = None).contains("neither"));
    }

    #[test]
    fn content_paths_must_fit_on_a_case_insensitive_disk() {
        let mut c = sample();
        c.contents.push(Content::from_text(
            "bread",
            "BREAD.md",
            "text/plain",
            "x".into(),
        ));
        assert!(error_of(c).contains("ignoring case"));
        let mut c = sample();
        c.contents.push(Content::from_text(
            "bread",
            "bread.MD/x",
            "text/plain",
            "x".into(),
        ));
        assert!(error_of(c).contains("both a file and a folder"));
    }

    #[test]
    fn line_ranges_stay_inside_the_file() {
        for bad in [(0, 1), (2, 1), (1, 2), (4_000_000_000, u32::MAX)] {
            let mut c = sample();
            c.records[0].content.as_mut().unwrap().lines = Some(bad);
            assert!(error_of(c).contains("line range"), "{bad:?}");
        }
    }

    #[test]
    fn edges_must_lead_somewhere_and_say_why() {
        let edge = |to: &str, evidence: &str| {
            let mut c = sample();
            c.edges.push(Edge {
                from: "bread".into(),
                to: to.into(),
                relation: Relation::DependsOn,
                origin: Origin::Declared,
                evidence: evidence.into(),
            });
            c.validate()
        };
        assert!(edge("ghost", "x").is_err());
        assert!(edge("kitchen:ghost", "x").is_err());
        assert!(edge("bread", " ").is_err());
        assert!(edge("kitchen:bread", "x").is_ok());
        assert!(edge("pantry:flour", "x").is_ok());
    }

    #[test]
    fn nothing_printable_can_drive_a_terminal() {
        let hostile = "a\x1b]0;x\x07\u{9b}2J\u{202e}b\x7f\r\nc\td\re";
        assert_eq!(
            printable(hostile),
            "a\u{fffd}]0;x\u{fffd}\u{fffd}2J\u{fffd}b\u{fffd}\nc\td\u{fffd}e"
        );
    }

    #[test]
    fn labels_are_clean_and_errors_are_short() {
        let mut c = sample();
        c.resources[0].title = "\u{1b}[2J".into();
        assert!(error_of(c).contains("control character"));
        let mut c = sample();
        c.records[0].names.push(String::new());
        assert!(error_of(c).contains("names is empty"));
        let mut c = sample();
        c.resources[0].id = "x".repeat(10_000_000);
        assert!(error_of(c).len() < 400);
        assert_eq!(clean_text("a\u{1b}[2J\tb\n"), "a[2J\tb\n");
    }

    #[test]
    fn header_comes_first_and_once() {
        let err = Collection::read(&br#"{"type":"edge","from":"a","to":"b","relation":"extends","origin":"declared","evidence":""}"#[..]);
        assert!(err.unwrap_err().to_string().contains("first line"));
    }
}
