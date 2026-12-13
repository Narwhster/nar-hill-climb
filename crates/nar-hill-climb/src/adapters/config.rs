use core::num::{NonZeroU64, NonZeroUsize};
use nar_hill_climb_core::{
    AgentTarget, BookmarkName, ClimbSettings, NonEmpty, Rotation, Round, RoundPlan, SettingsError,
    StopPolicy, UnitInterval,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

use crate::adapters::jj::DEFAULT_JJ_BIN;
use crate::infra::paths::AppPaths;

pub const DEFAULT_T3_MCP_URL: &str = "http://127.0.0.1:3773/mcp";
pub const REPO_CONFIG_FILE_NAME: &str = ".nar-hill-climb.toml";
const DEFAULT_MAX_CONCURRENCY: usize = 5;

pub const STARTER_CONFIG_TOML: &str = r#"# Uncomment the defaults you want to reuse. You can override them on any climb.
[defaults]
# Relative paths start at the root of each repository.
# Use an absolute path to share one file across projects.
# principles = ["examples/principles/code-quality.md"]

# Ask a T3 Code agent for provider and model IDs from orchestrator_capabilities.
# One model can climb and compare in separate threads.
# models = [{ providerInstanceId = "codex", model = "gpt-6.3-astra" }]
"#;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Could not read `{path}`. {detail}")]
    Read { path: PathBuf, detail: String },
    #[error("Check `{path}`. {detail}")]
    Parse { path: PathBuf, detail: String },
}

#[derive(Debug, thiserror::Error)]
pub enum ResolveSettingsError {
    #[error(
        "This climb needs {field}. Pass the missing settings to `start_climb` or save them under [defaults] in `{path}`."
    )]
    MissingSetting { field: &'static str, path: PathBuf },
    #[error("Cannot read principles from `{path}`. {detail}")]
    Principle { path: PathBuf, detail: String },
    #[error("Use a directory inside the repository for `target_path`. Got `{path}`.")]
    Target { path: String },
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

#[derive(JsonSchema, Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Installation {
    /// Path to jj if it is outside PATH.
    pub jj_bin: String,
    /// Minutes without a worker report before checking in. Zero disables check-ins.
    pub inactivity_timeout_minutes: u64,
}

impl Default for Installation {
    fn default() -> Self {
        Self {
            jj_bin: DEFAULT_JJ_BIN.to_owned(),
            inactivity_timeout_minutes: 60,
        }
    }
}

#[derive(JsonSchema, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartialClimbConfig {
    /// Markdown files describing what better means. Relative paths start at the repository root.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub principles: Option<Vec<String>>,
    /// T3 Code models in climbing order. Replacing this list resets the rotation.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub models: Option<Vec<AgentTarget>>,
    /// Repeat these rounds in order. Use each model’s name, or its ID if unnamed. Omit for automatic pairing.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub rotation: Option<Vec<RoundPlan>>,
    /// Minimum fraction of judged changes to keep going. Zero continues as long as any survive.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<f64>", range(min = 0.0, max = 1.0))]
    pub min_pass_ratio: Option<UnitInterval>,
    /// Stop after this many rounds. Zero removes the limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<usize>,
    /// Maximum number of workers running at once in this climb.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub max_concurrency: Option<usize>,
}

impl PartialClimbConfig {
    #[must_use]
    pub fn with_overrides(self, over: Self) -> Self {
        let rotation = if over.models.is_some() {
            over.rotation
        } else {
            over.rotation.or(self.rotation)
        };
        Self {
            principles: over.principles.or(self.principles),
            models: over.models.or(self.models),
            rotation,
            min_pass_ratio: over.min_pass_ratio.or(self.min_pass_ratio),
            max_rounds: over.max_rounds.or(self.max_rounds),
            max_concurrency: over.max_concurrency.or(self.max_concurrency),
        }
    }
}

#[derive(JsonSchema, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileConfig {
    pub installation: Installation,
    pub defaults: PartialClimbConfig,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoConfig {
    #[serde(default)]
    defaults: PartialClimbConfig,
}

fn read_optional<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, ConfigError> {
    let content = match std::fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                detail: err.to_string(),
            });
        }
    };
    toml::from_str(&content)
        .map(Some)
        .map_err(|err| ConfigError::Parse {
            path: path.to_owned(),
            detail: err.to_string(),
        })
}

impl FileConfig {
    pub fn load_optional(path: &Path) -> Result<Option<Self>, ConfigError> {
        read_optional(path)
    }

