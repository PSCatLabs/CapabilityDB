//! Agent Skills: one resource per folder that holds a `SKILL.md`.
//!
//! See <https://agentskills.io/specification>.

use nosewise_core::collection::{Collection, Record, Resource};
use serde_json::{Map, Value};

use crate::documents::push_sections;
use crate::files::{Bytes, Tree, content, is_markdown};
use crate::text::{Ids, id_from_path, shorten};
use crate::{Provenance, Warnings, frontmatter, markdown, spdx};

pub const FILE: &str = "SKILL.md";

#[derive(Debug, Default)]
pub struct Importer {
    kind: String,
    license: Option<String>,
    resources: Ids,
    records: Ids,
}

/// Folders that hold a `SKILL.md`, sorted. The root itself is `""`.
pub fn find(files: &[String]) -> Vec<String> {
    files
        .iter()
        .filter_map(|f| match f.strip_suffix(FILE)? {
            "" => Some(""),
            folder => folder.strip_suffix('/'),
        })
        .map(str::to_owned)
        .collect()
}

impl Importer {
    /// `kind` is the kind of the resources, `license` is used where a skill
    /// does not state its own.
    pub fn new(kind: &str, license: Option<String>) -> Self {
        Importer {
            kind: kind.into(),
            license,
            ..Default::default()
        }
    }

    pub fn import_all(
        &mut self,
        tree: &mut Tree,
        from: &Provenance,
        out: &mut Collection,
        warnings: &mut Warnings,
    ) {
        for folder in find(&tree.files) {
            self.import(tree, &folder, from, out, warnings);
        }
    }

    /// Reads one skill and returns its resource, or `None` if it was reported
    /// as unreadable.
    pub fn import<'a>(
        &mut self,
        tree: &mut Tree,
        folder: &str,
        from: &Provenance,
        out: &'a mut Collection,
        warnings: &mut Warnings,
    ) -> Option<&'a mut Resource> {
        let inside = |path: &str| match folder {
            "" => path.to_owned(),
            _ => format!("{folder}/{path}"),
        };
        let main = inside(FILE);
        let source = tree.read_text(&main, warnings)?;
        let front = frontmatter::read(&source);
        match &front.fields {
            Err(e) => warnings.add(format!("{main}: frontmatter ignored: {e}")),
            Ok(fields) if fields.is_empty() => {
                warnings.add(format!("{main}: no frontmatter, using the folder name"));
            }
            Ok(_) => {}
        }
        let folder_name = match folder.rsplit('/').next() {
            Some("") | None => tree.name(),
            Some(name) => name.to_owned(),
        };
        let name = match front.text("name") {
            Some(name) if valid_name(&name) => {
                if name != folder_name {
                    warnings.add(format!("{main}: named {name:?}, unlike its folder"));
                }
                name
            }
            Some(name) => {
                warnings.add(format!("{main}: {name:?} is not a valid skill name"));
                folder_name
            }
            None => folder_name,
        };
        let description = front.text("description");
        let parsed = markdown::parse(&source, front.body, &name);
        if description.is_none() && front.fields.as_ref().is_ok_and(|f| !f.is_empty()) {
            warnings.add(format!("{main}: no description"));
        }
        let summary = description
            .or(parsed.summary)
            .unwrap_or_else(|| name.clone());
        let id = self.resources.take(&id_from_path(&format!("skill/{name}")));

        let mut stated = Map::new();
        if let Ok(fields) = &front.fields {
            for (key, value) in fields {
                if !matches!(key.as_str(), "name" | "description") {
                    stated.insert(key.clone(), value.clone());
                }
            }
        }
        let version = stated
            .get("metadata")
            .and_then(|m| m.get("version")?.as_str())
            .map(str::to_owned);
        let license = match front.text("license") {
            Some(text) => {
                let known = spdx(&text);
                if known.is_none() {
                    warnings.add(format!(
                        "{main}: its licence is not an SPDX expression, kept in ext"
                    ));
                }
                known
            }
            None => self.license.clone(),
        };

        out.records.push(Record {
            id: self.records.take(&format!("{id}#summary")),
            resource: id.clone(),
            role: "summary".into(),
            title: name.clone(),
            text: shorten(&summary, 1500),
            names: vec![name.clone()],
            ..Default::default()
        });
        push_sections(
            &id,
            &id,
            FILE,
            &name,
            parsed.sections,
            &mut self.records,
            out,
        );
        out.contents.extend(content(
            &id,
            FILE,
            &main,
            Bytes::Text(source),
            from,
            warnings,
        ));

        let mut omitted = Vec::new();
        for path in package_files(&tree.files, folder) {
            let file = inside(&path);
            let Some(bytes) = tree.read(&file, warnings) else {
                omitted.push(Value::String(path));
                continue;
            };
            if let Bytes::Text(text) = &bytes
                && is_markdown(&path)
                && !is_licence(&path)
            {
                let front = frontmatter::read(text);
                let mut prefix = name.clone();
                let mut parsed = markdown::parse(text, front.body, &prefix);
                if parsed.title.is_none() {
                    // Without a title the file name says what this is about.
                    let stem = path.rsplit('/').next().unwrap_or(&path);
                    let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
                    prefix = format!("{name} > {stem}");
                    parsed = markdown::parse(text, front.body, &prefix);
                }
                let base = id_from_path(&format!("{id}/{path}"));
                push_sections(
                    &id,
                    &base,
                    &path,
                    &prefix,
                    parsed.sections,
                    &mut self.records,
                    out,
                );
            }
            match content(&id, &path, &file, bytes, from, warnings) {
                Some(c) => out.contents.push(c),
                None => omitted.push(Value::String(path)),
            }
        }

        let mut resource = Resource {
            id,
            kind: self.kind.clone(),
            title: name,
            summary: shorten(&summary, 1024),
            version,
            license,
            source: from.source(folder),
            ..Default::default()
        };
        if !stated.is_empty() {
            resource
                .ext
                .insert("frontmatter".into(), Value::Object(stated));
        }
        if !omitted.is_empty() {
            resource
                .ext
                .insert("omitted_files".into(), Value::Array(omitted));
        }
        out.resources.push(resource);
        out.resources.last_mut()
    }
}

/// Files below a skill, apart from its `SKILL.md` and skills nested in it.
fn package_files(files: &[String], folder: &str) -> Vec<String> {
    let below = |path: &str, folder: &str| match folder {
        "" => Some(path.to_owned()),
        _ => Some(path.strip_prefix(folder)?.strip_prefix('/')?.to_owned()),
    };
    let nested: Vec<String> = find(files)
        .into_iter()
        .filter(|f| f != folder && below(f, folder).is_some())
        .collect();
    files
        .iter()
        .filter(|f| !nested.iter().any(|n| below(f, n).is_some()))
        .filter_map(|f| below(f, folder))
        .filter(|f| f != FILE)
        .collect()
}

fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.split('-').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Licence texts are kept as content but would only add noise to a search.
fn is_licence(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    ["license", "licence", "notice", "copying"]
        .iter()
        .any(|p| name.starts_with(p))
}
