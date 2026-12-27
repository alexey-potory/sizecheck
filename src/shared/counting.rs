use std::{borrow::Cow, path::Path};

use tokei::{Config, LanguageType};

use super::config::extension;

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
    if let Some(language) = language {
        let stats = language
            .parse_from_str(&text, &Config::default())
            .summarise();
        return Some((
            stats.code as u64,
            stats.blanks as u64,
            stats.comments as u64,
        ));
    }
    let (code, blank) = text.lines().fold((0, 0), |(code, blank), line| {
        if line.trim().is_empty() {
            (code, blank + 1)
        } else {
            (code + 1, blank)
        }
    });
    Some((code, blank, 0))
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
