use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use crate::rust_graph::{CrateGraph, ModulePath, analyze, find_cycles};
use crate::workspace::Workspace;

pub const ARCHITECTURE_REL_PATH: &str = "verification/ARCHITECTURE.md";

#[derive(Debug)]
pub struct ArchitectureOutcome {
    pub path: PathBuf,
    pub changed: bool,
    pub cycle_messages: Vec<String>,
}

pub fn generate_and_check(workspace: &Workspace) -> Result<ArchitectureOutcome, String> {
    let crate_graphs = analyze(workspace)?;
    let crate_nodes: BTreeSet<String> = workspace.crates.iter().map(|c| c.name.clone()).collect();
    let crate_edges: BTreeSet<(String, String)> = workspace
        .crates
        .iter()
        .flat_map(|c| {
            c.workspace_deps
                .iter()
                .map(move |dep| (c.name.clone(), dep.clone()))
        })
        .collect();
    let (crate_cycles, crate_cycle_edges) = find_cycles(&crate_edges);

    let mut cycle_messages = Vec::new();
    for cycle in &crate_cycles {
        cycle_messages.push(format!("workspace crate cycle: {}", cycle.join(", ")));
    }
    for graph in &crate_graphs {
        for cycle in &graph.cycles {
            let names: Vec<String> = cycle.iter().map(ModulePath::display_name).collect();
            cycle_messages.push(format!(
                "`{}` module cycle: {}",
                graph.crate_name,
                names.join(", ")
            ));
        }
    }

    let rendered = render_markdown(
        &crate_nodes,
        &crate_edges,
        &crate_cycles,
        &crate_cycle_edges,
        &crate_graphs,
    );

    let out_path = workspace.root.join(ARCHITECTURE_REL_PATH);
    let previous = fs::read_to_string(&out_path).ok();
    let changed = previous.as_deref() != Some(rendered.as_str());

    if changed {
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
        }
        fs::write(&out_path, rendered)
            .map_err(|err| format!("failed to write {}: {err}", out_path.display()))?;
    }

    Ok(ArchitectureOutcome {
        path: out_path,
        changed,
        cycle_messages,
    })
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

fn render_markdown(
    crate_nodes: &BTreeSet<String>,
    crate_edges: &BTreeSet<(String, String)>,
    crate_cycles: &[Vec<String>],
    crate_cycle_edges: &BTreeSet<(String, String)>,
    crate_graphs: &[CrateGraph],
) -> String {
    let mut out = String::new();
    push_line(&mut out, "# Architecture");
    out.push('\n');
    push_line(
        &mut out,
        "> Generated automatically from workspace source files by `cargo ready`. Do not edit by hand.",
    );
    push_line(
        &mut out,
        "> Cargo supplies the workspace graph. Module arrows show imports and paths resolved by rust-analyzer in the default build, without procedural macro expansion. Red arrows mark cycles.",
    );
    out.push('\n');

    if crate_nodes.len() > 1 {
        push_line(&mut out, "## Workspace crates");
        out.push('\n');
        if !crate_cycles.is_empty() {
            push_line(&mut out, "> [!CAUTION]");
            for cycle in crate_cycles {
                push_line(
                    &mut out,
                    &format!("> Crates in a cycle: `{}`", cycle.join(", ")),
                );
            }
            out.push('\n');
        }
        render_workspace_mermaid(&mut out, crate_nodes, crate_edges, crate_cycle_edges);
        out.push('\n');
    }

    for graph in crate_graphs {
        push_line(
            &mut out,
            &format!("## `{}` (`{}`)", graph.crate_name, graph.rel_dir),
        );
        out.push('\n');
        if !graph.cycles.is_empty() {
            push_line(&mut out, "> [!CAUTION]");
            for cycle in &graph.cycles {
                let names: Vec<String> = cycle.iter().map(ModulePath::display_name).collect();
                push_line(
                    &mut out,
                    &format!("> Modules in a cycle: `{}`", names.join(", ")),
                );
            }
            out.push('\n');
        }
        render_crate_mermaid(&mut out, graph);
        out.push('\n');
    }

    out
}

