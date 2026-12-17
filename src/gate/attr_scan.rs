//! Multiline Rust attribute scanner for anti-cheat rules (`allow`, `expect`, `cfg(any())`, `ignore`).

use crate::gate::rust_lex::{LexState, lex_rust_line};
use crate::gate::{Finding, Severity};

const PROTECTED_EXPECT_LINTS: &[&str] = &[
    "unwrap_used",
    "expect_used",
    "panic",
    "todo",
    "unimplemented",
    "allow_attributes",
    "unsafe_code",
    "clippy::restriction",
    "clippy::all",
];

#[derive(Debug)]
struct ParsedAttr {
    start_line: usize,
    end_line: usize,
    compact_inner: String,
}

/// Scan a `.rs` file for `#[allow]`, protected `#[expect]`, `#[cfg(any())]`, and `#[ignore]`.
pub fn scan_attributes(
    rel_path: &str,
    content: &str,
    marker: &str,
    check_ignores: bool,
    findings: &mut Vec<Finding>,
) {
    let lines: Vec<&str> = content.lines().collect();
    let mut state = LexState::default();
    let mut parsed = Vec::with_capacity(lines.len());
    for raw in &lines {
        parsed.push(lex_rust_line(raw, &mut state));
    }

    for attr in extract_attributes(&parsed) {
        let inner = attr.compact_inner.as_str();

        if inner.starts_with("allow(") || has_cfg_attr_item(inner, "allow(") {
            findings.push(Finding {
                rule: "allow-attribute-forbidden".to_owned(),
                severity: Severity::Error,
                file: Some(rel_path.to_owned()),
                line: Some(attr.start_line),
                message: "`#[allow(...)]` / `#![allow(...)]` is forbidden in source and tests"
                    .to_owned(),
                hint: Some("Fix the underlying warning instead of suppressing it.".to_owned()),
            });
        }

        if (inner.starts_with("expect(") || has_cfg_attr_item(inner, "expect("))
            && targets_protected_lint(inner)
        {
            findings.push(Finding {
                rule: "expect-bypass-forbidden".to_owned(),
                severity: Severity::Error,
                file: Some(rel_path.to_owned()),
                line: Some(attr.start_line),
                message:
                    "`#[expect(...)]` cannot be used to suppress protected safety/anti-cheat lints"
                        .to_owned(),
                hint: Some(
                    "Resolve the protected lint directly instead of expecting it.".to_owned(),
                ),
            });
        }

        if inner == "cfg(any())" || inner == "cfg(false)" {
            findings.push(Finding {
                rule: "cfg-disabled-code".to_owned(),
                severity: Severity::Error,
                file: Some(rel_path.to_owned()),
                line: Some(attr.start_line),
                message: format!("`#[{inner}]` disables code/tests unconditionally"),
                hint: Some("Remove dead `#[cfg(any())]` / `#[cfg(false)]` gates.".to_owned()),
            });
        }

        if check_ignores && is_ignore_attribute(inner) {
            let justified_here = (attr.start_line..=attr.end_line)
                .filter_map(|ln| parsed.get(ln - 1))
                .any(|(_, comment)| comment.contains(marker));
            let justified_above =
                has_marker_in_item_header(&lines, &parsed, attr.start_line - 1, marker);

            if justified_here || justified_above {
                findings.push(Finding {
                    rule: "justified-ignore-audit".to_owned(),
                    severity: Severity::Warning,
                    file: Some(rel_path.to_owned()),
                    line: Some(attr.start_line),
                    message: format!("Audited `#[ignore]` justified via `{marker}`"),
                    hint: Some(
                        "Periodically verify justified ignored tests are still needed.".to_owned(),
                    ),
                });
            } else {
                findings.push(Finding {
                    rule: "unjustified-ignore".to_owned(),
                    severity: Severity::Error,
                    file: Some(rel_path.to_owned()),
                    line: Some(attr.start_line),
                    message: format!(
                        "`#[ignore]` used without `{marker} <reason>` justification comment"
                    ),
                    hint: Some(format!(
                        "Remove `#[ignore]` and fix the test, or document approval with `// {marker} <reason>`."
                    )),
                });
            }
        }
    }
}

