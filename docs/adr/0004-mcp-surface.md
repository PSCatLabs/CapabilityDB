# 0004: Three read-only MCP tools

**Decision.** `search`, `describe` and `get_content`, with the types in `capdb-core/src/search.rs`. The CLI has the same three, with the same JSON. Importing, indexing and fetching a model are CLI commands only.

**Why.** An agent should see a small, fixed cost before it searches, then pay only for what it opens. Read-only tools can be allowed without a prompt for each call.

**Consequences.**
- Detail comes in steps: ranked hits with short evidence, then one resource, then one file or range of lines.
- Every response has a size limit, and says when it was cut and how to continue.
- `rmcp` sends structured results twice, once as text. The text copy is a short summary, and measurements count both.
- Content is returned as data. A found skill is not installed or activated: the agent or user copies it to a skills folder by hand.
- The MCP Skills extension could deliver whole skills natively. It waits until we know clients load skills that are not listed.
