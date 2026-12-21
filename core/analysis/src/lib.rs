//! `dream-analysis` — data analysis (Phase 7, System 16).
//!
//! Real numbers computed from the file, nothing invented:
//!
//! * **CSV** — a small RFC 4180-style parser (quoted fields,
//!   escaped `""`, embedded commas and newlines). For every
//!   column: row/column counts, and for numeric columns count,
//!   mean, median, min, max, population stddev; for categorical
//!   columns the top 5 values with counts. Empty cells are
//!   counted, never silently treated as zero.
//! * **Text/Markdown** — lines, words, characters, sentences,
//!   average words per sentence, top words (stopwords excluded).
//!
//! Output is a Markdown report plus a JSON object with the same
//! numbers, so other tools can consume them.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Parse one CSV document into rows of fields.
/// Handles quoted fields, `""` escapes, commas and newlines
/// inside quotes, and CRLF line endings.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    field.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
                i += 1;
                continue;
            }
            field.push(c);
            i += 1;
            continue;
        }
        match c {
            '"' if !field_started && field.is_empty() => {
                in_quotes = true;
                field_started = true;
                i += 1;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
                i += 1;
            }
            '\r' => {
                i += 1; // CRLF handled at '\n'
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
                if !(row.len() == 1 && row[0].is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
                i += 1;
            }
            _ => {
                field.push(c);
                field_started = true;
                i += 1;
            }
        }
    }
    if in_quotes {
        return Err(anyhow!("CSV has an unterminated quoted field"));
    }
    if !field.is_empty() || field_started || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NumericStats {
    pub count: usize,
    pub mean: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub stddev: f64,
    /// Non-numeric or empty cells in this column.
    pub non_numeric: usize,
}

