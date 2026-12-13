use directories::ProjectDirs;
use nar_hill_climb_core::{ClimbId, StepToken, WorkspaceName};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("could not determine platform config/state directories")]
pub struct NoDirectoriesError;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_file: PathBuf,
    pub climbs_dir: PathBuf,
    pub oauth_file: PathBuf,
    pub workspaces_dir: PathBuf,
    pub comparisons_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve(
        config_override: Option<PathBuf>,
        state_dir_override: Option<PathBuf>,
    ) -> Result<Self, NoDirectoriesError> {
        let project_dirs =
            ProjectDirs::from("dev", "narwhster", "nar-hill-climb").ok_or(NoDirectoriesError)?;

        let config_file =
            config_override.unwrap_or_else(|| project_dirs.config_dir().join("config.toml"));
        let state_root = state_dir_override.unwrap_or_else(|| {
            project_dirs
                .state_dir()
                .unwrap_or_else(|| project_dirs.data_local_dir())
                .to_path_buf()
        });
        let temp_root = std::env::temp_dir().join("nar-hill-climb");

        Ok(Self {
            config_file,
            climbs_dir: state_root.join("climbs"),
            oauth_file: state_root.join("t3-oauth.json"),
            workspaces_dir: temp_root.join("workspaces"),
            comparisons_dir: temp_root.join("comparisons"),
        })
    }

    #[must_use]
    pub fn climb_state_file(&self, climb_id: &ClimbId) -> PathBuf {
        self.climbs_dir.join(format!("{climb_id}.json"))
    }

    #[must_use]
    pub fn climb_lock_file(&self, climb_id: &ClimbId) -> PathBuf {
        self.climbs_dir.join(format!("{climb_id}.lock"))
    }

    #[must_use]
    pub fn workspace_dir(&self, workspace_name: &WorkspaceName) -> PathBuf {
        self.workspaces_dir.join(workspace_name.as_str())
    }

    #[must_use]
    pub fn comparison_dir(&self, step_token: &StepToken) -> PathBuf {
        self.comparisons_dir.join(step_token.as_str())
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for dir in [
            &self.climbs_dir,
            &self.workspaces_dir,
            &self.comparisons_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        if let Some(parent) = self.oauth_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(())
    }
}
