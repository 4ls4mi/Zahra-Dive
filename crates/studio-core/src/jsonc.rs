//! Basalt configs are JSON with `//` comments. Read them, and change one value in place without
//! touching the comments or the layout.

use regex::Regex;
use serde_json::Value;

/// Drop `//` line comments outside strings.
pub fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let (mut in_str, mut escaped) = (false, false);
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for n in chars.by_ref() {
                if n == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse(text: &str) -> anyhow::Result<Value> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Ok(serde_json::from_str(&strip(text))?)
}

/// Replace the first `"key": <literal>` with `literal` (already JSON). Returns the new text and
/// whether the key was found.
pub fn set_literal(text: &str, key: &str, literal: &str) -> (String, bool) {
    let re = Regex::new(&format!(r#"("{}"\s*:\s*)("[^"]*"|-?\d+|true|false)"#, regex::escape(key)))
        .expect("escaped key makes a valid pattern");
    let mut found = false;
    let out = re
        .replacen(text, 1, |c: &regex::Captures| {
            found = true;
            format!("{}{}", &c[1], literal)
        })
        .into_owned();
    (out, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_comments_but_not_urls() {
        let text = "{\n // note\n \"a\": \"http://x\", // tail\n \"b\": 2\n}";
        let v = parse(text).unwrap();
        assert_eq!(v["a"], "http://x");
        assert_eq!(v["b"], 2);
    }

    #[test]
    fn edits_in_place() {
        let text = "{ // keep\n \"adapt-swaps\": 12, \"drafter\": \"mtp\" }";
        let (t, ok) = set_literal(text, "adapt-swaps", "160");
        assert!(ok && t.contains("// keep") && t.contains("\"adapt-swaps\": 160"));
        let (t, ok) = set_literal(&t, "drafter", "\"dflash2\"");
        assert!(ok && t.contains("\"drafter\": \"dflash2\""));
    }
}