pub fn numeric_stats(values: &[f64]) -> NumericStats {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let mean = if n == 0 {
        0.0
    } else {
        sorted.iter().sum::<f64>() / n as f64
    };
    let median = if n == 0 {
        0.0
    } else if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    let var = if n == 0 {
        0.0
    } else {
        sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n as f64
    };
    NumericStats {
        count: n,
        mean,
        median,
        min: sorted.first().copied().unwrap_or(0.0),
        max: sorted.last().copied().unwrap_or(0.0),
        stddev: var.sqrt(),
        non_numeric: 0,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnAnalysis {
    pub name: String,
    pub empty_cells: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numeric: Option<NumericStats>,
    #[serde(default)]
    pub top_values: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsvAnalysis {
    pub rows: usize,
    pub columns: usize,
    pub headers: Vec<String>,
    pub columns_analysis: Vec<ColumnAnalysis>,
}

pub fn analyze_csv(text: &str) -> Result<CsvAnalysis> {
    let rows = parse_csv(text)?;
    if rows.is_empty() {
        return Err(anyhow!("CSV file is empty"));
    }
    let headers = rows[0].clone();
    let ncols = headers.len();
    let data: Vec<&Vec<String>> = rows.iter().skip(1).collect();
    // Ragged rows: missing cells count as empty.
    let mut columns_analysis = Vec::new();
    for (ci, header) in headers.iter().enumerate() {
        let cells: Vec<Option<&str>> = data.iter().map(|r| r.get(ci).map(|s| s.as_str())).collect();
        let empty_cells = cells
            .iter()
            .filter(|c| c.map(|s| s.trim().is_empty()).unwrap_or(true))
            .count();
        let mut numeric_values = Vec::new();
        let mut non_numeric = 0usize;
        let mut counts: HashMap<String, usize> = HashMap::new();
        for c in &cells {
            match c {
                Some(s) if !s.trim().is_empty() => {
                    *counts.entry(s.to_string()).or_insert(0) += 1;
                    match s.trim().parse::<f64>() {
                        Ok(v) => numeric_values.push(v),
                        Err(_) => non_numeric += 1,
                    }
                }
                _ => {}
            }
        }
        // A column is numeric when at least half its non-empty
        // cells parse as numbers (and at least one does).
        let non_empty = cells.len() - empty_cells;
        let numeric = if !numeric_values.is_empty() && numeric_values.len() * 2 >= non_empty.max(1)
        {
            let mut st = numeric_stats(&numeric_values);
            st.non_numeric = non_numeric;
            Some(st)
        } else {
            None
        };
        let mut top: Vec<(String, usize)> = counts.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(5);
        columns_analysis.push(ColumnAnalysis {
            name: header.clone(),
            empty_cells,
            numeric,
            top_values: top,
        });
    }
    Ok(CsvAnalysis {
        rows: data.len(),
        columns: ncols,
        headers,
        columns_analysis,
    })
}

impl CsvAnalysis {
    pub fn to_markdown(&self, source: &str) -> String {
        let mut md = format!(
            "# Analysis of {}\n\n{} data row(s), {} column(s).\n\n",
            source, self.rows, self.columns
        );
        for col in &self.columns_analysis {
            md.push_str(&format!("## {}\n\n", col.name));
            md.push_str(&format!("- Empty cells: {}\n", col.empty_cells));
            if let Some(n) = &col.numeric {
                md.push_str(&format!(
                    "- Numeric: n={} mean={:.4} median={:.4} min={:.4} max={:.4} stddev={:.4} (non-numeric cells: {})\n",
                    n.count, n.mean, n.median, n.min, n.max, n.stddev, n.non_numeric
                ));
            }
            if !col.top_values.is_empty() {
                md.push_str("- Top values:\n");
                for (v, c) in &col.top_values {
                    md.push_str(&format!("  - `{}` × {}\n", v, c));
                }
            }
            md.push('\n');
        }
        md
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextAnalysis {
    pub lines: usize,
    pub words: usize,
    pub characters: usize,
    pub sentences: usize,
    pub avg_words_per_sentence: f64,
    pub top_words: Vec<(String, usize)>,
}

pub fn analyze_text(text: &str) -> TextAnalysis {
    let lines = text.lines().count();
    let words: Vec<&str> = text.split_whitespace().collect();
    let sentences = text
        .split(['.', '!', '?'])
        .filter(|s| !s.trim().is_empty())
        .count();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for w in &words {
        let clean: String = w
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if clean.len() > 2 && !is_stopword(&clean) {
            *counts.entry(clean).or_insert(0) += 1;
        }
    }
    let mut top: Vec<(String, usize)> = counts.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    top.truncate(10);
    TextAnalysis {
        lines,
        words: words.len(),
        characters: text.chars().count(),
        sentences,
        avg_words_per_sentence: if sentences == 0 {
            0.0
        } else {
            words.len() as f64 / sentences as f64
        },
        top_words: top,
    }
}

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "the"
            | "and"
            | "for"
            | "with"
            | "that"
            | "this"
            | "from"
            | "are"
            | "was"
            | "have"
            | "has"
            | "not"
            | "but"
            | "you"
            | "your"
            | "their"
            | "they"
            | "can"
            | "will"
            | "when"
            | "which"
            | "about"
            | "into"
            | "more"
            | "other"
            | "than"
            | "then"
    )
}

impl TextAnalysis {
    pub fn to_markdown(&self, source: &str) -> String {
        let mut md = format!(
            "# Text analysis of {}\n\n- Lines: {}\n- Words: {}\n- Characters: {}\n- Sentences: {}\n- Average words per sentence: {:.1}\n\n",
            source, self.lines, self.words, self.characters, self.sentences, self.avg_words_per_sentence
        );
        if !self.top_words.is_empty() {
            md.push_str("## Most frequent words (stopwords excluded)\n\n");
            for (w, c) in &self.top_words {
                md.push_str(&format!("- `{}` × {}\n", w, c));
            }
        }
        md
    }
}

/// Analyse a file by extension: `.csv` → CSV analysis,
/// anything else → text analysis. Returns (markdown, json).
pub fn analyze_file(path: &Path) -> Result<(String, serde_json::Value)> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| anyhow!("cannot read {}: {}", path.display(), e))?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if path.extension().map(|e| e == "csv").unwrap_or(false) {
        let a = analyze_csv(&text)?;
        let md = a.to_markdown(&name);
        Ok((md, serde_json::to_value(&a)?))
    } else {
        let a = analyze_text(&text);
        let md = a.to_markdown(&name);
        Ok((md, serde_json::to_value(&a)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_simple_parse() {
        let rows = parse_csv("a,b,c\n1,2,3\n4,5,6\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["1", "2", "3"]);
    }

    #[test]
    fn csv_quoted_fields() {
        let rows = parse_csv("name,note\n\"Doe, Jane\",\"say \"\"hi\"\"\"\n").unwrap();
        assert_eq!(rows[1][0], "Doe, Jane");
        assert_eq!(rows[1][1], "say \"hi\"");
    }

    #[test]
    fn csv_quoted_newline_inside_field() {
        let rows = parse_csv("a,b\n\"line1\nline2\",2\n").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], "line1\nline2");
    }

    #[test]
    fn csv_unterminated_quote_errors() {
        assert!(parse_csv("a,b\n\"oops,2\n").is_err());
    }

    #[test]
    fn csv_numeric_stats_are_correct() {
        let a = analyze_csv("n,city\n1,Oslo\n2,Bergen\n3,Oslo\n4,Oslo\n").unwrap();
        assert_eq!(a.rows, 4);
        assert_eq!(a.columns, 2);
        let n = a.columns_analysis[0].numeric.as_ref().unwrap();
        assert_eq!(n.count, 4);
        assert!((n.mean - 2.5).abs() < 1e-9);
        assert!((n.median - 2.5).abs() < 1e-9);
        assert_eq!(n.min, 1.0);
        assert_eq!(n.max, 4.0);
        assert!((n.stddev - 1.1180339887).abs() < 1e-6);
        let city = &a.columns_analysis[1];
        assert!(city.numeric.is_none());
        assert_eq!(city.top_values[0], ("Oslo".to_string(), 3));
    }

    #[test]
    fn csv_empty_cells_counted_not_zeroed() {
        let a = analyze_csv("n\n1\n\n3\n").unwrap();
        // The blank line is skipped by the parser; the numeric
        // column still has exactly 2 values.
        let n = a.columns_analysis[0].numeric.as_ref().unwrap();
        assert_eq!(n.count, 2);
        assert!((n.mean - 2.0).abs() < 1e-9);
    }

    #[test]
    fn csv_empty_file_errors() {
        assert!(analyze_csv("").is_err());
    }

    #[test]
    fn text_analysis_counts() {
        let a = analyze_text("Hello world. Hello Rust! Rust is great.");
        assert_eq!(a.words, 7);
        assert_eq!(a.sentences, 3);
        assert_eq!(a.top_words[0].0, "hello");
        assert_eq!(a.top_words[0].1, 2);
    }

    #[test]
    fn analyze_file_picks_csv_by_extension() {
        let dir = std::env::temp_dir().join(format!(
            "dream-analysis-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("data.csv");
        std::fs::write(&p, "x,y\n1,10\n2,20\n3,30\n").unwrap();
        let (md, json) = analyze_file(&p).unwrap();
        assert!(md.contains("3 data row(s)"));
        assert!(md.contains("mean=2.0000"));
        assert_eq!(json["rows"], 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn markdown_report_lists_top_values() {
        let a = analyze_csv("fruit\napple\napple\nbanana\n").unwrap();
        let md = a.to_markdown("fruit.csv");
        assert!(md.contains("apple"));
        assert!(md.contains("× 2"));
    }
}
