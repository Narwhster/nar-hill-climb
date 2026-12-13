use crate::workspace::Workspace;
use petgraph::{algo::tarjan_scc, graphmap::DiGraphMap};
use ra_ap_hir::{Crate, Module, ModuleDef, PathResolution, ScopeDef, Semantics};
use ra_ap_ide_db::RootDatabase;
use ra_ap_load_cargo::{LoadCargoConfig, ProcMacroServerChoice, load_workspace_at};
use ra_ap_syntax::{AstNode, ast};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModulePath(Vec<String>);

impl ModulePath {
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.0
    }

    #[must_use]
    pub fn display_name(&self) -> String {
        if self.0.is_empty() {
            "root".to_owned()
        } else {
            self.0.join("::")
        }
    }

    #[must_use]
    pub fn leaf_name(&self) -> &str {
        self.0.last().map_or("root", String::as_str)
    }

    #[must_use]
    pub fn parent_dirs(&self) -> &[String] {
        self.0.split_last().map_or(&[], |(_, parents)| parents)
    }
}

#[derive(Debug, Clone)]
pub struct CrateGraph {
    pub crate_name: String,
    pub rel_dir: String,
    pub nodes: BTreeSet<ModulePath>,
    pub edges: BTreeSet<(ModulePath, ModulePath)>,
    pub cycles: Vec<Vec<ModulePath>>,
    pub cycle_edges: BTreeSet<(ModulePath, ModulePath)>,
}

pub fn analyze(workspace: &Workspace) -> Result<Vec<CrateGraph>, String> {
    let config = LoadCargoConfig {
        load_out_dirs_from_check: false,
        with_proc_macro_server: ProcMacroServerChoice::None,
        prefill_caches: false,
        num_worker_threads: 1,
        proc_macro_processes: 0,
    };
    let (db, vfs, _) = load_workspace_at(
        &workspace.root,
        &ra_ap_project_model::CargoConfig {
            no_deps: true,
            set_test: false,
            ..Default::default()
        },
        &config,
        &|_| {},
    )
    .map_err(|e| e.to_string())?;
    ra_ap_hir::attach_db(&db, || {
        let crates = Crate::all(&db);
        let sema = Semantics::new(&db);
        let mut graphs = Vec::new();
        for package in &workspace.crates {
            let mut names = HashMap::new();
            for (label, path) in &package.targets {
                let krate = crates
                    .iter()
                    .find(|c| {
                        vfs.file_path(c.root_file(&db))
                            .as_path()
                            .is_some_and(|p| std::path::Path::new(p) == path)
                    })
                    .ok_or_else(|| format!("rust-analyzer did not load {}", path.display()))?;
                for module in krate.modules(&db) {
                    let mut parts = Vec::new();
                    if package.targets.len() > 1 {
                        parts.push(label.clone());
                    }
                    parts.extend(module.path_segments(&db).map(|n| n.as_str().to_owned()));
                    names.insert(module, ModulePath(parts));
                }
            }
            let mut edges = BTreeSet::new();
            let mut nodes = BTreeSet::new();
            for (&module, name) in &names {
                let has_items = module
                    .declarations(&db)
                    .iter()
                    .any(|d| !matches!(d, ModuleDef::Module(_)))
                    || !module.impl_defs(&db).is_empty();
                if !has_items {
                    continue;
                }
                nodes.insert(name.clone());
                for target in dependencies(&sema, module) {
                    if let Some(dest) = names.get(&target)
                        && dest != name
                    {
                        edges.insert((name.clone(), dest.clone()));
                        nodes.insert(dest.clone());
                    }
                }
            }
            let (cycles, cycle_edges) = find_cycles(&edges);
            graphs.push(CrateGraph {
                crate_name: package.name.clone(),
                rel_dir: package.rel_dir.clone(),
                nodes,
                edges,
                cycles,
                cycle_edges,
            });
        }
        Ok(graphs)
    })
}

fn dependencies(sema: &Semantics<'_, RootDatabase>, module: Module) -> Vec<Module> {
    let db = sema.db;
    let mut deps = Vec::new();
    for (_, item) in module.scope(db, None) {
        if let ScopeDef::ModuleDef(def) = item {
            match def {
                ModuleDef::Module(m) if m.parent(db) == Some(module) => (),
                ModuleDef::Module(m) => deps.push(m),
                other => deps.extend(other.module(db)),
            }
        }
    }
    // Module scope covers aliases and glob imports. Qualified paths and block-local
    // imports can reference other modules without adding names to that scope.
    let Some(file) = module.definition_source_file_id(db).file_id() else {
        return deps;
    };
    let source = sema.parse(file);
    let range = module.definition_source_range(db).value;
    for path in source.syntax().descendants().filter_map(ast::Path::cast) {
        if !range.contains_range(path.syntax().text_range()) {
            continue;
        }
        let import = path
            .syntax()
            .parent()
            .and_then(ast::UseTree::cast)
            .filter(|u| u.use_tree_list().is_none());
        if import.is_none() && path.qualifier().is_none() {
            continue;
        }
        if sema
            .scope(path.syntax())
            .is_none_or(|s| s.module() != module)
        {
            continue;
        }
        if let Some(PathResolution::Def(def)) = sema.resolve_path(&path) {
            match def {
                ModuleDef::Module(m) if import.is_some() => deps.push(m),
                ModuleDef::Module(_) => (),
                other => deps.extend(other.module(db)),
            }
        }
    }
    deps
}

pub fn find_cycles<T: Ord + Clone + std::hash::Hash>(
    edges: &BTreeSet<(T, T)>,
) -> (Vec<Vec<T>>, BTreeSet<(T, T)>) {
    let graph = DiGraphMap::<&T, ()>::from_edges(edges.iter().map(|(a, b)| (a, b)));
    let mut cycles = Vec::new();
    let mut red = BTreeSet::new();
    for group in tarjan_scc(&graph) {
        if group.len() > 1 {
            red.extend(
                edges
                    .iter()
                    .filter(|(a, b)| group.contains(&a) && group.contains(&b))
                    .cloned(),
            );
            let mut members: Vec<_> = group.into_iter().cloned().collect();
            members.sort();
            cycles.push(members);
        }
    }
    cycles.sort();
    (cycles, red)
}
