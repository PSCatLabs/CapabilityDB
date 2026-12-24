//! Reading: search, describe and content over one open catalog file.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use duckdb::types::Value;
use duckdb::{Connection, OptionalExt, params};
use nosewise_core::collection::{Content, Edge, Header, Record, Resource};
use nosewise_core::embed::Embedder;
use nosewise_core::rank::{Bm25, fuse, tokens};
use nosewise_core::search::{
    Compatibility, ContentRequest, ContentResponse, DEFAULT_CONTENT_CHARS, DEFAULT_LIMIT,
    DescribeRequest, Description, FileEntry, Hit, MAX_CONTENT_CHARS, MAX_LIMIT, MAX_QUERY_CHARS,
    MAX_REPHRASED, Match, QueryError, SearchRequest, SearchResponse, Via, compatibility,
};

use crate::db::StoredSpace;
use crate::snippet::{clip, snippet};
use crate::{CollectionInfo, StoreError, build, catalog_path, db, page};

/// Matching records shown for one resource, and the most that one resource
/// can put in either list, so a large one cannot fill it.
const MAX_MATCHES: usize = 3;
/// Records taken from each list. More than `MAX_LIMIT * MAX_MATCHES`, so
/// either list alone can fill the largest answer. Several wordings gain from long
/// lists, where one can support what another found.
const POOL: usize = 400;
/// Weight of each text in `rephrased`, with `query` at 1, so that two guesses
/// do not outvote the request itself.
const REPHRASED: f64 = 0.5;
const MAX_TITLE_CHARS: usize = 200;
const MAX_SUMMARY_CHARS: usize = 1_000;
/// Files and edges listed by `describe`.
const MAX_LISTED: usize = 200;

/// How search orders results. [`Searcher::search`] uses the default.
///
/// A weight of 0 turns a list off: `words: 0.0` searches by meaning only, and
/// with `meaning: 0.0` the embedder is not used at all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RankOptions {
    pub meaning: f64,
    pub words: f64,
    /// Put exact names first.
    pub names: bool,
}

impl Default for RankOptions {
    fn default() -> Self {
        RankOptions {
            meaning: 1.0,
            words: 0.5,
            names: true,
        }
    }
}

/// A read-only view of the catalog. It answers from the file it opened, also
/// while and after another process replaces it, until [`Searcher::refresh`].
pub struct Searcher {
    path: PathBuf,
    state: State,
}

struct State {
    conn: Mutex<Connection>,
    identity: Identity,
    /// Keeps the file's number from being used again for a newer catalog.
    _file: File,
    stored: StoredSpace,
    collections: Vec<CollectionInfo>,
    resources: Vec<Entry>,
    /// By `collection:id`.
    references: HashMap<String, u32>,
    /// By position, the same as in `words` and in the table.
    records: Vec<RecordEntry>,
    vectors: usize,
    words: Bm25,
    /// Lowercase name to resources, and the record that has the name if it is
    /// not a name of the resource itself.
    names: HashMap<String, Vec<(u32, Option<u32>)>>,
}

struct Entry {
    reference: String,
    /// Position in `State::collections`.
    collection: usize,
    first_record: Option<u32>,
    /// Without `ext` and `usage`, which only `describe` needs.
    resource: Resource,
}

struct RecordEntry {
    resource: u32,
    vector: u32,
}

#[derive(Debug, Clone, PartialEq)]
struct Identity {
    #[cfg(unix)]
    inode: (u64, u64),
    length: u64,
    modified: Option<SystemTime>,
}

impl Identity {
    fn of(m: &Metadata) -> Self {
        Identity {
            #[cfg(unix)]
            inode: {
                use std::os::unix::fs::MetadataExt;
                (m.dev(), m.ino())
            },
            length: m.len(),
            modified: m.modified().ok(),
        }
    }
}

struct Ranked {
    resource: u32,
    matches: Vec<(u32, Vec<Via>)>,
}

