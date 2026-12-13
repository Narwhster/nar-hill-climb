use nar_hill_climb_core::SettingsError;
use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::adapters::config::{
    ConfigError, FileConfig, InvalidRepository, PartialClimbConfig, ResolvedDefaults,
    repo_config_path, repository_root,
};
use crate::adapters::t3::{CredentialError, StoredOAuthCredentials};
use crate::infra::paths::AppPaths;

#[derive(Debug, thiserror::Error)]
pub enum InspectConfigError {
    #[error(transparent)]
    Repository(#[from] InvalidRepository),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Credentials(#[from] CredentialError),
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigInspection {
    pub global_config_path: PathBuf,
    pub global_config_exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_config_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_config_exists: Option<bool>,
    pub logged_in: bool,
    pub defaults: ResolvedDefaults,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needed: Vec<&'static str>,
}

pub fn inspect_config(
    paths: &AppPaths,
    repo_path: Option<&Path>,
) -> Result<ConfigInspection, InspectConfigError> {
    let global = FileConfig::load_optional(&paths.config_file)?;
    let repo_path = repo_path
        .map(repository_root)
        .transpose()?
        .as_deref()
        .map(repo_config_path);
    let repo = repo_path
        .as_deref()
        .map(|path| FileConfig::load_repo(path).map(|config| (path, config)))
        .transpose()?;
    let logged_in = StoredOAuthCredentials::load_optional(&paths.oauth_file)?.is_some();
    Ok(ConfigInspection::resolve(
        (&paths.config_file, global),
        repo,
        logged_in,
    )?)
}

impl ConfigInspection {
    pub fn resolve(
        (global_path, global): (&Path, Option<FileConfig>),
        repo: Option<(&Path, Option<PartialClimbConfig>)>,
        logged_in: bool,
    ) -> Result<Self, SettingsError> {
        let global_config_exists = global.is_some();
        let repo_config_exists = repo.as_ref().map(|(_, config)| config.is_some());
        let (repo_path, repo_config) = repo.unzip();
        let defaults = ResolvedDefaults::from_partial(
            global
                .unwrap_or_default()
                .defaults
                .with_overrides(repo_config.flatten().unwrap_or_default()),
        )?;
        let mut needed = Vec::new();
        if !logged_in {
            needed.push("Run `nar-hill-climb login` and approve access in the browser.");
        }
        if defaults.principles.is_none() {
            needed.push("Supply `principles` when starting the climb.");
        }
        if defaults.selection.is_none() {
            needed.push("Supply `models` from T3 Code's `orchestrator_capabilities`.");
        }
        Ok(Self {
            global_config_path: global_path.to_owned(),
            global_config_exists,
            repo_config_path: repo_path.map(Path::to_owned),
            repo_config_exists,
            logged_in,
            defaults,
            needed,
        })
    }
}
