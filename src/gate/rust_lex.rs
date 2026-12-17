//! Lightweight comment- and string-aware Rust line lexer for static checks.

/// Multi-line lexical state tracked across lines of a `.rs` file.
#[derive(Debug, Default, Clone, Copy)]
pub struct LexState {
    block_comment_depth: usize,
    in_string: bool,
    raw_string_hashes: Option<usize>,
}

/// Split a Rust source line into `(non_comment_code, comment_text)`.
pub fn lex_rust_line(line: &str, state: &mut LexState) -> (String, String) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut code = String::new();
    let mut comment = String::new();

    while i < bytes.len() {
        if let Some(hashes) = state.raw_string_hashes {
            if bytes[i] == b'"' && count_hashes(bytes, i + 1) >= hashes {
                state.raw_string_hashes = None;
                i += 1 + hashes;
            } else {
                i += 1;
            }
            continue;
        }
        if state.in_string {
            if bytes[i] == b'\\' {
                i += 1;
                if let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) {
                    i += ch.len_utf8();
                }
                continue;
            }
            if bytes[i] == b'"' {
                state.in_string = false;
            }
            i += 1;
            continue;
        }
        if state.block_comment_depth > 0 {
            if bytes.get(i..i + 2) == Some(b"/*") {
                state.block_comment_depth += 1;
                i += 2;
                continue;
            }
            if bytes.get(i..i + 2) == Some(b"*/") {
                state.block_comment_depth -= 1;
                i += 2;
                continue;
            }
            push_char(&line[i..], &mut comment, &mut i);
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"//") {
            comment.push_str(&line[i..]);
            break;
        }
        if bytes.get(i..i + 2) == Some(b"/*") {
            state.block_comment_depth += 1;
            i += 2;
            continue;
        }
        if let Some((start_len, hashes)) = match_raw_string_start(bytes, i) {
            state.raw_string_hashes = Some(hashes);
            i += start_len;
            continue;
        }
        if bytes[i] == b'b'
            && bytes.get(i + 1) == Some(&b'\'')
            && is_token_boundary(bytes, i)
            && let Some(end) = try_skip_char_literal(line, i + 1)
        {
            code.push_str(&line[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'\''
            && let Some(end) = try_skip_char_literal(line, i)
        {
            code.push_str(&line[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'"' {
            state.in_string = true;
            i += 1;
            continue;
        }
        push_char(&line[i..], &mut code, &mut i);
    }

    (code, comment)
}

fn try_skip_char_literal(line: &str, quote_idx: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    if bytes.get(quote_idx) != Some(&b'\'') {
        return None;
    }
    let next = *bytes.get(quote_idx + 1)?;
    if next == b'\\' {
        let esc = *bytes.get(quote_idx + 2)?;
        if esc == b'x' {
            if bytes.get(quote_idx + 5) == Some(&b'\'') {
                return Some(quote_idx + 6);
            }
            return None;
        }
        if esc == b'u' && bytes.get(quote_idx + 3) == Some(&b'{') {
            let mut j = quote_idx + 4;
            let limit = (quote_idx + 12).min(bytes.len());
            while j < limit && bytes[j] != b'}' {
                j += 1;
            }
            if bytes.get(j) == Some(&b'}') && bytes.get(j + 1) == Some(&b'\'') {
                return Some(j + 2);
            }
            return None;
        }
        let ch = line.get(quote_idx + 2..)?.chars().next()?;
        let close_idx = quote_idx + 2 + ch.len_utf8();
        if bytes.get(close_idx) == Some(&b'\'') {
            return Some(close_idx + 1);
        }
        return None;
    }

    if next == b'\'' {
        return None;
    }
    let ch = line.get(quote_idx + 1..)?.chars().next()?;
    let close_idx = quote_idx + 1 + ch.len_utf8();
    if bytes.get(close_idx) == Some(&b'\'') {
        Some(close_idx + 1)
    } else {
        None
    }
}

fn push_char(slice: &str, out: &mut String, idx: &mut usize) {
    if let Some(ch) = slice.chars().next() {
        out.push(ch);
        *idx += ch.len_utf8();
    } else {
        *idx += 1;
    }
}

fn is_token_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')
}

fn match_raw_string_start(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let offset = if bytes.get(i..i + 2) == Some(b"br") || bytes.get(i..i + 2) == Some(b"cr") {
        2
    } else if bytes.get(i) == Some(&b'r') {
        1
    } else {
        return None;
    };
    if !is_token_boundary(bytes, i) {
        return None;
    }
    let hashes = count_hashes(bytes, i + offset);
    if bytes.get(i + offset + hashes) == Some(&b'"') {
        Some((offset + hashes + 1, hashes))
    } else {
        None
    }
}

fn count_hashes(bytes: &[u8], mut idx: usize) -> usize {
    let mut count = 0;
    while bytes.get(idx) == Some(&b'#') {
        count += 1;
        idx += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_quote_char_and_byte_literals_do_not_blind_lexer() {
        let mut state = LexState::default();
        let (c1, _) = lex_rust_line("let q = '\\\"'; let bq = b'\\\"';", &mut state);
        assert!(c1.contains("let bq ="));
        let (c2, _) = lex_rust_line("#[ignore] fn skipped() {} unsafe { }", &mut state);
        assert!(c2.contains("#[ignore]"));
        assert!(c2.contains("unsafe"));
    }

    #[test]
    fn handles_unicode_chars_escapes_lifetimes_comments_and_raw_strings() {
        let mut state = LexState::default();
        let (c1, _) = lex_rust_line(
            "fn f<'a, 'b>(s: &'a str) -> char { let _ = ('\\'', 'ğ', '\\u{1f600}', '\\x7f'); 'a' }",
            &mut state,
        );
        assert!(c1.contains("fn f<'a, 'b>"));

        let (c2, cm2) = lex_rust_line(
            "let s = \"\\ğ\"; /* outer /* inner */ */ // tail",
            &mut state,
        );
        assert_eq!(c2.trim(), "let s = ;");
        assert!(cm2.contains("// tail"));

        let (c3, _) = lex_rust_line("let r = r#\"unsafe #[ignore]\"#; unsafe {}", &mut state);
        assert!(!c3.contains("#[ignore]"));
        assert!(c3.contains("unsafe {}"));
    }
}
