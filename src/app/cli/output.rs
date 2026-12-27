use super::Request;
use anyhow::Result;
use serde_json::Value;

pub(super) fn print(request: &Request, result: &Value) -> Result<()> {
    if matches!(request, Request::Diff(_)) {
        print_diff(result);
        return Ok(());
    }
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

fn print_diff(result: &Value) {
    if let Some(message) = result["message"].as_str() {
        eprintln!("Incomplete comparison. {message}");
        return;
    }
    println!(
        "Merge base {:.12} -> {:.12} (reference {:.12}).",
        result["merge_base"].as_str().unwrap_or_default(),
        result["target"].as_str().unwrap_or_default(),
        result["base"].as_str().unwrap_or_default()
    );
    let s = &result["summary"];
    println!(
        "Compared {} files. {} new, {} worsened, {} unchanged, {} improved, {} resolved. {} errors.",
        s["compared"],
        s["new"],
        s["worsened"],
        s["unchanged"],
        s["improved"],
        s["resolved"],
        s["errors"]
    );
    let rows = |key: &str| result[key].as_array().into_iter().flatten();
    for row in rows("findings") {
        let before = assessment(row, "before");
        let after = assessment(row, "after");
        println!(
            "  {}  {}  {before} -> {after}",
            row["change"].as_str().unwrap_or_default(),
            display_path(row)
        );
    }
    for file in rows("policy_files") {
        println!("Policy file changed  {}", file.as_str().unwrap_or_default());
    }
    let mode = &result["approval_mode"];
    if mode.is_object() {
        println!("MCP approval mode  {} -> {}", mode["before"], mode["after"]);
    }
    for row in rows("policy_changes") {
        let effects = row["effects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let before = assessment(row, "before");
        let old = assessment(row, "under_base_policy");
        let new = assessment(row, "after");
        println!("  {effects}  {}  {before} -> {new}", display_path(row));
        println!("    Target under previous policy  {old}");
        for side in ["before", "after"] {
            let entry = &row["approval"][side];
            if entry.is_object() {
                println!(
                    "    {side}  {} ceiling {}  {}",
                    entry["approved_by"], entry["ceiling"], entry["reason"]
                );
            }
        }
    }
    for row in rows("growth") {
        println!(
            "  +{} lines  {}  {} -> {}",
            row["delta"],
            display_path(row),
            row["before"],
            row["after"]
        );
    }
    for row in rows("errors") {
        eprintln!(
            "Cannot compare '{}'. {}",
            display_path(row),
            row["message"].as_str().unwrap_or_default()
        );
    }
}

fn display_path(row: &Value) -> String {
    let path = row["path"].as_str().unwrap_or_default();
    match row["previous_path"].as_str() {
        Some(old) => format!("{old} -> {path}"),
        None => path.to_owned(),
    }
}

fn assessment(row: &Value, side: &str) -> String {
    let value = &row[side];
    match value["excess"].as_u64() {
        None if side == "before" && row["added"] == true => "added".into(),
        None if side == "after" && row["deleted"] == true => "deleted".into(),
        None => "excluded".into(),
        Some(0) => format!("{} lines (limit {})", value["lines"], value["limit"]),
        Some(excess) => format!(
            "{} lines (limit {}, {excess} over)",
            value["lines"], value["limit"]
        ),
    }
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
