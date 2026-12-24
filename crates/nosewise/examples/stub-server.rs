//! The MCP server with an embedder that needs no model, for the tests.
//! Arguments: the folder of a catalog made with the same embedder, and for how
//! many milliseconds each query should take.

use std::sync::Arc;
use std::time::Duration;

use nosewise::{Engine, Error, serve_stdio};
use nosewise_core::embed::{EmbedError, Embedder, Space, StubEmbedder};

struct Slow(StubEmbedder, Duration);

impl Embedder for Slow {
    fn space(&self) -> &Space {
        self.0.space()
    }
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        self.0.embed_documents(texts)
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        std::thread::sleep(self.1);
        self.0.embed_query(text)
    }
}

fn main() -> Result<(), Error> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a catalog folder");
    let delay = args
        .next()
        .map_or(0, |ms| ms.parse().expect("milliseconds"));
    serve_stdio(Engine::new(dir.into(), move || {
        let delay = Duration::from_millis(delay);
        Ok(Arc::new(Slow(StubEmbedder::default(), delay)))
    }))
}
