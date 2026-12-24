//! Turns a pscat source tree and its `--capabilities` catalog into a
//! collection. Nothing in the tree is executed.

pub mod catalog;
pub mod licenses;
pub mod postscript;
pub mod versions;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use nosewise_core::collection::{Collection, ContentRef, Edge, Origin, Record, Relation, Resource};
use nosewise_import::files::{Bytes, Limits, Tree, content};
use nosewise_import::skills::{self, Importer};
use nosewise_import::text::{Ids, Size, clip, id_from_path, pack, shorten};
use nosewise_import::{Provenance, Warnings, check_url, spdx};
use serde_json::{Value, json};

use catalog::{Catalog, MANIFEST, Manifest, Piece, Row};
use licenses::Licenses;
use postscript::{Header, Paragraph, code, definition, described, header, names, run_calls};
use versions::{CHANGELOG, Versions};

pub struct Options<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub url: &'a str,
    pub revision: &'a str,
}

pub fn import(
    source: &Path,
    capabilities: &str,
    options: &Options,
    warnings: &mut Warnings,
) -> Result<Collection> {
    let revision = options.revision;
    ensure!(
        revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()),
        "the revision must be a full commit hash, not {revision:?}"
    );
    check_url(options.url)?;
    let catalog: Catalog = serde_json::from_str(capabilities).context("capabilities")?;
    let mut tree = Tree::open(source, Limits::default(), warnings)?;

    let cargo = required(&mut tree, "Cargo.toml", warnings)?;
    let built = cargo.lines().find_map(|l| l.strip_prefix("version = "));
    let built = built.unwrap_or_default().trim().trim_matches('"');
    ensure!(
        built == catalog.pscat_version.to_string(),
        "the source is version {built:?} but the capabilities are from {}",
        catalog.pscat_version
    );
    let licenses = Licenses::parse(&required(&mut tree, licenses::FILE, warnings)?)?;
    let manifest = required(&mut tree, MANIFEST, warnings)?;
    let manifest: Manifest = serde_json::from_str(&manifest).context(MANIFEST)?;
    let mut versions = Versions::new(catalog.pscat_version.clone());
    match optional(&mut tree, CHANGELOG, warnings) {
        Some(changelog) => versions.read_changelog(&changelog),
        None => warnings.add(format!(
            "{CHANGELOG}: not read, so fewer minimum versions are known"
        )),
    }

    let from = Provenance {
        url: Some(options.url.into()),
        revision: Some(revision.into()),
        base: String::new(),
    };
    let mut out = Collection {
        header: from.header(options.id, options.title),
        ..Default::default()
    };
    let ext = &mut out.header.ext;
    ext.insert("pscat_version".into(), json!(catalog.pscat_version));
    if let Some(signature) = &catalog.catalog_signature {
        ext.insert("catalog_signature".into(), json!(signature));
    }

    let mut import = Import {
        release: catalog.pscat_version.to_string(),
        tree,
        from,
        licenses,
        manifest,
        versions,
        ids: Ids::default(),
        out,
        warnings,
    };
    let skills = import.find_skills();
    let builtin = import.libraries(catalog.capabilities);
    import.builtins(builtin);
    import.examples();
    import.skills(&skills);
    import.check_edges();
    Ok(import.out)
}

fn required(tree: &mut Tree, path: &str, warnings: &mut Warnings) -> Result<String> {
    optional(tree, path, warnings).with_context(|| format!("{path} is missing or unreadable"))
}

fn optional(tree: &mut Tree, path: &str, warnings: &mut Warnings) -> Option<String> {
    let listed = tree.files.iter().any(|f| f == path);
    listed.then(|| tree.read_text(path, warnings))?
}

/// `lib/fonts/neon.ps` is `library/fonts/neon`.
pub(crate) fn library_id(file: &str) -> Option<String> {
    let stem = file.strip_prefix("lib/")?.strip_suffix(".ps")?;
    Some(format!("library/{}", id_from_path(stem)))
}

fn stem(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.strip_suffix(".ps").unwrap_or(name)
}

