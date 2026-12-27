use crate::shared::workspace::extension;
use std::path::Path;
use tokei::LanguageType;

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

pub(super) fn documentation(path: &str) -> bool {
    if path.rsplit_once('/').is_some_and(|(directory, _)| {
        directory.split('/').any(|part| {
            part.eq_ignore_ascii_case("docs") || part.eq_ignore_ascii_case("documentation")
        })
    }) {
        return true;
    }
    let cmake_file = path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("CMakeLists.txt"));
    !cmake_file
        && matches!(
            extension(path).as_deref(),
            Some(
                "md" | "markdown"
                    | "mdx"
                    | "rst"
                    | "adoc"
                    | "asciidoc"
                    | "txt"
                    | "tex"
                    | "org"
                    | "rtf"
            )
        )
}
