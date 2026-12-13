use std::path::Path;

use nar_hill_climb::adapters::store::{ListClimbsError, ReadClimbError};
use nar_hill_climb::app::config_inspection::{ConfigInspection, InspectConfigError};
use nar_hill_climb::app::orchestrator::{
    CancelClimbError, Orchestrator, ReportComparisonError, ReportStepDoneError, StartClimbError,
    StartClimbInput, StartClimbOutput,
};
use nar_hill_climb_core::{
    BookmarkName, ClimbId, ClimbSummary, CommitId, FinishedClimbSummary, Gap, Lens, StepToken,
    ThreadId,
};

pub fn climb_id(short_hex: u32) -> ClimbId {
    ClimbId::from_seed(u128::from(short_hex) << 96)
}

pub fn bookmark(short_hex: u32) -> BookmarkName {
    BookmarkName::from_seed(u128::from(short_hex) << 96)
}

pub fn commit_id(short_hex: u32) -> CommitId {
    CommitId::from_seed(u128::from(short_hex) << 96)
}

pub fn step_token(seed: u128) -> StepToken {
    StepToken::from_seed(seed)
}

pub fn thread_id(short_hex: u32) -> ThreadId {
    ThreadId::from_seed(u128::from(short_hex) << 96)
}

/// Compile-time check that the output and error types documented by verification
/// match the exact return types of every `Orchestrator` operation.
#[allow(dead_code)]
async fn assert_orchestrator_contracts(
    orchestrator: &Orchestrator,
    start_input: StartClimbInput,
    repo: Option<&Path>,
    id: &ClimbId,
    token: &StepToken,
    winner: Lens,
    rating: Gap,
) {
    let r1: Result<StartClimbOutput, StartClimbError> = orchestrator.start_climb(start_input).await;
    let r2: Result<ConfigInspection, InspectConfigError> = orchestrator.inspect_config(repo);
    let r3: Result<Vec<ClimbSummary>, ListClimbsError> = orchestrator.list();
    let r4: Result<ClimbSummary, ReadClimbError> = orchestrator.status(id);
    let r5: Result<FinishedClimbSummary, CancelClimbError> = orchestrator.cancel(id).await;
    let r6: Result<(), ReportStepDoneError> = orchestrator.report_step_done(id, token).await;
    let r7: Result<(), ReportComparisonError> = orchestrator
        .report_comparison(id, token, winner, rating)
        .await;
    drop((r1, r2, r3, r4, r5, r6, r7));
}
