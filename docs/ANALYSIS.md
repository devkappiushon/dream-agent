# Data analysis — Dream Agent (Phase 7, System 16)

```
dream analyze <file.csv|file.md> [--out report.md]
```

Real numbers computed from the file. Nothing is invented, and
empty cells are counted, never silently treated as zero.

## CSV

A small RFC 4180-style parser (quoted fields, `""` escapes,
commas and newlines inside quotes, CRLF). For each column:

- row/column counts, empty-cell count;
- numeric columns (at least half the non-empty cells parse as
  numbers): count, mean, median, min, max, population stddev,
  plus the number of non-numeric cells;
- categorical columns: top 5 values with counts.

Output: a Markdown report (`<file>.analysis.md` by default) and
the same numbers as JSON (returned by the library function for
other tools to consume).

Example:

```
# Analysis of sales.csv

3 data row(s), 3 column(s).

## price

- Empty cells: 0
- Numeric: n=3 mean=3.3333 median=3.0000 min=2.0000 max=5.0000 stddev=1.2472 (non-numeric cells: 0)
```

## Text / Markdown

Lines, words, characters, sentences, average words per sentence,
and the 10 most frequent content words (stopwords excluded).
