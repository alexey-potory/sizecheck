use super::Request;
use anyhow::Result;
use serde_json::Value;

pub(super) fn print(request: &Request, result: &Value) -> Result<()> {
    if matches!(request, Request::Check(_) | Request::Baseline { .. }) {
        return print_check(result);
    }

    let message = result["message"].as_str().map(|message| {
        let mut text = message.to_owned();
        if matches!(
            request,
            Request::Setup { .. } | Request::Unsetup { .. } | Request::Init { .. }
        ) && let Some(path) = result["path"].as_str()
        {
            text.push_str(&format!(" File '{path}'."));
        }
        if let Some(preview) = result["preview"].as_str() {
            text.push('\n');
            text.push_str(preview);
        }
        text
    });
    if let Some(message) = message {
        if matches!(
            result["status"].as_str(),
            Some("error" | "stale_review" | "confirmation_required")
        ) {
            eprintln!("{message}");
        } else {
            println!("{message}");
            if matches!(request, Request::Init { .. })
                && let Some(profile) = result["profile"].as_str()
            {
                println!("Selected profile '{profile}'.");
            }
        }
    } else {
        println!("{}", serde_json::to_string_pretty(result)?);
    }
    Ok(())
}

fn print_check(result: &Value) -> Result<()> {
    let summary = &result["summary"];
    if !summary.is_object() {
        if let Some(message) = result["message"].as_str() {
            eprintln!("{message}");
        } else {
            println!("{}", serde_json::to_string_pretty(result)?);
        }
        return Ok(());
    }
    let checked = summary["checked"].as_u64().unwrap_or_default();
    let findings = summary["review_required"].as_u64().unwrap_or_default();
    let errors = summary["errors"].as_u64().unwrap_or_default();
    let warnings = summary["warnings"].as_u64().unwrap_or_default();
    let changes = summary["changes"].as_u64().unwrap_or_default();
    println!("Checked {checked} files. {findings} require review. {errors} errors.");
    if warnings > 0 {
        println!("{warnings} files are approaching their size limit.");
    }
    let label = if result["changes_saved"] == true {
        "Saved"
    } else {
        "Proposed"
    };
    if changes > 0 {
        println!("{label} {changes} changes to size exceptions.");
    }

    if let Some(findings) = result["findings"].as_array() {
        for finding in findings {
            let path = finding["path"].as_str().unwrap_or("(unknown path)");
            let limit = &finding["limit"];
            let lines = &finding["lines"];
            let reason = finding["reason"].as_str().unwrap_or("review_required");
            println!("{path} has {lines} lines (limit {limit}, {reason}).");
            if let Some(review_id) = finding["review_id"].as_str() {
                println!("  Review ID {review_id}");
            }
        }
    }

    if let Some(items) = result["warnings"].as_array() {
        for warning in items {
            let path = warning["path"].as_str().unwrap_or("(unknown path)");
            println!(
                "{path} has {} of {} lines.",
                warning["lines"], warning["threshold"]
            );
        }
    }
    if let Some(items) = result["changes"].as_array() {
        for change in items {
            let path = change["path"].as_str().unwrap_or("(unknown path)");
            match change["action"].as_str() {
                Some("lowered") => println!(
                    "  {path} ceiling reduced from {} to {}.",
                    change["previous_ceiling"], change["ceiling"]
                ),
                Some("removed") => println!("  {path} exception removed."),
                Some("renamed") => println!(
                    "  Exception moved from {} to {path}.",
                    change["from"].as_str().unwrap_or("(unknown path)")
                ),
                Some("baseline") => println!("  {path} baseline ceiling {}.", change["ceiling"]),
                _ => println!("  {change}"),
            }
        }
    }
    if let Some(errors) = result["errors"].as_array() {
        for error in errors {
            let message = error["message"]
                .as_str()
                .or_else(|| error["code"].as_str())
                .unwrap_or("No measurement available.");
            if let Some(path) = error["path"].as_str() {
                eprintln!("Cannot check '{path}'. {message}");
            } else {
                eprintln!("{message}");
            }
        }
    }
    Ok(())
}
