# 0005: Fuse meaning, words and exact names by rank, then group by resource

**Decision.** Take the best records by cosine similarity and by BM25, and fuse them with reciprocal rank fusion. A query equal to a resource id, title or record name puts that resource first. Group records by resource and return resources, with the matching records as evidence.

**Why.** Meaning finds paraphrases, words find rare terms, and names must always win. Rank fusion needs no comparable scores. Without grouping, one large library fills the results with its own procedures and hides the skill that explains it.

**Consequences.**
- Relevance, trust and compatibility are separate. Known-incompatible resources are left out and counted; unknown compatibility is shown, not hidden.
- There is always a nearest neighbour, so a hit is not proof of a match. Responses say so.
- Weights and the query prefix are set from the [evaluation set](../../eval), which is written before looking at results.
