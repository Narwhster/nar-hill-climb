use nar_hill_climb_core::{
    AgentTarget, BookmarkName, ClimbId, ClimbStatus, ClimbSummary, CommitId, CommitOutcome,
    CommitVerdict, CommitVote, FinishReason, Gap, RoundSummary, ThreadId, ThreadRecord,
    UnitInterval, WorkerRole,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::path::Path;

#[derive(Serialize)]
pub struct ClimbListItem<'a> {
    pub repo_path: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<&'a str>,
    pub climb_id: &'a ClimbId,
    #[serde(flatten)]
    pub status: ClimbStatus,
    pub round: usize,
    pub kept: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<&'a BookmarkName>,
    pub last_activity: String,
}

impl<'a> From<&'a ClimbSummary> for ClimbListItem<'a> {
    fn from(summary: &'a ClimbSummary) -> Self {
        Self {
            repo_path: &summary.repo_path,
            target_path: summary.target_path.as_deref(),
            climb_id: &summary.climb_id,
            status: summary.status,
            round: summary.round,
            kept: summary.kept(),
            bookmark: summary.bookmark.as_ref(),
            last_activity: jiff::Timestamp::from_second(
                summary.last_activity_at_unix_secs.as_unix_secs(),
            )
            .map_or_else(|_| "unknown".to_owned(), |t| t.to_string()),
        }
    }
}

#[derive(Serialize)]
pub struct ListClimbsOutput<'a> {
    pub climbs: Vec<ClimbListItem<'a>>,
}

impl<'a> ListClimbsOutput<'a> {
    #[must_use]
    pub fn new(summaries: &'a [ClimbSummary], repo: Option<&Path>) -> Self {
        let filter = repo.map(|path| path.canonicalize().unwrap_or_else(|_| path.to_owned()));
        let climbs = summaries
            .iter()
            .filter(|summary| {
                filter
                    .as_ref()
                    .is_none_or(|path| path == Path::new(&summary.repo_path))
            })
            .map(ClimbListItem::from)
            .collect();
        Self { climbs }
    }
}

