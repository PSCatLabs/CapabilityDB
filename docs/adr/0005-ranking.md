# 0005: Fuse meaning, words and exact names by rank, then group by resource

**Decision.** Rank resources by their best record, once by cosine similarity and once by BM25, and fuse the two orders with reciprocal rank fusion. Words weigh half as much as meaning. A query equal to a resource id, title or record name puts that resource first. Return resources, with up to three matching records as evidence, chosen from both lists alike.

**Why.** Meaning finds paraphrases, words find rare terms, and names must always win. Rank fusion needs no comparable scores. Without grouping, one large library fills the results with its own procedures and hides the skill that explains it.

**Consequences.**
- Relevance, trust and compatibility are separate. Known-incompatible resources are left out and counted; unknown compatibility is shown, not hidden.
- There is always a nearest neighbour, so a hit is not proof of a match. Responses say so.
- Fusing records first and grouping afterwards was tried and dropped: it splits the vote of a resource whose best record by meaning is not its best by words.
- The weight was chosen on the tuning half of the [evaluation set](../../eval), written before any results. See the [results](../../eval/RESULTS.md).