    pub fn load_repo(path: &Path) -> Result<Option<PartialClimbConfig>, ConfigError> {
        Ok(read_optional::<RepoConfig>(path)?.map(|file| file.defaults))
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Cannot open `{0}`. Pass the absolute path to the root of a Git or jj repository.")]
pub struct InvalidRepository(pub PathBuf);

pub fn repository_root(path: &Path) -> Result<PathBuf, InvalidRepository> {
    if path.is_absolute()
        && let Ok(root) = path.canonicalize()
        && is_repository(&root)
    {
        return Ok(root);
    }
    Err(InvalidRepository(path.to_owned()))
}

#[must_use]
pub fn is_repository(root: &Path) -> bool {
    root.join(".jj").is_dir() || root.join(".git").exists()
}

#[must_use]
pub fn repo_config_path(repo_path: &Path) -> PathBuf {
    repo_path.join(REPO_CONFIG_FILE_NAME)
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principles: Option<Vec<String>>,
    #[serde(flatten)]
    pub selection: Option<ModelSelection>,
    pub min_pass_ratio: UnitInterval,
    pub max_rounds: usize,
    pub max_concurrency: NonZeroUsize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelSelection {
    pub models: Vec<AgentTarget>,
    #[serde(serialize_with = "rotation_names")]
    pub rotation: Rotation,
}

fn rotation_names<S: serde::Serializer>(
    rotation: &Rotation,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(rotation.rounds().map(Round::plan))
}

impl ResolvedDefaults {
    pub fn from_partial(p: PartialClimbConfig) -> Result<Self, SettingsError> {
        let stop = StopPolicy::default();
        let selection = match p.models {
            Some(models) => Some(ModelSelection {
                rotation: Rotation::resolve(&models, p.rotation.as_deref())?,
                models,
            }),
            None if p.rotation.is_some() => return Err(SettingsError::NoModels),
            None => None,
        };
        if let Some(files) = &p.principles
            && (files.is_empty() || files.iter().any(|file| file.trim().is_empty()))
        {
            return Err(SettingsError::NoPrinciples);
        }
        Ok(Self {
            principles: p.principles,
            selection,
            min_pass_ratio: p.min_pass_ratio.unwrap_or(stop.min_pass_ratio),
            max_rounds: p
                .max_rounds
                .unwrap_or_else(|| stop.max_rounds.map_or(0, NonZeroUsize::get)),
            max_concurrency: NonZeroUsize::new(
                p.max_concurrency.unwrap_or(DEFAULT_MAX_CONCURRENCY),
            )
            .ok_or(SettingsError::ZeroConcurrency)?,
        })
    }
}

pub fn resolve_settings(
    paths: &AppPaths,
    repo_path: &Path,
    target_path: Option<String>,
    bookmark: BookmarkName,
    call_overrides: PartialClimbConfig,
) -> Result<(Installation, ClimbSettings), ResolveSettingsError> {
    let global = FileConfig::load_optional(&paths.config_file)?.unwrap_or_default();
    let repo = FileConfig::load_repo(&repo_config_path(repo_path))?.unwrap_or_default();
    let defaults = ResolvedDefaults::from_partial(
        global
            .defaults
            .with_overrides(repo)
            .with_overrides(call_overrides),
    )?;
    let missing = |field| ResolveSettingsError::MissingSetting {
        field,
        path: paths.config_file.clone(),
    };
    let (principles, selection) = match (defaults.principles, defaults.selection) {
        (Some(files), Some(models)) => (files, models),
        (None, None) => return Err(missing("`principles` and `models`")),
        (None, _) => return Err(missing("`principles`")),
        (_, None) => return Err(missing("`models`")),
    };
    let principle_paths = principles
        .iter()
        .map(|raw| {
            principle_path(repo_path, raw)
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    let settings = ClimbSettings {
        repo_path: repo_path.to_string_lossy().into_owned(),
        target_path,
        principle_paths: NonEmpty::try_from(principle_paths)
            .map_err(|_| SettingsError::NoPrinciples)?,
        bookmark,
        rotation: selection.rotation,
        stop_policy: StopPolicy {
            min_pass_ratio: defaults.min_pass_ratio,
            max_rounds: NonZeroUsize::new(defaults.max_rounds),
        },
        max_concurrency: defaults.max_concurrency,
        inactivity_timeout_minutes: NonZeroU64::new(global.installation.inactivity_timeout_minutes),
    };
    Ok((global.installation, settings))
}

#[must_use]
pub fn principle_path(repo: &Path, raw: &str) -> PathBuf {
    let path = Path::new(raw.trim());
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = std::env::home_dir()
    {
        return home.join(rest);
    }
    repo.join(path)
}

pub fn check_principle(path: &Path) -> Result<(), ResolveSettingsError> {
    let problem = |detail: String| ResolveSettingsError::Principle {
        path: path.to_owned(),
        detail,
    };
    if !path.is_file() {
        return Err(problem("Choose an existing Markdown file.".into()));
    }
    let content = std::fs::read_to_string(path).map_err(|err| problem(err.to_string()))?;
    if content.trim().is_empty() {
        return Err(problem(
            "The file is empty. Describe what a meaningful improvement looks like.".into(),
        ));
    }
    Ok(())
}

pub fn check_target(root: &Path, target: &str) -> Result<(), ResolveSettingsError> {
    let path = Path::new(target);
    if !target.trim().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::CurDir | Component::Normal(_)))
        && let Ok(resolved) = root.join(path).canonicalize()
        && resolved.is_dir()
        && root
            .canonicalize()
            .is_ok_and(|canonical| resolved.starts_with(canonical))
    {
        return Ok(());
    }
    Err(ResolveSettingsError::Target {
        path: target.to_owned(),
    })
}
