//! Checks an installation from end to end, without the network.

use std::fmt::Write;

use nosewise_core::collection::FORMAT;
use nosewise_core::search::SearchRequest;
use rmcp::model::ProtocolVersion;
use serde::Serialize;

use crate::paths::Paths;
use crate::render::printable;
use crate::{Engine, Error};

#[derive(Debug, Serialize)]
pub struct Report {
    pub version: &'static str,
    pub collection_format: &'static str,
    /// The newest one the server speaks.
    pub mcp_protocol: String,
    pub data_dir: String,
    pub model_dir: String,
    /// The catalog opens and has a schema this version reads.
    pub catalog: Check,
    /// The model's files have the right hashes and it loads.
    pub model: Check,
    /// A search works, so catalog and model use the same embedding space.
    pub search: Check,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub ok: bool,
    /// What was found, or the error with its code.
    pub detail: String,
}

impl From<Result<String, Error>> for Check {
    fn from(r: Result<String, Error>) -> Self {
        Check {
            ok: r.is_ok(),
            detail: r.unwrap_or_else(|e| e.to_string()),
        }
    }
}

pub fn run(engine: &Engine, paths: &Paths) -> Report {
    let collections = engine.collections();
    let records = collections
        .as_ref()
        .map_or(0, |all| all.iter().map(|c| c.records).sum::<usize>());
    let catalog: Check = collections
        .map(|all| format!("{} collections, {records} records", all.len()))
        .into();
    let model: Check = engine
        .space()
        .map(|s| {
            format!(
                "{} at {}, {} dimensions, space {}",
                s.model,
                s.revision.get(..12).unwrap_or(&s.revision),
                s.dimension,
                s.document_id()
            )
        })
        .into();
    let search = if !(catalog.ok && model.ok) {
        Err(Error::new("not_checked", "needs a catalog and a model"))
    } else if records == 0 {
        Err(Error::new(
            "no_catalog",
            "nothing to search; run `nosewise import FILE`",
        ))
    } else {
        let probe = SearchRequest {
            query: "how to start".into(),
            ..Default::default()
        };
        engine
            .search(&probe)
            .map(|_| "works; catalog and model use the same space".into())
    };
    Report {
        version: env!("CARGO_PKG_VERSION"),
        collection_format: FORMAT,
        mcp_protocol: ProtocolVersion::LATEST.to_string(),
        data_dir: paths.data.display().to_string(),
        model_dir: paths.model.display().to_string(),
        catalog,
        model,
        search: search.into(),
    }
}

impl Report {
    pub fn ok(&self) -> bool {
        self.catalog.ok && self.model.ok && self.search.ok
    }

    pub fn plain(&self) -> String {
        let mut out = format!(
            "nosewise {}, reads {}, MCP up to {}\ndata   {}\nmodel  {}\n",
            self.version,
            self.collection_format,
            self.mcp_protocol,
            printable(&self.data_dir),
            printable(&self.model_dir)
        );
        for (name, check) in [
            ("catalog", &self.catalog),
            ("model", &self.model),
            ("search", &self.search),
        ] {
            let state = if check.ok { "ok  " } else { "FAIL" };
            let _ = writeln!(out, "{state} {name}: {}", printable(&check.detail));
        }
        out
    }
}