/// Best first.
struct Candidates {
    /// A list for each wording of the request.
    meaning: Vec<Vec<u32>>,
    words: Vec<Vec<u32>>,
    /// Resources with the exact name, and the records that have it.
    named: BTreeMap<u32, Named>,
}

#[derive(Default)]
struct Named {
    itself: bool,
    records: Vec<u32>,
}

impl Searcher {
    pub fn open(dir: &Path) -> Result<Self, QueryError> {
        let path = catalog_path(dir);
        let state = State::load(&path)?;
        Ok(Searcher { path, state })
    }

    /// Opens the catalog again if the file was replaced. True if it was. On an
    /// error the open catalog stays in use.
    pub fn refresh(&mut self) -> Result<bool, QueryError> {
        let now = fs::metadata(&self.path).map_err(|e| no_catalog(&self.path, &e))?;
        if Identity::of(&now) == self.state.identity {
            return Ok(false);
        }
        self.state = State::load(&self.path)?;
        Ok(true)
    }

    pub fn collections(&self) -> Vec<CollectionInfo> {
        self.state.collections.clone()
    }

    pub fn search(
        &self,
        r: &SearchRequest,
        e: &dyn Embedder,
    ) -> Result<SearchResponse, QueryError> {
        self.search_with(r, e, &RankOptions::default())
    }

    /// Search with other weights, for evaluation.
    ///
    /// There is always a nearest neighbour, so "matching" means being among
    /// the best records by meaning, by words, or having the exact name.
    /// `truncated` says there were more such resources than were returned.
    /// `incompatible` counts resources that `runtimes` rules out and that
    /// would have ranked above the last one returned at this `limit`, or all
    /// that matched if fewer than `limit` are returned.
    pub fn search_with(
        &self,
        r: &SearchRequest,
        e: &dyn Embedder,
        options: &RankOptions,
    ) -> Result<SearchResponse, QueryError> {
        self.state.search(r, e, options)
    }

    /// Edges are listed from and to the resource, those from it first. Both
    /// ends are given as `collection:id`.
    pub fn describe(&self, r: &DescribeRequest) -> Result<Description, QueryError> {
        self.state.describe(r)
    }

    pub fn content(&self, r: &ContentRequest) -> Result<ContentResponse, QueryError> {
        self.state.content(r)
    }
}

impl State {
    fn load(path: &Path) -> Result<Self, QueryError> {
        // The file can be replaced between any two steps. While `file` is open
        // its number cannot be reused, so if the path still leads to it after
        // DuckDB opened the path, DuckDB opened the same file.
        for _ in 0..20 {
            let file = File::open(path).map_err(|e| no_catalog(path, &e))?;
            let metadata = file.metadata().map_err(|e| no_catalog(path, &e))?;
            let identity = Identity::of(&metadata);
            let opened = db::open(path);
            let now = fs::metadata(path).map_err(|e| no_catalog(path, &e))?;
            if Identity::of(&now) != identity {
                continue;
            }
            let opened = opened.map_err(|e| match e {
                StoreError::Database(e) => internal(e),
                e => QueryError::NoCatalog(e.to_string()),
            })?;
            return State::read(opened, identity, file);
        }
        Err(QueryError::Internal(
            "the catalog is being replaced over and over; try again".into(),
        ))
    }

    fn read(opened: db::Opened, identity: Identity, file: File) -> Result<Self, QueryError> {
        let db::Opened { conn, stored } = opened;
        let mut state = State {
            conn: Mutex::new(conn),
            identity,
            _file: file,
            stored,
            collections: Vec::new(),
            resources: Vec::new(),
            references: HashMap::new(),
            records: Vec::new(),
            vectors: 0,
            words: Bm25::default(),
            names: HashMap::new(),
        };
        state.fill()?;
        Ok(state)
    }

