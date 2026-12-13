use crate::diagnostics::Warning;
use crate::infra::time;
use nar_hill_climb_core::{
    Action, AgentTarget, AlreadyFinishedError, BookmarkName, Cleanup, ClimbId, ClimbSession,
    ClimbSummary, ClimberReportError, CommitId, CommitTreeError, ComparisonReportError,
    EnvironmentId, FinalSummary, FinishedClimbSummary, Gap, IdSource, Lens, LensAssignment,
    OriginMessage, OriginThread, StepKind, StepLookupError, StepToken, ThreadId, WorkerSpec,
    WorkspaceName,
};
use rand::RngExt;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::adapters::config::{
    ConfigError, FileConfig, Installation, InvalidRepository, PartialClimbConfig,
    ResolveSettingsError, check_principle, check_target, repository_root, resolve_settings,
};
use crate::adapters::jj::{
    JjError, JjRepo, LandWinnerError, ReadClimberTreeError, ResolveBookmarkError,
};
use crate::adapters::store::{
    ClimbStore, ListClimbsError, LockedClimb, ReadClimbError, StoreWriteError,
};
use crate::adapters::t3::{T3Error, T3McpClient};
use crate::app::config_inspection::{ConfigInspection, InspectConfigError, inspect_config};
use crate::app::watchdog::{spawn_deferred_archive, spawn_watchdog};
use crate::infra::paths::AppPaths;

