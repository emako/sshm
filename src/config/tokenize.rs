//! Tokenizer for SSH config lines: splits a line into its keyword and
//! arguments the way OpenSSH does (`readconf.c` and `argv_split` in `misc.c`),
//! so sshm reads values identically to `ssh`.

/// One line of an SSH config file, split the way OpenSSH splits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigLine {
    /// Keyword as written (case preserved).
    pub keyword: String,
    /// Arguments with quotes and escapes resolved, trailing comment dropped.
    pub args: Vec<String>,
    /// Text after the keyword and its separator, verbatim.
    pub raw: String,
    /// `raw` without its trailing comment.
    pub raw_no_comment: String,
}

/// Reports whether OpenSSH takes the rest of the line verbatim for this
/// lowercased keyword, comments and quotes included.
pub fn is_verbatim_keyword(keyword: &str) -> bool {
    matches!(
        keyword,
        "proxycommand" | "remotecommand" | "localcommand" | "knownhostscommand"
    )
}

/// Splits a config line into its keyword and arguments.
/// Returns `None` for blank lines and full-line comments.
///
/// Rules follow OpenSSH (`readconf.c` and `argv_split` in `misc.c`):
/// - spaces and tabs separate words, and the keyword may be followed by `=`;
/// - double and single quotes group words, and quoted parts glued to text are concatenated;
/// - a backslash only escapes a quote, a backslash, or (outside quotes) a space,
///   so Windows paths such as `C:\Users\me\id` are kept as written;
/// - a `#` at the start of a word starts a comment that runs to the end of the line.
///
/// Where OpenSSH rejects the line, sshm stays lenient: an unterminated quote
/// keeps the rest of the line.
pub fn split_config_line(line: &str) -> Option<ConfigLine> {
    let s = line.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
    if s.is_empty() || s.starts_with('#') {
        return None;
    }

    let Some(end) = s.find([' ', '\t', '=']) else {
        return Some(ConfigLine {
            keyword: s.to_string(),
            args: Vec::new(),
            raw: String::new(),
            raw_no_comment: String::new(),
        });
    };

    let keyword = s[..end].to_string();
    let mut rest = s[end..].trim_start_matches([' ', '\t']);
    if let Some(after_eq) = rest.strip_prefix('=') {
        rest = after_eq.trim_start_matches([' ', '\t']);
    }

    let raw = rest.to_string();
    let mut raw_no_comment = raw.clone();
    let mut args = Vec::new();

    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'#' {
            raw_no_comment = rest[..i].trim_end_matches([' ', '\t']).to_string();
            break;
        }

        let mut arg_bytes = Vec::new();
        let mut quote: u8 = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'\\' && i + 1 < bytes.len() {
                let next = bytes[i + 1];
                if next == b'\'' || next == b'"' || next == b'\\' || (quote == 0 && next == b' ') {
                    arg_bytes.push(next);
                    i += 2;
                    continue;
                }
            }
            if quote == 0 && (c == b' ' || c == b'\t') {
                break;
            }
            if quote == 0 && (c == b'"' || c == b'\'') {
                quote = c;
                i += 1;
                continue;
            }
            if quote != 0 && c == quote {
                quote = 0;
                i += 1;
                continue;
            }
            arg_bytes.push(c);
            i += 1;
        }

        // `rest` is valid UTF-8 and we only manipulate single-byte ASCII delimiters,
        // so `arg_bytes` is guaranteed to remain valid UTF-8.
        let arg = String::from_utf8(arg_bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        args.push(arg);
    }

    Some(ConfigLine {
        keyword,
        args,
        raw,
        raw_no_comment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_config_line_follows_openssh() {
        let cases: &[(&str, &str, &[&str])] = &[
            ("plain value", r#"IdentityFile /a/id"#, &[r#"/a/id"#]),
            (
                "double quotes keep inner spaces",
                r#"IdentityFile "/a  b/id""#,
                &[r#"/a  b/id"#],
            ),
            ("single quotes", r#"IdentityFile '/a b/id'"#, &[r#"/a b/id"#]),
            ("escaped space", r#"IdentityFile /a\ b/id"#, &[r#"/a b/id"#]),
            (
                "windows path unquoted",
                r#"IdentityFile C:\Users\me\id"#,
                &[r#"C:\Users\me\id"#],
            ),
            (
                "windows path double-quoted",
                r#"IdentityFile "C:\Users\me\id""#,
                &[r#"C:\Users\me\id"#],
            ),
            (
                "escaped backslashes",
                r#"IdentityFile C:\\x\\id"#,
                &[r#"C:\x\id"#],
            ),
            (
                "escaped backslashes inside double quotes",
                r#"IdentityFile "C:\\x\\id""#,
                &[r#"C:\x\id"#],
            ),
            (
                "escaped quote inside double quotes",
                r#"IdentityFile "/a\"b""#,
                &[r#"/a"b"#],
            ),
            (
                "backslash-space kept inside single quotes",
                r#"IdentityFile '/a\ b'"#,
                &[r#"/a\ b"#],
            ),
            (
                "escaped backslash inside single quotes",
                r#"IdentityFile '/a\\b'"#,
                &[r#"/a\b"#],
            ),
            (
                "escaped quote inside single quotes",
                r#"IdentityFile '/a\'b'"#,
                &[r#"/a'b"#],
            ),
            (
                "backslash-space kept inside double quotes",
                r#"IdentityFile "/a\ b""#,
                &[r#"/a\ b"#],
            ),
            (
                "quoted part glued to text",
                r#"IdentityFile "/a"b"#,
                &[r#"/ab"#],
            ),
            (
                "tab inside double quotes",
                "IdentityFile \"/a\tb\"",
                &["/a\tb"],
            ),
            (
                "trailing comment",
                r#"IdentityFile /a/id # old key"#,
                &[r#"/a/id"#],
            ),
            (
                "hash inside a word",
                r#"IdentityFile /a/id#x"#,
                &[r#"/a/id#x"#],
            ),
            (
                "hash inside quotes",
                r#"IdentityFile "/a #b""#,
                &[r#"/a #b"#],
            ),
            ("key=value", r#"IdentityFile=/a/id"#, &[r#"/a/id"#]),
            ("key = value", r#"IdentityFile = /a/id"#, &[r#"/a/id"#]),
            ("tab separators", "\tIdentityFile\t/a/id", &[r#"/a/id"#]),
            (
                "several arguments",
                r#"Host a "b c" 'd'"#,
                &["a", "b c", "d"],
            ),
            ("quoted user", r#"User "john doe""#, &["john doe"]),
        ];

        for (name, line, want) in cases {
            let got = split_config_line(line)
                .unwrap_or_else(|| panic!("case '{name}': split_config_line returned None"));
            let want_vec: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            assert_eq!(got.args, want_vec, "case '{name}'");
        }
    }

    #[test]
    fn test_split_config_line_keyword_and_raw() {
        let cases = [
            (
                r#"ProxyCommand ssh -W "%h:%p" bastion # c"#,
                "ProxyCommand",
                r#"ssh -W "%h:%p" bastion # c"#,
                r#"ssh -W "%h:%p" bastion"#,
            ),
            (
                r#"ProxyCommand=ssh -W %h:%p bastion"#,
                "ProxyCommand",
                r#"ssh -W %h:%p bastion"#,
                r#"ssh -W %h:%p bastion"#,
            ),
            (
                r#"  SetEnv FOO="a  b"   "#,
                "SetEnv",
                r#"FOO="a  b""#,
                r#"FOO="a  b""#,
            ),
            ("HostName\t=\tex.com", "HostName", "ex.com", "ex.com"),
        ];

        for (line, keyword, raw, raw_no_comment) in cases {
            let got = split_config_line(line).expect("should parse");
            assert_eq!(got.keyword, keyword);
            assert_eq!(got.raw, raw);
            assert_eq!(got.raw_no_comment, raw_no_comment);
        }
    }

    #[test]
    fn test_split_config_line_skips_blank_and_comments() {
        for line in ["", "   ", "\t", "# a comment", "   # Tags: prod"] {
            assert!(split_config_line(line).is_none(), "line: {line:?}");
        }
    }

    #[test]
    fn test_split_config_line_lenient() {
        let got = split_config_line(r#"IdentityFile "/a b"#).unwrap();
        assert_eq!(got.args, vec!["/a b"]);

        let got = split_config_line(r#"IdentityFile C:\My Drive\key"#).unwrap();
        assert_eq!(got.args, vec![r#"C:\My"#, r#"Drive\key"#]);

        let got = split_config_line("Host").unwrap();
        assert!(got.args.is_empty());
    }
}
