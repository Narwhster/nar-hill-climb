use core::fmt;

use crate::id::{CommitId, ModelId, StepToken};

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("Set `max_concurrency` to at least 1. Use 1 to run one worker at a time.")]
    ZeroConcurrency,

    #[error("min_pass_ratio must be between 0 and 1. Use 0.5 for 50% (received {value}).")]
    InvalidUnitInterval { value: f64 },

    #[error(
        "Give each model a unique name. To run `{name}` twice, repeat its name in the rotation."
    )]
    DuplicateName { name: ModelId },

    #[error("Round {round} lists `{name}` under {role}. Use a name from models ({available}).")]
    UnknownModel {
        round: usize,
        role: &'static str,
        name: ModelId,
        available: String,
    },

    #[error("Round {round} has no {role}. Give it at least one model name under `{role}`.")]
    EmptyRole { round: usize, role: &'static str },

    #[error("Add a round to `rotation` or omit it for automatic pairing.")]
    EmptyRotation,

    #[error(
        "Add at least one model to `models`. T3 Code's `orchestrator_capabilities` lists model and provider IDs."
    )]
    NoModels,

    #[error("Supply at least one Markdown file in `principles` describing what to improve.")]
    NoPrinciples,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommitTreeError {
    #[error(
        "Two proposals refer to the same commit `{commit}`. Check that every change has its own commit."
    )]
    DuplicateCommit { commit: CommitId },

    #[error(
        "Commit `{commit}` has an unknown parent `{parent}`. Base each change on the starting commit or one of your own proposals."
    )]
    UnknownCommitParent { commit: CommitId, parent: CommitId },

    #[error("The dependencies of `{commit}` form a cycle. Check the commit tree with `jj log`.")]
    CommitCycle { commit: CommitId },

    #[error(
        "The starting commit `{root}` appears among the proposed changes. Put your changes on top of it."
    )]
    RootInCommitTree { root: CommitId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("This climb has already finished")]
pub struct AlreadyFinishedError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::VariantArray)]
pub enum ComparisonMismatch {
    ExpectedClimberGotComparer,
    ExpectedMergerGotComparer,
}

impl fmt::Display for ComparisonMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let expected = match self {
            Self::ExpectedClimberGotComparer => "climber",
            Self::ExpectedMergerGotComparer => "merger",
        };
        write!(
            f,
            "is for a {expected}. Use `report_step_done` when finished."
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepLookupError {
    #[error(transparent)]
    AlreadyFinished(#[from] AlreadyFinishedError),

    #[error("Step `{token}` is no longer active")]
    UnknownStepToken { token: StepToken },
}

impl StepLookupError {
    #[must_use]
    pub fn unknown(token: &StepToken) -> Self {
        Self::UnknownStepToken {
            token: token.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClimberReportError {
    #[error(transparent)]
    Step(#[from] StepLookupError),

    #[error(transparent)]
    CommitTree(#[from] CommitTreeError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComparisonReportError {
    #[error(transparent)]
    Step(#[from] StepLookupError),

    #[error("Token `{token}` {mismatch}")]
    WrongStepKind {
        token: StepToken,
        mismatch: ComparisonMismatch,
    },
}
