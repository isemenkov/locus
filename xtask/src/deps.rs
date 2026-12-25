use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use anyhow::{Context, Result, bail};
use cargo_metadata::{CargoOpt, DependencyKind, Metadata, MetadataCommand};

const ALLOWED: &[(&str, &[&str])] = &[
    ("locus-core", &[]),
    ("locus-layout", &["locus-core"]),
    ("locus-rules", &["locus-core"]),
    ("locus-anim", &["locus-core"]),
    ("locus-ipc", &["locus-core"]),
    (
        "locus-wm",
        &["locus-core", "locus-layout", "locus-rules", "locus-anim"],
    ),
    ("locus-config", &["locus-core", "locus-wm"]),
    ("locus-render", &["locus-core", "locus-config", "locus-wm"]),
    (
        "locus-compositor",
        &[
            "locus-core",
            "locus-wm",
            "locus-config",
            "locus-render",
            "locus-ipc",
        ],
    ),
    ("locus-bar", &["locus-core", "locus-config", "locus-ipc"]),
    (
        "locus-wallpaper",
        &["locus-core", "locus-config", "locus-ipc"],
    ),
    ("locus-prompt", &["locus-core", "locus-config", "locus-ipc"]),
    (
        "locus-polkit",
        &["locus-core", "locus-config", "locus-ipc", "locus-prompt"],
    ),
    (
        "locus-secrets",
        &["locus-core", "locus-config", "locus-ipc", "locus-prompt"],
    ),
    (
        "locus-greeter",
        &["locus-config", "locus-ipc", "locus-prompt"],
    ),
    ("locus-lock", &["locus-config", "locus-ipc", "locus-prompt"]),
    ("locus", &["locus-core", "locus-config", "locus-compositor"]),
    ("locusctl", &["locus-core", "locus-ipc"]),
    ("xtask", &["locus-wm"]),
];

const PURE: &[&str] = &[
    "locus-core",
    "locus-layout",
    "locus-rules",
    "locus-anim",
    "locus-wm",
    "locus-config",
    "locus-ipc",
];

const FORBIDDEN_EXACT: &[&str] = &["smithay", "winit", "tokio", "zbus", "nix", "rustix", "mio"];

const FORBIDDEN_PREFIX: &[&str] = &["calloop", "wayland-", "pipewire"];

#[derive(Debug, Default)]
pub(crate) struct DepGraph {
    members: BTreeSet<String>,
    edges: BTreeMap<String, BTreeSet<String>>,
}

impl DepGraph {
    fn add_dep(&mut self, from: &str, to: &str, kinds: &[DependencyKind]) {
        if kinds.iter().all(|k| *k == DependencyKind::Development) {
            return;
        }
        self.edges
            .entry(from.to_owned())
            .or_default()
            .insert(to.to_owned());
    }