    fn fill(&mut self) -> Result<(), QueryError> {
        let conn = self.conn.get_mut().unwrap_or_else(PoisonError::into_inner);

        let mut positions = HashMap::new();
        let mut statement = conn
            .prepare("SELECT header FROM collections ORDER BY id")
            .map_err(internal)?;
        let mut rows = statement.query([]).map_err(internal)?;
        while let Some(row) = rows.next().map_err(internal)? {
            let header: Header = parse(row.get(0).map_err(internal)?)?;
            positions.insert(header.id.clone(), self.collections.len());
            self.collections.push(CollectionInfo {
                id: header.id,
                title: header.title,
                description: header.description,
                source: header.source,
                ..Default::default()
            });
        }

        let mut statement = conn
            .prepare("SELECT collection, json FROM resources ORDER BY collection, id")
            .map_err(internal)?;
        let mut rows = statement.query([]).map_err(internal)?;
        while let Some(row) = rows.next().map_err(internal)? {
            let id: String = row.get(0).map_err(internal)?;
            let mut resource: Resource = parse(row.get(1).map_err(internal)?)?;
            resource.ext.clear();
            resource.usage.clear();
            let collection = *positions.get(&id).ok_or_else(damaged)?;
            let info = &mut self.collections[collection];
            *info.kinds.entry(resource.kind.clone()).or_default() += 1;
            let reference = format!("{id}:{}", resource.id);
            let ix = self.resources.len() as u32;
            let own: HashSet<String> = [&reference, &resource.id, &resource.title]
                .map(|n| fold(n))
                .into();
            for name in own {
                self.names.entry(name).or_default().push((ix, None));
            }
            self.references.insert(reference.clone(), ix);
            self.resources.push(Entry {
                reference,
                collection,
                first_record: None,
                resource,
            });
        }

        let mut vectors: HashMap<String, u32> = HashMap::new();
        let mut statement = conn
            .prepare("SELECT text_hash, ix FROM vectors")
            .map_err(internal)?;
        let mut rows = statement.query([]).map_err(internal)?;
        while let Some(row) = rows.next().map_err(internal)? {
            let ix: i64 = row.get(1).map_err(internal)?;
            vectors.insert(row.get(0).map_err(internal)?, ix as u32);
        }
        self.vectors = vectors.len();

        let mut statement = conn
            .prepare("SELECT ix, collection, resource, text_hash, json FROM records ORDER BY ix")
            .map_err(internal)?;
        let mut rows = statement.query([]).map_err(internal)?;
        while let Some(row) = rows.next().map_err(internal)? {
            let ix = self.records.len() as u32;
            let stored: i64 = row.get(0).map_err(internal)?;
            let collection: String = row.get(1).map_err(internal)?;
            let resource: String = row.get(2).map_err(internal)?;
            let hash: String = row.get(3).map_err(internal)?;
            let record: Record = parse(row.get(4).map_err(internal)?)?;
            let vector = *vectors.get(&hash).ok_or_else(damaged)?;
            let resource = *self
                .references
                .get(&format!("{collection}:{resource}"))
                .ok_or_else(damaged)?;
            if stored != i64::from(ix) || vector as usize >= self.vectors {
                return Err(damaged());
            }
            let entry = &mut self.resources[resource as usize];
            entry.first_record.get_or_insert(ix);
            self.collections[entry.collection].records += 1;
            let mut text = record.embedding_text();
            for name in &record.names {
                text.push('\n');
                text.push_str(name);
            }
            self.words.add(&text);
            for name in record.names.iter().map(|n| fold(n)).collect::<HashSet<_>>() {
                let same = self.names.entry(name).or_default();
                same.push((resource, Some(ix)));
            }
            self.records.push(RecordEntry { resource, vector });
        }
        Ok(())
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn search(
        &self,
        r: &SearchRequest,
        e: &dyn Embedder,
        options: &RankOptions,
    ) -> Result<SearchResponse, QueryError> {
        let query = r.query.trim();
        let limit = self.check(r, options)?;

        // Everything below sees only resources that pass the filters, so the
        // others cannot take places in any list.
        let status: Vec<Option<Compatibility>> = self
            .resources
            .iter()
            .map(|entry| {
                self.passes(entry, r)
                    .then(|| compatibility(&entry.resource.requires, &r.runtimes))
            })
            .collect();
        let passes = |resource: u32| status[resource as usize].is_some();
        let fits = |resource: u32| {
            !matches!(
                status[resource as usize],
                None | Some(Compatibility::Incompatible { .. })
            )
        };

        let mut found = Candidates {
            meaning: Vec::new(),
            words: Vec::new(),
            named: BTreeMap::new(),
        };
        let wordings = || std::iter::once(query).chain(r.rephrased.iter().map(|s| s.trim()));
        for wording in wordings() {
            if options.meaning > 0.0 {
                found.meaning.push(self.by_meaning(wording, e, passes)?);
            }
            if options.words > 0.0 {
                let list = self
                    .words
                    .search(wording, usize::MAX, |ix| passes(self.records[ix].resource));
                found
                    .words
                    .push(list.into_iter().map(|(ix, _)| ix as u32).collect());
            }
        }
        // Only `query` can be an exact name: a guessed name must not win.
        if options.names {
            for &(resource, record) in self.names.get(&fold(query)).into_iter().flatten() {
                if passes(resource) {
                    let named = found.named.entry(resource).or_default();
                    named.itself |= record.is_none();
                    named.records.extend(record);
                }
            }
        }

        let ranked = self.rank(&found, options, fits);
        let shown = &ranked[..limit.min(ranked.len())];
        let incompatible = if status
            .iter()
            .any(|s| matches!(s, Some(Compatibility::Incompatible { .. })))
        {
            let all = self.rank(&found, options, passes);
            let last = shown
                .iter()
                .map(|s| all.iter().position(|a| a.resource == s.resource))
                .map(|p| p.unwrap_or(all.len()))
                .max()
                .filter(|_| shown.len() == limit)
                .unwrap_or(all.len());
            all[..last].iter().filter(|a| !fits(a.resource)).count()
        } else {
            0
        };

        let records = self.records_of(shown)?;
        let words: HashSet<String> = wordings().flat_map(tokens).collect();
        let mut response = SearchResponse {
            incompatible,
            ..Default::default()
        };
        for ranked_resource in shown {
            let entry = &self.resources[ranked_resource.resource as usize];
            let status = status[ranked_resource.resource as usize].clone();
            let hit = hit(
                entry,
                status.unwrap_or(Compatibility::Unstated),
                &ranked_resource.matches,
                &records,
                &words,
            )?;
            response.hits.push(hit);
            if let Some(budget) = r.token_budget
                && response.hits.len() > 1
                && serde_json::to_vec(&response).map_err(internal)?.len() > budget.saturating_mul(4)
            {
                response.hits.pop();
                break;
            }
        }
        response.truncated = ranked.len() > response.hits.len();
        Ok(response)
    }

    /// Checks the request and returns the limit.
    fn check(&self, r: &SearchRequest, options: &RankOptions) -> Result<usize, QueryError> {
        let bad = |message: String| Err(QueryError::InvalidRequest(message));
        if r.query.trim().is_empty() {
            return bad("query is empty; say what you want to do, or give an exact name".into());
        }
        if r.rephrased.len() > MAX_REPHRASED {
            return bad(format!("give at most {MAX_REPHRASED} texts in `rephrased`"));
        }
        if r.rephrased.iter().any(|s| s.trim().is_empty()) {
            return bad("a text in `rephrased` is empty; leave it out".into());
        }
        let texts = r.rephrased.iter().map(|s| ("a text in `rephrased`", s));
        for (name, text) in std::iter::once(("query", &r.query)).chain(texts) {
            let length = text.trim().chars().count();
            if length > MAX_QUERY_CHARS {
                return bad(format!(
                    "{name} has {length} characters, the most is {MAX_QUERY_CHARS}; shorten it to the task"
                ));
            }
        }
        let limit = r.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return bad(format!("limit is {limit}; use 1 to {MAX_LIMIT}"));
        }
        for id in &r.collections {
            if !self.collections.iter().any(|c| c.id == *id) {
                let known: Vec<&str> = self.collections.iter().map(|c| c.id.as_str()).collect();
                return Err(QueryError::NotFound(format!(
                    "no collection {id:?}; use one of: {}",
                    known.join(", ")
                )));
            }
        }
        // Authors choose tags freely, so a caller can only guess.
        let mut known: BTreeMap<&str, usize> = BTreeMap::new();
        if !r.tags.is_empty() {
            for entry in self.resources.iter().filter(|e| self.searched(e, r)) {
                for tag in &entry.resource.tags {
                    *known.entry(tag).or_default() += 1;
                }
            }
        }
        if let Some(tag) = r.tags.iter().find(|t| !known.contains_key(t.as_str())) {
            let mut most: Vec<_> = known.into_iter().collect();
            most.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
            let most: Vec<String> = most.iter().take(20).map(|(t, _)| clip(t, 60)).collect();
            return Err(QueryError::NotFound(match most.is_empty() {
                true => format!("no tag {tag:?}; nothing searched here has tags"),
                false => format!("no tag {tag:?}; use some of: {}", most.join(", ")),
            }));
        }
        for (runtime, version) in &r.runtimes {
            if semver::Version::parse(version).is_err() {
                return bad(format!(
                    "{version:?} is not a version of {runtime:?}; give all three numbers, for example \"1.2.0\", or leave it out"
                ));
            }
        }
        let weights = [options.meaning, options.words];
        if weights.iter().any(|w| !w.is_finite() || *w < 0.0) {
            return bad("weights must be 0 or more".into());
        }
        if weights == [0.0, 0.0] && !options.names {
            return bad("every way to search is turned off".into());
        }
        Ok(limit)
    }

