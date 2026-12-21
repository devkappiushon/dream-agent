//! `dream-creative` — creative production studio (Phase 7, System 17).
//!
//! Everything here produces a real file on disk, with sources
//! cited, and nothing is invented:
//!
//! * **Report** — Phase 3 research (live search, credibility,
//!   cross-source verification) written as Markdown with a
//!   Sources section. When no sources can be reached, the report
//!   says so instead of presenting unverified claims.
//! * **Slides** — a real self-contained HTML slide deck built
//!   from the same research: one slide per verified claim, a
//!   sources slide, keyboard navigation (arrow keys). Viewable in
//!   any browser, no build step.
//! * **Summary** — extractive summarisation: sentences scored by
//!   the frequency of their content words (stopwords excluded),
//!   top N kept in document order. No model, no paraphrase, no
//!   invented content — every sentence in the summary is a
//!   sentence from the source document.
//! * **Newsletter** — recent decisions from memory (with reasons)
//!   plus a quick research pass on the topic, as Markdown.

use anyhow::{anyhow, Result};
use dream_memory::MemoryStore;
use dream_research::{run_research, ResearchDepth};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Stopwords excluded from extractive-summary scoring.
pub const STOPWORDS: &[&str] = &[
    "the", "a", "an", "and", "or", "but", "of", "to", "in", "on", "for", "with", "as", "at", "by",
    "is", "are", "was", "were", "be", "been", "it", "its", "this", "that", "these", "those",
    "from", "into", "about", "over", "under", "after", "before", "between", "through", "during",
    "we", "you", "he", "she", "they", "i", "have", "has", "had", "do", "does", "did", "will",
    "would", "can", "could", "should", "may", "might", "not", "no", "so", "if", "then", "than",
    "also", "more", "most", "other", "some", "any", "all", "each", "when", "where", "which", "who",
    "what", "how", "why", "there", "here", "been", "being", "our", "your", "their",
];

/// Split text into sentences (keeps the terminator).
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        cur.push(ch);
        if matches!(ch, '.' | '!' | '?') {
            let s = cur.trim().to_string();
            if s.len() > 1 {
                out.push(s);
            }
            cur.clear();
        }
    }
    let s = cur.trim().to_string();
    if s.len() > 1 {
        out.push(s);
    }
    out
}

fn content_words(sentence: &str) -> Vec<String> {
    sentence
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| !STOPWORDS.contains(&w.as_str()) && w.len() > 2)
        .collect()
}

/// Extractive summary: the `max_sentences` highest-scoring
/// sentences, in document order. Purely computed from the text.
pub fn summarize_text(text: &str, max_sentences: usize) -> Vec<String> {
    let sentences = split_sentences(text);
    if sentences.len() <= max_sentences {
        return sentences;
    }
    let mut freq: HashMap<String, usize> = HashMap::new();
    for s in &sentences {
        for w in content_words(s) {
            *freq.entry(w).or_insert(0) += 1;
        }
    }
    let mut scored: Vec<(usize, f64)> = sentences
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let words = content_words(s);
            let score: usize = words
                .iter()
                .map(|w| freq.get(w).copied().unwrap_or(0))
                .sum();
            let norm = if words.is_empty() {
                0.0
            } else {
                score as f64 / words.len() as f64
            };
            // Mild preference for early sentences (lead bias).
            (i, norm + 0.1 * (1.0 - i as f64 / sentences.len() as f64))
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut picked: Vec<usize> = scored.iter().take(max_sentences).map(|(i, _)| *i).collect();
    picked.sort_unstable();
    picked.into_iter().map(|i| sentences[i].clone()).collect()
}

/// Slug for output filenames.
pub fn slug(topic: &str) -> String {
    topic
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(40)
        .collect()
}

/// Research a topic and write the Markdown report to `out`.
/// Returns the report markdown.
pub fn create_report(topic: &str, out: &Path) -> Result<String> {
    let report = run_research(topic, ResearchDepth::Deep)?;
    let mut md = report.to_markdown();
    if report.sources.is_empty() {
        md.push_str(
            "\n> Note: no live sources could be reached when this report was generated. \
             Nothing above is presented as verified — check the network and re-run.\n",
        );
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out, &md)?;
    Ok(md)
}

