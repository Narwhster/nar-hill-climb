use core::num::{NonZeroU64, NonZeroUsize};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::comparison::{ComparingRound, ComparisonResults, VoteProgress};
use super::types::{
    Action, ActivePhase, Cleanup, ClimbStatus, ClimbSummary, ClimberLaunch, ClimberResult,
    CommitVerdict, FinalSummary, FinishReason, FinishedClimbSummary, IdSource, InactivityNotice,
    Lens, OriginThread, RoundSummary, StepKind, ThreadRecord,
};
use crate::config::{AgentTarget, ClimbSettings};
use crate::error::{
    AlreadyFinishedError, ClimberReportError, CommitTreeError, ComparisonMismatch,
    ComparisonReportError, StepLookupError,
};
use crate::id::{
    BookmarkName, ClimbId, CommitId, StepToken, ThreadId, UnixTimestamp, WorkspaceName,
};
use crate::nonempty::NonEmpty;
use crate::scale::Gap;
use crate::tree::CommitTree;
use crate::worker::{PromptContext, WorkerRole};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LaunchedThread {
    round: usize,
    role: WorkerRole,
    label: String,
    thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ActiveClimber {
    target: AgentTarget,
    workspace_name: WorkspaceName,
    thread_id: Option<ThreadId>,
    base_commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClimbingRound {
    queued: VecDeque<AgentTarget>,
    active: BTreeMap<StepToken, ActiveClimber>,
    finished: Vec<ClimberResult>,
    base_commits: Vec<CommitId>,
}

impl ClimbingRound {
    fn new(climbers: NonEmpty<AgentTarget>) -> Self {
        Self {
            queued: VecDeque::from(climbers.into_vec()),
            active: BTreeMap::new(),
            finished: Vec::new(),
            base_commits: Vec::new(),
        }
    }

    fn active_count(&self) -> usize {
        self.active.len()
    }

    fn active_thread_ids(&self) -> impl Iterator<Item = &ThreadId> {
        self.active
            .values()
            .filter_map(|climber| climber.thread_id.as_ref())
    }

    fn lookup_step(
        &self,
        token: &StepToken,
        round_root: &CommitId,
    ) -> Result<StepKind, StepLookupError> {
        self.active
            .get(token)
            .map(|climber| StepKind::Climber {
                workspace_name: climber.workspace_name.clone(),
                round_root: round_root.clone(),
                base_commit: climber
                    .base_commit
                    .clone()
                    .unwrap_or_else(|| round_root.clone()),
            })
            .ok_or_else(|| StepLookupError::unknown(token))
    }

    fn record_launched(
        &mut self,
        token: &StepToken,
        thread_id: ThreadId,
    ) -> Result<String, StepLookupError> {
        let entry = self
            .active
            .get_mut(token)
            .ok_or_else(|| StepLookupError::unknown(token))?;
        entry.thread_id = Some(thread_id);
        Ok(entry.target.label())
    }

    fn fill_slots(
        &mut self,
        max_concurrency: NonZeroUsize,
        starting_commit: &CommitId,
        ids: &mut dyn IdSource,
    ) -> Vec<ClimberLaunch> {
        let mut launches = Vec::new();
        while self.active.len() < max_concurrency.get() {
            let Some(target) = self.queued.pop_front() else {
                break;
            };
            let token = ids.next_step_token();
            let workspace_name = ids.next_workspace_name();
            self.active.insert(
                token.clone(),
                ActiveClimber {
                    target: target.clone(),
                    workspace_name: workspace_name.clone(),
                    thread_id: None,
                    base_commit: None,
                },
            );
            launches.push(ClimberLaunch {
                token,
                target,
                workspace_name,
                starting_commit: starting_commit.clone(),
            });
        }
        launches
    }

    fn finish_climber(
        &mut self,
        token: &StepToken,
        tree: CommitTree,
        actions: &mut Vec<Action>,
    ) -> Result<Option<NonEmpty<ClimberResult>>, StepLookupError> {
        let active = self
            .active
            .remove(token)
            .ok_or_else(|| StepLookupError::unknown(token))?;
        let thread_id = active
            .thread_id
            .ok_or_else(|| StepLookupError::unknown(token))?;
        actions.push(Action::ArchiveThread {
            thread_id: thread_id.clone(),
        });
        actions.push(Action::Cleanup(Cleanup::Workspace {
            workspace_name: active.workspace_name,
        }));
        let result = ClimberResult { thread_id, tree };
        if self.queued.is_empty() && self.active.is_empty() {
            let earlier = core::mem::take(&mut self.finished);
            Ok(Some(NonEmpty::ending_with(earlier, result)))
        } else {
            self.finished.push(result);
            Ok(None)
        }
    }

    fn cancel(&self) -> Vec<Cleanup> {
        let mut cleanup = Vec::new();
        for climber in self.active.values() {
            cleanup.extend(stop_worker(
                climber.thread_id.as_ref(),
                &climber.workspace_name,
            ));
        }
        cleanup.extend(
            self.base_commits
                .iter()
                .cloned()
                .map(|base| Cleanup::AbandonClimberTree { base }),
        );
        cleanup
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
enum MergeMode {
    SingleWinner,
    MergerThread {
        merger_label: String,
        workspace_name: WorkspaceName,
        thread_id: Option<ThreadId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergingRound {
    climber_labels: Vec<String>,
    token: StepToken,
    mode: MergeMode,
    verdicts: Vec<CommitVerdict>,
    base_commits: Vec<CommitId>,
}

impl MergingRound {
    fn active_thread_id(&self) -> Option<&ThreadId> {
        match &self.mode {
            MergeMode::SingleWinner => None,
            MergeMode::MergerThread { thread_id, .. } => thread_id.as_ref(),
        }
    }

    fn lookup_step(
        &self,
        token: &StepToken,
        bookmark: &BookmarkName,
    ) -> Result<StepKind, StepLookupError> {
        if &self.token == token
            && let MergeMode::MergerThread { workspace_name, .. } = &self.mode
        {
            Ok(StepKind::Merger {
                workspace_name: workspace_name.clone(),
                bookmark: bookmark.clone(),
            })
        } else {
            Err(StepLookupError::unknown(token))
        }
    }

    fn record_launched(
        &mut self,
        token: &StepToken,
        thread_id: ThreadId,
    ) -> Result<String, StepLookupError> {
        if &self.token == token
            && let MergeMode::MergerThread {
                merger_label,
                thread_id: slot,
                ..
            } = &mut self.mode
        {
            *slot = Some(thread_id);
            Ok(merger_label.clone())
        } else {
            Err(StepLookupError::unknown(token))
        }
    }

    fn complete(
        &self,
        token: &StepToken,
        round_number: usize,
        merged_commit: CommitId,
        actions: &mut Vec<Action>,
    ) -> Result<RoundSummary, StepLookupError> {
        if &self.token != token {
            return Err(StepLookupError::unknown(token));
        }
        if let MergeMode::MergerThread {
            workspace_name,
            thread_id,
            ..
        } = &self.mode
        {
            if let Some(thread_id) = thread_id {
                actions.push(Action::ArchiveThread {
                    thread_id: thread_id.clone(),
                });
            }
            actions.push(Action::Cleanup(Cleanup::Workspace {
                workspace_name: workspace_name.clone(),
            }));
            actions.extend(abandon_losers(&self.verdicts));
        }
        actions.extend(Cleanup::abandon(self.base_commits.clone()).map(Action::from));
        Ok(RoundSummary::new(
            round_number,
            self.climber_labels.clone(),
            self.verdicts.clone(),
            merged_commit,
        ))
    }

    fn cancel(&self) -> Vec<Cleanup> {
        let mut cleanup = match &self.mode {
            MergeMode::SingleWinner => Vec::new(),
            MergeMode::MergerThread {
                workspace_name,
                thread_id,
                ..
            } => stop_worker(thread_id.as_ref(), workspace_name),
        };
        let commits = self
            .verdicts
            .iter()
            .map(|v| v.commit_id.clone())
            .chain(self.base_commits.iter().cloned())
            .collect();
        cleanup.extend(Cleanup::abandon(commits));
        cleanup
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinishedClimb {
    pub reason: FinishReason,
    pub failure: Option<String>,
    pub final_commit: CommitId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum ClimbPhase {
    Climbing(ClimbingRound),
    Comparing(Box<ComparingRound>),
    Merging(MergingRound),
    Finished(FinishedClimb),
}

impl ClimbPhase {
    fn active_thread_ids(&self) -> BTreeSet<&ThreadId> {
        match self {
            Self::Climbing(round) => round.active_thread_ids().collect(),
            Self::Comparing(round) => round.active_thread_ids().collect(),
            Self::Merging(round) => round.active_thread_id().into_iter().collect(),
            Self::Finished(_) => BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClimbSession {
    pub climb_id: ClimbId,
    pub settings: ClimbSettings,
    pub origin: Option<OriginThread>,
    pub started_at_unix_secs: UnixTimestamp,
    pub last_activity_at_unix_secs: UnixTimestamp,
    pub stalled_notified: bool,
    pub round_number: usize,
    pub starting_commit: CommitId,
    pub round_root: CommitId,
    pub completed_rounds: Vec<RoundSummary>,
    threads: Vec<LaunchedThread>,
    pub phase: ClimbPhase,
}

impl ClimbSession {
    #[must_use]
    pub fn start(
        climb_id: ClimbId,
        settings: ClimbSettings,
        starting_commit: CommitId,
        origin: Option<OriginThread>,
        now: UnixTimestamp,
        ids: &mut dyn IdSource,
    ) -> (Self, Vec<ClimberLaunch>) {
        let climbers = settings.rotation.at(1).climbers.clone();
        let mut round = ClimbingRound::new(climbers);
        let launches = round.fill_slots(settings.max_concurrency, &starting_commit, ids);
        let session = Self {
            climb_id,
            settings,
            origin,
            started_at_unix_secs: now,
            last_activity_at_unix_secs: now,
            stalled_notified: false,
            round_number: 1,
            starting_commit: starting_commit.clone(),
            round_root: starting_commit,
            completed_rounds: Vec::new(),
            threads: Vec::new(),
            phase: ClimbPhase::Climbing(round),
        };
        (session, launches)
    }

    #[must_use]
    pub fn prompt_context(&self, role: WorkerRole) -> PromptContext<'_> {
        PromptContext {
            climb_id: &self.climb_id,
            principles: &self.settings.principle_paths,
            scope: self.settings.target_path.as_deref(),
            round: self.round_number,
            worker: self
                .threads
                .iter()
                .rev()
                .take_while(|thread| thread.round == self.round_number && thread.role == role)
                .count()
                + 1,
        }
    }

    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(self.phase, ClimbPhase::Finished(_))
    }

    #[must_use]
    pub fn inactivity_deadline(&self) -> Option<UnixTimestamp> {
        self.pending_check_in_minutes()
            .map(|minutes| self.deadline_after(minutes))
    }

    pub fn take_due_check_in(&mut self, now: UnixTimestamp) -> Option<InactivityNotice> {
        let minutes = self.pending_check_in_minutes()?;
        if now < self.deadline_after(minutes) {
            return None;
        }
        let phase = match &self.phase {
            ClimbPhase::Climbing(round) => ActivePhase::Climbing {
                round: self.round_number,
                active_climbers: round.active_count(),
            },
            ClimbPhase::Comparing(round) => ActivePhase::Comparing {
                round: self.round_number,
                active_comparisons: round.active_count(),
            },
            ClimbPhase::Merging(_) => ActivePhase::Merging {
                round: self.round_number,
            },
            ClimbPhase::Finished(_) => return None,
        };
        self.stalled_notified = true;
        Some(InactivityNotice {
            climb_id: self.climb_id.clone(),
            timeout_minutes: minutes,
            phase,
        })
    }

    fn deadline_after(&self, minutes: NonZeroU64) -> UnixTimestamp {
        self.last_activity_at_unix_secs
            .saturating_add_minutes(minutes.get())
    }

    const fn pending_check_in_minutes(&self) -> Option<NonZeroU64> {
        if self.is_finished() || self.stalled_notified {
            return None;
        }
        self.settings.inactivity_timeout_minutes
    }

    pub fn lookup_step(&self, token: &StepToken) -> Result<StepKind, StepLookupError> {
        match &self.phase {
            ClimbPhase::Climbing(round) => round.lookup_step(token, &self.round_root),
            ClimbPhase::Comparing(round) => round.lookup_step(token),
            ClimbPhase::Merging(round) => round.lookup_step(token, &self.settings.bookmark),
            ClimbPhase::Finished(_) => Err(StepLookupError::AlreadyFinished(AlreadyFinishedError)),
        }
    }

    pub fn record_launched(
        &mut self,
        token: &StepToken,
        thread_id: ThreadId,
        link: Option<String>,
    ) -> Result<(), StepLookupError> {
        let (role, label) = match &mut self.phase {
            ClimbPhase::Climbing(round) => (
                WorkerRole::Climber,
                round.record_launched(token, thread_id.clone())?,
            ),
            ClimbPhase::Comparing(round) => (
                WorkerRole::Comparer,
                round.record_launched(token, thread_id.clone())?,
            ),
            ClimbPhase::Merging(round) => (
                WorkerRole::Merger,
                round.record_launched(token, thread_id.clone())?,
            ),
            ClimbPhase::Finished(_) => {
                return Err(StepLookupError::AlreadyFinished(AlreadyFinishedError));
            }
        };
        self.threads.push(LaunchedThread {
            round: self.round_number,
            role,
            label,
            thread_id,
            link,
        });
        Ok(())
    }

    pub fn record_climber_base(
        &mut self,
        token: &StepToken,
        base: CommitId,
    ) -> Result<(), StepLookupError> {
        let ClimbPhase::Climbing(round) = &mut self.phase else {
            return Err(StepLookupError::unknown(token));
        };
        let active = round
            .active
            .get_mut(token)
            .ok_or_else(|| StepLookupError::unknown(token))?;
        active.base_commit = Some(base.clone());
        round.base_commits.push(base);
        Ok(())
    }

    pub fn fail(
        &mut self,
        now: UnixTimestamp,
        failure: String,
    ) -> Result<(FinalSummary, Vec<Cleanup>), AlreadyFinishedError> {
        let cleanup = self.discard_round(now)?;
        let summary = self.finish(FinishReason::Failed, Some(failure));
        Ok((summary, cleanup))
    }

    fn discard_round(&mut self, now: UnixTimestamp) -> Result<Vec<Cleanup>, AlreadyFinishedError> {
        let cleanup = match &mut self.phase {
            ClimbPhase::Climbing(round) => round.cancel(),
            ClimbPhase::Comparing(round) => round.cancel(),
            ClimbPhase::Merging(round) => round.cancel(),
            ClimbPhase::Finished(_) => return Err(AlreadyFinishedError),
        };
        self.touch(now);
        Ok(cleanup)
    }

    pub fn cancel(
        &mut self,
        now: UnixTimestamp,
    ) -> Result<(FinishedClimbSummary, Vec<Cleanup>), AlreadyFinishedError> {
        let cleanup = self.discard_round(now)?;
        let kept = self.finish(FinishReason::Canceled, None).kept;
        let summary = FinishedClimbSummary {
            climb_id: self.climb_id.clone(),
            round: self.round_number,
            kept,
            bookmark: (kept > 0).then(|| self.settings.bookmark.clone()),
        };
        Ok((summary, cleanup))
    }

    pub fn report_climber_done(
        &mut self,
        token: &StepToken,
        tree: CommitTree,
        now: UnixTimestamp,
        ids: &mut dyn IdSource,
    ) -> Result<Vec<Action>, ClimberReportError> {
        if tree.root() != &self.round_root {
            return Err(CommitTreeError::UnknownCommitParent {
                commit: tree.root().clone(),
                parent: self.round_root.clone(),
            }
            .into());
        }

        let mut actions = Vec::new();
        let finished_climbers = match &mut self.phase {
            ClimbPhase::Climbing(round) => {
                if let Some(results) = round.finish_climber(token, tree, &mut actions)? {
                    Some((results, core::mem::take(&mut round.base_commits)))
                } else {
                    let launches =
                        round.fill_slots(self.settings.max_concurrency, &self.round_root, ids);
                    actions.extend(launches.into_iter().map(Action::from));
                    None
                }
            }
            ClimbPhase::Comparing(_) | ClimbPhase::Merging(_) => {
                return Err(StepLookupError::unknown(token).into());
            }
            ClimbPhase::Finished(_) => {
                return Err(StepLookupError::AlreadyFinished(AlreadyFinishedError).into());
            }
        };

        self.touch(now);

        if let Some((finished, base_commits)) = finished_climbers {
            actions.extend(self.enter_comparing_or_finish(&finished, base_commits, ids)?);
        }

        Ok(actions)
    }

    pub fn report_comparison(
        &mut self,
        token: &StepToken,
        winner: Lens,
        gap: Gap,
        now: UnixTimestamp,
        ids: &mut dyn IdSource,
    ) -> Result<Vec<Action>, ComparisonReportError> {
        let mut actions = Vec::new();

        let results = match &mut self.phase {
            ClimbPhase::Comparing(round) => {
                match round.record_vote(token, winner, gap, &mut actions)? {
                    VoteProgress::Pending => {
                        actions.extend(round.fill_slots(self.settings.max_concurrency, ids));
                        None
                    }
                    VoteProgress::Complete => Some(round.results(&self.round_root)),
                }
            }
            ClimbPhase::Climbing(_) => {
                return Err(ComparisonReportError::WrongStepKind {
                    token: token.clone(),
                    mismatch: ComparisonMismatch::ExpectedClimberGotComparer,
                });
            }
            ClimbPhase::Merging(_) => {
                return Err(ComparisonReportError::WrongStepKind {
                    token: token.clone(),
                    mismatch: ComparisonMismatch::ExpectedMergerGotComparer,
                });
            }
            ClimbPhase::Finished(_) => {
                return Err(StepLookupError::AlreadyFinished(AlreadyFinishedError).into());
            }
        };

        self.touch(now);

        if let Some(results) = results {
            actions.extend(self.finish_comparing_phase(results, ids));
        }

        Ok(actions)
    }

    pub fn report_merger_done(
        &mut self,
        token: &StepToken,
        merged_commit: CommitId,
        now: UnixTimestamp,
        ids: &mut dyn IdSource,
    ) -> Result<Vec<Action>, StepLookupError> {
        let mut actions = Vec::new();
        let round_summary = match &self.phase {
            ClimbPhase::Merging(round) => {
                round.complete(token, self.round_number, merged_commit, &mut actions)?
            }
            ClimbPhase::Climbing(_) | ClimbPhase::Comparing(_) => {
                return Err(StepLookupError::unknown(token));
            }
            ClimbPhase::Finished(_) => {
                return Err(StepLookupError::AlreadyFinished(AlreadyFinishedError));
            }
        };

        self.touch(now);
        actions.extend(self.complete_round(round_summary, ids));
        Ok(actions)
    }

    #[must_use]
    pub fn status(&self) -> ClimbStatus {
        match &self.phase {
            ClimbPhase::Climbing(r) => ClimbStatus::Climbing {
                active_steps: r.active_count(),
            },
            ClimbPhase::Comparing(r) => ClimbStatus::Comparing {
                active_steps: r.active_count(),
            },
            ClimbPhase::Merging(_) => ClimbStatus::Merging { active_steps: 1 },
            ClimbPhase::Finished(f) => ClimbStatus::Finished {
                finish_reason: f.reason,
            },
        }
    }

    #[must_use]
    pub fn summary(&self) -> ClimbSummary {
        ClimbSummary {
            repo_path: self.settings.repo_path.clone(),
            target_path: self.settings.target_path.clone(),
            principles: self.settings.principle_paths.clone().into_vec(),
            min_pass_ratio: self.settings.stop_policy.min_pass_ratio,
            max_rounds: self
                .settings
                .stop_policy
                .max_rounds
                .map_or(0, NonZeroUsize::get),
            max_concurrency: self.settings.max_concurrency.get(),
            rotation: self.settings.rotation.clone(),
            climb_id: self.climb_id.clone(),
            status: self.status(),
            failure: match &self.phase {
                ClimbPhase::Finished(finished) => finished.failure.clone(),
                _ => None,
            },
            round: self.round_number,
            starting_commit: self.starting_commit.clone(),
            current_commit: self.round_root.clone(),
            bookmark: self
                .completed_rounds
                .iter()
                .any(|round| round.passed_count > 0)
                .then(|| self.settings.bookmark.clone()),
            completed_rounds: self.completed_rounds.clone(),
            threads: self.thread_records(),
            last_activity_at_unix_secs: self.last_activity_at_unix_secs,
        }
    }

    fn thread_records(&self) -> Vec<ThreadRecord> {
        let active_ids = self.phase.active_thread_ids();
        self.threads
            .iter()
            .map(|thread| ThreadRecord {
                round: thread.round,
                role: thread.role,
                label: thread.label.clone(),
                thread_id: thread.thread_id.clone(),
                link: thread.link.clone(),
                active: active_ids.contains(&thread.thread_id),
            })
            .collect()
    }

    const fn touch(&mut self, now: UnixTimestamp) {
        self.last_activity_at_unix_secs = now;
        self.stalled_notified = false;
    }

    fn begin_next_round(&mut self, ids: &mut dyn IdSource) -> Vec<Action> {
        self.round_number = self.round_number.saturating_add(1);
        let climbers = self
            .settings
            .rotation
            .at(self.round_number)
            .climbers
            .clone();
        let mut round = ClimbingRound::new(climbers);
        let launches = round.fill_slots(self.settings.max_concurrency, &self.round_root, ids);
        self.phase = ClimbPhase::Climbing(round);
        launches.into_iter().map(Action::from).collect()
    }

    fn enter_comparing_or_finish(
        &mut self,
        finished_climbers: &NonEmpty<ClimberResult>,
        base_commits: Vec<CommitId>,
        ids: &mut dyn IdSource,
    ) -> Result<Vec<Action>, CommitTreeError> {
        let plan = self.settings.rotation.at(self.round_number);
        if finished_climbers
            .iter()
            .all(|result| result.tree.is_empty())
        {
            let result = RoundSummary::new(
                self.round_number,
                plan.climbers.iter().map(AgentTarget::label).collect(),
                Vec::new(),
                self.round_root.clone(),
            );
            let mut actions = Vec::from_iter(Cleanup::abandon(base_commits).map(Action::from));
            actions.extend(self.complete_round(result, ids));
            return Ok(actions);
        }

        let mut round =
            ComparingRound::prepare(&self.round_root, finished_climbers, base_commits, plan)?;
        let actions = round.fill_slots(self.settings.max_concurrency, ids);
        self.phase = ClimbPhase::Comparing(Box::new(round));
        Ok(actions)
    }

    fn finish_comparing_phase(
        &mut self,
        results: ComparisonResults,
        ids: &mut dyn IdSource,
    ) -> Vec<Action> {
        let ComparisonResults {
            climber_labels,
            primary_climber,
            winning_commits,
            verdicts,
            base_commits,
        } = results;

        if winning_commits.is_empty() {
            let mut actions = Vec::from_iter(abandon_losers(&verdicts));
            actions.extend(Cleanup::abandon(base_commits).map(Action::from));
            let result = RoundSummary::new(
                self.round_number,
                climber_labels,
                verdicts,
                self.round_root.clone(),
            );
            actions.extend(self.complete_round(result, ids));
            return actions;
        }

        if let [winning_commit] = winning_commits.as_slice() {
            let mut actions = Vec::from_iter(abandon_losers(&verdicts));
            let token = ids.next_step_token();
            self.phase = ClimbPhase::Merging(MergingRound {
                climber_labels,
                token: token.clone(),
                mode: MergeMode::SingleWinner,
                verdicts,
                base_commits,
            });
            actions.push(Action::LandSingleWinner {
                token,
                starting_commit: self.round_root.clone(),
                winning_commit: winning_commit.clone(),
                bookmark: self.settings.bookmark.clone(),
            });
            return actions;
        }

        let token = ids.next_step_token();
        let workspace_name = ids.next_workspace_name();
        let merger_target = primary_climber;
        let merger_label = merger_target.label();

        self.phase = ClimbPhase::Merging(MergingRound {
            climber_labels,
            token: token.clone(),
            mode: MergeMode::MergerThread {
                merger_label,
                workspace_name: workspace_name.clone(),
                thread_id: None,
            },
            verdicts,
            base_commits,
        });

        vec![Action::LaunchMerger {
            token,
            target: merger_target,
            workspace_name,
            starting_commit: self.round_root.clone(),
            winning_commits,
            bookmark: self.settings.bookmark.clone(),
        }]
    }

    fn check_stop_policy(&self, round: &RoundSummary) -> Option<FinishReason> {
        let policy = self.settings.stop_policy;
        let passed = round.passed_count;
        let judged = round.judged_count;
        if judged == 0 {
            return Some(FinishReason::NoCommitsProduced);
        }
        if passed == 0 {
            return Some(FinishReason::NothingKept);
        }
        #[allow(clippy::cast_precision_loss)]
        let pass_ratio = (passed as f64) / (judged as f64);
        if pass_ratio < policy.min_pass_ratio.get() {
            return Some(FinishReason::PassRatioBelowThreshold);
        }
        if let Some(max_rounds) = policy.max_rounds
            && round.round >= max_rounds.get()
        {
            return Some(FinishReason::MaxRoundsReached);
        }
        None
    }

    fn complete_round(&mut self, round: RoundSummary, ids: &mut dyn IdSource) -> Vec<Action> {
        self.round_root = round.resulting_commit.clone();
        let Some(reason) = self.check_stop_policy(&round) else {
            self.completed_rounds.push(round);
            return self.begin_next_round(ids);
        };
        self.completed_rounds.push(round);
        vec![Action::NotifyOrigin(self.finish(reason, None))]
    }

    fn finish(&mut self, reason: FinishReason, failure: Option<String>) -> FinalSummary {
        self.phase = ClimbPhase::Finished(FinishedClimb {
            reason,
            failure: failure.clone(),
            final_commit: self.round_root.clone(),
        });
        let last = self.completed_rounds.last();
        FinalSummary {
            climb_id: self.climb_id.clone(),
            reason,
            failure,
            round: self.round_number,
            last_judged: last.map_or(0, |r| r.judged_count),
            last_passed: last.map_or(0, |r| r.passed_count),
            kept: self.completed_rounds.iter().map(|r| r.passed_count).sum(),
            bookmark: self.settings.bookmark.clone(),
            final_commit: self.round_root.clone(),
            min_pass_ratio: self.settings.stop_policy.min_pass_ratio,
        }
    }
}

fn stop_worker(thread_id: Option<&ThreadId>, workspace_name: &WorkspaceName) -> Vec<Cleanup> {
    thread_id
        .cloned()
        .map(|thread_id| Cleanup::InterruptAndArchiveThread { thread_id })
        .into_iter()
        .chain([Cleanup::Workspace {
            workspace_name: workspace_name.clone(),
        }])
        .collect()
}

fn abandon_losers(verdicts: &[CommitVerdict]) -> Option<Action> {
    let losers = verdicts
        .iter()
        .filter(|verdict| !verdict.outcome.is_passed())
        .map(|verdict| verdict.commit_id.clone())
        .collect();
    Cleanup::abandon(losers).map(Action::from)
}
