# 0002: Local embeddings with candle and bge-small-en-v1.5

**Decision.** The default model is `BAAI/bge-small-en-v1.5` (MIT, 384 dimensions) at revision `5c38ec7c405ec4b44b94cc5a9bb96e735b38267a`, run with `candle`. The model is fetched once by an explicit command, checked against a pinned SHA-256, and loaded from disk after that. Search and indexing never use the network.

**Why.** Measured in the [technology audit](../audit/technology.md), section 4: no binary download at build, about 6 ms per query with Accelerate on an M4, and the same scores as ONNX. The bge query prefix stays on: it made little difference in the [evaluation](../../eval/RESULTS.md).

**Consequences.**
- Everything that affects a vector is in `Space`. The catalog stores its `document_id()`, which leaves out the query prefix because document vectors do not depend on it. A query against a catalog with another `document_id()` is an error.
- The model's files are hashed in full at every load: 52 ms of 75 ms on an M4, once per process.
- Changing the model means embedding everything again. Unchanged text in the same space is reused by hash.
- bge scores of unrelated text are 0.6 to 0.7, so scores are never shown or cut at a fixed value.
