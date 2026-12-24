//! Markdown documents: one resource per file.

use nosewise_core::collection::{Collection, ContentRef, Record, Resource};

use crate::files::{Bytes, Tree, content, is_markdown};
use crate::text::{Ids, id_from_path, shorten};
use crate::{Provenance, Warnings, frontmatter, markdown, spdx};

#[derive(Debug, Clone)]
pub struct Options {
    pub kind: String,
    /// Used where a file does not state its own.
    pub license: Option<String>,
}

pub fn import(
    tree: &mut Tree,
    from: &Provenance,
    options: &Options,
    out: &mut Collection,
    warnings: &mut Warnings,
) {
    let mut resource_ids = Ids::default();
    let mut record_ids = Ids::default();
    let files: Vec<_> = tree
        .files
        .iter()
        .filter(|f| is_markdown(f))
        .cloned()
        .collect();
    for path in files {
        let Some(source) = tree.read_text(&path, warnings) else {
            continue;
        };
        let front = frontmatter::read(&source);
        if let Err(e) = &front.fields {
            warnings.add(format!("{path}: frontmatter ignored: {e}"));
        }
        let stem = path.rsplit_once('.').map_or(path.as_str(), |(s, _)| s);
        let name = stem.rsplit('/').next().unwrap_or(stem);
        let first = markdown::parse(&source, front.body, "");
        let title = front.text("title").or(first.title);
        let title = shorten(&title.unwrap_or_else(|| name.to_owned()), 200);
        // The title is part of every record, so its length decides the split.
        let parsed = markdown::parse(&source, front.body, &title);
        if parsed.sections.is_empty() {
            warnings.add(format!("{path}: skipped, no text"));
            continue;
        }
        let description = front.text("description");
        let summary = description.clone().or(parsed.summary);
        let id = resource_ids.take(&id_from_path(stem));
        let license = front.text("license");
        let stated = license.as_deref().and_then(spdx);
        if license.is_some() && stated.is_none() {
            warnings.add(format!("{path}: its licence is not an SPDX expression"));
        }
        out.resources.push(Resource {
            id: id.clone(),
            kind: options.kind.clone(),
            title: title.clone(),
            summary: shorten(&summary.unwrap_or_else(|| title.clone()), 300),
            license: match license {
                Some(_) => stated,
                None => options.license.clone(),
            },
            source: from.source(&path),
            ..Default::default()
        });
        if let Some(text) = description {
            out.records.push(Record {
                id: record_ids.take(&format!("{id}#summary")),
                resource: id.clone(),
                role: "summary".into(),
                title: title.clone(),
                text: shorten(&text, 1500),
                ..Default::default()
            });
        }
        push_sections(
            &id,
            &id,
            &path,
            &title,
            parsed.sections,
            &mut record_ids,
            out,
        );
        out.contents.extend(content(
            &id,
            &path,
            &path,
            Bytes::Text(source),
            from,
            warnings,
        ));
    }
}

/// Adds one record per section. `base` starts the record ids.
pub fn push_sections(
    resource: &str,
    base: &str,
    path: &str,
    prefix: &str,
    sections: Vec<markdown::Section>,
    ids: &mut Ids,
    out: &mut Collection,
) {
    for section in sections {
        out.records.push(Record {
            id: ids.take(&format!("{base}#{}", section.anchor())),
            resource: resource.into(),
            role: "section".into(),
            title: section.title(prefix),
            content: Some(ContentRef {
                path: path.into(),
                lines: Some(section.lines),
            }),
            text: section.text,
            names: section.names,
            ..Default::default()
        });
    }
}
