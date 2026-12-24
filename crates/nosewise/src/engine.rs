//! The three questions, answered the same for the command line and MCP.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nosewise_core::embed::{Embedder, Space};
use nosewise_core::search::{
    ContentRequest, ContentResponse, DescribeRequest, Description, SearchRequest, SearchResponse,
};
use nosewise_embed::BgeSmall;
use nosewise_store::{CollectionInfo, Searcher};

use crate::{Error, size};

type Load = Box<dyn Fn() -> Result<Arc<dyn Embedder>, Error> + Send + Sync>;

/// Opens the catalog and loads the model when they are first needed, and keeps
/// them. A failure is not kept, so once the user has fixed the cause the next
/// request works.
pub struct Engine {
    dir: PathBuf,
    load: Load,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    searcher: Option<Searcher>,
    embedder: Option<Arc<dyn Embedder>>,
}

impl Engine {
    pub fn new(
        dir: PathBuf,
        load: impl Fn() -> Result<Arc<dyn Embedder>, Error> + Send + Sync + 'static,
    ) -> Self {
        Engine {
            dir,
            load: Box::new(load),
            open: Mutex::default(),
        }
    }

    /// With the default model, read from `model_dir`.
    pub fn with_model(dir: PathBuf, model_dir: PathBuf) -> Self {
        Self::new(dir, move || Ok(Arc::new(BgeSmall::load(&model_dir)?)))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn search(&self, r: &SearchRequest) -> Result<SearchResponse, Error> {
        let mut open = self.current()?;
        let open = &mut *open;
        let searcher = open.searcher.as_ref().expect("opened by current");
        check_kinds(r, &searcher.collections())?;
        let embedder = self.embedder(&mut open.embedder)?;
        let mut r = r.clone();
        let budget = r.token_budget.unwrap_or(size::MAX_SEARCH_TOKENS);
        r.token_budget = Some(budget.min(size::MAX_SEARCH_TOKENS));
        let mut response = searcher.search(&r, &*embedder)?;
        size::limit_search(&mut response);
        Ok(response)
    }

    pub fn describe(&self, r: &DescribeRequest) -> Result<Description, Error> {
        let open = self.current()?;
        let searcher = open.searcher.as_ref().expect("opened by current");
        let mut description = searcher.describe(r)?;
        size::limit_description(&mut description);
        Ok(description)
    }

    pub fn content(&self, r: &ContentRequest) -> Result<ContentResponse, Error> {
        let open = self.current()?;
        let searcher = open.searcher.as_ref().expect("opened by current");
        Ok(searcher.content(r)?)
    }

    pub fn collections(&self) -> Result<Vec<CollectionInfo>, Error> {
        let open = self.current()?;
        let searcher = open.searcher.as_ref().expect("opened by current");
        Ok(searcher.collections())
    }

    /// Loads the model and says which space it embeds into.
    pub fn space(&self) -> Result<Space, Error> {
        Ok(self.embedder(&mut self.lock().embedder)?.space().clone())
    }

    fn lock(&self) -> MutexGuard<'_, Open> {
        // Requests only read, so a panic in one leaves nothing half done.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The catalog as it is now, also if it was replaced since the last call.
    fn current(&self) -> Result<MutexGuard<'_, Open>, Error> {
        let mut open = self.lock();
        match &mut open.searcher {
            Some(searcher) => {
                searcher.refresh()?;
            }
            none => *none = Some(Searcher::open(&self.dir)?),
        }
        Ok(open)
    }

    fn embedder(&self, slot: &mut Option<Arc<dyn Embedder>>) -> Result<Arc<dyn Embedder>, Error> {
        if let Some(e) = slot {
            return Ok(e.clone());
        }
        Ok(slot.insert((self.load)()?).clone())
    }
}

/// `kind` is an open vocabulary, so a caller can only guess. Without this, a
/// wrong guess looks like "nothing matches".
fn check_kinds(r: &SearchRequest, collections: &[CollectionInfo]) -> Result<(), Error> {
    let searched = |c: &&CollectionInfo| r.collections.is_empty() || r.collections.contains(&c.id);
    let mut known: Vec<&str> = collections
        .iter()
        .filter(searched)
        .flat_map(|c| c.kinds.keys().map(String::as_str))
        .collect();
    known.sort_unstable();
    known.dedup();
    // An unknown collection is reported by the search itself.
    if known.is_empty() || r.kinds.iter().all(|k| known.contains(&k.as_str())) {
        return Ok(());
    }
    known.truncate(20);
    let known: Vec<String> = known.into_iter().map(|k| size::clip(k, 60)).collect();
    Err(Error::new(
        "not_found",
        format!(
            "no such kind in {:?}; use some of: {}",
            r.kinds,
            known.join(", ")
        ),
    ))
}
