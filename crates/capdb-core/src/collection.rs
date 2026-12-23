//! The `capdb-collection/1` file format: one JSON object per line.
//!
//! The first line is the [`Header`]. The rest are resources, records,
//! content and edges in any order. See `docs/collection-format.md`.

use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Write};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "capdb-collection/1";

/// Limits applied while reading a collection. Input is untrusted.
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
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

impl Collection {
    pub fn read(mut input: impl BufRead) -> Result<Self, FormatError> {
        let mut out = Collection::default();
        let mut buf = Vec::new();
        let mut number = 0;
        let mut have_header = false;
        loop {
            buf.clear();
            let mut limited = std::io::Read::take(&mut input, MAX_LINE_BYTES as u64 + 1);
            if limited.read_until(b'\n', &mut buf)? == 0 {
                break;
            }
            number += 1;
            let fail = |message: String| FormatError::Line {
                line: number,
                message,
            };
            if buf.len() > MAX_LINE_BYTES {
                return Err(fail(format!("longer than {MAX_LINE_BYTES} bytes")));
            }
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let line: Line = serde_json::from_slice(&buf).map_err(|e| fail(e.to_string()))?;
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
        let bad = |message: String| Err(FormatError::Invalid(message));
        if self.header.format != FORMAT {
            return bad(format!(
                "unsupported format {:?}, expected {FORMAT:?}",
                self.header.format
            ));
        }
        if !valid_collection_id(&self.header.id) {
            return bad(format!("invalid collection id {:?}", self.header.id));
        }
        let mut resources = HashSet::new();
        for r in &self.resources {
            if !valid_id(&r.id) {
                return bad(format!("invalid resource id {:?}", r.id));
            }
            if !resources.insert(r.id.as_str()) {
                return bad(format!("duplicate resource {:?}", r.id));
            }
            if r.kind.trim().is_empty() || r.title.trim().is_empty() {
                return bad(format!("resource {:?} needs a kind and a title", r.id));
            }
            for q in &r.requires {
                if semver::VersionReq::parse(&q.version).is_err() {
                    return bad(format!(
                        "resource {:?}: bad version requirement {:?} for {:?}",
                        r.id, q.version, q.runtime
                    ));
                }
            }
        }
        let mut paths = HashSet::new();
        for c in &self.contents {
            if !resources.contains(c.resource.as_str()) {
                return bad(format!(
                    "content {:?} names unknown resource {:?}",
                    c.path, c.resource
                ));
            }
            if !valid_path(&c.path) {
                return bad(format!("invalid content path {:?}", c.path));
            }
            if !paths.insert((c.resource.as_str(), c.path.as_str())) {
                return bad(format!(
                    "duplicate content {:?} in {:?}",
                    c.path, c.resource
                ));
            }
            if let Some(text) = &c.text
                && (text.len() as u64 != c.bytes || sha256_hex(text.as_bytes()) != c.sha256)
            {
                return bad(format!(
                    "content {:?} in {:?} does not match its size or sha256",
                    c.path, c.resource
                ));
            }
            if c.text.is_none() && c.url.is_none() {
                return bad(format!("content {:?} has neither text nor url", c.path));
            }
        }
        let mut records = HashSet::new();
        for r in &self.records {
            if !valid_id(&r.id) {
                return bad(format!("invalid record id {:?}", r.id));
            }
            if !records.insert(r.id.as_str()) {
                return bad(format!("duplicate record {:?}", r.id));
            }
            if !resources.contains(r.resource.as_str()) {
                return bad(format!(
                    "record {:?} names unknown resource {:?}",
                    r.id, r.resource
                ));
            }
            if r.embedding_text().trim().is_empty() {
                return bad(format!("record {:?} has no text", r.id));
            }
            if let Some(c) = &r.content {
                if !paths.contains(&(r.resource.as_str(), c.path.as_str())) {
                    return bad(format!(
                        "record {:?} names missing content {:?}",
                        r.id, c.path
                    ));
                }
                if c.lines.is_some_and(|(a, b)| a == 0 || b < a) {
                    return bad(format!("record {:?} has a bad line range", r.id));
                }
            }
        }
        for e in &self.edges {
            if !resources.contains(e.from.as_str()) {
                return bad(format!("edge from unknown resource {:?}", e.from));
            }
            let known = match e.to.split_once(':') {
                Some((collection, id)) => valid_collection_id(collection) && valid_id(id),
                None => resources.contains(e.to.as_str()),
            };
            if !known {
                return bad(format!("edge to unknown resource {:?}", e.to));
            }
        }
        Ok(())
    }
}

impl Record {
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

/// Resource and record ids: no spaces, control characters or `:`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || "._-/#+@".contains(c))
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
    fn header_comes_first_and_once() {
        let err = Collection::read(&br#"{"type":"edge","from":"a","to":"b","relation":"extends","origin":"declared","evidence":""}"#[..]);
        assert!(err.unwrap_err().to_string().contains("first line"));
    }
}
