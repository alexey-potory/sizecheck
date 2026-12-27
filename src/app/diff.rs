mod policy;
mod report;

use super::request::DiffRequest;
use crate::features::files;
use anyhow::Result;
use policy::{APPROVALS, CONFIG, Policy};
use report::Report;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

pub(super) fn run(root: &Path, args: &DiffRequest) -> Value {
    compare(root, args).unwrap_or_else(
        |error| json!({"status":"incomplete","read_only":true,"message":format!("{error:#}")}),
    )
}

fn compare(root: &Path, args: &DiffRequest) -> Result<Value> {
    let (base, mut original, mut target) = files::history(root, &args.base, &args.target)?;
    let old = Policy::load(&mut original)?;
    let new = Policy::load(&mut target)?;
    let mut report = Report::default();
    let paths = candidates(
        original.entries(),
        target.entries(),
        &mut report.policy_files,
    );
    for (path, previous_path) in paths {
        let from = previous_path.as_deref().unwrap_or(&path);
        match policy::evaluate(&mut original, &old, from, &mut target, &new, &path) {
            Ok(Some(evaluation)) => {
                report.record(&path, previous_path.as_deref(), evaluation, args.growth)
            }
            Ok(None) => {}
            Err(error) => report
                .errors
                .push(json!({"path":path,"message":format!("{error:#}")})),
        }
    }
    let mut result = report.finish(args.growth);
    result["base"] = json!(base);
    result["merge_base"] = json!(original.commit);
    result["target"] = json!(target.commit);
    if old.config.human != new.config.human {
        let mode = |human| if human { "human" } else { "agent" };
        result["approval_mode"] =
            json!({"before":mode(old.config.human),"after":mode(new.config.human)});
    }
    Ok(result)
}

type Entries = BTreeMap<String, String>;

fn candidates(
    before: &Entries,
    after: &Entries,
    policy_files: &mut Vec<String>,
) -> BTreeMap<String, Option<String>> {
    let paths: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    for &path in &paths {
        if before.get(path) != after.get(path)
            && (matches!(path.as_str(), CONFIG | APPROVALS)
                || Path::new(path).ends_with(".gitignore"))
        {
            policy_files.push(path.clone());
        }
    }
    let mut selected = BTreeMap::new();
    for path in paths {
        if !matches!(path.as_str(), CONFIG | APPROVALS)
            && (!policy_files.is_empty() || before.get(path) != after.get(path))
        {
            selected.insert(path.clone(), None);
        }
    }
    // Pair only exact, unambiguous moves. Copies remain independent additions.
    if selected.keys().any(|path| !after.contains_key(path)) {
        let old = unique_paths(before);
        for (id, destination) in unique_paths(after) {
            if let Some(&source) = old.get(id)
                && !before.contains_key(destination)
                && !after.contains_key(source)
                && selected.contains_key(destination)
                && selected.remove(source).is_some()
            {
                selected.insert(destination.clone(), Some(source.clone()));
            }
        }
    }
    selected
}

fn unique_paths(entries: &Entries) -> HashMap<&String, &String> {
    let mut paths = HashMap::new();
    for (path, id) in entries {
        paths
            .entry(id)
            .and_modify(|p| *p = None)
            .or_insert(Some(path));
    }
    paths
        .into_iter()
        .filter_map(|(id, path)| Some((id, path?)))
        .collect()
}
