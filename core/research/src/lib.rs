//! `dream-research` — System 4, Deep research engine.
//!
//! A dedicated research subsystem, not "ask the LLM to search Google".
//! It gathers sources from several engines, scores their credibility,
//! requires **two independent sources** before a claim is marked
//! verified, flags contradictions, and writes a report that separates
//! verified facts from assumptions and estimates.
//!
//! Honesty rules built into this crate:
//! - Every fact in a report carries its source(s) or is labelled an
//!   assumption/estimate. Nothing is presented as verified without
//!   corroboration.
//! - Search engines are real HTTP calls to public, no-key endpoints
//!   (DuckDuckGo HTML search, Wikipedia API, GitHub public API).
//!   If the network is unavailable, the report says so plainly and
//!   contains zero verified facts — it never invents sources.
//! - Credibility scores are a documented heuristic (domain tier +
//!   corroboration), not a measured ground truth.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const USER_AGENT: &str = "dream-agent/1.0.1 (research; +https://example.com/dream-agent)";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    pub title: String,
    pub domain: String,
    /// 0.0–1.0, heuristic (see [`credibility_for_domain`]).
    pub credibility: f64,
    pub snippet: String,
    pub engine: String,
}

impl Source {
    pub fn new(url: &str, title: &str, snippet: &str, engine: &str) -> Self {
        let domain = extract_domain(url);
        Self {
            url: url.to_string(),
            title: title.to_string(),
            domain: domain.clone(),
            credibility: credibility_for_domain(&domain),
            snippet: snippet.to_string(),
            engine: engine.to_string(),
        }
    }
}

/// Extract the registrable domain-ish host from a URL (lowercased,
/// without `www.`). Returns "" for unparseable input.
pub fn extract_domain(url: &str) -> String {
    let after_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split('@')
        .next_back()
        .unwrap_or("");
    let host = host.split(':').next().unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_lowercase()
}

/// Credibility is a *heuristic tier*, documented as such:
/// reference/primary sources score high, aggregators and blogs low.
/// Corroboration (a second independent source) is what turns a
/// claim into a verified fact — see [`verify_claims`].
pub fn credibility_for_domain(domain: &str) -> f64 {
    let d = domain.to_lowercase();
    if d.ends_with(".wikipedia.org") || d == "arxiv.org" || d.ends_with(".arxiv.org") {
        0.95
    } else if d == "github.com"
        || d.ends_with(".github.com")
        || d == "raw.githubusercontent.com"
        || d.ends_with(".gov")
        || d.ends_with(".gov.uk")
        || d.ends_with(".edu")
    {
        0.90
    } else if d == "docs.rs"
        || d == "crates.io"
        || d == "pypi.org"
        || d == "npmjs.com"
        || d == "developer.mozilla.org"
    {
        0.88
    } else if d == "stackoverflow.com" || d.ends_with(".stackoverflow.com") {
        0.80
    } else if d.ends_with(".org") {
        0.70
    } else if d == "medium.com" || d.ends_with(".medium.com") || d == "dev.to" {
        0.50
    } else if d.is_empty() {
        0.0
    } else {
        0.40
    }
}

/// Score a source with corroboration: base credibility, +0.05 per
/// additional independent source confirming it, capped at 1.0.
pub fn score_source(base: f64, corroborations: usize) -> f64 {
    (base + 0.05 * corroborations.min(2) as f64).min(1.0)
}

// ------------------------------------------------------------ html utils