/// Build a self-contained HTML slide deck from live research.
/// Returns the path written.
pub fn create_slides(topic: &str, out: &Path) -> Result<PathBuf> {
    let report = run_research(topic, ResearchDepth::Quick)?;
    let verified: Vec<_> = report
        .verified
        .iter()
        .filter(|v| v.status == dream_research::ClaimStatus::Verified)
        .collect();
    let single: Vec<_> = report
        .verified
        .iter()
        .filter(|v| v.status == dream_research::ClaimStatus::SingleSource)
        .collect();
    let mut slides = String::new();
    slides.push_str(&format!(
        "<section><h1>{}</h1><p>Generated by Dream Agent from live research.<br>{} sources · {} verified facts.</p></section>\n",
        escape_html(topic),
        report.sources.len(),
        verified.len()
    ));
    if verified.is_empty() && single.is_empty() {
        slides.push_str(
            "<section><h2>No verified facts</h2><p>No live sources could be reached, or nothing could be cross-verified. This deck contains no claims presented as fact — re-run with network access.</p></section>\n",
        );
    }
    for v in &verified {
        slides.push_str(&format!(
            "<section><h2>Verified fact</h2><p>{}</p><p class=\"tag\">Verified by 2+ independent sources</p></section>\n",
            escape_html(&v.claim.text)
        ));
    }
    for v in single.iter().take(5) {
        slides.push_str(&format!(
            "<section><h2>Single-source claim</h2><p>{}</p><p class=\"tag\">Single source — treat as unconfirmed</p></section>\n",
            escape_html(&v.claim.text)
        ));
    }
    if !report.assumptions.is_empty() {
        let items: String = report
            .assumptions
            .iter()
            .map(|a| format!("<li>{}</li>", escape_html(a)))
            .collect();
        slides.push_str(&format!(
            "<section><h2>Assumptions</h2><ul>{}</ul></section>\n",
            items
        ));
    }
    let sources: String = report
        .sources
        .iter()
        .map(|s| {
            format!(
                "<li><a href=\"{}\">{}</a> <span class=\"tag\">{}</span></li>",
                escape_html(&s.url),
                escape_html(&s.title),
                escape_html(&s.engine)
            )
        })
        .collect();
    slides.push_str(&format!(
        "<section><h2>Sources</h2><ul>{}</ul></section>\n",
        sources
    ));
    let html = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<style>\nbody{{margin:0;font-family:system-ui,sans-serif;background:#0f1115;color:#e6e6e6;}}\nsection{{display:none;min-height:100vh;box-sizing:border-box;padding:12vh 8vw;}}\nsection.active{{display:block;}}\nh1{{font-size:56px;}} h2{{font-size:40px;color:#7fb3ff;}}\np{{font-size:26px;line-height:1.5;}}\n.tag{{color:#9aa;font-size:18px;}}\nli{{font-size:22px;line-height:1.6;}}\na{{color:#7fb3ff;}}\n#nav{{position:fixed;bottom:16px;right:20px;color:#9aa;}}\n</style>\n</head>\n<body>\n{}\n<div id=\"nav\">← → to navigate · <span id=\"n\"></span></div>\n<script>\nconst s=[...document.querySelectorAll('section')];let i=0;\nfunction show(){{s.forEach((el,j)=>el.classList.toggle('active',j===i));document.getElementById('n').textContent=(i+1)+' / '+s.length;}}\naddEventListener('keydown',e=>{{if(e.key==='ArrowRight')i=Math.min(i+1,s.length-1);if(e.key==='ArrowLeft')i=Math.max(i-1,0);show();}});\nshow();\n</script>\n</body>\n</html>\n",
        escape_html(topic),
        slides
    );
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out, &html)?;
    Ok(out.to_path_buf())
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Summarise a document on disk (extractive) and write
/// `<stem>.summary.md` next to it. Returns the summary path.
pub fn create_summary(file: &Path, max_sentences: usize) -> Result<PathBuf> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| anyhow!("cannot read {}: {}", file.display(), e))?;
    let picked = summarize_text(&text, max_sentences);
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string());
    let out = file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("{}.summary.md", stem));
    let original_sentences = split_sentences(&text).len();
    let md = format!(
        "# Summary of {}\n\n_Extractive summary: {} sentence(s) kept from {} in the source, in document order. No content was added or paraphrased._\n\n{}\n",
        file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        picked.len(),
        original_sentences,
        picked
            .iter()
            .map(|s| format!("- {}", s))
            .collect::<Vec<_>>()
            .join("\n")
    );
    std::fs::write(&out, md)?;
    Ok(out)
}