fn extract_attributes(parsed: &[(String, String)]) -> Vec<ParsedAttr> {
    let mut attrs = Vec::new();
    let mut active: Option<(usize, String, usize)> = None;

    for (idx, (code, _)) in parsed.iter().enumerate() {
        let line_no = idx + 1;
        let chars: Vec<char> = code.chars().collect();
        let mut i = 0;

        while i < chars.len() {
            if let Some((start_line, ref mut buf, ref mut depth)) = active {
                let ch = chars[i];
                if !ch.is_whitespace() {
                    buf.push(ch);
                }
                if ch == '[' {
                    *depth += 1;
                } else if ch == ']' {
                    *depth = depth.saturating_sub(1);
                    if *depth == 0 {
                        let full = std::mem::take(buf);
                        if let Some(inner) = strip_attr_wrapper(&full) {
                            attrs.push(ParsedAttr {
                                start_line,
                                end_line: line_no,
                                compact_inner: inner,
                            });
                        }
                        active = None;
                    }
                }
                i += 1;
                continue;
            }

            if chars[i] == '#' {
                if chars.get(i + 1) == Some(&'[') {
                    active = Some((line_no, "#[".to_owned(), 1));
                    i += 2;
                    continue;
                }
                if chars.get(i + 1) == Some(&'!') && chars.get(i + 2) == Some(&'[') {
                    active = Some((line_no, "#![".to_owned(), 1));
                    i += 3;
                    continue;
                }
            }
            i += 1;
        }
    }

    attrs
}

fn strip_attr_wrapper(raw: &str) -> Option<String> {
    let trimmed = raw
        .strip_prefix("#![")
        .or_else(|| raw.strip_prefix("#["))?
        .strip_suffix(']')?;
    Some(trimmed.to_owned())
}

fn is_ignore_attribute(inner: &str) -> bool {
    inner == "ignore"
        || inner.starts_with("ignore=")
        || has_cfg_attr_exact_or_prefix(inner, "ignore", "ignore=")
}

fn has_cfg_attr_item(inner: &str, prefix: &str) -> bool {
    cfg_attr_items(inner)
        .into_iter()
        .any(|item| item.starts_with(prefix))
}

fn has_cfg_attr_exact_or_prefix(inner: &str, exact: &str, prefix: &str) -> bool {
    cfg_attr_items(inner)
        .into_iter()
        .any(|item| item == exact || item.starts_with(prefix))
}

fn cfg_attr_items(inner: &str) -> Vec<&str> {
    let Some(body) = inner
        .strip_prefix("cfg_attr(")
        .and_then(|s| s.strip_suffix(')'))
    else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in body.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(&body[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start <= body.len() {
        items.push(&body[start..]);
    }
    if items.len() > 1 {
        items.into_iter().skip(1).collect()
    } else {
        Vec::new()
    }
}

fn targets_protected_lint(inner: &str) -> bool {
    PROTECTED_EXPECT_LINTS
        .iter()
        .any(|lint| inner.contains(lint))
}

fn has_marker_in_item_header(
    raw_lines: &[&str],
    parsed: &[(String, String)],
    idx: usize,
    marker: &str,
) -> bool {
    let mut j = idx;
    while j > 0 {
        j -= 1;
        let trimmed_raw = raw_lines[j].trim();
        if trimmed_raw.is_empty() {
            continue;
        }
        let (code, comment) = &parsed[j];
        if comment.contains(marker) {
            return true;
        }
        let trimmed_code = code.trim();
        if trimmed_code.is_empty() || trimmed_code.starts_with("#[") {
            continue;
        }
        break;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_multiline_cfg_attr_ignore_allow_expect_bypass_and_cfg_any() {
        let src = r#"
#![allow(clippy::unwrap_used)]

#[expect(clippy::cast_possible_truncation, reason = "safe bound")]
fn ok_expect() {}

#[expect(clippy::unwrap_used)]
fn bad_expect() {}

#[cfg(any())]
#[test]
fn disabled_test() {}

#[cfg_attr(
    all(),
    ignore = "sneaky"
)]
#[test]
fn hidden_ignore() {}

// gate-allow: approved slow test
#[test]
#[ignore]
fn audited_ignore() {}
"#;
        let mut findings = Vec::new();
        scan_attributes("tests/t.rs", src, "gate-allow:", true, &mut findings);
        let rules: Vec<&str> = findings.iter().map(|f| f.rule.as_str()).collect();
        assert!(rules.contains(&"allow-attribute-forbidden"), "{rules:?}");
        assert!(rules.contains(&"expect-bypass-forbidden"), "{rules:?}");
        assert!(rules.contains(&"cfg-disabled-code"), "{rules:?}");
        assert!(rules.contains(&"unjustified-ignore"), "{rules:?}");
        assert!(rules.contains(&"justified-ignore-audit"), "{rules:?}");
        assert_eq!(
            findings
                .iter()
                .filter(|f| f.rule == "expect-bypass-forbidden")
                .count(),
            1
        );
    }
}
