use super::policy::Evaluation;
use serde::Serialize;
use serde_json::{Value, json};
use std::cmp::Reverse;

#[derive(Default, Serialize)]
struct Summary {
    compared: usize,
    new: usize,
    worsened: usize,
    unchanged: usize,
    improved: usize,
    resolved: usize,
    policy_changes: usize,
    errors: usize,
}

impl Summary {
    fn classify(&mut self, before: u64, after: u64) -> Option<&'static str> {
        let (counter, label) = match (before, after) {
            (0, 0) => return None,
            (0, _) => (&mut self.new, "new"),
            (_, 0) => (&mut self.resolved, "resolved"),
            (a, b) if a < b => (&mut self.worsened, "worsened"),
            (a, b) if a > b => (&mut self.improved, "improved"),
            _ => (&mut self.unchanged, "unchanged"),
        };
        *counter += 1;
        Some(label)
    }
}

#[derive(Default)]
pub(super) struct Report {
    summary: Summary,
    findings: Vec<Value>,
    policy_changes: Vec<Value>,
    pub policy_files: Vec<String>,
    growth: Vec<Value>,
    pub errors: Vec<Value>,
}

impl Report {
    pub fn record(&mut self, path: &str, from: Option<&str>, file: Evaluation, growth: bool) {
        self.summary.compared += 1;
        let initial = file.before.as_ref();
        let proposed = file.after.as_ref();
        let change = self.summary.classify(
            initial.map_or(0, |v| v.excess),
            proposed.map_or(0, |v| v.excess),
        );
        if growth
            && let Some(before) = initial.map(|v| v.lines).or(file.added.then_some(0))
            && let Some(after) = proposed.or(file.under_base_policy.as_ref())
            && after.lines > before
        {
            self.growth
                .push(json!({"path":path,"previous_path":from,"before":before,
                "after":after.lines,"delta":after.lines-before}));
        }
        if change.is_none() && file.effects.is_empty() {
            return;
        }
        let mut row = json!({"path":path, "previous_path":from,
            "added":file.added,"deleted":file.deleted,
            "before":file.before,"after":file.after});
        if !file.effects.is_empty() {
            let mut effect = row.clone();
            effect["effects"] = json!(file.effects);
            effect["under_base_policy"] = json!(file.under_base_policy);
            if let Some(approval) = file.approval {
                effect["approval"] = json!(approval);
            }
            self.policy_changes.push(effect);
        }
        if let Some(change) = change {
            row["change"] = json!(change);
            self.findings.push(row);
        }
    }

    pub fn finish(mut self, growth: bool) -> Value {
        self.summary.policy_changes = self.policy_changes.len();
        self.summary.errors = self.errors.len();
        let status = if !self.errors.is_empty() {
            "incomplete"
        } else if self.summary.new + self.summary.worsened > 0 {
            "review_required"
        } else {
            "ok"
        };
        self.findings.sort_by_key(|row| {
            let regression = matches!(row["change"].as_str(), Some("new" | "worsened"));
            (!regression, Reverse(row["after"]["excess"].as_u64()))
        });
        let mut result = json!({"status":status,"read_only":true,"summary":self.summary,
            "findings":self.findings,"policy_changes":self.policy_changes,
            "policy_files":self.policy_files,"errors":self.errors});
        if growth {
            self.growth
                .sort_by_key(|row| Reverse(row["delta"].as_u64()));
            result["growth"] = Value::Array(self.growth);
        }
        result
    }
}