/// Build a Markdown newsletter from recent memory decisions plus
/// a quick research pass on the topic.
pub fn create_newsletter(topic: &str, data_dir: &Path, out: &Path) -> Result<String> {
    let mut md = format!("# Dream Agent newsletter — {}\n\n", topic);
    let memory = MemoryStore::open(&data_dir.join("memory.db"));
    match memory {
        Ok(store) => match store.recent_decisions(10) {
            Ok(decisions) => {
                if decisions.is_empty() {
                    md.push_str("## From memory\n\n_No decisions recorded yet — run some goals first and they will show up here._\n\n");
                } else {
                    md.push_str("## From memory — recent decisions\n\n");
                    for d in &decisions {
                        md.push_str(&format!("- **{}** — why: {}\n", d.decision, d.reason));
                    }
                    md.push('\n');
                }
            }
            Err(e) => md.push_str(&format!(
                "## From memory\n\n_Could not read decisions: {}_\n\n",
                e
            )),
        },
        Err(e) => md.push_str(&format!(
            "## From memory\n\n_Could not open memory: {}_\n\n",
            e
        )),
    }
    md.push_str("## Research\n\n");
    match run_research(topic, ResearchDepth::Quick) {
        Ok(report) => {
            let verified = report
                .verified
                .iter()
                .filter(|v| v.status == dream_research::ClaimStatus::Verified)
                .count();
            md.push_str(&format!(
                "{} source(s), {} verified fact(s).\n\n",
                report.sources.len(),
                verified
            ));
            for v in report.verified.iter().take(5) {
                md.push_str(&format!("- {} _{:?}_\n", v.claim.text, v.status));
            }
            md.push_str("\n### Sources\n\n");
            for s in &report.sources {
                md.push_str(&format!("- [{}]({}) ({})\n", s.title, s.url, s.engine));
            }
            if report.sources.is_empty() {
                md.push_str("_No live sources could be reached._\n");
            }
        }
        Err(e) => md.push_str(&format!("_Research failed: {}_\n", e)),
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(out, &md)?;
    Ok(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_split_on_terminators() {
        let s = split_sentences("Hello world. How are you? Fine!");
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], "Hello world.");
    }

    #[test]
    fn extractive_summary_keeps_source_sentences_only() {
        let text = "Rust is a systems programming language. It is known for memory safety. \
            The borrow checker enforces ownership rules. Rust is fast and reliable. \
            Many developers enjoy using Rust for servers. The language has a steep learning curve.";
        let picked = summarize_text(text, 2);
        assert_eq!(picked.len(), 2);
        for p in &picked {
            assert!(
                text.contains(p.as_str()),
                "summary sentence must come from the source"
            );
        }
    }

    #[test]
    fn summary_shorter_than_source_returns_source() {
        let text = "One sentence only.";
        assert_eq!(
            summarize_text(text, 5),
            vec!["One sentence only.".to_string()]
        );
    }

    #[test]
    fn summary_respects_document_order() {
        let text = "Alpha beta gamma. Delta epsilon zeta. Eta theta iota. Kappa lambda mu. \
            Nu xi omicron. Pi rho sigma. Tau upsilon phi. Chi psi omega. \
            Alpha beta gamma again. Delta epsilon zeta again.";
        let picked = summarize_text(text, 3);
        let mut idx: Vec<usize> = picked
            .iter()
            .map(|p| text.find(p.as_str()).unwrap())
            .collect();
        let sorted = {
            let mut v = idx.clone();
            v.sort();
            v
        };
        assert_eq!(idx, sorted, "picked sentences must be in document order");
        let _ = &mut idx;
    }

    #[test]
    fn slug_is_filesafe() {
        assert_eq!(slug("Rust Async Programming!"), "rust-async-programming");
        assert_eq!(slug(""), "");
    }

    #[test]
    fn summary_file_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "dream-creative-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("doc.md");
        std::fs::write(
            &src,
            "Rust is a systems language. It guarantees memory safety without a garbage collector. \
             The borrow checker is its core idea. Rust compiles to fast native code. \
             Developers use Rust for servers, CLIs and embedded work. The ecosystem is growing fast.",
        )
        .unwrap();
        let out = create_summary(&src, 2).unwrap();
        assert!(out.exists());
        let md = std::fs::read_to_string(&out).unwrap();
        assert!(md.contains("Extractive summary"));
        assert!(md.contains("2 sentence(s)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_missing_file_errors() {
        assert!(create_summary(Path::new("/tmp/definitely-missing-doc-xyz.md"), 3).is_err());
    }

    #[test]
    fn html_escape_is_safe() {
        assert_eq!(escape_html("<a>&\""), "&lt;a&gt;&amp;&quot;");
    }
}