fn render_workspace_mermaid(
    out: &mut String,
    nodes: &BTreeSet<String>,
    edges: &BTreeSet<(String, String)>,
    cycle_edges: &BTreeSet<(String, String)>,
) {
    push_line(out, "```mermaid");
    push_line(out, "flowchart TD");
    for name in nodes {
        push_line(
            out,
            &format!(
                "    {}[\"{}\"]",
                mermaid_id("crate", std::slice::from_ref(name)),
                name
            ),
        );
    }

    if !edges.is_empty() {
        out.push('\n');
    }

    let mut red_indices = Vec::new();
    for (idx, (from, to)) in edges.iter().enumerate() {
        push_line(
            out,
            &format!(
                "    {} --> {}",
                mermaid_id("crate", std::slice::from_ref(from)),
                mermaid_id("crate", std::slice::from_ref(to))
            ),
        );
        if cycle_edges.contains(&(from.clone(), to.clone())) {
            red_indices.push(idx.to_string());
        }
    }

    if !red_indices.is_empty() {
        push_line(
            out,
            &format!(
                "    linkStyle {} stroke:#ef4444,stroke-width:2.5px",
                red_indices.join(",")
            ),
        );
    }
    push_line(out, "```");
}

#[derive(Default)]
struct FolderTree {
    children: BTreeMap<String, Self>,
    modules: Vec<ModulePath>,
}

impl FolderTree {
    fn insert(&mut self, module: &ModulePath) {
        let mut cursor = self;
        for dir in module.parent_dirs() {
            cursor = cursor.children.entry(dir.clone()).or_default();
        }
        cursor.modules.push(module.clone());
    }
}

fn render_crate_mermaid(out: &mut String, graph: &CrateGraph) {
    push_line(out, "```mermaid");
    push_line(out, "flowchart TD");

    let mut tree = FolderTree::default();
    for node in &graph.nodes {
        tree.insert(node);
    }
    let mut prefix = Vec::new();
    render_folder_tree(out, &tree, &mut prefix, 1);

    if !graph.edges.is_empty() {
        out.push('\n');
    }

    let mut red_indices = Vec::new();
    for (idx, (from, to)) in graph.edges.iter().enumerate() {
        push_line(
            out,
            &format!(
                "    {} --> {}",
                mermaid_id("m", from.segments()),
                mermaid_id("m", to.segments())
            ),
        );
        if graph.cycle_edges.contains(&(from.clone(), to.clone())) {
            red_indices.push(idx.to_string());
        }
    }

    if !red_indices.is_empty() {
        push_line(
            out,
            &format!(
                "    linkStyle {} stroke:#ef4444,stroke-width:2.5px",
                red_indices.join(",")
            ),
        );
    }
    push_line(out, "```");
}

fn render_folder_tree(
    out: &mut String,
    tree: &FolderTree,
    prefix: &mut Vec<String>,
    indent_level: usize,
) {
    let indent = "    ".repeat(indent_level);
    for module in &tree.modules {
        push_line(
            out,
            &format!(
                "{indent}{}[\"{}\"]",
                mermaid_id("m", module.segments()),
                module.leaf_name()
            ),
        );
    }

    for (folder, subtree) in &tree.children {
        prefix.push(folder.clone());
        let sg_id = mermaid_id("sg", prefix);
        push_line(out, &format!("{indent}subgraph {sg_id}[\"{folder}\"]"));
        render_folder_tree(out, subtree, prefix, indent_level + 1);
        push_line(out, &format!("{indent}end"));
        let _ = prefix.pop();
    }
}

fn mermaid_id(prefix: &str, segments: &[String]) -> String {
    let mut id = String::from(prefix);
    id.push('_');
    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            id.push_str("__");
        }
        for ch in seg.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                id.push(ch);
            } else {
                id.push('_');
            }
        }
    }
    id
}