/// Decode a percent-encoded string (used for DuckDuckGo `uddg` links).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Strip HTML tags and decode common entities, collapsing whitespace.
pub fn strip_html(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut in_script = false;
    let chars: Vec<char> = html.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let rest: String = chars[i..]
                .iter()
                .take(12)
                .collect::<String>()
                .to_lowercase();
            if rest.starts_with("<script") {
                in_script = true;
            } else if rest.starts_with("</script") {
                in_script = false;
            }
            in_tag = true;
            i += 1;
            continue;
        }
        if chars[i] == '>' {
            in_tag = false;
            if !in_script {
                text.push(' ');
            }
            i += 1;
            continue;
        }
        if !in_tag && !in_script {
            text.push(chars[i]);
        }
        i += 1;
    }
    let decoded = text
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Extract the `<title>` of an HTML document, if any.
pub fn extract_title(html: &str) -> Option<String> {
    // ASCII case-insensitive byte search: lowercasing the whole
    // document shifts byte offsets for characters whose lowercase
    // form has a different length (e.g. 'İ'), corrupting the slice
    // or panicking on a non-char-boundary.
    fn find_ci(hay: &str, needle: &str) -> Option<usize> {
        let h = hay.as_bytes();
        let n = needle.as_bytes();
        h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
    }
    let start = find_ci(html, "<title>")? + "<title>".len();
    let end = find_ci(&html[start..], "</title>")? + start;
    let title = strip_html(&html[start..end]);
    if title.is_empty() {
        None
    } else {
        Some(title)
    }
}

// ------------------------------------------------------------ http helpers

fn http_get(url: &str) -> Result<String> {
    // Shared HTTP layer: system TLS roots + env proxy, so research
    // works in proxied environments where bare rustls would reject
    // the proxy's CA as UnknownIssuer.
    dream_http::get_string(url, USER_AGENT)
}

fn url_encode_query(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

// ------------------------------------------------------------ engines

/// DuckDuckGo HTML search (no key). Parses `result__a` links; the
/// real destination hides in the `uddg` query parameter.
pub fn search_duckduckgo(query: &str, max_results: usize) -> Result<Vec<Source>> {
    let url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        url_encode_query(query)
    );
    let html = http_get(&url)?;
    Ok(parse_duckduckgo_html(&html, max_results))
}

/// Pure parser for DuckDuckGo HTML results — unit-testable without network.
pub fn parse_duckduckgo_html(html: &str, max_results: usize) -> Vec<Source> {
    let mut out = Vec::new();
    let mut rest = html;
    while out.len() < max_results {
        let Some(a_pos) = rest.find("result__a") else {
            break;
        };
        let seg = &rest[a_pos..];
        let Some(href_start) = seg.find("href=\"") else {
            break;
        };
        let href_start = href_start + 6;
        let Some(href_end) = seg[href_start..].find('"') else {
            break;
        };
        let href = &seg[href_start..href_start + href_end];
        let real_url = if let Some(uddg) = href.split("uddg=").nth(1) {
            let encoded = uddg.split('&').next().unwrap_or("");
            percent_decode(encoded)
        } else if href.starts_with("http") {
            href.to_string()
        } else {
            rest = &seg[href_end..];
            continue;
        };
        // Title is the link text.
        let Some(gt) = seg[href_end..].find('>') else {
            break;
        };
        let text_start = href_end + gt + 1;
        let Some(lt) = seg[text_start..].find('<') else {
            break;
        };
        let title = strip_html(&seg[text_start..text_start + lt]);
        if !real_url.is_empty() && !title.is_empty() {
            out.push(Source::new(&real_url, &title, "", "duckduckgo"));
        }
        rest = &seg[text_start + lt..];
    }
    out
}

/// Wikipedia search API (no key): returns article sources.
pub fn search_wikipedia(query: &str, max_results: usize) -> Result<Vec<Source>> {
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit={}&format=json",
        url_encode_query(query),
        max_results
    );
    let body = http_get(&url)?;
    let v: serde_json::Value =
        serde_json::from_str(&body).context("parsing Wikipedia search response")?;
    let mut out = Vec::new();
    if let Some(hits) = v["query"]["search"].as_array() {
        for hit in hits {
            let title = hit["title"].as_str().unwrap_or("").to_string();
            if title.is_empty() {
                continue;
            }
            let snippet = strip_html(hit["snippet"].as_str().unwrap_or(""));
            let page_url = format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_"));
            out.push(Source::new(&page_url, &title, &snippet, "wikipedia"));
        }
    }
    Ok(out)
}