    fn deps(&self, name: &str) -> impl Iterator<Item = &str> {
        self.edges
            .get(name)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    fn from_metadata(metadata: &Metadata) -> Result<Self> {
        let resolve = metadata
            .resolve
            .as_ref()
            .context("cargo metadata returned no resolve graph")?;
        let name_of = |id| -> Result<&str> {
            Ok(metadata
                .packages
                .iter()
                .find(|p| &p.id == id)
                .with_context(|| format!("package {id} missing from cargo metadata"))?
                .name
                .as_str())
        };

        let mut graph = Self::default();
        for id in &metadata.workspace_members {
            graph.members.insert(name_of(id)?.to_owned());
        }
        for node in &resolve.nodes {
            let from = name_of(&node.id)?;
            for dep in &node.deps {
                let kinds: Vec<_> = dep.dep_kinds.iter().map(|k| k.kind).collect();
                graph.add_dep(from, name_of(&dep.pkg)?, &kinds);
            }
        }
        Ok(graph)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Violation {
    UnlistedEdge { from: String, to: String },
    ForbiddenDependency { path: Vec<String> },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnlistedEdge { from, to } => write!(
                f,
                "{from} -> {to} is not in the dependency DAG (docs/architecture/workspace.md)"
            ),
            Self::ForbiddenDependency { path } => write!(
                f,
                "{} reaches forbidden crate {} (pure crates stay free of Smithay, calloop, wayland and I/O crates)",
                path.join(" -> "),
                path.last().map_or("", String::as_str),
            ),
        }
    }
}

fn is_forbidden(name: &str) -> bool {
    FORBIDDEN_EXACT.contains(&name) || FORBIDDEN_PREFIX.iter().any(|p| name.starts_with(p))
}

fn allowed_edge(from: &str, to: &str) -> bool {
    ALLOWED
        .iter()
        .any(|(crate_name, deps)| *crate_name == from && deps.contains(&to))
}

pub(crate) fn check(graph: &DepGraph) -> Vec<Violation> {
    let mut violations = Vec::new();

    for from in &graph.members {
        for to in graph.deps(from) {
            if graph.members.contains(to) && !allowed_edge(from, to) {
                violations.push(Violation::UnlistedEdge {
                    from: from.clone(),
                    to: to.to_owned(),
                });
            }
        }
    }

    for &root in PURE.iter().filter(|p| graph.members.contains(**p)) {
        let mut parent: BTreeMap<&str, &str> = BTreeMap::new();
        let mut queue = VecDeque::from([root]);
        while let Some(current) = queue.pop_front() {
            for dep in graph.deps(current) {
                if dep == root || parent.contains_key(dep) {
                    continue;
                }
                parent.insert(dep, current);
                if is_forbidden(dep) {
                    let mut path = vec![dep.to_owned()];
                    let mut node = dep;
                    while let Some(&up) = parent.get(node) {
                        path.push(up.to_owned());
                        node = up;
                    }
                    path.reverse();
                    violations.push(Violation::ForbiddenDependency { path });
                } else {
                    queue.push_back(dep);
                }
            }
        }
    }

    violations
}

pub(crate) fn run() -> Result<()> {
    let metadata = MetadataCommand::new()
        .features(CargoOpt::AllFeatures)
        .exec()
        .context("running cargo metadata")?;
    let violations = check(&DepGraph::from_metadata(&metadata)?);
    if violations.is_empty() {
        println!("deps: dependency DAG ok");
        return Ok(());
    }
    for v in &violations {
        eprintln!("error: {v}");
    }
    bail!("{} dependency DAG violation(s)", violations.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(members: &[&str], edges: &[(&str, &str)]) -> DepGraph {
        let mut graph = DepGraph {
            members: members.iter().map(|m| (*m).to_owned()).collect(),
            ..DepGraph::default()
        };
        for (from, to) in edges {
            graph.add_dep(from, to, &[DependencyKind::Normal]);
        }
        graph
    }

    #[test]
    fn allowed_edge_passes() {
        let g = graph(
            &["locus-core", "locus-layout"],
            &[("locus-layout", "locus-core")],
        );
        assert_eq!(check(&g), vec![]);
    }

    #[test]
    fn sibling_edge_is_rejected() {
        let g = graph(
            &["locus-core", "locus-layout", "locus-rules"],
            &[
                ("locus-layout", "locus-core"),
                ("locus-rules", "locus-core"),
                ("locus-layout", "locus-rules"),
            ],
        );
        let violations = check(&g);
        assert_eq!(
            violations,
            vec![Violation::UnlistedEdge {
                from: "locus-layout".into(),
                to: "locus-rules".into(),
            }]
        );
        assert!(
            violations[0]
                .to_string()
                .starts_with("locus-layout -> locus-rules is not in the dependency DAG")
        );
    }

    #[test]
    fn transitive_forbidden_crate_reports_full_path() {
        let g = graph(
            &["locus-core", "locus-config"],
            &[
                ("locus-config", "locus-core"),
                ("locus-config", "foo"),
                ("foo", "calloop"),
            ],
        );
        assert_eq!(
            check(&g),
            vec![Violation::ForbiddenDependency {
                path: vec!["locus-config".into(), "foo".into(), "calloop".into()],
            }]
        );
    }

    #[test]
    fn dev_only_forbidden_crate_is_ignored() {
        let mut g = graph(&["locus-core"], &[]);
        g.add_dep("locus-core", "calloop", &[DependencyKind::Development]);
        assert_eq!(check(&g), vec![]);
    }

    #[test]
    fn impure_crate_may_use_smithay() {
        let g = graph(
            &["locus-core", "locus-compositor"],
            &[
                ("locus-compositor", "locus-core"),
                ("locus-compositor", "smithay"),
                ("smithay", "calloop"),
            ],
        );
        assert_eq!(check(&g), vec![]);
    }

    #[test]
    fn unknown_member_edges_are_rejected() {
        let g = graph(&["locus-core", "locus-new"], &[("locus-new", "locus-core")]);
        assert_eq!(
            check(&g),
            vec![Violation::UnlistedEdge {
                from: "locus-new".into(),
                to: "locus-core".into(),
            }]
        );
    }
}
