//! Writing a collection and saying what is in it.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use nosewise_core::collection::{
    Collection, Ext, MAX_EXT_BYTES, MAX_ITEMS, MAX_LABEL_BYTES, clean_text, printable,
};

use crate::{Warnings, text::Size};

/// Makes what was read keep the rules of the format, so that one odd file does
/// not make the whole collection invalid. Anything lost is reported.
pub fn tidy(collection: &mut Collection, warnings: &mut Warnings) {
    clean_label(&mut collection.header.title);
    for r in &mut collection.resources {
        clean_label(&mut r.title);
        if r.title.is_empty() {
            r.title.clone_from(&r.id);
        }
        clean(&mut r.summary);
        r.usage.iter_mut().for_each(clean);
        for field in [&mut r.version, &mut r.license] {
            field.iter_mut().for_each(clean_label);
            field.take_if(|v| v.is_empty());
        }
        clean_list(&r.id, "tags", &mut r.tags, warnings);
        clean_ext(&r.id, &mut r.ext, warnings);
    }
    let mut paths = HashSet::new();
    let mut lost = HashSet::new();
    collection.contents.retain(|c| {
        // Seen folders end with a slash, so a file and a folder can clash.
        let path = c.path.to_lowercase();
        let key = |p: &str| (c.resource.clone(), p.to_owned());
        let folders: Vec<_> = path.match_indices('/').map(|(i, _)| &path[..i]).collect();
        let fits = !paths.contains(&key(&path))
            && !paths.contains(&key(&format!("{path}/")))
            && !folders.iter().any(|f| paths.contains(&key(f)));
        if fits {
            paths.extend(folders.iter().map(|f| key(&format!("{f}/"))));
            paths.insert(key(&path));
        } else {
            warnings.add(format!(
                "{}: {} skipped, its name clashes with another file if case is ignored",
                c.resource, c.path
            ));
            lost.insert((c.resource.clone(), c.path.clone()));
        }
        fits
    });
    collection.records.retain_mut(|r| {
        clean_label(&mut r.title);
        clean(&mut r.text);
        clean_list(&r.id, "names", &mut r.names, warnings);
        clean_ext(&r.id, &mut r.ext, warnings);
        let at = r
            .content
            .as_ref()
            .map(|c| (r.resource.clone(), c.path.clone()));
        !at.is_some_and(|at| lost.contains(&at)) && !r.embedding_text().trim().is_empty()
    });
}

fn clean(text: &mut String) {
    if let Cow::Owned(cleaned) = clean_text(text) {
        *text = cleaned;
    }
}

/// One line, cut to the longest label.
fn clean_label(label: &mut String) {
    clean(label);
    if label.contains(['\n', '\t']) || label.trim() != label.as_str() {
        *label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if label.len() > MAX_LABEL_BYTES {
        let mut end = MAX_LABEL_BYTES;
        while !label.is_char_boundary(end) {
            end -= 1;
        }
        label.truncate(end);
    }
}

fn clean_list(id: &str, field: &str, list: &mut Vec<String>, warnings: &mut Warnings) {
    list.iter_mut().for_each(clean_label);
    list.retain(|s| !s.is_empty());
    if list.len() > MAX_ITEMS {
        warnings.add(format!("{id}: only the first {MAX_ITEMS} {field} are kept"));
        list.truncate(MAX_ITEMS);
    }
}

fn clean_ext(id: &str, ext: &mut Ext, warnings: &mut Warnings) {
    let size = |v: &serde_json::Value| v.to_string().len();
    while ext
        .iter()
        .map(|(k, v)| k.len() + size(v) + 6)
        .sum::<usize>()
        > MAX_EXT_BYTES
    {
        let largest = ext
            .iter()
            .max_by_key(|(_, v)| size(v))
            .map(|(k, _)| k.clone());
        let Some(key) = largest else { return };
        ext.remove(&key);
        warnings.add(format!("{id}: {key} left out of ext, it is too long"));
    }
}

/// Writes the collection to a file or stdout, and warnings and counts to stderr.
pub fn finish(
    mut collection: Collection,
    output: Option<&Path>,
    mut warnings: Warnings,
) -> Result<()> {
    tidy(&mut collection, &mut warnings);
    for warning in &warnings.0 {
        eprintln!("warning: {}", printable(warning));
    }
    let mut bytes = Vec::new();
    collection.write(&mut bytes)?;
    match output {
        Some(path) => {
            std::fs::write(path, &bytes).with_context(|| format!("{}", path.display()))?;
        }
        None => {
            let mut out = std::io::stdout().lock();
            if out.is_terminal() {
                bytes = printable(&String::from_utf8(bytes)?).into_bytes();
            }
            out.write_all(&bytes)?;
        }
    }
    let summary = describe(&collection, bytes.len(), warnings.0.len());
    eprint!("{}", printable(&summary));
    Ok(())
}

/// The end of an importer's `main`. An error can quote what was read.
pub fn exit(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {}", printable(&format!("{e:?}")));
            ExitCode::FAILURE
        }
    }
}