    fn searched(&self, entry: &Entry, r: &SearchRequest) -> bool {
        let collection = &self.collections[entry.collection].id;
        r.collections.is_empty() || r.collections.contains(collection)
    }

    fn passes(&self, entry: &Entry, r: &SearchRequest) -> bool {
        self.searched(entry, r)
            && (r.kinds.is_empty() || r.kinds.contains(&entry.resource.kind))
            && r.tags.iter().all(|t| entry.resource.tags.contains(t))
    }

    /// All accepted records, nearest first. An exact scan.
    fn by_meaning(
        &self,
        query: &str,
        e: &dyn Embedder,
        accept: impl Fn(u32) -> bool,
    ) -> Result<Vec<u32>, QueryError> {
        if self.records.is_empty() {
            return Ok(Vec::new());
        }
        if e.space().document_id() != self.stored.document_id {
            return Err(QueryError::SpaceMismatch(format!(
                "the catalog was embedded with {} (space {}), and this query would use {} (space {}); \
                 use the same model and settings, or import the collections again with this one",
                self.stored.space.model,
                self.stored.document_id,
                e.space().model,
                e.space().document_id()
            )));
        }
        let vector = e.embed_query(query).map_err(internal)?;
        let vector = build::checked(vector, &self.stored.space).map_err(internal)?;
        let mut scores = vec![f32::NAN; self.vectors];
        {
            let conn = self.conn();
            let mut statement = conn
                .prepare_cached(&format!(
                    "SELECT ix, array_cosine_similarity(embedding, ?::FLOAT[{}]) FROM vectors",
                    self.stored.space.dimension
                ))
                .map_err(internal)?;
            let mut rows = statement.query([Value::List(vector)]).map_err(internal)?;
            while let Some(row) = rows.next().map_err(internal)? {
                let ix: i64 = row.get(0).map_err(internal)?;
                *scores.get_mut(ix as usize).ok_or_else(damaged)? = row.get(1).map_err(internal)?;
            }
        }
        let mut found: Vec<(f32, u32)> = (0..)
            .zip(&self.records)
            .filter(|(_, r)| accept(r.resource))
            .map(|(ix, r)| (scores[r.vector as usize], ix))
            .filter(|(score, _)| score.is_finite())
            .collect();
        found.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(found.into_iter().map(|(_, ix)| ix).collect())
    }

