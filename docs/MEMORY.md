# Advanced memory — System 6 (Phase 3)

Memory is what lets Dream Agent continue a project after weeks
away without making the user re-explain everything. Phase 3 keeps
the Phase 1 SQLite + FTS5 store and adds retrieval, structure,
compression, hygiene, and project continuity on top of it.

## Layers (unchanged from Phase 1)

- Short-term: in-memory working context for the current run.
- Conversations and sessions: SQLite.
- Project knowledge: SQLite + indexed documents.
- Execution history: append-only event log.
- Semantic retrieval and the knowledge graph: see below.

## Ranked retrieval — TF-IDF, honestly labelled

`dream memory ranked "<query>"` ranks memories with TF-IDF over
the FTS5 index instead of returning raw FTS matches in insertion
order. This is **not a vector database**: there are no embeddings
and no semantic similarity beyond shared terms. For vector-style
retrieval, see the next section (Phase 5).

## Vector index — Phase 5

`dream memory vector "<query>"` searches by cosine similarity
over embeddings stored as f32 blobs in the `vectors` table
(`dream memory index` rebuilds the index; searches rebuild it
automatically when it is empty, stale, or the mode changed).

Two modes, labelled honestly on every hit and in the CLI output:

- **`ollama`** — real embeddings from a local Ollama model
  (`nomic-embed-text`, or any model with "embed" in its name), if
  Ollama is running on `127.0.0.1:11434`. Start it with
  `ollama serve && ollama pull nomic-embed-text`.
- **`tfidf`** — TF-IDF vectors over a corpus vocabulary (up to 512
  terms), cosine similarity. This is vector-style retrieval, not a
  neural embedding — the mode is reported so nobody is misled.

The mode is re-probed on every search: start Ollama and the next
search switches to real embeddings. The HTTP API exposes the same
search at `GET /v1/memory/vector?q=...` with the mode in the
response.

## Knowledge graph

Memories can carry typed relations between entities:

- `decided_because` — a decision and the reason behind it
- `depends_on`, `caused_by`, `fixed_by`, `supersedes`,
  `relates_to`

The graph supports BFS path finding (`find_path`), so the agent
can answer "why did we choose X?" by walking from the decision to
its reason. **Memory stores WHY a decision was made, not just
what** — a decision row without a recorded reason is treated as
incomplete, and `dream memory summarize` preserves decisions and
their reasons while compressing the surrounding detail.

## Summarisation and context compression

- `dream memory summarize <session>` — compresses an old session
  into an extractive summary: decisions + reasons kept, detail
  dropped. Summaries are stored as memory rows, so they are
  searchable like everything else.
- `dream memory context --budget <tokens>` — builds a model
  context block within a token budget (estimated, ~4 chars per
  token). Oldest content is dropped or summarised first; the
  **safety policy and the current goal are pinned and never
  dropped**, whatever the budget. See "Context management" below.

## Hygiene

- `dream memory dedupe` — removes exact-duplicate memory rows
  and duplicate graph edges. (The FTS5 index is standalone, so
  deletes rebuild it — a bug found and fixed in Phase 3, where
  deleted rows left stale search results.)
- `dream memory expire --days <N>` — deletes conversation and
  attempt records older than N days. **Decisions are never
  expired**: the reason a choice was made outlives the chat that
  made it.

## Project continuity — `dream resume`

```sh
dream resume <project>
```

Restores a project's state after any gap: recent decisions (with
reasons), open tasks, and the last known state, printed as a
briefing the agent and the user can continue from. Projects are
tracked in memory with tasks and state (`dream run` records them);
`dream resume` for an unknown project says so plainly instead of
inventing a project.

## Context management

Context is a budget, not a hope:

- Token use is **estimated** before a call (character-based
  heuristic), and the context block is built to fit the budget.
- Ordering: safety policy first (pinned), current goal second
  (pinned), recent decisions, then history — oldest history is
  summarised, then dropped.
- Project-specific instructions live in `dream-agent.yaml` in the
  project root (name, mode, instructions, allowed tools). The
  parser is in the runtime; a malformed file is reported, not
  silently ignored.

## What is NOT here yet

- No real vector embeddings / vector DB (Phase 5+).
- No automatic cross-project knowledge transfer (the graph is
  per-project unless explicitly linked).
- Summarisation is extractive (keeps the most load-bearing
  sentences), not abstractive — the model does not rewrite history
  into new words.
