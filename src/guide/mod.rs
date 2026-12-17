//! Offline embedded Modern Rust guidance catalog, search, and retrieval.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use serde::Serialize;

/// Full metadata and Markdown content for one embedded guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuideEntry {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub tags: &'static [&'static str],
    pub content: &'static str,
}

/// Compact summary returned by `guide list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuideSummary {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub tags: &'static [&'static str],
}

/// Ranked match returned by `guide search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuideMatch {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub score: usize,
}

/// Serializable guide payload returned by `guide get --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuideDocument {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub content: &'static str,
}

const CATALOG: &[GuideEntry] = &[
    GuideEntry {
        id: "ownership-borrowing",
        title: "Ownership, Borrowing & Zero-Copy APIs",
        summary: "Prefer borrowed slices (&str, &[T], &Path), Cow, and buffer reuse over unnecessary .clone().",
        tags: &[
            "ownership",
            "borrow",
            "borrowing",
            "clone",
            "slice",
            "str",
            "cow",
            "zero-copy",
        ],
        content: include_str!("../../guides/ownership-borrowing.md"),
    },
    GuideEntry {
        id: "error-handling",
        title: "Error Handling (Libraries vs. Binaries)",
        summary: "Structured error enums in libraries; contextual anyhow errors at application/CLI I/O boundaries.",
        tags: &[
            "error",
            "errors",
            "result",
            "thiserror",
            "anyhow",
            "context",
            "library",
        ],
        content: include_str!("../../guides/error-handling.md"),
    },
    GuideEntry {
        id: "type-driven-design",
        title: "Type-Driven Design & Making Invalid States Unrepresentable",
        summary: "Use enums instead of bool pairs, validated newtypes, and typestate instead of runtime checks.",
        tags: &[
            "type",
            "types",
            "newtype",
            "enum",
            "typestate",
            "builder",
            "invariants",
        ],
        content: include_str!("../../guides/type-driven-design.md"),
    },
    GuideEntry {
        id: "modern-std-2024",
        title: "Modern Rust std & Edition 2024 Idioms",
        summary: "Replace legacy crates (lazy_static, once_cell, async-trait) with LazyLock, OnceLock, let-else, and RPITIT.",
        tags: &[
            "modern",
            "std",
            "2024",
            "lazylock",
            "oncelock",
            "lazy_static",
            "once_cell",
            "let-else",
            "rpitit",
            "expect",
        ],
        content: include_str!("../../guides/modern-std-2024.md"),
    },
    GuideEntry {
        id: "panic-freedom",
        title: "Panic-Free Production Rust",
        summary: "Eliminate unwrap(), expect(), raw indexing, and truncation in production code.",
        tags: &[
            "panic", "unwrap", "expect", "indexing", "get", "overflow", "safety",
        ],
        content: include_str!("../../guides/panic-freedom.md"),
    },
    GuideEntry {
        id: "async-hygiene",
        title: "Async Hygiene, Non-Blocking I/O & Cancellation Safety",
        summary: "Avoid blocking std calls in async fn, never hold std Mutex across .await, and keep select! cancellation-safe.",
        tags: &[
            "async",
            "tokio",
            "await",
            "mutex",
            "blocking",
            "cancellation",
            "send",
            "concurrency",
        ],
        content: include_str!("../../guides/async-hygiene.md"),
    },
    GuideEntry {
        id: "testing-and-mutants",
        title: "Real Behavioral Testing & Killing Mutants",
        summary: "Write boundary and non-identity assertions that kill cargo-mutants rather than superficial smoke tests.",
        tags: &[
            "test",
            "tests",
            "testing",
            "mutant",
            "mutants",
            "boundary",
            "assertions",
        ],
        content: include_str!("../../guides/testing-and-mutants.md"),
    },
    GuideEntry {
        id: "dependency-hygiene",
        title: "Dependency Hygiene & Supply-Chain Discipline",
        summary: "Prefer std, disable unused default features, lock Cargo.lock, and enforce cargo-deny.",
        tags: &[
            "dependency",
            "dependencies",
            "crates",
            "deny",
            "features",
            "cargo-deny",
            "machete",
        ],
        content: include_str!("../../guides/dependency-hygiene.md"),
    },
    GuideEntry {
        id: "unsafe-and-miri",
        title: "unsafe Discipline & Miri Verification",
        summary: "Forbid unsafe by default; encapsulate unavoidable unsafe with SAFETY contracts and verify with Miri.",
        tags: &["unsafe", "miri", "ffi", "pointer", "safety", "ub"],
        content: include_str!("../../guides/unsafe-and-miri.md"),
    },
    GuideEntry {
        id: "performance-basics",
        title: "Zero-Cost Abstractions & Allocation Discipline",
        summary: "Use fused iterators, pre-sized Vec/String buffers, and avoid temporary heap allocations in loops.",
        tags: &[
            "performance",
            "allocation",
            "allocations",
            "iterator",
            "capacity",
            "loop",
            "speed",
        ],
        content: include_str!("../../guides/performance-basics.md"),
    },
];

