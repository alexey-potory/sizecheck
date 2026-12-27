mod cache;
mod counting;
mod language;
mod measurements;

use crate::shared::{Config, Rule, SizeEvidence};
use anyhow::Result;
pub use cache::cache_health;
use language::{detect_language, documentation};
use measurements::Measurement;
pub use measurements::Measurements;

#[derive(Clone)]
pub struct Plan<'a> {
    path: &'a str,
    language: Option<tokei::LanguageType>,
    pub rule: Rule,
}

pub fn plan<'a>(config: &Config, path: &'a str) -> Result<Option<Plan<'a>>> {
    let language = detect_language(path);
    let eligible = language.is_some() && !documentation(path);
    Ok(config.size_rule(path, eligible)?.map(|rule| Plan {
        path,
        language,
        rule,
    }))
}

pub struct Inspection<'a> {
    path: &'a str,
    pub rule: Rule,
    pub count: Measurement,
}

impl Inspection<'_> {
    pub fn evidence(&self) -> SizeEvidence<'_> {
        SizeEvidence {
            path: self.path,
            rule: &self.rule,
            lines: self.count.code,
            previous_lines: self.count.previous,
            hash: &self.count.hash,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_source_is_eligible_and_exact_rules_can_enable_documentation() {
        let config = Config::parse(
            r#"
            [files]
            "docs/example.unknown" = 24
            ".sizecheck/config.toml" = 50
            "#,
        )
        .unwrap();
        assert!(plan(&config, "tests/size.rs").unwrap().is_some());
        assert!(plan(&config, "README.md").unwrap().is_none());
        assert!(plan(&config, "docs/sample.rs").unwrap().is_none());
        assert!(plan(&config, "random.unknown").unwrap().is_none());
        assert!(plan(&config, ".sizecheck/config.toml").unwrap().is_none());
        assert_eq!(
            plan(&config, "docs/example.unknown")
                .unwrap()
                .unwrap()
                .rule
                .threshold,
            24
        );
    }
}
