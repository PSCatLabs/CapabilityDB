//! Contracts shared by every part of the search tool.
//!
//! Nothing here knows where a collection came from. Importers write the
//! format in [`collection`]; the store, ranking and server read only that.

pub mod collection;
pub mod embed;
pub mod rank;
pub mod search;
