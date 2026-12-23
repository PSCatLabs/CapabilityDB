# 0002: Local embeddings with candle and bge-small-en-v1.5

**Decision.** The default model is `BAAI/bge-small-en-v1.5` (MIT, 384 dimensions) at revision `5c38ec7c405ec4b44b94cc5a9bb96e735b38267a`, run with `candle`. The model is fetched once by an explicit command, checked against a pinned SHA-256, and loaded from disk after that. Search and indexing never use the network.

**Why.** Measured in the [technology audit](../audit/technology.md), section 4: no binary download at build, about 6 ms per query with Accelerate on an M4, and the same scores as ONNX. The bge query prefix is on for now; the evaluation set decides.

**Consequences.**
- Everything that affects a vector is in `Space`, and its hash is stored with each vector. Vectors from different spaces are never compared: a query against a catalog built in another space is an error.
- Changing the model means embedding everything again. Unchanged text in the same space is reused by hash.
- bge scores of unrelated text are 0.6 to 0.7, so scores are never shown or cut at a fixed value.
