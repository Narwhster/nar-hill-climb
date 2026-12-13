use cargo_metadata::MetadataCommand;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub struct Workspace {
    pub root: PathBuf,
    pub crates: Vec<WorkspaceCrate>,
}

pub struct WorkspaceCrate {
    pub name: String,
    pub rel_dir: String,
    pub targets: Vec<(String, PathBuf)>,
    pub workspace_deps: BTreeSet<String>,
    pub has_default_bin: bool,
}

pub fn discover_workspace() -> Result<Workspace, String> {
    let metadata = MetadataCommand::new()
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .no_deps()
        .exec()
        .map_err(|e| e.to_string())?;
    let root = &metadata.workspace_root;
    let members = metadata.workspace_packages();
    let by_path: BTreeMap<_, _> = members
        .iter()
        .filter_map(|p| Some((p.manifest_path.parent()?, p.name.to_string())))
        .collect();
    let mut crates = Vec::new();
    for p in members {
        let dir = p
            .manifest_path
            .parent()
            .ok_or("missing package directory")?;
        let rel_dir = dir
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .as_str()
            .replace('\\', "/");
        let workspace_deps = p
            .dependencies
            .iter()
            .filter_map(|d| by_path.get(d.path.as_deref()?).cloned())
            .collect();
        let targets = p
            .targets
            .iter()
            .filter(|t| t.is_lib() || t.is_bin() || t.is_proc_macro())
            .map(|t| {
                (
                    if t.is_bin() {
                        t.name.clone()
                    } else {
                        "lib".to_owned()
                    },
                    t.src_path.clone().into_std_path_buf(),
                )
            })
            .collect();
        crates.push(WorkspaceCrate {
            name: p.name.to_string(),
            rel_dir,
            targets,
            workspace_deps,
            has_default_bin: p
                .targets
                .iter()
                .any(|t| t.is_bin() && t.name == p.name.as_str()),
        });
    }
    crates.sort_by(|a, b| a.rel_dir.cmp(&b.rel_dir));
    Ok(Workspace {
        root: root.clone().into_std_path_buf(),
        crates,
    })
}
