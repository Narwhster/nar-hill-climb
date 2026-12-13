use crate::diagnostics::{DoctorConclusion, Finding, Level};
use std::path::Path;

use crate::adapters::config::{
    FileConfig, PartialClimbConfig, ResolvedDefaults, check_principle, is_repository,
    principle_path, repo_config_path,
};
use crate::adapters::jj;
use crate::adapters::t3::{AuthError, T3Error, T3McpClient};
use crate::infra::paths::AppPaths;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Fix the [fail] lines above and run `nar-hill-climb doctor` again.")]
pub struct DoctorFailedError;

#[derive(Default)]
struct DoctorReport {
    diagnostics: Vec<Finding>,
}

impl DoctorReport {
    fn push(&mut self, finding: Finding) {
        self.diagnostics.push(finding);
    }

    fn render(&self) -> Result<(), DoctorFailedError> {
        for diag in &self.diagnostics {
            println!("{}", diag.line());
        }
        let worst = self
            .diagnostics
            .iter()
            .map(Finding::level)
            .max()
            .unwrap_or(Level::Ok);
        let conclusion = match worst {
            Level::Info | Level::Ok => DoctorConclusion::ready(),
            Level::Warn => DoctorConclusion::warnings(),
            Level::Fail => return Err(DoctorFailedError),
        };
        println!("\n{conclusion}");
        Ok(())
    }
}

pub async fn run(paths: &AppPaths, repo_path: Option<&Path>) -> Result<(), DoctorFailedError> {
    let mut report = DoctorReport::default();
    let global = match FileConfig::load_optional(&paths.config_file) {
        Ok(Some(cfg)) => {
            report.push(Finding::global_config(paths.config_file.display()));
            Some(cfg)
        }
        Ok(None) => {
            report.push(Finding::no_global_config());
            Some(FileConfig::default())
        }
        Err(err) => {
            report.push(Finding::invalid_config(err));
            None
        }
    };
    let repo = match repo_path {
        Some(path) => check_repo(path, &mut report),
        None => Some(PartialClimbConfig::default()),
    };
    let jj_bin = global.as_ref().map(|cfg| cfg.installation.jj_bin.as_str());
    report.push(match jj::check_version(jj_bin).await {
        Ok(ver) => Finding::jj_available(ver),
        Err(err) => Finding::jj_failed(err),
    });
    let client = check_connection(paths, &mut report).await;
    if let (Some(global), Some(repo)) = (global, repo) {
        match ResolvedDefaults::from_partial(global.defaults.with_overrides(repo)) {
            Ok(defaults) => {
                check_defaults(&defaults, repo_path, &mut report);
                if let (Some(client), Some(selection)) = (client, defaults.selection) {
                    check_models(&client, &selection.models, &mut report).await;
                }
            }
            Err(err) => report.push(Finding::invalid_defaults(err)),
        }
    }
    report.render()
}

fn check_repo(repo: &Path, report: &mut DoctorReport) -> Option<PartialClimbConfig> {
    if !is_repository(repo) {
        report.push(Finding::invalid_repository(repo.display()));
        return None;
    }
    let path = repo_config_path(repo);
    match FileConfig::load_repo(&path) {
        Ok(Some(config)) => {
            report.push(Finding::repo_config(path.display()));
            Some(config)
        }
        Ok(None) => Some(PartialClimbConfig::default()),
        Err(err) => {
            report.push(Finding::invalid_config(err));
            None
        }
    }
}

fn check_defaults(defaults: &ResolvedDefaults, repo: Option<&Path>, report: &mut DoctorReport) {
    if let Some(files) = &defaults.principles {
        for raw in files {
            let path = principle_path(repo.unwrap_or_else(|| Path::new("")), raw);
            if path.is_relative() && repo.is_none() {
                report.push(Finding::relative_path(path.display()));
            } else if let Err(err) = check_principle(&path) {
                report.push(Finding::bad_principle(err));
            } else {
                report.push(Finding::principle(path.display()));
            }
        }
    } else {
        report.push(Finding::no_principles());
    }
    if let Some(selection) = &defaults.selection {
        for (i, round) in selection.rotation.rounds().enumerate() {
            let (climbers, comparers) = round.names();
            report.push(Finding::round(i + 1, climbers, comparers));
        }
        let limit = match defaults.max_rounds {
            0 => "no round limit".into(),
            1 => "1 round".into(),
            n => format!("up to {n} rounds"),
        };
        report.push(Finding::limits(
            limit,
            defaults.min_pass_ratio.percentage(),
            defaults.max_concurrency,
        ));
    } else {
        report.push(Finding::no_models());
    }
}

async fn check_connection(paths: &AppPaths, report: &mut DoctorReport) -> Option<T3McpClient> {
    let client = match T3McpClient::from_stored_credentials(paths.oauth_file.clone()) {
        Ok(client) => client,
        Err(T3Error::Auth(AuthError::NotLoggedIn)) => {
            report.push(Finding::not_logged_in());
            return None;
        }
        Err(err) => {
            report.push(Finding::invalid_credentials(err));
            return None;
        }
    };
    if let Err(err) = client.check_connection().await {
        report.push(Finding::check_failed(err));
        return None;
    }
    report.push(Finding::reachable(client.mcp_url()));
    report.push(match client.workers_have_server().await {
        Ok(true) => Finding::server_registered(),
        Ok(false) => Finding::missing_server(),
        Err(err) => Finding::check_failed(err),
    });
    Some(client)
}

async fn check_models(
    client: &T3McpClient,
    models: &[nar_hill_climb_core::AgentTarget],
    report: &mut DoctorReport,
) {
    let providers = match client.providers().await {
        Ok(providers) => providers,
        Err(err) => {
            report.push(Finding::check_failed(err));
            return;
        }
    };
    for model in models {
        let provider_id = &model.provider_instance_id;
        let Some(provider) = providers
            .iter()
            .find(|p| p.provider_instance_id == *provider_id)
        else {
            report.push(Finding::missing_provider(provider_id));
            continue;
        };
        if !provider.models.iter().any(|m| m.id == model.model)
            && provider.omitted_models.unwrap_or(0) == 0
        {
            report.push(Finding::unknown_model(&model.model, provider_id));
        }
    }
}
