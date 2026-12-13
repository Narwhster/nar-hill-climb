use core::num::NonZeroU64;
use serde::{Deserialize, Serialize};

use crate::config::{AgentTarget, Rotation, UnitInterval};
use crate::id::{
    BookmarkName, ClimbId, CommitId, EnvironmentId, StepToken, ThreadId, UnixTimestamp,
    WorkspaceName,
};
use crate::scale::Gap;
use crate::tree::CommitTree;
use crate::worker::WorkerRole;

pub trait IdSource {
    fn next_step_token(&mut self) -> StepToken;
    fn next_workspace_name(&mut self) -> WorkspaceName;
    fn flip_a_is_child(&mut self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub enum Lens {
    A,
    B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LensAssignment {
    pub a_is_child: bool,
}

impl LensAssignment {
    #[must_use]
    pub const fn child_won(self, winner: Lens) -> bool {
        match winner {
            Lens::A => self.a_is_child,
            Lens::B => !self.a_is_child,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginThread {
    pub thread_id: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_id: Option<EnvironmentId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    Climber {
        workspace_name: WorkspaceName,
        round_root: CommitId,
        base_commit: CommitId,
    },
    Comparer {
        commit: CommitId,
    },
    Merger {
        workspace_name: WorkspaceName,
        bookmark: BookmarkName,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClimberLaunch {
    pub token: StepToken,
    pub target: AgentTarget,
    pub workspace_name: WorkspaceName,
    pub starting_commit: CommitId,
}

/// Teardown never adds work to a climb, and its failures never stop one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cleanup {
    InterruptAndArchiveThread { thread_id: ThreadId },
    ComparisonDir { token: StepToken },
    Workspace { workspace_name: WorkspaceName },
    AbandonCommits { commits: Vec<CommitId> },
    AbandonClimberTree { base: CommitId },
}

impl Cleanup {
    #[must_use]
    pub fn abandon(commits: Vec<CommitId>) -> Option<Self> {
        (!commits.is_empty()).then_some(Self::AbandonCommits { commits })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    LaunchClimber(ClimberLaunch),
    LaunchComparer {
        token: StepToken,
        target: AgentTarget,
        parent_commit: CommitId,
        child_commit: CommitId,
        assignment: LensAssignment,
    },
    LaunchMerger {
        token: StepToken,
        target: AgentTarget,
        workspace_name: WorkspaceName,
        starting_commit: CommitId,
        winning_commits: Vec<CommitId>,
        bookmark: BookmarkName,
    },
    LandSingleWinner {
        token: StepToken,
        starting_commit: CommitId,
        winning_commit: CommitId,
        bookmark: BookmarkName,
    },
    ArchiveThread {
        thread_id: ThreadId,
    },
    Cleanup(Cleanup),
    NotifyOrigin(FinalSummary),
}

impl From<ClimberLaunch> for Action {
    fn from(launch: ClimberLaunch) -> Self {
        Self::LaunchClimber(launch)
    }
}

impl From<Cleanup> for Action {
    fn from(cleanup: Cleanup) -> Self {
        Self::Cleanup(cleanup)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::VariantArray)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    NoCommitsProduced,
    NothingKept,
    PassRatioBelowThreshold,
    MaxRoundsReached,
    Canceled,
    Failed,
}

impl FinishReason {
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::NoCommitsProduced => "nothing proposed in the last round",
            Self::NothingKept => "no changes passed in the last round",
            Self::PassRatioBelowThreshold => "below the stopping threshold",
            Self::MaxRoundsReached => "round limit reached",
            Self::Canceled => "canceled",
            Self::Failed => "worker or repository error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitVote {
    pub comparer: String,
    pub child_won: bool,
    pub gap: Gap,
    pub thread_id: ThreadId,
}

impl CommitVote {
    #[must_use]
    pub const fn counts_for_change(&self) -> bool {
        self.child_won && self.gap.worth_keeping()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum CommitOutcome {
    Passed { votes: Vec<CommitVote> },
    Failed { votes: Vec<CommitVote> },
    Pruned,
}

impl CommitOutcome {
    #[must_use]
    pub const fn is_passed(&self) -> bool {
        matches!(self, Self::Passed { .. })
    }

    #[must_use]
    pub const fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    #[must_use]
    pub const fn is_pruned(&self) -> bool {
        matches!(self, Self::Pruned)
    }

    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Passed { .. } => "kept",
            Self::Failed { .. } => "discarded",
            Self::Pruned => "skipped",
        }
    }

    #[must_use]
    pub fn votes(&self) -> &[CommitVote] {
        match self {
            Self::Passed { votes } | Self::Failed { votes } => votes,
            Self::Pruned => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitVerdict {
    pub commit_id: CommitId,
    pub parent_commit: CommitId,
    pub climber_thread_id: ThreadId,
    pub description: String,
    #[serde(flatten)]
    pub outcome: CommitOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThreadRecord {
    pub round: usize,
    pub role: WorkerRole,
    pub label: String,
    pub thread_id: ThreadId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundSummary {
    pub round: usize,
    pub climbers: Vec<String>,
    pub judged_count: usize,
    pub passed_count: usize,
    pub failed_count: usize,
    pub pruned_count: usize,
    pub resulting_commit: CommitId,
    pub commits: Vec<CommitVerdict>,
}

impl RoundSummary {
    #[must_use]
    pub fn new(
        round: usize,
        climbers: Vec<String>,
        commits: Vec<CommitVerdict>,
        resulting_commit: CommitId,
    ) -> Self {
        let passed_count = commits.iter().filter(|v| v.outcome.is_passed()).count();
        let failed_count = commits.iter().filter(|v| v.outcome.is_failed()).count();
        Self {
            round,
            climbers,
            judged_count: passed_count + failed_count,
            passed_count,
            failed_count,
            pruned_count: commits.len() - passed_count - failed_count,
            resulting_commit,
            commits,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum ClimbStatus {
    Climbing { active_steps: usize },
    Comparing { active_steps: usize },
    Merging { active_steps: usize },
    Finished { finish_reason: FinishReason },
}

impl ClimbStatus {
    #[must_use]
    pub const fn phase_str(self) -> &'static str {
        match self {
            Self::Climbing { .. } => "climbing",
            Self::Comparing { .. } => "comparing",
            Self::Merging { .. } => "merging",
            Self::Finished { .. } => "finished",
        }
    }

    #[must_use]
    pub const fn active_steps(self) -> usize {
        match self {
            Self::Climbing { active_steps }
            | Self::Comparing { active_steps }
            | Self::Merging { active_steps } => active_steps,
            Self::Finished { .. } => 0,
        }
    }

    #[must_use]
    pub const fn finish_reason(self) -> Option<FinishReason> {
        match self {
            Self::Finished { finish_reason } => Some(finish_reason),
            Self::Climbing { .. } | Self::Comparing { .. } | Self::Merging { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClimbSummary {
    pub repo_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    pub principles: Vec<String>,
    pub min_pass_ratio: UnitInterval,
    pub max_rounds: usize,
    pub max_concurrency: usize,
    pub rotation: Rotation,
    pub climb_id: ClimbId,
    #[serde(flatten)]
    pub status: ClimbStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    pub round: usize,
    pub starting_commit: CommitId,
    pub current_commit: CommitId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<BookmarkName>,
    pub completed_rounds: Vec<RoundSummary>,
    pub threads: Vec<ThreadRecord>,
    pub last_activity_at_unix_secs: UnixTimestamp,
}

impl ClimbSummary {
    #[must_use]
    pub fn kept(&self) -> usize {
        self.completed_rounds
            .iter()
            .map(|round| round.passed_count)
            .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FinishedClimbSummary {
    pub climb_id: ClimbId,
    pub round: usize,
    pub kept: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<BookmarkName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalSummary {
    pub climb_id: ClimbId,
    pub reason: FinishReason,
    pub failure: Option<String>,
    pub bookmark: BookmarkName,
    pub final_commit: CommitId,
    pub round: usize,
    pub last_judged: usize,
    pub last_passed: usize,
    pub kept: usize,
    pub min_pass_ratio: UnitInterval,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePhase {
    Climbing {
        round: usize,
        active_climbers: usize,
    },
    Comparing {
        round: usize,
        active_comparisons: usize,
    },
    Merging {
        round: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InactivityNotice {
    pub climb_id: ClimbId,
    pub timeout_minutes: NonZeroU64,
    pub phase: ActivePhase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ClimberResult {
    pub(super) thread_id: ThreadId,
    pub(super) tree: CommitTree,
}