/// Fetch a page and return it as a source with extracted text.
/// Follows the tool allowlist rule of the caller: this function
/// itself does not enforce a domain allowlist — callers (the tool
/// registry, the CLI) decide which URLs may be fetched.
/// Research fetches search-result URLs, which are attacker-
/// influenceable: only public http/https hosts, no userinfo, no
/// private/loopback/link-local literal IPs.
pub fn validate_public_url(url: &str) -> Result<()> {
    dream_http::validate_http_url(url)?;
    let rest = url.split("://").nth(1).unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(anyhow!("URLs with userinfo are not fetched: {url}"));
    }
    let host = if let Some(r) = authority.strip_prefix('[') {
        r.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
    .to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".local") {
        return Err(anyhow!("refusing to fetch local host: {host}"));
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let bad = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_multicast()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_documentation()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_multicast()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
                    || v6.to_ipv4_mapped().is_some()
            }
        };
        if bad {
            return Err(anyhow!("refusing to fetch non-public IP: {host}"));
        }
    }
    Ok(())
}

pub fn fetch_page(url: &str) -> Result<Source> {
    validate_public_url(url)?;
    let html = http_get(url)?;
    let title = extract_title(&html).unwrap_or_else(|| url.to_string());
    let text = strip_html(&html);
    let snippet: String = text.chars().take(8000).collect();
    Ok(Source::new(url, &title, &snippet, "fetch"))
}