fn chain<'a>(files: impl IntoIterator<Item = &'a String>) -> String {
    let calls: Vec<_> = files.into_iter().map(|f| format!("({f}) run")).collect();
    calls.join(" ")
}

struct Import<'a> {
    release: String,
    tree: Tree,
    from: Provenance,
    licenses: Licenses,
    manifest: Manifest,
    versions: Versions,
    /// Record ids.
    ids: Ids,
    out: Collection,
    warnings: &'a mut Warnings,
}

impl Import<'_> {
    fn exists(&self, file: &str) -> bool {
        self.tree.files.iter().any(|f| f == file)
    }

    /// Version, requirement, licence and copyright, with their evidence.
    fn state(&mut self, resource: &mut Resource, file: Option<&str>) {
        let (requirement, basis) = self.versions.of(&resource.id);
        resource.version = Some(self.release.clone());
        if requirement.is_none() {
            resource.usage.push(format!(
                "Taken from pscat {}. The source states no minimum version.",
                self.release
            ));
        }
        resource.requires = requirement.into_iter().collect();
        let ext = &mut resource.ext;
        ext.insert("requires_basis".into(), json!(basis));
        let Some(file) = file else { return };
        let Some(entry) = self.licenses.of(file) else {
            return self
                .warnings
                .add(format!("{file}: no licence is stated for it"));
        };
        let evidence = format!("{} entry {:?}", licenses::FILE, entry.id);
        ext.insert("license_evidence".into(), json!(evidence));
        if let Some(copyright) = &entry.copyright {
            ext.insert("copyright".into(), json!(copyright));
        }
        resource.license = spdx(&entry.license);
        if resource.license.is_none() {
            self.warnings.add(format!(
                "{file}: licence {:?} is not an SPDX expression",
                entry.license
            ));
        }
    }

    fn edge(&mut self, from: &str, to: &str, relation: Relation, origin: Origin, evidence: &str) {
        self.out.edges.push(Edge {
            from: from.into(),
            to: to.into(),
            relation,
            origin,
            evidence: evidence.into(),
        });
    }

    /// One record, or several if the units do not fit in one.
    fn records(&mut self, base: &str, record: Record, units: &[String]) {
        for (i, piece) in pack(&record.title, units, "\n").into_iter().enumerate() {
            let id = match i {
                0 => base.to_owned(),
                _ => format!("{base}/{}", i + 1),
            };
            self.out.records.push(Record {
                id: self.ids.take(&id),
                text: piece.text,
                ..record.clone()
            });
        }
    }

    /// Records for the prose at the top of a file.
    fn prose(&mut self, resource: &str, title: &str, file: &str, paragraphs: Vec<Paragraph>) {
        let paragraphs = postscript::split_long(paragraphs, Size::of(title));
        let units: Vec<_> = paragraphs.iter().map(|p| p.text.clone()).collect();
        for (i, piece) in pack(title, &units, "\n\n").into_iter().enumerate() {
            let used = &paragraphs[piece.units];
            // Lines of one long paragraph go back together.
            let mut text = used[0].text.clone();
            for pair in used.windows(2) {
                let adjacent = pair[0].lines.1 + 1 == pair[1].lines.0;
                text.push_str(if adjacent { "\n" } else { "\n\n" });
                text.push_str(&pair[1].text);
            }
            // A single line that had to be cut has only its piece.
            if !Size::of(&text).plus(Size::of(title)).fits() {
                text = piece.text;
            }
            let id = match i {
                0 => format!("{resource}#about"),
                _ => format!("{resource}#about/{}", i + 1),
            };
            self.out.records.push(Record {
                id: self.ids.take(&id),
                resource: resource.into(),
                role: "section".into(),
                title: title.into(),
                text,
                content: Some(ContentRef {
                    path: file.into(),
                    lines: Some((used[0].lines.0, used[used.len() - 1].lines.1)),
                }),
                ..Default::default()
            });
        }
    }

    fn content(&mut self, resource: &str, file: &str, bytes: Bytes) {
        let found = content(resource, file, file, bytes, &self.from, self.warnings);
        self.out.contents.extend(found);
    }

    /// Imports `lib/`, and returns the catalog rows that belong to no file.
    fn libraries(&mut self, rows: Vec<Row>) -> Vec<Row> {
        let mut by_source: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for row in rows {
            by_source.entry(row.source.clone()).or_default().push(row);
        }
        let files = self.tree.files.iter();
        let files: Vec<String> = files.filter(|f| library_id(f).is_some()).cloned().collect();
        let mut read = Vec::new();
        // A paragraph that several files repeat is about the project, not the
        // library.
        let mut repeats: HashMap<String, usize> = HashMap::new();
        for file in files {
            let Some(source) = self.tree.read_text(&file, self.warnings) else {
                continue;
            };
            let top = header(&source);
            for p in &top.paragraphs {
                *repeats.entry(p.text.clone()).or_default() += 1;
            }
            read.push((file, source, top));
        }
        for (file, _, _) in &read {
            let id = library_id(file).expect("filtered above");
            let names = by_source.get(file).into_iter().flatten();
            let names: Vec<_> = names.map(|r| r.name.as_str()).collect();
            self.versions.read_library(&id, file, &names);
        }
        for (file, source, mut top) in read {
            top.paragraphs
                .retain(|p| repeats[&p.text] < 3 && !p.text.starts_with("Prerequisite check"));
            let rows = by_source.remove(&file).unwrap_or_default();
            self.library(&file, source, top, &rows);
        }
        let mut rest = Vec::new();
        for (source, rows) in by_source {
            if library_id(&source).is_some() {
                self.warnings.add(format!(
                    "{source}: in the catalog but not in the source, {} entries skipped",
                    rows.len()
                ));
            } else {
                rest.extend(rows);
            }
        }
        rest
    }

    fn library(&mut self, file: &str, source: String, top: Header, rows: &[Row]) {
        let id = library_id(file).expect("checked by the caller");
        let name = file
            .trim_start_matches("lib/")
            .trim_end_matches(".ps")
            .to_owned();
        let tagline = tagline(file, &top);
        let (load, evidence) = self.load_chain(&id, file, &top, rows);

        let entry = |kind: &str| Record {
            resource: id.clone(),
            role: "api".into(),
            ext: [("kind".to_owned(), json!(kind))].into(),
            ..Default::default()
        };
        let lines: Vec<&str> = source.lines().collect();
        let mut public = Vec::new();
        for row in rows {
            let kind = row.kind.replace('_', " ");
            let record = Record {
                title: format!("{} ({name} {kind})", row.name),
                names: vec![row.name.clone()],
                content: Some(ContentRef {
                    path: file.into(),
                    lines: definition(&lines, &row.name),
                }),
                ..entry(&row.kind)
            };
            let base = format!("{id}#{}", id_from_path(&row.name));
            self.records(&base, record, &row.text());
            public.push(row.name.clone());
        }
        // With no catalog entry the comments are the only documentation.
        let derived = match rows.is_empty() {
            true => described(&source, &top),
            false => Vec::new(),
        };
        for d in &derived {
            let mut record = Record {
                title: format!("{} ({name} definition)", d.name),
                names: vec![d.name.clone()],
                content: Some(ContentRef {
                    path: file.into(),
                    lines: Some((d.line, d.line)),
                }),
                ..entry("definition")
            };
            let how = format!("comments in {file}; not in the catalog");
            record.ext.insert("derived_from".into(), json!(how));
            let base = format!("{id}#{}", id_from_path(&d.name));
            self.records(&base, record, &d.notes);
            public.push(d.name.clone());
        }

        let mut names = vec![name.clone(), file.to_owned()];
        if stem(file) != name {
            names.insert(1, stem(file).to_owned());
        }
        let summary = Record {
            resource: id.clone(),
            role: "summary".into(),
            title: name.clone(),
            names,
            ..Default::default()
        };
        let text = std::slice::from_ref(&tagline);
        self.records(&format!("{id}#summary"), summary, text);
        if rows.len() > 1 {
            let contents = Record {
                resource: id.clone(),
                role: "contents".into(),
                title: format!("{name}: what it provides"),
                ..Default::default()
            };
            let entries: Vec<_> = rows
                .iter()
                .map(|r| format!("{}: {}", r.name, shorten(&r.description, 140)))
                .collect();
            self.records(&format!("{id}#contents"), contents, &entries);
        }
        let title = clip(&format!("{name}: {tagline}"), 160);
        self.prose(&id, &title, file, top.paragraphs);

        let mut summary = tagline;
        if !public.is_empty() {
            let stop = if summary.ends_with('.') { "" } else { "." };
            summary = format!("{summary}{stop} Public names: {}", public.join(", "));
        }
        let mut resource = Resource {
            id: id.clone(),
            kind: "postscript-library".into(),
            title: name.clone(),
            summary: clip(&summary, 300),
            source: self.from.source(file),
            usage: vec![format!("Load: {}", chain(&load))],
            ..Default::default()
        };
        let guide = self.manifest.libraries.get(&name);
        if let Some(guide) = guide.and_then(|g| g.guide.clone())
            && self.exists(&guide)
        {
            let (url, revision) = (&self.from.url, &self.from.revision);
            let (url, revision) = (url.as_deref(), revision.as_deref());
            resource.usage.push(format!(
                "Guide: {}/blob/{}/{guide}",
                url.unwrap_or_default(),
                revision.unwrap_or_default()
            ));
        }
        let ext = &mut resource.ext;
        ext.insert("load_evidence".into(), json!(evidence));
        if !derived.is_empty() {
            let how = "Not in the catalog. The names are definitions that the header comment of \
                       the file mentions.";
            ext.insert("names_basis".into(), json!(how));
        }
        let needs: Vec<_> = load.iter().filter_map(|f| library_id(f)).collect();
        self.versions.inherit(&id, &needs);
        self.state(&mut resource, Some(file));
        self.out.resources.push(resource);
        self.content(&id, file, Bytes::Text(source));
    }

    /// The files to run, in order, and what says so: the `@requires` tag, else
    /// the catalog, else nothing. Adds the `depends_on` edges.
    fn load_chain(
        &mut self,
        id: &str,
        file: &str,
        top: &Header,
        rows: &[Row],
    ) -> (Vec<String>, String) {
        let listed = rows.first().map(|r| run_calls(&r.load));
        if rows.iter().any(|r| r.load != rows[0].load) {
            self.warnings.add(format!(
                "{file}: catalog entries disagree on how to load it"
            ));
        }
        let (mut load, origin, evidence) = match (&top.requires, &listed) {
            (Some((files, line)), _) => (
                files.clone(),
                Origin::Declared,
                format!("{file}:{line} @requires"),
            ),
            (None, Some(listed)) => (
                listed.iter().filter(|f| *f != file).cloned().collect(),
                Origin::Inferred,
                format!("pscat --capabilities, load of {}", rows[0].name),
            ),
            (None, None) => (
                Vec::new(),
                Origin::Inferred,
                "no @requires tag and no catalog entry".to_owned(),
            ),
        };
        for needed in &load {
            match library_id(needed) {
                Some(to) => self.edge(id, &to, Relation::DependsOn, origin, &evidence),
                None => self
                    .warnings
                    .add(format!("{file}: cannot tell what {needed} is")),
            }
        }
        load.push(file.to_owned());
        if listed.is_some_and(|l| l != load) {
            self.warnings
                .add(format!("{file}: @requires and the catalog load differ"));
        }
        (load, evidence)
    }

    /// Catalog entries that no library file defines, one resource per kind.
    fn builtins(&mut self, rows: Vec<Row>) {
        let mut kinds: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
        for row in &rows {
            kinds.entry(&row.kind).or_default().push(row);
        }
        for (kind, rows) in kinds {
            let id = format!("builtin/{}", id_from_path(kind));
            let kind = kind.replace('_', " ");
            // Aliases of one font differ only in name.
            let mut groups: BTreeMap<Vec<String>, Vec<&Row>> = BTreeMap::new();
            for row in &rows {
                groups.entry(row.text()).or_default().push(row);
            }
            for (mut text, group) in groups {
                let names: Vec<_> = group.iter().map(|r| r.name.clone()).collect();
                let title = match names.len() {
                    1 => format!("{} (built-in {kind})", names[0]),
                    n => format!("{} and {} more (built-in {kind}s)", names[0], n - 1),
                };
                if names.len() > 1 {
                    text.insert(1, format!("Names: {}", names.join(", ")));
                }
                let record = Record {
                    resource: id.clone(),
                    role: "api".into(),
                    title,
                    ext: [("kind".to_owned(), json!(group[0].kind))].into(),
                    names,
                    ..Default::default()
                };
                let base = format!("{id}#{}", id_from_path(&group[0].name));
                self.records(&base, record, &text);
            }
            let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
            let summary = format!(
                "The {} {kind}s that pscat has without loading a library: {}",
                rows.len(),
                names.join(", ")
            );
            let mut resource = Resource {
                id,
                kind: "postscript-library".into(),
                title: format!("Built-in {kind}s"),
                summary: clip(&summary, 300),
                source: self.from.source(""),
                usage: vec!["Built in: there is nothing to load.".into()],
                ..Default::default()
            };
            self.state(&mut resource, None);
            self.out.resources.push(resource);
        }
    }

    /// Gallery pieces, and the demos that are not among them.
    fn examples(&mut self) {
        let pieces = std::mem::take(&mut self.manifest.pieces);
        let specimens = std::mem::take(&mut self.manifest.specimens);
        let shown: HashSet<_> = pieces.iter().map(|p| p.source.clone()).collect();
        let files = self.tree.files.iter();
        let demos: Vec<Piece> = files
            .filter(|f| is_demo(f) && !shown.contains(*f))
            .map(|f| Piece {
                source: f.clone(),
                ..specimens
                    .iter()
                    .find(|s| s.source == *f)
                    .cloned()
                    .unwrap_or_default()
            })
            .collect();
        let mut seen = HashSet::new();
        for (list, piece) in pieces
            .iter()
            .map(|p| ("pieces", p))
            .chain(demos.iter().map(|p| ("specimens", p)))
        {
            let file = &piece.source;
            if !self.exists(file) {
                self.warnings
                    .add(format!("{MANIFEST}: {file} does not exist"));
            } else if !seen.insert(stem(file).to_owned()) {
                self.warnings
                    .add(format!("{file}: skipped, another example has its name"));
            } else {
                self.example(list, piece);
            }
        }
    }

    fn example(&mut self, list: &str, piece: &Piece) {
        let file = piece.source.as_str();
        let Some(source) = self.tree.read_text(file, self.warnings) else {
            return;
        };
        let id = format!("example/{}", id_from_path(stem(file)));
        let top = header(&source);
        let title = Some(piece.title.clone())
            .filter(|t| !t.is_empty())
            .or(top.title.as_deref().map(without_issue))
            .unwrap_or_else(|| stem(file).to_owned());
        let title = clip(&title, 160);

        let mut loads: Vec<(String, u32)> = Vec::new();
        let mut assets: Vec<String> = Vec::new();
        let mut words: HashSet<&str> = HashSet::new();
        let mut own: HashSet<&str> = HashSet::new();
        for (n, line) in (1..).zip(source.lines()) {
            let code = code(line);
            for lib in run_calls(code) {
                if !loads.iter().any(|(l, _)| *l == lib) {
                    loads.push((lib, n));
                }
            }
            for s in postscript::strings(code) {
                let new = s != file && !assets.iter().any(|a| a == s);
                if new && !s.starts_with("lib/") && self.exists(s) {
                    assets.push(s.to_owned());
                }
            }
            for (name, literal) in names(code) {
                match literal {
                    true => own.insert(name),
                    false => words.insert(name),
                };
            }
        }
        self.check_libraries(file, piece, &loads);
        for (lib, line) in &loads {
            if let Some(to) = library_id(lib) {
                let evidence = format!("{file}:{line} ({lib}) run");
                self.edge(&id, &to, Relation::ExampleOf, Origin::Declared, &evidence);
            }
        }
        let loaded: HashSet<_> = loads.iter().filter_map(|(l, _)| library_id(l)).collect();
        let api = self.out.records.iter();
        let mut used: Vec<String> = api
            .filter(|r| r.role == "api" && loaded.contains(&r.resource))
            .flat_map(|r| &r.names)
            .filter(|n| words.contains(n.as_str()) && !own.contains(n.as_str()))
            .cloned()
            .collect();
        used.sort();
        used.dedup();

        let first = top.paragraphs.first().map(|p| shorten(&p.text, 300));
        let summary = piece.blurb.clone().or(first);
        let summary = summary.unwrap_or_else(|| title.clone());
        let mut units: Vec<String> = [&piece.blurb, &piece.technique, &piece.alt]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        if units.is_empty() {
            units.push(summary.clone());
        }
        if !loads.is_empty() {
            let names: Vec<_> = loads.iter().map(|(l, _)| stem(l)).collect();
            units.push(format!("Libraries: {}", names.join(", ")));
        }
        if !used.is_empty() {
            units.push(format!("Uses: {}", used.join(", ")));
        }
        let record = Record {
            resource: id.clone(),
            role: "example".into(),
            title: title.clone(),
            names: vec![stem(file).to_owned()],
            content: Some(ContentRef {
                path: file.into(),
                lines: None,
            }),
            ..Default::default()
        };
        self.records(&format!("{id}#summary"), record, &units);
        self.prose(&id, &title, file, top.paragraphs);

        let mut resource = Resource {
            id: id.clone(),
            kind: "example".into(),
            title,
            summary: shorten(&summary, 300),
            tags: piece.category.iter().chain(&piece.tags).cloned().collect(),
            source: self.from.source(file),
            ..Default::default()
        };
        if !loads.is_empty() {
            let files = chain(loads.iter().map(|(l, _)| l));
            resource.usage.push(format!("Loads: {files}"));
        }
        let needs: Vec<_> = loads.iter().filter_map(|(l, _)| library_id(l)).collect();
        self.versions.inherit(&id, &needs);
        let page = piece.page.clone();
        if let Some(page) = page.or(top.page.as_deref().and_then(page_size)) {
            resource.usage.push(format!("Page size: {page} points"));
        }
        let ext = &mut resource.ext;
        if !piece.id.is_empty() {
            let place = format!("{MANIFEST} {list} {:?}", piece.id);
            ext.insert("manifest".into(), json!(place));
        }
        if !used.is_empty() {
            ext.insert("uses".into(), json!(used));
        }
        if let Some(render) = piece.render.as_deref().filter(|r| self.exists(r)) {
            ext.insert("render".into(), json!(self.from.file_url(render)));
        }
        let mut other = serde_json::Map::new();
        let mut omitted = Vec::new();
        for asset in assets {
            let Some(bytes) = self.tree.read(&asset, self.warnings) else {
                omitted.push(asset);
                continue;
            };
            if let Some(entry) = self.licenses.of(&asset) {
                other.insert(asset.clone(), json!(entry.license));
            }
            self.content(&id, &asset, bytes);
        }
        if !omitted.is_empty() {
            ext.insert("omitted_files".into(), json!(omitted));
        }
        if !other.is_empty() {
            ext.insert("asset_licenses".into(), Value::Object(other));
        }
        self.state(&mut resource, Some(file));
        self.out.resources.push(resource);
        self.content(&id, file, Bytes::Text(source));
    }

    /// Reports a piece whose code and manifest entry name different libraries.
    fn check_libraries(&mut self, file: &str, piece: &Piece, loads: &[(String, u32)]) {
        let Some(mut listed) = piece.libraries.clone() else {
            return;
        };
        let loads = loads.iter().map(|(l, _)| l.trim_start_matches("lib/"));
        let mut loaded: Vec<_> = loads.map(|l| l.trim_end_matches(".ps")).collect();
        listed.sort();
        loaded.sort_unstable();
        if listed != loaded {
            self.warnings.add(format!(
                "{file}: loads {loaded:?} but {MANIFEST} lists {listed:?}"
            ));
        }
    }

    /// Folders of the plugin's skills. Their version statements are read here,
    /// because they also cover libraries.
    fn find_skills(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for folder in skills::find(&self.tree.files) {
            let file = format!("{folder}/{}", skills::FILE);
            if folder.starts_with("plugin-chatgpt/cloud/") {
                self.warnings
                    .add(format!("{file}: skipped, it holds edits to another skill"));
                continue;
            }
            if !["plugin/skills/", "plugin-chatgpt/skills/"]
                .iter()
                .any(|p| folder.starts_with(p))
            {
                self.warnings
                    .add(format!("{file}: skipped, not a skill of the plugin"));
                continue;
            }
            let Some(text) = self.tree.read_text(&file, self.warnings) else {
                continue;
            };
            if text.contains("{{") {
                self.warnings.add(format!(
                    "{file}: skipped, a template whose placeholders only a build fills in"
                ));
                continue;
            }
            let id = format!("skill/{}", stem(&folder));
            self.versions.read_skill(&id, &file, &text);
            out.push(folder);
        }
        out
    }

    fn skills(&mut self, folders: &[String]) {
        let mut importer = Importer::new("skill", None);
        for folder in folders {
            let (tree, out) = (&mut self.tree, &mut self.out);
            if importer
                .import(tree, folder, &self.from, out, self.warnings)
                .is_some()
            {
                let mut resource = self.out.resources.pop().expect("just added");
                self.state(&mut resource, Some(&format!("{folder}/{}", skills::FILE)));
                self.out.resources.push(resource);
            }
        }
    }

    /// Drops edges to libraries the source does not have.
    fn check_edges(&mut self) {
        let known: HashSet<_> = self.out.resources.iter().map(|r| r.id.as_str()).collect();
        let warnings = &mut self.warnings;
        self.out.edges.retain(|edge| {
            let found = known.contains(edge.to.as_str());
            if !found {
                warnings.add(format!(
                    "{}: no {} in the source, edge dropped ({})",
                    edge.from, edge.to, edge.evidence
                ));
            }
            found
        });
    }
}

