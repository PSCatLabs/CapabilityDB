//! Local embedding models. See docs/adr/0002-embeddings.md.
//!
//! [`fetch`] is the only code here that uses the network, and nothing calls it
//! implicitly. [`BgeSmall::load`] reads local files only.
//!
//! `cargo test --release -p nosewise-embed bge -- --ignored` runs the tests that
//! need `NOSEWISE_MODEL_DIR`; with `fetch` in place of `bge`, those that use the
//! network.

mod bge;
mod fetch;
mod files;

pub use bge::BgeSmall;
pub use fetch::{Progress, fetch};
pub use files::ModelError;