/// List summaries for all embedded guides.
pub fn list_guides() -> Vec<GuideSummary> {
    CATALOG
        .iter()
        .map(|g| GuideSummary {
            id: g.id,
            title: g.title,
            summary: g.summary,
            tags: g.tags,
        })
        .collect()
}

/// Search embedded guides by weighted keyword matching.
pub fn search_guides(query: &str) -> Vec<GuideMatch> {
    let tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    if tokens.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    for entry in CATALOG {
        let score = score_entry(entry, &tokens);
        if score > 0 {
            matches.push(GuideMatch {
                id: entry.id,
                title: entry.title,
                summary: entry.summary,
                score,
            });
        }
    }

    matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(b.id)));
    matches
}

/// Retrieve one or more guides by comma-separated IDs.
pub fn get_guides(ids_csv: &str) -> Result<Vec<GuideDocument>> {
    let ids: Vec<&str> = ids_csv
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if ids.is_empty() {
        bail!("no guide ID provided; run `rust-gate guide list` to see available IDs");
    }

    let mut docs = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(entry) = CATALOG.iter().find(|g| g.id == id) else {
            let available: Vec<&str> = CATALOG.iter().map(|g| g.id).collect();
            bail!(
                "unknown guide `{id}`. Available guides: {}",
                available.join(", ")
            );
        };
        docs.push(GuideDocument {
            id: entry.id,
            title: entry.title,
            summary: entry.summary,
            content: entry.content,
        });
    }
    Ok(docs)
}

fn score_entry(entry: &GuideEntry, tokens: &[String]) -> usize {
    let id_lower = entry.id.to_ascii_lowercase();
    let title_lower = entry.title.to_ascii_lowercase();
    let summary_lower = entry.summary.to_ascii_lowercase();
    let content_lower = entry.content.to_ascii_lowercase();

    let mut total = 0;
    for tok in tokens {
        let mut tok_score = 0;
        if id_lower == *tok {
            tok_score += 12;
        } else if id_lower.contains(tok) {
            tok_score += 7;
        }
        for &tag in entry.tags {
            if tag == tok {
                tok_score += 10;
            } else if tag.contains(tok) {
                tok_score += 5;
            }
        }
        if title_lower.contains(tok) {
            tok_score += 5;
        }
        if summary_lower.contains(tok) {
            tok_score += 3;
        }
        if content_lower.contains(tok) {
            tok_score += 1;
        }
        total += tok_score;
    }
    total
}

/// Render human-readable list output.
pub fn render_list_human(items: &[GuideSummary]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Embedded Modern Rust guides ({}):", items.len());
    for item in items {
        let _ = writeln!(out, "  {:<22} {}", item.id, item.summary);
    }
    out
}

/// Render human-readable search results.
pub fn render_search_human(query: &str, matches: &[GuideMatch]) -> String {
    let mut out = String::new();
    if matches.is_empty() {
        let _ = writeln!(
            out,
            "No guides matched `{query}`. Run `rust-gate guide list` to view all guides."
        );
        return out;
    }
    let _ = writeln!(out, "Matches for `{query}`:");
    for m in matches {
        let _ = writeln!(out, "  [score {:>2}] {:<22} {}", m.score, m.id, m.summary);
    }
    out
}

/// Render human-readable retrieved guide documents.
pub fn render_docs_human(docs: &[GuideDocument]) -> String {
    let mut out = String::new();
    for (idx, doc) in docs.iter().enumerate() {
        if idx > 0 {
            let _ = writeln!(out, "\n---\n");
        }
        out.push_str(doc.content);
        if !doc.content.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_contains_all_ten_guides_with_non_empty_content() {
        let items = list_guides();
        assert_eq!(items.len(), 10);
        for item in items {
            let docs = get_guides(item.id).unwrap();
            assert_eq!(docs.len(), 1);
            assert_ne!(docs[0].content.trim(), "");
        }
    }

    #[test]
    fn search_ranks_relevant_guides_first() {
        let err_hits = search_guides("error handling");
        assert_eq!(err_hits.first().unwrap().id, "error-handling");
        let lazy_hits = search_guides("lazylock");
        assert_eq!(lazy_hits.first().unwrap().id, "modern-std-2024");
        assert_eq!(search_guides("   "), Vec::<GuideMatch>::new());
    }

    #[test]
    fn get_supports_comma_separated_ids_and_rejects_unknown() {
        let docs = get_guides("ownership-borrowing, panic-freedom").unwrap();
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].id, "ownership-borrowing");
        assert_eq!(docs[1].id, "panic-freedom");
        assert!(get_guides("nonexistent-guide").is_err());
    }
}
