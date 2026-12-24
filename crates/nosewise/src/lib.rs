//! The command line and MCP server, as a library so that tests can start the
//! server with another embedder. See ADR 0004.

pub mod doctor;
mod engine;
mod error;
pub mod paths;
pub mod render;
mod server;
mod size;

pub use engine::Engine;
pub use error::Error;
pub use server::serve_stdio;