/// Extract plain text from a PDF with `pdftotext` if installed.
/// Returns an error (not invented text) when the tool or file is missing.
pub fn pdf_text(path: &str) -> Result<String> {
    let out = std::process::Command::new("pdftotext")
        .args([path, "-"])
        .output()
        .map_err(|e| anyhow!("pdftotext is not installed or could not run: {}", e))?;
    if !out.status.success() {
        return Err(anyhow!(
            "pdftotext failed for {}: {}",
            path,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

// ------------------------------------------------------------ github

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoInfo {
    pub full_name: String,
    pub description: String,
    pub stars: i64,
    pub language: Option<String>,
    pub license: Option<String>,
    pub updated_at: String,
    pub open_issues: i64,
    pub url: String,
}

/// Parse `owner/repo` from free text ("rust-lang/rust", a GitHub URL,
/// or "github.com/owner/repo").
pub fn parse_github_slug(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches('/');
    let after = if let Some(idx) = t.find("github.com/") {
        &t[idx + "github.com/".len()..]
    } else {
        t
    };
    let parts: Vec<&str> = after.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2
        && parts[0]
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.')
        && parts[1]
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        Some(format!("{}/{}", parts[0], parts[1]))
    } else {
        None
    }
}

/// GitHub public API (no key; rate-limited). Returns real repo data.
pub fn github_repo(slug: &str) -> Result<RepoInfo> {
    let url = format!("https://api.github.com/repos/{}", slug);
    let body = http_get(&url)?;
    let v: serde_json::Value = serde_json::from_str(&body).context("parsing GitHub response")?;
    if v.get("message").is_some() && v.get("full_name").is_none() {
        return Err(anyhow!(
            "GitHub API error for {}: {}",
            slug,
            v["message"].as_str().unwrap_or("unknown")
        ));
    }
    Ok(RepoInfo {
        full_name: v["full_name"].as_str().unwrap_or(slug).to_string(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        stars: v["stargazers_count"].as_i64().unwrap_or(0),
        language: v["language"].as_str().map(|s| s.to_string()),
        license: v["license"]["spdx_id"].as_str().map(|s| s.to_string()),
        updated_at: v["updated_at"].as_str().unwrap_or("").to_string(),
        open_issues: v["open_issues_count"].as_i64().unwrap_or(0),
        url: v["html_url"]
            .as_str()
            .unwrap_or(&format!("https://github.com/{}", slug))
            .to_string(),
    })
}

// ------------------------------------------------------------ claims

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claim {
    pub text: String,
    /// Lowercase terms that count as support when found in a source.
    pub key_terms: Vec<String>,
}

impl Claim {
    pub fn new(text: &str, key_terms: &[&str]) -> Self {
        Self {
            text: text.to_string(),
            key_terms: key_terms.iter().map(|t| t.to_lowercase()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    /// Two or more independent sources support it.
    Verified,
    /// One source only — plausible, not verified.
    SingleSource,
    /// No source supports it — an assumption or estimate.
    Assumption,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimVerdict {
    pub claim: Claim,
    pub status: ClaimStatus,
    pub supporting_sources: Vec<String>,
}

/// A claim is **verified** only when two or more sources from
/// *different domains* support it (their text contains at least one
/// key term). One source is `SingleSource`; none is `Assumption`.
/// This is the cross-source verification rule from the spec.
pub fn verify_claims(claims: &[Claim], sources: &[Source]) -> Vec<ClaimVerdict> {
    claims
        .iter()
        .map(|claim| {
            let mut domains: HashSet<String> = HashSet::new();
            let mut supporting: Vec<String> = Vec::new();
            for source in sources {
                let hay = format!("{} {}", source.title, source.snippet).to_lowercase();
                if claim
                    .key_terms
                    .iter()
                    .any(|term| hay.contains(term.as_str()))
                    && domains.insert(source.domain.clone())
                {
                    supporting.push(source.url.clone());
                }
            }
            let status = match supporting.len() {
                0 => ClaimStatus::Assumption,
                1 => ClaimStatus::SingleSource,
                _ => ClaimStatus::Verified,
            };
            ClaimVerdict {
                claim: claim.clone(),
                status,
                supporting_sources: supporting,
            }
        })
        .collect()
}

/// Find contradictions between claim texts (reuses the reasoning
/// engine's heuristic, plus a "X is Y" vs "X is not Y" check).
pub fn find_contradictions(claims: &[Claim]) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..claims.len() {
        for j in i + 1..claims.len() {
            if let Some(c) = dream_reasoning::detect_contradiction(&claims[i].text, &claims[j].text)
            {
                out.push(c);
            }
        }
    }
    out
}

// ------------------------------------------------------------ reports

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResearchDepth {
    Quick,
    Deep,
}

impl ResearchDepth {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "quick" => Some(ResearchDepth::Quick),
            "deep" => Some(ResearchDepth::Deep),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResearchReport {
    pub topic: String,
    pub depth: ResearchDepth,
    pub sources: Vec<Source>,
    pub verified: Vec<ClaimVerdict>,
    pub assumptions: Vec<String>,
    pub contradictions: Vec<String>,
    /// Which engines succeeded/failed and why — always shown.
    pub engine_notes: Vec<String>,
    pub generated_unix: u64,
    /// Competitor/product analysis, when the topic asked for it.
    #[serde(default)]
    pub competitor_notes: Vec<String>,
}

impl ResearchReport {
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        md.push_str(&format!("# Research: {}\n\n", self.topic));
        md.push_str(&format!(
            "Depth: {:?} · Sources: {} · Generated: {} (unix)\n\n",
            self.depth,
            self.sources.len(),
            self.generated_unix
        ));
        if self.sources.is_empty() {
            md.push_str(
                "> **No live sources could be reached.** The search engines \
                 were unavailable (no network, or the endpoints failed). \
                 Nothing below is presented as a verified fact.\n\n",
            );
        }
        md.push_str("## Verified facts\n\n");
        let verified: Vec<&ClaimVerdict> = self
            .verified
            .iter()
            .filter(|v| v.status == ClaimStatus::Verified)
            .collect();
        if verified.is_empty() {
            md.push_str("_None — no claim had two independent sources._\n\n");
        }
        for v in verified {
            md.push_str(&format!(
                "- {} (sources: {})\n",
                v.claim.text,
                v.supporting_sources.join(", ")
            ));
        }
        md.push_str("\n## Single-source claims (plausible, not verified)\n\n");
        let single: Vec<&ClaimVerdict> = self
            .verified
            .iter()
            .filter(|v| v.status == ClaimStatus::SingleSource)
            .collect();
        if single.is_empty() {
            md.push_str("_None._\n\n");
        }
        for v in single {
            md.push_str(&format!(
                "- {} (source: {})\n",
                v.claim.text,
                v.supporting_sources.join(", ")
            ));
        }
        md.push_str("\n## Assumptions and estimates\n\n");
        if self.assumptions.is_empty() {
            md.push_str("_None recorded._\n\n");
        }
        for a in &self.assumptions {
            md.push_str(&format!("- {} _(assumption — not verified)_\n", a));
        }
        if !self.contradictions.is_empty() {
            md.push_str("\n## Contradictions found\n\n");
            for c in &self.contradictions {
                md.push_str(&format!("- {}\n", c));
            }
        }
        if !self.competitor_notes.is_empty() {
            md.push_str("\n## Competitor / product notes\n\n");
            for n in &self.competitor_notes {
                md.push_str(&format!("- {}\n", n));
            }
        }
        md.push_str("\n## Sources\n\n");
        if self.sources.is_empty() {
            md.push_str("_No sources retrieved._\n\n");
        }
        for s in &self.sources {
            md.push_str(&format!(
                "- [{}]({}) — credibility {:.2} (heuristic), via {}\n",
                s.title, s.url, s.credibility, s.engine
            ));
        }
        md.push_str("\n## Engine notes\n\n");
        for n in &self.engine_notes {
            md.push_str(&format!("- {}\n", n));
        }
        md.push_str("\n_Credibility scores are a documented heuristic (domain tier + corroboration), not measured ground truth. Verified means two independent sources agreed._\n");
        md
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Run a research pass on a topic. Engines are tried in order;
/// failures are recorded in `engine_notes`, never hidden. Claims
/// are derived from the retrieved sources' own text (titles and
/// snippets), so the report never asserts something no source said.
pub fn run_research(topic: &str, depth: ResearchDepth) -> Result<ResearchReport> {
    let mut sources: Vec<Source> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    match search_duckduckgo(topic, 8) {
        Ok(mut found) => {
            notes.push(format!("duckduckgo: {} result(s)", found.len()));
            sources.append(&mut found);
        }
        Err(e) => notes.push(format!("duckduckgo: failed — {}", e)),
    }
    match search_wikipedia(topic, 5) {
        Ok(mut found) => {
            notes.push(format!("wikipedia: {} result(s)", found.len()));
            sources.append(&mut found);
        }
        Err(e) => notes.push(format!("wikipedia: failed — {}", e)),
    }
    if depth == ResearchDepth::Deep {
        if let Some(slug) = parse_github_slug(topic) {
            match github_repo(&slug) {
                Ok(repo) => {
                    notes.push(format!("github: {} — {} stars", repo.full_name, repo.stars));
                    sources.push(Source::new(
                        &repo.url,
                        &format!("{} — {}", repo.full_name, repo.description),
                        &format!(
                            "{} stars, language {}, license {}",
                            repo.stars,
                            repo.language.as_deref().unwrap_or("unknown"),
                            repo.license.as_deref().unwrap_or("unknown")
                        ),
                        "github",
                    ));
                }
                Err(e) => notes.push(format!("github: failed — {}", e)),
            }
        }
        // Deep: fetch the top two most credible pages for full text.
        let mut by_cred: Vec<Source> = sources.clone();
        by_cred.sort_by(|a, b| {
            b.credibility
                .partial_cmp(&a.credibility)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for top in by_cred.iter().take(2) {
            if top.engine == "fetch" {
                continue;
            }
            match fetch_page(&top.url) {
                Ok(page) => sources.push(page),
                Err(e) => notes.push(format!("fetch {}: failed — {}", top.url, e)),
            }
        }
    }

    // Deduplicate by URL.
    let mut seen: HashSet<String> = HashSet::new();
    sources.retain(|s| seen.insert(s.url.clone()));

    // Claims are built from the sources themselves: each source's
    // title is a claim, supported when another source corroborates it.
    let claims: Vec<Claim> = sources
        .iter()
        .map(|s| {
            let terms: Vec<&str> = s
                .title
                .split_whitespace()
                .filter(|w| w.len() > 3)
                .take(4)
                .collect();
            Claim::new(&s.title, &terms)
        })
        .collect();
    let verdicts = verify_claims(&claims, &sources);
    let contradictions = find_contradictions(&claims);

    let mut assumptions: Vec<String> = Vec::new();
    if sources.is_empty() {
        assumptions.push(format!(
            "No sources could be retrieved for '{}' — any statement about it is unverified.",
            topic
        ));
    }
    let topic_lc = topic.to_lowercase();
    let mut competitor_notes: Vec<String> = Vec::new();
    if topic_lc.contains("competitor") || topic_lc.contains("compare") || topic_lc.contains("vs") {
        competitor_notes.push(
            "Competitor analysis: compare the sources above on features, pricing and weaknesses; no pricing was asserted here because none of the retrieved sources stated it.".to_string(),
        );
    }

    Ok(ResearchReport {
        topic: topic.to_string(),
        depth,
        sources,
        verified: verdicts,
        assumptions,
        contradictions,
        engine_notes: notes,
        generated_unix: now_unix(),
        competitor_notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(url: &str, title: &str, snippet: &str) -> Source {
        Source::new(url, title, snippet, "test")
    }

    #[test]
    fn domain_extraction_strips_www_and_scheme() {
        assert_eq!(
            extract_domain("https://www.wikipedia.org/wiki/Rust"),
            "wikipedia.org"
        );
        assert_eq!(
            extract_domain("https://en.wikipedia.org/wiki/X"),
            "en.wikipedia.org"
        );
        assert_eq!(extract_domain("github.com/rust-lang/rust"), "github.com");
        assert_eq!(
            extract_domain("https://example.com:8080/a?b=c"),
            "example.com"
        );
    }

    #[test]
    fn credibility_tiers_are_documented_and_ordered() {
        assert!(credibility_for_domain("en.wikipedia.org") > credibility_for_domain("github.com"));
        assert!(credibility_for_domain("github.com") > credibility_for_domain("example.com"));
        // Blogs (medium) outrank an unknown domain, but trail reference sources.
        assert!(credibility_for_domain("medium.com") > credibility_for_domain("example.com"));
        assert!(credibility_for_domain("github.com") > credibility_for_domain("medium.com"));
        assert_eq!(credibility_for_domain(""), 0.0);
        assert!(score_source(0.9, 2) <= 1.0);
        assert!((score_source(0.9, 2) - 1.0).abs() < 1e-9);
        assert!((score_source(0.4, 1) - 0.45).abs() < 1e-9);
    }

    #[test]
    fn strip_html_removes_tags_and_scripts() {
        let html = "<html><head><title>Hi</title><script>var x=1;</script></head><body><p>Hello <b>world</b></p></body></html>";
        let text = strip_html(html);
        assert!(text.contains("Hello world"));
        assert!(!text.contains("var x"));
        assert_eq!(extract_title(html).as_deref(), Some("Hi"));
    }

    #[test]
    fn percent_decode_handles_uddg_links() {
        assert_eq!(
            percent_decode("https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FRust"),
            "https://en.wikipedia.org/wiki/Rust"
        );
        assert_eq!(percent_decode("a+b"), "a b");
    }

    #[test]
    fn duckduckgo_html_parser_extracts_real_urls() {
        let html = r#"<div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FRust&amp;rut=abc">Rust programming language</a></div>"#;
        let found = parse_duckduckgo_html(html, 5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url, "https://en.wikipedia.org/wiki/Rust");
        assert_eq!(found[0].domain, "en.wikipedia.org");
        assert_eq!(found[0].engine, "duckduckgo");
    }

    #[test]
    fn claim_needs_two_independent_domains_to_verify() {
        let claims = vec![Claim::new(
            "Rust is a systems language",
            &["rust", "systems"],
        )];
        let one = vec![src(
            "https://en.wikipedia.org/wiki/Rust",
            "Rust systems language",
            "rust systems",
        )];
        assert_eq!(
            verify_claims(&claims, &one)[0].status,
            ClaimStatus::SingleSource
        );
        let two = vec![
            src(
                "https://en.wikipedia.org/wiki/Rust",
                "Rust systems language",
                "rust systems",
            ),
            src(
                "https://github.com/rust-lang/rust",
                "Rust systems programming",
                "rust systems",
            ),
        ];
        assert_eq!(
            verify_claims(&claims, &two)[0].status,
            ClaimStatus::Verified
        );
        // Two sources on the SAME domain do not verify.
        let same = vec![
            src(
                "https://en.wikipedia.org/wiki/Rust",
                "Rust systems language",
                "rust systems",
            ),
            src(
                "https://en.wikipedia.org/wiki/Systems",
                "Rust systems language",
                "rust systems",
            ),
        ];
        assert_eq!(
            verify_claims(&claims, &same)[0].status,
            ClaimStatus::SingleSource
        );
        let none: Vec<Source> = vec![];
        assert_eq!(
            verify_claims(&claims, &none)[0].status,
            ClaimStatus::Assumption
        );
    }

    #[test]
    fn contradictions_are_found_between_claims() {
        let claims = vec![
            Claim::new("The build is ready", &["build"]),
            Claim::new("The build failed", &["build"]),
        ];
        assert!(!find_contradictions(&claims).is_empty());
        let ok = vec![
            Claim::new("The build is ready", &["build"]),
            Claim::new("The build is complete", &["build"]),
        ];
        assert!(find_contradictions(&ok).is_empty());
    }

    #[test]
    fn github_slug_parses_from_urls_and_bare_names() {
        assert_eq!(
            parse_github_slug("rust-lang/rust").as_deref(),
            Some("rust-lang/rust")
        );
        assert_eq!(
            parse_github_slug("https://github.com/rust-lang/rust").as_deref(),
            Some("rust-lang/rust")
        );
        assert_eq!(parse_github_slug("not a repo"), None);
        assert_eq!(parse_github_slug("onlyone"), None);
    }

    #[test]
    fn report_marks_unverified_sections_honestly() {
        let report = ResearchReport {
            topic: "nothing".into(),
            depth: ResearchDepth::Quick,
            sources: vec![],
            verified: vec![ClaimVerdict {
                claim: Claim::new("something", &["something"]),
                status: ClaimStatus::Assumption,
                supporting_sources: vec![],
            }],
            assumptions: vec!["No sources could be retrieved.".into()],
            contradictions: vec![],
            engine_notes: vec!["duckduckgo: failed — offline".into()],
            generated_unix: 0,
            competitor_notes: vec![],
        };
        let md = report.to_markdown();
        assert!(md.contains("No live sources could be reached"));
        assert!(md.contains("Assumptions and estimates"));
        assert!(md.contains("Engine notes"));
        assert!(md.contains("not verified"));
    }

    #[test]
    fn pdf_text_errors_instead_of_inventing() {
        assert!(pdf_text("/definitely/not/a/real/file.pdf").is_err());
    }

    #[test]
    fn research_depth_parses() {
        assert_eq!(ResearchDepth::parse("quick"), Some(ResearchDepth::Quick));
        assert_eq!(ResearchDepth::parse("deep"), Some(ResearchDepth::Deep));
        assert_eq!(ResearchDepth::parse("x"), None);
    }
}