#[derive(Debug, thiserror::Error)]
pub enum StartClimbError {
    #[error(transparent)]
    Repository(#[from] InvalidRepository),
    #[error("The climb could not start. {detail}")]
    Launch { detail: String },
    #[error(transparent)]
    ResolveSettings(#[from] ResolveSettingsError),
    #[error("{0}")]
    Jj(#[from] JjError),
    #[error(transparent)]
    T3(#[from] T3Error),
    #[error(transparent)]
    StoreWrite(#[from] StoreWriteError),
}

#[derive(Debug, thiserror::Error)]
pub enum OpenClimbError {
    #[error(transparent)]
    AlreadyFinished(#[from] AlreadyFinishedError),
    #[error(transparent)]
    Lock(#[from] StoreWriteError),
    #[error(transparent)]
    ReadClimb(#[from] ReadClimbError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    T3(#[from] T3Error),
}

#[derive(Debug, thiserror::Error)]
pub enum CancelClimbError {
    #[error(transparent)]
    Open(#[from] OpenClimbError),
    #[error(transparent)]
    StoreWrite(#[from] StoreWriteError),
}

#[derive(Debug, thiserror::Error)]
pub enum ReportStepDoneError {
    #[error(transparent)]
    Open(#[from] OpenClimbError),
    #[error(transparent)]
    Step(#[from] StepLookupError),
    #[error("Use `report_comparison` to submit the verdict for `{token}`.")]
    WrongCallback { token: StepToken },
    #[error(transparent)]
    CommitTree(#[from] CommitTreeError),
    #[error("{0}")]
    Jj(#[from] JjError),
    #[error("{0}")]
    ResolveBookmark(#[from] ResolveBookmarkError),
    #[error(transparent)]
    StoreWrite(#[from] StoreWriteError),
}

impl From<ClimberReportError> for ReportStepDoneError {
    fn from(err: ClimberReportError) -> Self {
        match err {
            ClimberReportError::Step(e) => Self::Step(e),
            ClimberReportError::CommitTree(e) => Self::CommitTree(e),
        }
    }
}

impl From<ReadClimberTreeError> for ReportStepDoneError {
    fn from(err: ReadClimberTreeError) -> Self {
        match err {
            ReadClimberTreeError::Jj(e) => Self::Jj(e),
            ReadClimberTreeError::CommitTree(e) => Self::CommitTree(e),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReportComparisonError {
    #[error(transparent)]
    Open(#[from] OpenClimbError),
    #[error(transparent)]
    Report(#[from] ComparisonReportError),
    #[error(transparent)]
    StoreWrite(#[from] StoreWriteError),
}

#[derive(Debug, thiserror::Error)]
enum ExecuteError {
    #[error(transparent)]
    Jj(#[from] JjError),
    #[error(transparent)]
    LandWinner(#[from] LandWinnerError),
    #[error("Could not start the {role} using `{model}`. {source}")]
    Launch {
        role: nar_hill_climb_core::WorkerRole,
        model: String,
        source: T3Error,
    },
    #[error(transparent)]
    Step(#[from] StepLookupError),
    #[error(transparent)]
    Target(#[from] ResolveSettingsError),
}

#[derive(Debug, Clone)]
pub struct StartClimbInput {
    pub repo_path: PathBuf,
    pub target_path: Option<String>,
    pub start_from: Option<String>,
    pub bookmark: Option<BookmarkName>,
    pub origin_thread_id: Option<ThreadId>,
    pub overrides: PartialClimbConfig,
}

#[derive(Debug, Clone)]
pub struct StartClimbOutput {
    pub climb_id: ClimbId,
    pub bookmark: BookmarkName,
    pub starting_commit: CommitId,
    pub launched_climbers: usize,
    pub queued_climbers: Option<core::num::NonZeroUsize>,
    pub will_notify: bool,
}

impl StartClimbOutput {
    #[must_use]
    pub fn from_session(session: &ClimbSession) -> Self {
        let launched_climbers = session.status().active_steps();
        let total = session.settings.rotation.at(1).climbers.len().get();
        Self {
            climb_id: session.climb_id.clone(),
            bookmark: session.settings.bookmark.clone(),
            starting_commit: session.round_root.clone(),
            launched_climbers,
            queued_climbers: core::num::NonZeroUsize::new(total.saturating_sub(launched_climbers)),
            will_notify: session.origin.is_some(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Orchestrator {
    paths: AppPaths,
    store: ClimbStore,
    state_dir_override: Option<PathBuf>,
    default_origin_thread: Option<ThreadId>,
}

impl Orchestrator {
    #[must_use]
    pub fn new(
        paths: AppPaths,
        state_dir_override: Option<PathBuf>,
        default_origin_thread: Option<ThreadId>,
    ) -> Self {
        Self {
            store: ClimbStore::new(paths.clone()),
            paths,
            state_dir_override,
            default_origin_thread,
        }
    }

    pub async fn start_climb(
        &self,
        input: StartClimbInput,
    ) -> Result<StartClimbOutput, StartClimbError> {
        let repo_path = repository_root(&input.repo_path)?;
        let raw_uuid = uuid::Uuid::new_v4().as_u128();
        let climb_id = ClimbId::from_seed(raw_uuid);
        let bookmark = input
            .bookmark
            .unwrap_or_else(|| BookmarkName::from_seed(raw_uuid));

        let (conn, settings) = resolve_settings(
            &self.paths,
            &repo_path,
            input.target_path,
            bookmark,
            input.overrides,
        )?;

        for path in &settings.principle_paths {
            check_principle(Path::new(path))?;
        }
        if input.start_from.is_none()
            && let Some(target) = &settings.target_path
        {
            check_target(&repo_path, target)?;
        }
        let (jj, t3) = self.connect(&conn, repo_path)?;
        let environment_id = t3.check_connection().await?;
        let origin = input
            .origin_thread_id
            .or_else(|| self.default_origin_thread.clone())
            .map(|thread_id| OriginThread {
                thread_id,
                environment_id,
            });
        jj.ensure_colocated().await?;
        let starting_commit = jj
            .snapshot_starting_commit(input.start_from.as_deref())
            .await?;
        jj.require_unused_bookmark(&settings.bookmark).await?;

        let (session, launches) = ClimbSession::start(
            climb_id.clone(),
            settings,
            starting_commit,
            origin,
            time::now(),
            &mut RandomIdSource,
        );

        let output = StartClimbOutput::from_session(&session);
        let locked = self.store.lock(&climb_id)?;
        let mut climb = OpenClimb::new(&self.paths, locked, session, jj, t3);
        climb.start_watchdog = true;
        let actions = launches.into_iter().map(Action::from).collect();
        if let Err(err) = climb.advance(actions).await {
            climb.stop_workers().await;
            return Err(StartClimbError::Launch {
                detail: err.to_string(),
            });
        }
        if let Err(err) = self.save(&climb) {
            climb.stop_workers().await;
            return Err(err.into());
        }

        Ok(output)
    }

    pub async fn report_step_done(
        &self,
        climb_id: &ClimbId,
        step_token: &StepToken,
    ) -> Result<(), ReportStepDoneError> {
        let mut climb = self.open(climb_id)?;
        let now = time::now();

        let actions = match climb.session.lookup_step(step_token)? {
            StepKind::Climber {
                workspace_name,
                round_root,
                base_commit,
            } => {
                let ws_dir = self.paths.workspace_dir(&workspace_name);
                let tree = climb
                    .jj
                    .read_climber_tree(&ws_dir, &round_root, &base_commit)
                    .await?;
                climb
                    .session
                    .report_climber_done(step_token, tree, now, &mut RandomIdSource)?
            }
            StepKind::Merger {
                workspace_name,
                bookmark,
            } => {
                let ws_dir = self.paths.workspace_dir(&workspace_name);
                let merged_commit = climb
                    .jj
                    .resolve_bookmark(&ws_dir, &bookmark, &climb.session.round_root)
                    .await?;
                climb.session.report_merger_done(
                    step_token,
                    merged_commit,
                    now,
                    &mut RandomIdSource,
                )?
            }
            StepKind::Comparer { .. } => {
                return Err(ReportStepDoneError::WrongCallback {
                    token: step_token.clone(),
                });
            }
        };

        self.finish_step(&mut climb, actions).await?;
        Ok(())
    }

    pub async fn report_comparison(
        &self,
        climb_id: &ClimbId,
        step_token: &StepToken,
        winner: Lens,
        gap: Gap,
    ) -> Result<(), ReportComparisonError> {
        let mut climb = self.open(climb_id)?;
        let actions = climb.session.report_comparison(
            step_token,
            winner,
            gap,
            time::now(),
            &mut RandomIdSource,
        )?;

        self.finish_step(&mut climb, actions).await?;
        Ok(())
    }

    pub async fn cancel(
        &self,
        climb_id: &ClimbId,
    ) -> Result<FinishedClimbSummary, CancelClimbError> {
        let mut climb = self.open(climb_id)?;
        let (summary, cleanup) = climb
            .session
            .cancel(time::now())
            .map_err(OpenClimbError::from)?;
        for item in cleanup {
            climb.clean_up(item).await;
        }
        self.save(&climb)?;
        Ok(summary)
    }

    pub fn status(&self, climb_id: &ClimbId) -> Result<ClimbSummary, ReadClimbError> {
        Ok(self.store.read(climb_id)?.summary())
    }

    pub fn list(&self) -> Result<Vec<ClimbSummary>, ListClimbsError> {
        self.store.list()
    }

    pub fn inspect_config(
        &self,
        repo_path: Option<&Path>,
    ) -> Result<ConfigInspection, InspectConfigError> {
        inspect_config(&self.paths, repo_path)
    }

    fn open(&self, climb_id: &ClimbId) -> Result<OpenClimb<'_>, OpenClimbError> {
        let locked = self.store.lock(climb_id)?;
        let session = locked.read()?;
        if session.is_finished() {
            return Err(AlreadyFinishedError.into());
        }
        let conn = FileConfig::load_optional(&self.paths.config_file)?
            .unwrap_or_default()
            .installation;
        let repo_path = PathBuf::from(&session.settings.repo_path);
        let (jj, t3) = self.connect(&conn, repo_path)?;
        Ok(OpenClimb::new(&self.paths, locked, session, jj, t3))
    }

    fn connect(
        &self,
        conn: &Installation,
        repo_path: PathBuf,
    ) -> Result<(JjRepo, T3McpClient), T3Error> {
        let jj = JjRepo::new(repo_path, Some(conn.jj_bin.clone()));
        let t3 = T3McpClient::from_stored_credentials(self.paths.oauth_file.clone())?;
        Ok((jj, t3))
    }

    async fn finish_step(
        &self,
        climb: &mut OpenClimb<'_>,
        actions: Vec<Action>,
    ) -> Result<(), StoreWriteError> {
        // Once a report is accepted, failure to start the next worker belongs to
        // the climb. Replaying the report could start the same worker twice.
        if let Err(error) = climb.advance(actions).await
            && let Ok((summary, cleanup)) = climb.session.fail(time::now(), error.to_string())
        {
            for item in cleanup {
                climb.clean_up(item).await;
            }
            climb.notification = Some(summary);
        }
        if let Err(error) = self.save(climb) {
            climb.stop_workers().await;
            return Err(error);
        }
        if let Some(summary) = climb.notification.take() {
            climb.notify_origin(summary).await;
        }
        Ok(())
    }

    fn save(&self, climb: &OpenClimb<'_>) -> Result<(), StoreWriteError> {
        climb.locked.write(&climb.session)?;
        let id = &climb.session.climb_id;
        if climb.start_watchdog
            && climb.session.origin.is_some()
            && climb.session.inactivity_deadline().is_some()
            && let Err(err) = spawn_watchdog(id, self.state_dir_override.as_ref())
        {
            Warning::watchdog(id, err).emit();
        }
        if let Err(err) = spawn_deferred_archive(
            &climb.finished_threads,
            climb.origin_environment(),
            self.state_dir_override.as_ref(),
        ) {
            Warning::archiver(err).emit();
        }
        Ok(())
    }
}

/// A single command holds the climb lock until its effects are saved.
struct OpenClimb<'a> {
    paths: &'a AppPaths,
    locked: LockedClimb<'a>,
    session: ClimbSession,
    jj: JjRepo,
    t3: T3McpClient,
    /// Their workers are still waiting on this command's reply.
    finished_threads: Vec<ThreadId>,
    notification: Option<FinalSummary>,
    start_watchdog: bool,
}

impl<'a> OpenClimb<'a> {
    const fn new(
        paths: &'a AppPaths,
        locked: LockedClimb<'a>,
        session: ClimbSession,
        jj: JjRepo,
        t3: T3McpClient,
    ) -> Self {
        Self {
            paths,
            locked,
            // The watchdog exits after a check-in. A later report starts a new wait.
            start_watchdog: session.stalled_notified,
            session,
            jj,
            t3,
            finished_threads: Vec::new(),
            notification: None,
        }
    }

    fn origin_environment(&self) -> Option<&EnvironmentId> {
        self.session.origin.as_ref()?.environment_id.as_ref()
    }

    async fn advance(&mut self, actions: Vec<Action>) -> Result<(), ExecuteError> {
        let mut queue = VecDeque::from(actions);
        while let Some(action) = queue.pop_front() {
            match action {
                Action::LaunchClimber(launch) => {
                    let workspace = self.paths.workspace_dir(&launch.workspace_name);
                    let base = self
                        .jj
                        .create_climber_workspace(
                            &launch.workspace_name,
                            &workspace,
                            &launch.starting_commit,
                        )
                        .await?;
                    self.session
                        .record_climber_base(&launch.token, base.clone())?;
                    if let Some(target) = &self.session.settings.target_path {
                        check_target(&workspace, target)?;
                    }
                    let spec = WorkerSpec::Climber {
                        workspace,
                        starting_commit: base,
                    };
                    self.launch_worker(&launch.token, &spec, launch.target)
                        .await?;
                }
                Action::LaunchComparer {
                    token,
                    target,
                    parent_commit,
                    child_commit,
                    assignment,
                } => {
                    let spec = self
                        .prepare_comparer(&token, &parent_commit, &child_commit, assignment)
                        .await?;
                    self.launch_worker(&token, &spec, target).await?;
                }
                Action::LaunchMerger {
                    token,
                    target,
                    workspace_name,
                    starting_commit,
                    winning_commits,
                    bookmark,
                } => {
                    let workspace = self.paths.workspace_dir(&workspace_name);
                    self.jj
                        .create_merger_workspace(&workspace_name, &workspace, &starting_commit)
                        .await?;
                    let spec = WorkerSpec::Merger {
                        workspace,
                        starting_commit,
                        winning_commits,
                        bookmark,
                    };
                    self.launch_worker(&token, &spec, target).await?;
                }
                Action::LandSingleWinner {
                    token,
                    starting_commit,
                    winning_commit,
                    bookmark,
                } => {
                    let landed_commit = self
                        .jj
                        .land_single_winner(&starting_commit, &winning_commit, &bookmark)
                        .await?;
                    let next_round = self.session.report_merger_done(
                        &token,
                        landed_commit,
                        time::now(),
                        &mut RandomIdSource,
                    )?;
                    queue = next_round.into_iter().chain(queue).collect();
                }
                Action::ArchiveThread { thread_id } => self.finished_threads.push(thread_id),
                Action::Cleanup(cleanup) => self.clean_up(cleanup).await,
                Action::NotifyOrigin(summary) => self.notification = Some(summary),
            }
        }
        Ok(())
    }

    async fn clean_up(&self, cleanup: Cleanup) {
        match cleanup {
            Cleanup::InterruptAndArchiveThread { thread_id } => {
                let environment_id = self.origin_environment();
                if let Err(err) = self.t3.interrupt_thread(&thread_id, environment_id).await {
                    Warning::interrupt(&thread_id, err).emit();
                }
                if let Err(err) = self.t3.archive_thread(&thread_id, environment_id).await {
                    Warning::archive(&thread_id, err).emit();
                }
            }
            Cleanup::ComparisonDir { token } => {
                let dir = self.paths.comparison_dir(&token);
                if dir.exists()
                    && let Err(err) = std::fs::remove_dir_all(&dir)
                {
                    Warning::remove_dir(dir.display(), err).emit();
                }
            }
            Cleanup::Workspace { workspace_name } => {
                let dir = self.paths.workspace_dir(&workspace_name);
                if let Err(err) = self.jj.cleanup_workspace(&workspace_name, &dir).await {
                    Warning::clean_workspace(workspace_name, err).emit();
                }
            }
            Cleanup::AbandonClimberTree { base } => {
                if let Err(err) = self.jj.abandon_climber_tree(&base).await {
                    Warning::abandon(err).emit();
                }
            }
            Cleanup::AbandonCommits { commits } => {
                if let Err(err) = self.jj.abandon_commits(&commits).await {
                    Warning::abandon(err).emit();
                }
            }
        }
    }

    async fn stop_workers(&mut self) {
        if let Ok((_, cleanup)) = self.session.cancel(time::now()) {
            for item in cleanup {
                self.clean_up(item).await;
            }
        }
    }

    async fn prepare_comparer(
        &self,
        token: &StepToken,
        parent: &CommitId,
        child: &CommitId,
        assignment: LensAssignment,
    ) -> Result<WorkerSpec, JjError> {
        let (commit_a, commit_b) = if assignment.a_is_child {
            (child, parent)
        } else {
            (parent, child)
        };
        let dir = self.paths.comparison_dir(token);
        let path_a = dir.join("A");
        let path_b = dir.join("B");
        self.jj.export_clean_snapshot(commit_a, &path_a).await?;
        self.jj.export_clean_snapshot(commit_b, &path_b).await?;
        Ok(WorkerSpec::Comparer { path_a, path_b })
    }

    async fn launch_worker(
        &mut self,
        token: &StepToken,
        spec: &WorkerSpec,
        target: AgentTarget,
    ) -> Result<(), ExecuteError> {
        let request = spec.build_request(self.session.prompt_context(spec.role()), token, target);
        let thread = self
            .t3
            .launch_thread(self.jj.path(), &request)
            .await
            .map_err(|source| ExecuteError::Launch {
                role: spec.role(),
                model: request.target().label(),
                source,
            })?;
        self.session
            .record_launched(token, thread.thread_id, thread.link)?;
        Ok(())
    }

    async fn notify_origin(&self, summary: FinalSummary) {
        let Some(origin) = &self.session.origin else {
            return;
        };
        let message = OriginMessage::FinalSummary(summary).render();
        if let Err(err) = self
            .t3
            .send_message(&origin.thread_id, origin.environment_id.as_ref(), &message)
            .await
        {
            Warning::notify(&origin.thread_id, err).emit();
        }
    }
}

struct RandomIdSource;

impl IdSource for RandomIdSource {
    fn next_step_token(&mut self) -> StepToken {
        StepToken::from_seed(uuid::Uuid::new_v4().as_u128())
    }

    fn next_workspace_name(&mut self) -> WorkspaceName {
        WorkspaceName::from_seed(uuid::Uuid::new_v4().as_u128())
    }

    fn flip_a_is_child(&mut self) -> bool {
        rand::rng().random_bool(0.5)
    }
}