impl Display for ListClimbsOutput<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.climbs.is_empty() {
            return writeln!(f, "No saved climbs.");
        }
        for climb in &self.climbs {
            write!(
                f,
                "{}  {}  {}",
                climb.last_activity, climb.climb_id, climb.repo_path
            )?;
            if let Some(target) = climb.target_path {
                write!(f, " · {target}")?;
            }
            write!(f, "  {} kept  ", climb.kept)?;
            if let Some(reason) = climb.status.finish_reason() {
                writeln!(f, "{}", reason.description())?;
            } else {
                writeln!(f, "{} in round {}", climb.status.phase_str(), climb.round)?;
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct ClimbOverview<'a> {
    #[serde(flatten)]
    climb: ClimbListItem<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<&'a str>,
    starting_commit: &'a CommitId,
    current_commit: &'a CommitId,
    principles: &'a [String],
    min_pass_ratio: UnitInterval,
    max_rounds: usize,
    max_concurrency: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    completed_rounds: Vec<RoundOverview<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    active_threads: Vec<&'a ThreadRecord>,
}

impl<'a> ClimbOverview<'a> {
    #[must_use]
    pub fn new(summary: &'a ClimbSummary) -> Self {
        Self {
            climb: summary.into(),
            failure: summary.failure.as_deref(),
            starting_commit: &summary.starting_commit,
            current_commit: &summary.current_commit,
            principles: &summary.principles,
            min_pass_ratio: summary.min_pass_ratio,
            max_rounds: summary.max_rounds,
            max_concurrency: summary.max_concurrency,
            completed_rounds: summary
                .completed_rounds
                .iter()
                .map(RoundOverview::from)
                .collect(),
            active_threads: summary
                .threads
                .iter()
                .filter(|thread| thread.active)
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct RoundOverview<'a> {
    round: usize,
    climbers: &'a [String],
    judged_count: usize,
    passed_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    kept: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    discarded: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<&'a str>,
}

impl<'a> From<&'a RoundSummary> for RoundOverview<'a> {
    fn from(round: &'a RoundSummary) -> Self {
        let mut overview = Self {
            round: round.round,
            climbers: &round.climbers,
            judged_count: round.judged_count,
            passed_count: round.passed_count,
            kept: Vec::new(),
            discarded: Vec::new(),
            skipped: Vec::new(),
        };
        for change in &round.commits {
            let group = match &change.outcome {
                CommitOutcome::Passed { .. } => &mut overview.kept,
                CommitOutcome::Failed { .. } => &mut overview.discarded,
                CommitOutcome::Pruned => &mut overview.skipped,
            };
            group.push(if change.description.is_empty() {
                change.commit_id.as_str()
            } else {
                &change.description
            });
        }
        overview
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Round {requested} is outside this climb. Choose a round from 1 to {latest}.")]
pub struct UnknownRound {
    pub requested: usize,
    pub latest: usize,
}

#[derive(Serialize)]
pub struct RoundDetail<'a> {
    climb_id: &'a ClimbId,
    round: usize,
    #[serde(flatten)]
    result: Option<RoundResult<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    models: Vec<&'a AgentTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'static str>,
    threads: Vec<&'a ThreadRecord>,
}

#[derive(Serialize)]
struct RoundResult<'a> {
    climbers: &'a [String],
    judged_count: usize,
    passed_count: usize,
    resulting_commit: &'a CommitId,
    changes: Vec<Change<'a>>,
}

#[derive(Serialize)]
struct Change<'a> {
    commit_id: &'a CommitId,
    description: &'a str,
    #[serde(serialize_with = "outcome_label")]
    outcome: &'a CommitOutcome,
    parent_commit: &'a CommitId,
    climber_thread_id: &'a ThreadId,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    votes: Vec<Vote<'a>>,
}

fn outcome_label<S: serde::Serializer>(
    outcome: &CommitOutcome,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(outcome.label())
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Preference {
    Change,
    Parent,
    Neither,
}

#[derive(Serialize)]
struct Vote<'a> {
    comparer: &'a str,
    preferred: Preference,
    gap: Gap,
    counts_for_change: bool,
    thread_id: &'a ThreadId,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<&'a str>,
}

impl<'a> Vote<'a> {
    fn new(vote: &'a CommitVote, thread: Option<&'a ThreadRecord>) -> Self {
        Self {
            comparer: &vote.comparer,
            preferred: if vote.gap == Gap::None {
                Preference::Neither
            } else if vote.child_won {
                Preference::Change
            } else {
                Preference::Parent
            },
            gap: vote.gap,
            counts_for_change: vote.counts_for_change(),
            thread_id: &vote.thread_id,
            link: thread.and_then(|t| t.link.as_deref()),
        }
    }
}

impl<'a> Change<'a> {
    fn new(
        change: &'a CommitVerdict,
        threads: &mut BTreeMap<&'a ThreadId, &'a ThreadRecord>,
    ) -> Self {
        let votes = change
            .outcome
            .votes()
            .iter()
            .map(|vote| {
                let thread = threads.remove(&vote.thread_id);
                Vote::new(vote, thread)
            })
            .collect();
        Self {
            commit_id: &change.commit_id,
            description: &change.description,
            outcome: &change.outcome,
            parent_commit: &change.parent_commit,
            climber_thread_id: &change.climber_thread_id,
            votes,
        }
    }
}

impl<'a> RoundDetail<'a> {
    pub fn new(summary: &'a ClimbSummary, requested: usize) -> Result<Self, UnknownRound> {
        if !(1..=summary.round).contains(&requested) {
            return Err(UnknownRound {
                requested,
                latest: summary.round,
            });
        }
        let result = summary
            .completed_rounds
            .iter()
            .find(|r| r.round == requested);
        let note = match result {
            None if summary.status.finish_reason().is_some() => {
                Some("The climb stopped before this round finished.")
            }
            None => {
                Some("The round is still running. Verdicts will be available when it finishes.")
            }
            Some(_) => None,
        };
        let mut models = Vec::new();
        let round = summary.rotation.at(requested);
        for model in round.climbers.iter().chain(round.comparers.iter()) {
            if !models.contains(&model) {
                models.push(model);
            }
        }
        let threads_for_round = summary.threads.iter().filter(|t| t.round == requested);
        let mut by_id = threads_for_round
            .clone()
            .map(|t| (&t.thread_id, t))
            .collect();
        let result = result.map(|round| RoundResult {
            climbers: &round.climbers,
            judged_count: round.judged_count,
            passed_count: round.passed_count,
            resulting_commit: &round.resulting_commit,
            changes: round
                .commits
                .iter()
                .map(|change| Change::new(change, &mut by_id))
                .collect(),
        });
        Ok(Self {
            climb_id: &summary.climb_id,
            models,
            result,
            round: requested,
            note,
            threads: threads_for_round
                .filter(|t| by_id.contains_key(&t.thread_id))
                .collect(),
        })
    }
}

pub struct StatusText<'a>(pub &'a ClimbSummary);

