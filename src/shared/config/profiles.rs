use super::{
    policy::{Definition, Policy},
    validate_relative,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};

type Catalog = BTreeMap<String, Arc<Policy>>;

static BUILTINS: LazyLock<Catalog> = LazyLock::new(|| {
    [
        ("rust", include_str!("../../../profiles/rust.toml")),
        ("nextjs", include_str!("../../../profiles/nextjs.toml")),
        ("unity", include_str!("../../../profiles/unity.toml")),
    ]
    .into_iter()
    .map(|(name, text)| {
        let definition = toml::from_str(text).expect("Invalid embedded profile TOML");
        let policy = Policy::compile(definition).expect("Invalid embedded profile rules");
        (name.to_owned(), Arc::new(policy))
    })
    .collect()
});

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Project {
    path: String,
    profile: String,
}

pub(super) struct Profiles {
    root: Option<String>,
    projects: Vec<Project>,
    catalog: Catalog,
}

impl Profiles {
    pub fn new(
        root: Option<String>,
        mut projects: Vec<Project>,
        custom: BTreeMap<String, Definition>,
    ) -> Result<Self> {
        let mut catalog = BUILTINS.clone();
        for (name, definition) in custom {
            ensure!(
                !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
                "Invalid profile name '{name}'. Use letters, digits, '-' or '_'."
            );
            ensure!(
                name != "none" && !BUILTINS.contains_key(&name),
                "Profile name '{name}' is reserved. Choose another name."
            );
            if let Some(base) = &definition.extends {
                ensure!(
                    BUILTINS.contains_key(base),
                    "Profile '{name}' extends '{base}'. Only built-in profiles can be extended."
                );
            }
            let policy =
                Policy::compile(definition).with_context(|| format!("Invalid profile '{name}'"))?;
            catalog.insert(name, Arc::new(policy));
        }
        let validate = |name: &str| -> Result<()> {
            ensure!(
                name == "none" || catalog.contains_key(name),
                "Unknown profile '{name}'. Available profiles: {}, none.",
                catalog.keys().cloned().collect::<Vec<_>>().join(", ")
            );
            Ok(())
        };
        if let Some(name) = &root {
            validate(name)?;
        }
        let mut seen = BTreeSet::new();
        for project in &projects {
            validate_relative(&project.path)?;
            ensure!(
                seen.insert(&project.path),
                "Duplicate project path '{}'. Configure one profile per directory.",
                project.path
            );
            validate(&project.profile)?;
        }
        projects.sort_by_key(|project| std::cmp::Reverse(project.path.len()));
        Ok(Self {
            root: root.filter(|name| name != "none"),
            projects,
            catalog,
        })
    }

    pub fn root(&self) -> Option<&str> {
        self.root.as_deref()
    }

    fn scope<'a, 'p>(&'a self, path: &'p str) -> Option<(&'a str, &'p str)> {
        for project in &self.projects {
            if let Some(relative) = path
                .strip_prefix(&project.path)
                .and_then(|p| p.strip_prefix('/'))
            {
                return (project.profile != "none").then_some((&project.profile, relative));
            }
        }
        Some((self.root()?, path))
    }

    pub fn active(&self, path: &str) -> Option<&str> {
        self.scope(path).map(|(name, _)| name)
    }

    pub fn layers<'a>(
        &'a self,
        path: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a Policy, &'a str)> {
        self.scope(path).into_iter().flat_map(|(name, relative)| {
            let policy = &self.catalog[name];
            std::iter::once((name, policy.as_ref(), relative)).chain(
                policy
                    .definition
                    .extends
                    .as_deref()
                    .map(|base| (base, self.catalog[base].as_ref(), relative)),
            )
        })
    }

    pub fn nested_in(&self, prefix: &str) -> bool {
        self.projects.iter().any(|p| p.path.starts_with(prefix))
    }

    pub fn describe(&self, local: &Definition) -> serde_json::Value {
        let profiles = self
            .catalog
            .iter()
            .map(|(name, policy)| (name, &policy.definition))
            .collect::<BTreeMap<_, _>>();
        serde_json::json!({
            "status":"ok",
            "profile":self.root,
            "projects":self.projects,
            "profiles":profiles,
            "overrides":local
        })
    }
}
