use tokei::{CodeStats, LanguageType};

pub(super) fn supports(language: LanguageType) -> bool {
    use LanguageType::*;
    matches!(
        language,
        C | CHeader
            | Cpp
            | CppHeader
            | CppModule
            | CSharp
            | Go
            | Java
            | JavaScript
            | Jsx
            | Rust
            | TypeScript
            | Tsx
    )
}

pub(super) fn count(language: LanguageType, text: &str) -> CodeStats {
    let mut counter = Counter {
        language,
        comment_depth: 0,
        literal: None,
    };
    let mut stats = CodeStats::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            stats.blanks += 1;
        } else if counter.has_code(line) {
            stats.code += 1;
        } else {
            stats.comments += 1;
        }
    }
    stats
}

struct Counter<'a> {
    language: LanguageType,
    comment_depth: usize,
    literal: Option<Literal<'a>>,
}

impl<'a> Counter<'a> {
    fn has_code(&mut self, source: &'a str) -> bool {
        let mut code = self.literal.is_some();
        let mut line = source;
        let mut code_end = 0;
        while !line.is_empty() {
            if let Some(literal) = &self.literal {
                if let Some(end) = literal.close(line) {
                    self.literal = None;
                    line = end;
                    code_end = source.len() - line.len();
                } else {
                    line = literal.advance(line);
                }
            } else if self.comment_depth > 0 {
                if let Some(rest) = line.strip_prefix("*/") {
                    self.comment_depth -= 1;
                    line = rest;
                } else if self.language.allows_nested()
                    && let Some(rest) = line.strip_prefix("/*")
                {
                    self.comment_depth += 1;
                    line = rest;
                } else {
                    line = advance(line);
                }
            } else if let Some(rest) = line.strip_prefix("/*") {
                self.comment_depth = 1;
                line = rest;
            } else if line.starts_with("//") {
                break;
            } else {
                let ch = line.chars().next().unwrap();
                let prefix = &source[..source.len() - line.len()];
                if matches!(ch, '"' | '\'' | '@' | 'r' | 'R' | '`')
                    && let Some((literal, rest)) = opening_literal(self.language, line, prefix)
                {
                    self.literal = Some(literal);
                    code = true;
                    line = rest;
                    continue;
                }
                if ch == '/'
                    && javascript(self.language)
                    && regex_can_start(&source[..code_end])
                    && let Some(rest) = after_regex(&line[1..])
                {
                    code = true;
                    line = rest;
                    code_end = source.len() - line.len();
                    continue;
                }
                line = &line[ch.len_utf8()..];
                if !ch.is_whitespace() {
                    code = true;
                    code_end = source.len() - line.len();
                }
            }
        }
        code
    }
}

enum Literal<'a> {
    Escaped(&'a str),
    Verbatim(&'a str),
    CSharpVerbatim,
    RustRaw(usize),
    CppRaw(&'a str),
}

impl Literal<'_> {
    fn close<'a>(&self, line: &'a str) -> Option<&'a str> {
        match self {
            Self::Escaped(end) | Self::Verbatim(end) => line.strip_prefix(end),
            Self::CSharpVerbatim => {
                if line.starts_with("\"\"") {
                    None
                } else {
                    line.strip_prefix('"')
                }
            }
            Self::RustRaw(hashes) => {
                let rest = line.strip_prefix('"')?;
                let closing = rest.as_bytes().get(..*hashes)?;
                closing.iter().all(|b| *b == b'#').then(|| &rest[*hashes..])
            }
            Self::CppRaw(delimiter) => line
                .strip_prefix(')')?
                .strip_prefix(delimiter)?
                .strip_prefix('"'),
        }
    }

    fn advance<'a>(&self, line: &'a str) -> &'a str {
        match self {
            Self::Escaped(_) if line.starts_with('\\') => advance(&line[1..]),
            Self::CSharpVerbatim if line.starts_with("\"\"") => &line[2..],
            _ => advance(line),
        }
    }
}