/// The part of `%%Title: x.ps — what it is` after the file name, or the first
/// sentence of the comments.
fn tagline(file: &str, top: &Header) -> String {
    let own = file.rsplit('/').next().unwrap_or(file);
    let rest = |text: &str| {
        let text = text.strip_prefix(own).unwrap_or(text).trim_start();
        text.trim_start_matches(['—', '-']).trim_start().to_owned()
    };
    let title = top.title.as_deref().map(rest).filter(|t| !t.is_empty());
    let first = top.paragraphs.first().map(|p| shorten(&rest(&p.text), 200));
    title.or(first).unwrap_or_else(|| own.to_owned())
}

/// `Oil strokes (issue #47)` is `Oil strokes`.
fn without_issue(title: &str) -> String {
    let cut = title.rsplit_once(" (issue #").filter(|(_, n)| {
        let digits = n.strip_suffix(')').unwrap_or_default();
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    });
    cut.map_or(title, |(t, _)| t).to_owned()
}

/// `0 0 620 820` is `620x820`.
fn page_size(bounding_box: &str) -> Option<String> {
    match bounding_box.split_whitespace().collect::<Vec<_>>()[..] {
        ["0", "0", w, h] if w.parse::<u32>().is_ok() && h.parse::<u32>().is_ok() => {
            Some(format!("{w}x{h}"))
        }
        _ => None,
    }
}

/// Paintkit demos and dry-media specimens.
fn is_demo(file: &str) -> bool {
    let name = file.strip_prefix("examples/");
    let Some(name) = name.and_then(|f| f.strip_suffix(".ps")) else {
        return false;
    };
    let paintkit = name.starts_with("paintkit_") && name.ends_with("_demo");
    let dry = name.starts_with("dry") && name.ends_with("_specimen");
    !name.contains('/') && (paintkit || dry)
}
