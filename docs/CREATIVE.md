# Creative production studio — Dream Agent (Phase 7, System 17)

Every command writes a real file on disk, with sources cited.
Nothing is invented.

## Report

```
dream create report "Rust async programming" [--out report.md]
```

Runs the Phase 3 research engine (deep: DuckDuckGo + Wikipedia +
GitHub + page fetches, credibility scoring, cross-source
verification) and writes the Markdown report. When no sources can
be reached, the report says so instead of presenting unverified
claims.

## Slides

```
dream create slides "Rust async programming" [--out slides.html]
```

Builds a self-contained HTML slide deck from the same research:
title slide, one slide per verified fact, single-source claims
labelled as unconfirmed, an assumptions slide, and a sources
slide. Open it in any browser; arrow keys navigate. No build step,
no external assets.

## Summary

```
dream create summary <file> [--sentences 5]
```

Extractive summarisation: sentences are scored by the frequency
of their content words (stopwords excluded), the top N are kept
in document order, and written to `<stem>.summary.md`. Every
sentence in the summary is a sentence from the source document —
nothing is added or paraphrased. The file states how many
sentences were kept out of how many in the source.

## Newsletter

```
dream create newsletter "Rust" [--out newsletter.md]
```

A Markdown newsletter with two sections: recent decisions from
memory (with reasons — the "why", not just the "what") and a
quick research pass on the topic with verified facts and sources.
When memory is empty or research is unreachable, the newsletter
says so.