pub fn describe(collection: &Collection, bytes: usize, warnings: usize) -> String {
    let count = |keys: Vec<&str>| {
        let mut counts = BTreeMap::<&str, usize>::new();
        for key in &keys {
            *counts.entry(key).or_default() += 1;
        }
        let each: Vec<_> = counts.iter().map(|(k, n)| format!("{k} {n}")).collect();
        format!("{} ({})", keys.len(), each.join(", "))
    };
    let mut words: Vec<usize> = collection
        .records
        .iter()
        .map(|r| Size::of(&r.embedding_text()).words)
        .collect();
    words.sort_unstable();
    let kinds = count(
        collection
            .resources
            .iter()
            .map(|r| r.kind.as_str())
            .collect(),
    );
    let roles = count(collection.records.iter().map(|r| r.role.as_str()).collect());
    let origins = count(
        collection
            .edges
            .iter()
            .map(|e| match e.origin {
                nosewise_core::collection::Origin::Declared => "declared",
                nosewise_core::collection::Origin::Inferred => "inferred",
            })
            .collect(),
    );
    format!(
        "resources: {kinds}\nrecords: {roles}; words: median {}, most {}\nfiles: {} ({} bytes)\n\
         edges: {origins}\nwarnings: {warnings}\nwrote {bytes} bytes\n",
        words.get(words.len() / 2).unwrap_or(&0),
        words.last().unwrap_or(&0),
        collection.contents.len(),
        collection.contents.iter().map(|c| c.bytes).sum::<u64>(),
    )
}

/// One line per item, short enough to review, ending with the hash of the
/// whole file. Golden tests compare it.
pub fn outline(collection: &Collection) -> Result<String> {
    let mut bytes = Vec::new();
    collection.write(&mut bytes)?;
    let sorted = Collection::read(&bytes[..])?;
    let mut out = String::new();
    for r in &sorted.resources {
        let requires: Vec<_> = r.requires.iter().map(|q| q.version.as_str()).collect();
        out += &format!(
            "resource {} | {} | {} | {} | {}\n",
            r.id,
            r.kind,
            r.title,
            r.license.as_deref().unwrap_or("no licence"),
            requires.join(", "),
        );
    }
    for r in &sorted.records {
        let place = match &r.content {
            Some(c) => match c.lines {
                Some((a, b)) => format!("{}:{a}-{b}", c.path),
                None => c.path.clone(),
            },
            None => "-".into(),
        };
        let names = r.names.join(" ");
        let words = Size::of(&r.text).words;
        out += &format!(
            "record {} | {} | {place} | {words}w | {names}\n",
            r.id, r.title
        );
    }
    for c in &sorted.contents {
        let kept = if c.text.is_some() { "text" } else { "url" };
        out += &format!(
            "content {} | {} | {} {kept}\n",
            c.resource, c.path, c.media_type
        );
    }
    for e in &sorted.edges {
        out += &format!(
            "edge {} | {:?} | {} | {:?} | {}\n",
            e.from, e.relation, e.to, e.origin, e.evidence
        );
    }
    let hash = nosewise_core::collection::sha256_hex(&bytes);
    Ok(out + &format!("sha256 {hash}\n"))
}
