use crate::engine::{ActivePhase, FinalSummary, FinishReason, InactivityNotice};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadMessage(String);

impl ThreadMessage {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginMessage {
    FinalSummary(FinalSummary),
    Inactivity(InactivityNotice),
}

impl OriginMessage {
    #[must_use]
    pub fn render(&self) -> ThreadMessage {
        ThreadMessage(match self {
            Self::FinalSummary(summary) => format_final_report(summary),
            Self::Inactivity(notice) => format_inactivity_message(notice),
        })
    }
}

fn count(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn format_final_report(summary: &FinalSummary) -> String {
    let round = summary.round;
    let reason = match summary.reason {
        FinishReason::NoCommitsProduced => format!(
            "The hill climb ended in round {round} because the climbers proposed no changes."
        ),
        FinishReason::NothingKept => {
            format!("The hill climb ended in round {round} because no changes passed comparison.")
        }
        FinishReason::PassRatioBelowThreshold => {
            format!(
                "The hill climb stopped after round {round}. Only {} of {} changes passed in that round, below the {} needed to continue.",
                summary.last_passed,
                summary.last_judged,
                summary.min_pass_ratio.percentage()
            )
        }
        FinishReason::MaxRoundsReached => format!(
            "The hill climb reached its limit of {}.",
            count(round, "round")
        ),
        FinishReason::Failed => format!(
            "The hill climb failed in round {round}. {}",
            summary.failure.as_deref().unwrap_or_default()
        ),
        FinishReason::Canceled => format!("The hill climb was canceled in round {round}."),
    };
    let result = if summary.kept == 0 {
        "There’s no new bookmark.".to_owned()
    } else {
        format!(
            "Kept {} on `{}` at `{}`.",
            count(summary.kept, "change"),
            summary.bookmark,
            summary.final_commit
        )
    };
    format!(
        "{reason} {result}\n\n\
         If the user hasn’t seen the result, share what matters for their request. Use `climb_status` with `{}` to see the changes. Add `round` for votes and archived threads.",
        summary.climb_id
    )
}

fn format_inactivity_message(notice: &InactivityNotice) -> String {
    let (round, activity) = match notice.phase {
        ActivePhase::Climbing {
            round,
            active_climbers,
        } => (round, count(active_climbers, "climber")),
        ActivePhase::Comparing {
            round,
            active_comparisons,
        } => (round, count(active_comparisons, "comparison")),
        ActivePhase::Merging { round } => (round, "the merger".into()),
    };
    let minutes = notice.timeout_minutes.get();
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    format!(
        "Round {round} is waiting on {activity}. No worker has reported back in {minutes} {unit}. \
         Use `climb_status` with `{}` to check the active threads. Tell the user if any need attention.",
        notice.climb_id
    )
}
