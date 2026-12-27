use super::*;
use crate::shared::Rule;

const PATH: &str = "src/parser.rs";

fn rule(threshold: u64) -> Rule {
    Rule {
        threshold,
        source: "default".into(),
        profile: None,
        pattern: String::new(),
    }
}

fn review(rule: &Rule, lines: u64) -> FileReview<'_> {
    FileReview {
        evidence: SizeEvidence {
            path: PATH,
            rule,
            lines,
            previous_lines: Some(40),
            hash: "file-content",
        },
        renamed_from: None,
    }
}

#[test]
fn warns_at_the_configured_percentage_without_requiring_review() {
    let rule = rule(100);
    let mut book = Book::default();
    let mut changes = Vec::new();
    assert!(matches!(
        review(&rule, 89)
            .record(&mut book, Mode::Preview, &mut changes, Some(90))
            .unwrap(),
        Outcome::WithinThreshold
    ));
    let outcome = review(&rule, 90)
        .record(&mut book, Mode::Preview, &mut changes, Some(90))
        .unwrap();
    let Outcome::Warning(warning) = outcome else {
        panic!("Expected a warning at 90 percent of the threshold.");
    };
    assert_eq!(
        serde_json::to_value(warning).unwrap(),
        serde_json::json!({"path": PATH, "lines": 90, "threshold": 100}),
    );
    assert!(changes.is_empty());
}

#[test]
fn keeps_a_shrinking_file_approved_and_requires_review_above_the_reduced_ceiling() {
    let rule = rule(100);
    let mut book = Book::default();
    let mut changes = Vec::new();
    review(&rule, 200)
        .approve(&mut book, "human", "Keep parser state together.")
        .unwrap();
    assert!(matches!(
        review(&rule, 150)
            .record(&mut book, Mode::Update, &mut changes, Some(90))
            .unwrap(),
        Outcome::Approved
    ));
    assert_eq!(book.files[PATH].ceiling, 150);
    let outcome = review(&rule, 160)
        .record(&mut book, Mode::Update, &mut changes, Some(90))
        .unwrap();
    let Outcome::ReviewRequired(finding) = outcome else {
        panic!("Expected a review above the reduced ceiling.");
    };
    assert_eq!(finding.limit, 150);
    assert_eq!(finding.excess, 10);
    assert_eq!(finding.reason, "ceiling_exceeded");
}

#[test]
fn preview_id_matches_the_stored_approval_under_a_stricter_threshold() {
    let original_rule = rule(100);
    let stricter_rule = rule(80);
    let mut book = Book::default();
    review(&original_rule, 200)
        .approve(&mut book, "human", "Keep parser state together.")
        .unwrap();
    let review = review(&stricter_rule, 150);
    let original_id = review.finding(&book).unwrap().review_id;
    for mode in [Mode::Preview, Mode::Update] {
        let mut proposed_book = book.clone();
        let outcome = review
            .record(&mut proposed_book, mode, &mut Vec::new(), None)
            .unwrap();
        let Outcome::ReviewRequired(finding) = outcome else {
            panic!("Expected a review under the stricter threshold.");
        };
        assert_eq!(finding.reason, "threshold_tightened");
        let expected = match mode {
            Mode::Preview => original_id.clone(),
            _ => {
                let updated_id = review.finding(&proposed_book).unwrap().review_id;
                assert_ne!(original_id, updated_id);
                updated_id
            }
        };
        assert_eq!(finding.review_id, expected);
    }
}