    fn rank(
        &self,
        found: &Candidates,
        options: &RankOptions,
        accept: impl Fn(u32) -> bool,
    ) -> Vec<Ranked> {
        let best = |list: &[u32]| {
            let mut taken: HashMap<u32, usize> = HashMap::new();
            list.iter()
                .copied()
                .filter(|&ix| {
                    let resource = self.records[ix as usize].resource;
                    accept(resource) && {
                        let n = taken.entry(resource).or_default();
                        *n += 1;
                        *n <= MAX_MATCHES
                    }
                })
                .take(POOL)
                .collect::<Vec<u32>>()
        };
        let meaning: Vec<_> = found.meaning.iter().map(|l| best(l)).collect();
        let words: Vec<_> = found.words.iter().map(|l| best(l)).collect();
        let weighted = [(options.meaning, &meaning), (options.words, &words)];
        let resources = |list: &[u32]| {
            let mut seen = HashSet::new();
            list.iter()
                .map(|&ix| self.records[ix as usize].resource)
                .filter(|&resource| seen.insert(resource))
                .collect::<Vec<u32>>()
        };

        // Each list ranks a resource by its best record there, and these ranks
        // are fused. Fusing records first would split the vote of a resource
        // whose best record by meaning is not its best by words.
        let lists: Vec<(f64, Vec<u32>)> = weighted
            .iter()
            .flat_map(|&(weight, lists)| {
                lists.iter().enumerate().map(move |(wording, list)| {
                    let share = if wording == 0 { 1.0 } else { REPHRASED };
                    (weight * share, resources(list))
                })
            })
            .collect();
        let lists: Vec<_> = lists.iter().map(|(w, l)| (*w, &l[..])).collect();
        let mut order: Vec<Ranked> = fuse(&lists)
            .into_iter()
            .map(|(resource, _)| Ranked {
                resource,
                matches: Vec::new(),
            })
            .collect();
        let mut at: HashMap<u32, usize> = (0..).zip(&order).map(|(i, r)| (r.resource, i)).collect();
        // The weights order resources. Evidence counts both lists alike, or the
        // lighter one would hardly ever be shown. A list that is off is empty.
        let lists: Vec<_> = meaning
            .iter()
            .chain(&words)
            .map(|l| (1.0, &l[..]))
            .collect();
        for (ix, _) in fuse(&lists) {
            let via = [(Via::Meaning, &meaning), (Via::Words, &words)]
                .into_iter()
                .filter(|(_, lists)| lists.iter().any(|l| l.contains(&ix)))
                .map(|(via, _)| via)
                .collect();
            let position = at[&self.records[ix as usize].resource];
            order[position].matches.push((ix, via));
        }

        for (&resource, named) in found.named.iter().filter(|(r, _)| accept(**r)) {
            let position = *at.entry(resource).or_insert_with(|| {
                order.push(Ranked {
                    resource,
                    matches: Vec::new(),
                });
                order.len() - 1
            });
            let matches = &mut order[position].matches;
            for &ix in &named.records {
                if !matches.iter().any(|(m, _)| *m == ix) {
                    matches.push((ix, Vec::new()));
                }
            }
            if matches.is_empty() {
                let first = self.resources[resource as usize].first_record;
                matches.extend(first.map(|ix| (ix, Vec::new())));
            }
            for (ix, via) in matches.iter_mut() {
                if named.itself || named.records.contains(ix) {
                    via.insert(0, Via::Name);
                }
            }
            // Stable: the rest keeps its order.
            matches.sort_by_key(|(ix, _)| !named.records.contains(ix));
        }
        order.sort_by_key(|r| !found.named.contains_key(&r.resource));
        for r in &mut order {
            r.matches.truncate(MAX_MATCHES);
        }
        order
    }