fn opening_literal<'a>(
    language: LanguageType,
    line: &'a str,
    prefix: &str,
) -> Option<(Literal<'a>, &'a str)> {
    use LanguageType::*;
    match language {
        Rust => {
            if let Some(rest) = line.strip_prefix('r') {
                let hashes = rest.bytes().take_while(|b| *b == b'#').count();
                if let Some(body) = rest[hashes..].strip_prefix('"') {
                    return Some((Literal::RustRaw(hashes), body));
                }
            }
        }
        Cpp | CppHeader | CppModule => {
            if let Some(rest) = line.strip_prefix("R\"")
                && let Some((delimiter, body)) = rest.split_once('(')
                && delimiter.len() <= 16
                && delimiter
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !matches!(b, b')' | b'\\'))
            {
                return Some((Literal::CppRaw(delimiter), body));
            }
        }
        CSharp => {
            if let Some(body) = line.strip_prefix("@\"") {
                return Some((Literal::CSharpVerbatim, body));
            }
            let quotes = line.bytes().take_while(|b| *b == b'"').count();
            if quotes >= 3 {
                return Some((Literal::Verbatim(&line[..quotes]), &line[quotes..]));
            }
        }
        Java => {
            if let Some(body) = line.strip_prefix("\"\"\"") {
                return Some((Literal::Escaped("\"\"\""), body));
            }
        }
        Go => {
            if let Some(body) = line.strip_prefix('`') {
                return Some((Literal::Verbatim("`"), body));
            }
        }
        _ => {}
    }
    if let Some(body) = line.strip_prefix('"') {
        return Some((Literal::Escaped("\""), body));
    }
    if javascript(language)
        && let Some(body) = line.strip_prefix('`')
    {
        return Some((Literal::Escaped("`"), body));
    }
    // Rust apostrophes also start lifetimes. Only an enclosed character is a literal.
    let body = line.strip_prefix('\'')?;
    let quoted = if language == Rust {
        rust_character(body)
    } else {
        let digits = matches!(language, C | CHeader | Cpp | CppHeader | CppModule);
        body.contains('\'') && !(digits && digit_separator(prefix))
    };
    quoted.then_some((Literal::Escaped("'"), body))
}

fn digit_separator(prefix: &str) -> bool {
    prefix
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'\'' | b'_' | b'.'))
        .last()
        .is_some_and(|b| b.is_ascii_digit())
}

fn javascript(language: LanguageType) -> bool {
    use LanguageType::*;
    matches!(language, JavaScript | Jsx | TypeScript | Tsx)
}

fn regex_can_start(prefix: &str) -> bool {
    prefix.is_empty()
        || prefix.ends_with(['=', '(', '{', '[', ',', ':', ';', '!', '?', '&', '|'])
        || prefix.ends_with("=>")
        || prefix
            .rsplit(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '_' | '$'))
            .next()
            .is_some_and(|token| {
                matches!(
                    token,
                    "case"
                        | "return"
                        | "throw"
                        | "yield"
                        | "default"
                        | "typeof"
                        | "void"
                        | "delete"
                        | "await"
                        | "in"
                        | "of"
                        | "instanceof"
                        | "else"
                        | "do"
                )
            })
}

fn after_regex(mut body: &str) -> Option<&str> {
    let mut in_class = false;
    while let Some(ch) = body.chars().next() {
        body = &body[ch.len_utf8()..];
        match ch {
            '/' if !in_class => return Some(body),
            '[' => in_class = true,
            ']' => in_class = false,
            '\\' => body = advance(body),
            _ => {}
        }
    }
    None
}

fn rust_character(body: &str) -> bool {
    let tail = if let Some(hex) = body.strip_prefix("\\x") {
        hex.get(2..)
    } else if let Some(hex) = body.strip_prefix("\\u{") {
        hex.split_once('}').map(|(_, tail)| tail)
    } else {
        Some(advance(body.strip_prefix('\\').unwrap_or(body)))
    };
    tail.is_some_and(|tail| tail.starts_with('\''))
}

fn advance(text: &str) -> &str {
    text.chars().next().map_or("", |ch| &text[ch.len_utf8()..])
}
