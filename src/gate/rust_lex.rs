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
                i = (i + 2).min(bytes.len());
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
        if bytes[i] == b'"' && !is_char_literal_quote(bytes, i) {
            state.in_string = true;
            i += 1;
            continue;
        }
        push_char(&line[i..], &mut code, &mut i);
    }

    (code, comment)
}

fn push_char(slice: &str, out: &mut String, idx: &mut usize) {
    if let Some(ch) = slice.chars().next() {
        out.push(ch);
        *idx += ch.len_utf8();
    } else {
        *idx += 1;
    }
}

fn match_raw_string_start(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let offset = if bytes.get(i..i + 2) == Some(b"br") || bytes.get(i..i + 2) == Some(b"cr") {
        2
    } else if bytes.get(i) == Some(&b'r') {
        1
    } else {
        return None;
    };
    if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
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

fn is_char_literal_quote(bytes: &[u8], i: usize) -> bool {
    i > 0 && bytes[i - 1] == b'\'' && bytes.get(i + 1) == Some(&b'\'')
}