impl Display for StatusText<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let summary = self.0;
        write!(f, "{}  {}", summary.climb_id, summary.repo_path)?;
        if let Some(target) = &summary.target_path {
            write!(f, "  ·  {target}")?;
        }
        writeln!(f)?;
        match summary.status.finish_reason() {
            Some(FinishReason::Canceled) => writeln!(
                f,
                "Canceled during round {} · {} kept",
                summary.round,
                summary.kept()
            )?,
            Some(FinishReason::Failed) => writeln!(
                f,
                "Failed during round {} · {} kept",
                summary.round,
                summary.kept()
            )?,
            Some(reason) => {
                let rounds = summary.completed_rounds.len();
                let plural = if rounds == 1 { "" } else { "s" };
                write!(
                    f,
                    "Finished · {rounds} round{plural} · {} kept · {}",
                    summary.kept(),
                    reason.description()
                )?;
                if reason == FinishReason::PassRatioBelowThreshold {
                    write!(f, " ({})", summary.min_pass_ratio.percentage())?;
                }
                writeln!(f)?;
            }
            None => {
                write!(f, "Round {}", summary.round)?;
                if summary.max_rounds > 0 {
                    write!(f, " of {}", summary.max_rounds)?;
                }
                writeln!(f, " · {}", summary.status.phase_str())?;
                for thread in summary.threads.iter().filter(|t| t.active) {
                    writeln!(f, "  {}  {}  {}", thread.role, thread.label, link(thread))?;
                }
            }
        }
        if let Some(problem) = &summary.failure {
            writeln!(f, "{problem}")?;
        }
        if let Some(bookmark) = &summary.bookmark {
            writeln!(
                f,
                "Result  {bookmark}  {:.12}",
                summary.current_commit.as_str()
            )?;
            writeln!(
                f,
                "Review  jj diff --from {} --to {}",
                summary.starting_commit, summary.current_commit
            )?;
        }
        for round in &summary.completed_rounds {
            writeln!(f)?;
            print_round(
                f,
                round.round,
                &round.climbers,
                round.passed_count,
                round.judged_count,
            )?;
            for change in &round.commits {
                print_change(
                    f,
                    change.outcome.label(),
                    &change.commit_id,
                    &change.description,
                )?;
                writeln!(f)?;
            }
        }
        if !summary.threads.is_empty() {
            let round = summary
                .completed_rounds
                .last()
                .map_or(summary.round, |r| r.round);
            writeln!(f, "\nAdd `--round {round}` for votes and thread links.")?;
        }
        Ok(())
    }
}

impl Display for RoundDetail<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let multiple = self
            .result
            .as_ref()
            .is_some_and(|round| round.climbers.len() > 1);
        if let Some(round) = &self.result {
            print_round(
                f,
                self.round,
                round.climbers,
                round.passed_count,
                round.judged_count,
            )?;
            for change in &round.changes {
                print_change(
                    f,
                    change.outcome.label(),
                    change.commit_id,
                    change.description,
                )?;
                if multiple
                    && let Some(index) = self
                        .threads
                        .iter()
                        .filter(|t| t.role == WorkerRole::Climber)
                        .position(|t| &t.thread_id == change.climber_thread_id)
                {
                    write!(f, "  (climber {})", index + 1)?;
                }
                writeln!(f)?;
                if change.outcome.is_pruned() {
                    writeln!(f, "    Depends on {:.8}", change.parent_commit.as_str())?;
                }
                for vote in &change.votes {
                    writeln!(f, "    {vote}")?;
                }
            }
        } else {
            writeln!(f, "Round {}", self.round)?;
        }
        if let Some(note) = self.note {
            writeln!(f, "{note}")?;
        }
        for model in &self.models {
            if let Some(name) = &model.name {
                writeln!(
                    f,
                    "  {name}  {}/{}",
                    model.provider_instance_id, model.model
                )?;
            }
        }
        let mut climber = 0;
        for thread in &self.threads {
            write!(f, "  {}", thread.role)?;
            if thread.role == WorkerRole::Climber && multiple {
                climber += 1;
                write!(f, " {climber}")?;
            }
            writeln!(f, "  {}  {}", thread.label, link(thread))?;
        }
        Ok(())
    }
}

fn link(thread: &ThreadRecord) -> &str {
    thread
        .link
        .as_deref()
        .unwrap_or_else(|| thread.thread_id.as_str())
}

fn print_round(
    f: &mut Formatter<'_>,
    round: usize,
    climbers: &[String],
    kept: usize,
    judged: usize,
) -> fmt::Result {
    write!(f, "Round {round} · {} · ", climbers.join(", "))?;
    if judged == 0 {
        writeln!(f, "no changes proposed")
    } else {
        writeln!(f, "kept {kept} of {judged} judged")
    }
}

fn print_change(
    f: &mut Formatter<'_>,
    outcome: &str,
    id: &CommitId,
    description: &str,
) -> fmt::Result {
    write!(f, "  {outcome:<10} {:.8}  {description}", id.as_str())
}

impl Display for Vote<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}  ", self.comparer)?;
        match self.preferred {
            Preference::Neither => write!(f, "no preference")?,
            Preference::Change => {
                write!(
                    f,
                    "preferred the change · {}",
                    self.gap.to_string().replace('_', " ")
                )?;
                if !self.counts_for_change {
                    write!(f, " (below the cutoff)")?;
                }
            }
            Preference::Parent => {
                write!(
                    f,
                    "preferred the parent · {}",
                    self.gap.to_string().replace('_', " ")
                )?;
            }
        }
        write!(
            f,
            "  {}",
            self.link.unwrap_or_else(|| self.thread_id.as_str())
        )
    }
}