    fn records_of(&self, shown: &[Ranked]) -> Result<HashMap<u32, Record>, QueryError> {
        let wanted: Vec<String> = shown
            .iter()
            .flat_map(|r| &r.matches)
            .map(|(ix, _)| ix.to_string())
            .collect();
        let mut out = HashMap::new();
        if wanted.is_empty() {
            return Ok(out);
        }
        let conn = self.conn();
        let mut statement = conn
            .prepare(&format!(
                "SELECT ix, json FROM records WHERE ix IN ({})",
                wanted.join(", ")
            ))
            .map_err(internal)?;
        let mut rows = statement.query([]).map_err(internal)?;
        while let Some(row) = rows.next().map_err(internal)? {
            let ix: i64 = row.get(0).map_err(internal)?;
            out.insert(ix as u32, parse(row.get(1).map_err(internal)?)?);
        }
        Ok(out)
    }

    /// Finds a resource by `collection:id`.
    fn find<'a>(&'a self, reference: &'a str) -> Result<(&'a Entry, &'a str), QueryError> {
        let Some((collection, _)) = reference.split_once(':') else {
            return Err(QueryError::InvalidRequest(format!(
                "{reference:?} is not a ref; use the `ref` of a search result, written collection:id"
            )));
        };
        match self.references.get(reference) {
            Some(&ix) => Ok((&self.resources[ix as usize], collection)),
            None => Err(QueryError::NotFound(format!(
                "no resource {reference:?}; search again for its current `ref`"
            ))),
        }
    }

    fn describe(&self, r: &DescribeRequest) -> Result<Description, QueryError> {
        let (entry, collection) = self.find(&r.reference)?;
        let id = &entry.resource.id;
        let conn = self.conn();
        let resource: String = conn
            .query_row(
                "SELECT json FROM resources WHERE collection = ? AND id = ?",
                [collection, id],
                |row| row.get(0),
            )
            .map_err(internal)?;
        let mut files: Vec<FileEntry> = strings(
            &conn,
            "SELECT json, body IS NOT NULL FROM contents
             WHERE collection = ? AND resource = ? ORDER BY path LIMIT ?",
            params![collection, id, MAX_LISTED as i64 + 1],
        )?
        .into_iter()
        .map(|(json, stored)| {
            let c: Content = parse(json)?;
            Ok(FileEntry {
                path: c.path,
                media_type: c.media_type,
                bytes: c.bytes,
                sha256: c.sha256,
                url: c.url.filter(|_| !stored),
            })
        })
        .collect::<Result<_, QueryError>>()?;
        let mut edges: Vec<Edge> = strings(
            &conn,
            "SELECT json, from_ref = ?1 AS own FROM edges WHERE from_ref = ?1 OR to_ref = ?1
             ORDER BY own DESC, from_ref, to_ref, json LIMIT ?2",
            params![r.reference, MAX_LISTED as i64 + 1],
        )?
        .into_iter()
        .map(|(json, _)| parse(json))
        .collect::<Result<_, QueryError>>()?;
        let truncated = files.len() > MAX_LISTED || edges.len() > MAX_LISTED;
        files.truncate(MAX_LISTED);
        edges.truncate(MAX_LISTED);
        Ok(Description {
            reference: entry.reference.clone(),
            resource: parse(resource)?,
            files,
            edges,
            truncated,
        })
    }

    fn content(&self, r: &ContentRequest) -> Result<ContentResponse, QueryError> {
        let (entry, collection) = self.find(&r.reference)?;
        let max_chars = r.max_chars.unwrap_or(DEFAULT_CONTENT_CHARS);
        if !(1..=MAX_CONTENT_CHARS).contains(&max_chars) {
            return Err(QueryError::InvalidRequest(format!(
                "max_chars is {max_chars}; use 1 to {MAX_CONTENT_CHARS}, and `next_line` to read on"
            )));
        }
        if let Some((first, last)) = r.lines
            && (first == 0 || last < first)
        {
            return Err(QueryError::InvalidRequest(format!(
                "lines {first} to {last} is not a range; lines count from 1 and the first comes first"
            )));
        }
        let row: Option<(String, Option<String>)> = self
            .conn()
            .query_row(
                "SELECT json, body FROM contents WHERE collection = ? AND resource = ? AND path = ?",
                [collection, &entry.resource.id, &r.path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(internal)?;
        let Some((file, body)) = row else {
            return Err(QueryError::NotFound(format!(
                "{} has no file {:?}; describe it to see its files",
                entry.reference, r.path
            )));
        };
        let file: Content = parse(file)?;
        let Some(body) = body else {
            return Err(QueryError::NotStored(format!(
                "{:?} is not text or was not copied here; fetch it from {} and check that its sha256 is {}",
                file.path,
                file.url.unwrap_or_default(),
                file.sha256
            )));
        };
        let Some(page) = page::page(&body, r.lines, max_chars) else {
            let total = body.split_inclusive('\n').count().max(1);
            return Err(QueryError::InvalidRequest(format!(
                "{:?} has only {total} lines",
                file.path
            )));
        };
        Ok(ContentResponse {
            reference: entry.reference.clone(),
            path: file.path,
            media_type: file.media_type,
            sha256: file.sha256,
            lines: page.lines,
            total_lines: page.total_lines,
            text: page.text,
            next_line: page.next_line,
            line_cut: page.line_cut,
        })
    }
}

fn hit(
    entry: &Entry,
    compatibility: Compatibility,
    matches: &[(u32, Vec<Via>)],
    records: &HashMap<u32, Record>,
    words: &HashSet<String>,
) -> Result<Hit, QueryError> {
    let matches = matches
        .iter()
        .map(|(ix, via)| {
            let record = records.get(ix).ok_or_else(damaged)?;
            Ok(Match {
                role: record.role.clone(),
                title: clip(&record.title, MAX_TITLE_CHARS),
                snippet: snippet(&record.text, words),
                via: via.clone(),
                content: record.content.clone(),
            })
        })
        .collect::<Result<_, QueryError>>()?;
    let r = &entry.resource;
    Ok(Hit {
        reference: entry.reference.clone(),
        kind: r.kind.clone(),
        title: clip(&r.title, MAX_TITLE_CHARS),
        summary: clip(&r.summary, MAX_SUMMARY_CHARS),
        version: r.version.clone(),
        license: r.license.clone(),
        compatibility,
        matches,
    })
}

fn strings(
    conn: &Connection,
    sql: &str,
    params: impl duckdb::Params,
) -> Result<Vec<(String, bool)>, QueryError> {
    let mut statement = conn.prepare(sql).map_err(internal)?;
    statement
        .query_map(params, |row| Ok((row.get(0)?, row.get(1)?)))
        .and_then(|rows| rows.collect())
        .map_err(internal)
}

/// Names are compared without case.
fn fold(name: &str) -> String {
    name.trim().to_lowercase()
}

fn parse<T: serde::de::DeserializeOwned>(json: String) -> Result<T, QueryError> {
    serde_json::from_str(&json).map_err(internal)
}

fn internal(e: impl std::fmt::Display) -> QueryError {
    QueryError::Internal(e.to_string())
}

fn damaged() -> QueryError {
    QueryError::Internal(
        "the catalog contradicts itself; delete it and import the collections again".into(),
    )
}

fn no_catalog(path: &Path, e: &io::Error) -> QueryError {
    QueryError::NoCatalog(match e.kind() {
        io::ErrorKind::NotFound => {
            format!("there is no {}; import a collection first", path.display())
        }
        _ => format!("cannot read {}: {e}", path.display()),
    })
}
