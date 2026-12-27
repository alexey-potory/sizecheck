use std::{borrow::Cow, path::Path};

use tokei::{Config, LanguageType};

use super::config::extension;

mod c_style;

pub(super) fn detect_language(path: &str) -> Option<LanguageType> {
    let name = Path::new(path).file_name()?.to_str()?;
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "dockerfile" | "containerfile" => return LanguageType::from_name("Dockerfile"),
        "makefile" | "gnumakefile" => return LanguageType::from_name("Makefile"),
        "cmakelists.txt" => return LanguageType::from_name("CMake"),
        _ => {}
    }
    let ext = extension(path)?;
    LanguageType::from_file_extension(&ext)
}

pub(super) fn language_name(language: Option<LanguageType>) -> &'static str {
    language.map_or("Plain text", LanguageType::name)
}

pub(super) fn count(language: Option<LanguageType>, bytes: &[u8]) -> Option<(u64, u64, u64)> {
    let text = decode(bytes)?;
    if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return None;
    }
    let stats = match language {
        Some(language) if c_style::supports(language) => c_style::count(language, &text),
        Some(language) => count_with_tokei(language, &text),
        None => {
            let mut stats = tokei::CodeStats::new();
            for line in text.lines() {
                if line.trim().is_empty() {
                    stats.blanks += 1;
                } else {
                    stats.code += 1;
                }
            }
            stats
        }
    };
    Some((
        stats.code as u64,
        stats.blanks as u64,
        stats.comments as u64,
    ))
}

fn count_with_tokei(language: LanguageType, text: &str) -> tokei::CodeStats {
    let config = Config::default();
    // Notebooks already count logical cell contents instead of physical JSON lines.
    if language == LanguageType::Jupyter {
        return language.parse_from_str(text, &config).summarise();
    }

    let mut blanks = 0;
    let mut nonblank = String::new();
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() {
            blanks += 1;
        } else {
            nonblank.push_str(line);
        }
    }
    let mut stats = language.parse_from_str(&nonblank, &config).summarise();
    stats.blanks = blanks;
    stats
}

fn decode(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let content = match bytes {
        [0xFF, 0xFE, rest @ ..] | [0xFE, 0xFF, rest @ ..] => rest,
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            return std::str::from_utf8(bytes).ok().map(Cow::Borrowed);
        }
    };
    let (words, tail) = content.as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let utf16 = words.iter().map(|&word| {
        if bytes[0] == 0xFF {
            u16::from_le_bytes(word)
        } else {
            u16::from_be_bytes(word)
        }
    });
    char::decode_utf16(utf16)
        .collect::<Result<String, _>>()
        .ok()
        .map(Cow::Owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_code_on_both_sides_of_block_comments() {
        let input = "/* documentation\n */ code(); /* note\n more notes */\n";
        for language in [
            LanguageType::C,
            LanguageType::Cpp,
            LanguageType::CSharp,
            LanguageType::Go,
            LanguageType::Java,
            LanguageType::JavaScript,
            LanguageType::Rust,
            LanguageType::TypeScript,
        ] {
            assert_eq!(count(Some(language), input.as_bytes()), Some((1, 0, 2)));
        }
    }

    #[test]
    fn ignores_comment_markers_and_quotes_inside_literals() {
        for (language, input, expected) in [
            (
                LanguageType::CSharp,
                "var s = @\"/* \"\"note\"\"\ncontinued */\";\n// comment",
                (2, 0, 1),
            ),
            (
                LanguageType::Cpp,
                "auto s = R\"(// note\n\" */)\";\n// comment",
                (2, 0, 1),
            ),
            (
                LanguageType::Cpp,
                "auto n = 1'000; // don't start a /* block\nint x;",
                (2, 0, 0),
            ),
            (
                LanguageType::TypeScript,
                "const re = /* note */ /[/*]/; // regex\nconst x = 1;\n// comment",
                (2, 0, 1),
            ),
            (
                LanguageType::JavaScript,
                "export default /[/*]/;\nconst x = 1;\nconst y = 2;",
                (3, 0, 0),
            ),
            (
                LanguageType::JavaScript,
                "const x = a / /* actual comment\n */ b;\n// comment",
                (2, 0, 1),
            ),
            (
                LanguageType::Rust,
                "let s = r###\"/* note\n\"## still in the string */\"###;\n// comment",
                (2, 0, 1),
            ),
            (
                LanguageType::Rust,
                "fn quote<'a>(c: &'a char) { let _ = '\"'; } /* comment\n*/",
                (1, 0, 1),
            ),
        ] {
            assert_eq!(count(Some(language), input.as_bytes()), Some(expected));
        }
    }

    #[test]
    fn fallback_keeps_non_ascii_whitespace_lines_blank() {
        let input = "# comment\n\u{00a0}\nprint('code')\n";
        assert_eq!(
            count(Some(LanguageType::Python), input.as_bytes()),
            Some((1, 1, 1))
        );
    }

    #[test]
    fn counts_code_with_trailing_comments_and_ignores_comment_only_lines() {
        let input = "/// doc\r\n\t \r\n/* comment\r\n  /* nested */\r\n*/\r\nfn main() {\r\n    let x = \"// in a string\"; // a comment\r\n}\r\n";
        assert_eq!(
            count(Some(LanguageType::Rust), input.as_bytes()),
            Some((3, 1, 4))
        );
    }

    #[test]
    fn counts_plain_text_and_skips_binary() {
        assert_eq!(
            count(None, b"\nhello\n # comment-like text\n"),
            Some((2, 1, 0))
        );
        assert_eq!(count(None, b"something\0binary"), None);
        assert_eq!(count(None, &[0xFF, 0xFE, b'x', 0]), Some((1, 0, 0)));
    }
}
