# Deep research engine — System 4 (Phase 3)

Dream Agent researches **before** it implements. When a goal needs
facts — competitors, prices, libraries, limitations — the agent runs
a research step first, and the plan is built on what the research
actually found, not on what the model already believes.

## What it does

- **Multi-engine search** (`core/research`, crate `dream-research`):
  - DuckDuckGo HTML search (no key, free endpoint).
  - Wikipedia API search (no key).
  - GitHub public API search (no key) — repositories and code
    references for a topic. Used at `--depth deep`.
  - Page fetch + HTML stripping for `--depth deep`.
  - PDF text extraction via the `pdftotext` binary when installed;
    when it is missing the engine reports "PDF extraction
    unavailable" instead of pretending to have read the PDF.
  - A provider-key search path exists in the design (set a key and
    a compatible endpoint in config); no key is bundled and none is
    required for the default engines.
- **Source credibility scoring** — a heuristic, labelled as such:
  domain tier (e.g. official docs and Wikipedia score higher than
  an unknown blog) plus corroboration count (how many independent
  sources say the same thing). The score is a ranking aid, not a
  truth value.
- **Cross-source verification** — a claim is marked **verified**
  only when **2+ independent domains** corroborate it. One source
  = single-source claim (plausible, not verified). Anything the
  model adds without a source = assumption or estimate, listed in
  its own section. Contradictions between sources are detected and
  listed with both sides cited.
- **Citation management** — every claim in a report carries its
  source URLs. The report never presents an uncited claim as fact.
- **Report generation** — Markdown with sections: Verified facts,
  Single-source claims, Assumptions and estimates, Contradictions,
  Sources (with credibility scores and the engine that found them),
  Engine notes (which engines succeeded, which failed, and why).

## CLI

```sh
dream research "<topic>" --depth quick|deep --out research-<slug>.md
```

- `quick` (default): DuckDuckGo + Wikipedia.
- `deep`: adds GitHub search and fetches the top result pages.
- The report is written to `--out` (default
  `research-<slug>.md` in the current directory) and a one-line
  summary is printed: sources, verified facts, single-source
  claims, assumptions, contradictions.

The agent loop can run a research step before coding: the Planner
emits research steps for goals that ask for investigation, and the
`research_topic` tool (29th tool, Network category) writes its
report to `research/<slug>.md` inside the workspace.

## Transport — read this before debugging "no sources"

Search engines are fetched over HTTPS by the shared HTTP layer
(`core/http`, crate `dream-http`):

1. Native rustls client first, with the **system** certificate
   store (via `rustls-native-certs`) plus Mozilla roots, and
   `HTTPS_PROXY`/`https_proxy` honoured for non-local hosts
   (ureq does not read proxy env vars on its own). Local hosts
   never go through the proxy.
2. If the native client fails, the system **`curl`** binary is
   tried (it uses the OS TLS stack). This exists because some
   TLS-terminating proxies accept OpenSSL (curl) but close rustls
   sessions before any response bytes — observed in the Dream Agent
   dev VM in November 2026, where the native client failed for
   every host and curl succeeded for every host.
3. If both fail, the engine reports the failure honestly
   ("No live sources could be reached") and the report contains
   zero verified facts. **Results are never invented.**

The proxy URL may contain credentials; it is never logged.

## What is NOT here yet

- No paid search API integration (no key handling wired in yet).
- No JavaScript-rendered page scraping (static HTML only).
- No vector-based relevance ranking of sources (TF-IDF over
  memory exists; a vector index landed in Phase 5 — see
  `docs/MEMORY.md`).
- Credibility scores are heuristics, not ground truth — a
  well-known domain can still publish something wrong, and an
  unknown domain can be right. Corroboration is the stronger
  signal, and the report shows both.
