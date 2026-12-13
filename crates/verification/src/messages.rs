use std::fmt::Write as _;

use nar_hill_climb_core::{ActivePhase, CommitOutcome, FinishReason, OriginMessage};
use strum::VariantArray;

use crate::document::{Report, blockquote, heading};

const _: fn(&CommitOutcome) = |outcome| match outcome {
    CommitOutcome::Passed { .. } | CommitOutcome::Failed { .. } | CommitOutcome::Pruned => (),
};

pub fn render(messages: &[OriginMessage]) -> Report<String> {
    let mut out = heading("Messages to the originating thread");
    out.push_str(
        "What an agent in the originating conversation sees when a climb ends or a worker takes a long time.\n",
    );

    out.push_str("\n## When a climb ends\n");
    for &reason in FinishReason::VARIANTS {
        writeln!(out, "\n### {}\n", reason.description())?;
        if reason == FinishReason::Canceled {
            writeln!(out, "The caller receives the cancellation result directly.")?;
            continue;
        }
        for message in messages {
            if let OriginMessage::FinalSummary(summary) = message
                && summary.reason == reason
            {
                blockquote(&mut out, message.render().as_str());
            }
        }
    }

    out.push_str("\n## Inactivity\n");
    for message in messages {
        let phase = match message {
            OriginMessage::FinalSummary(_) => continue,
            OriginMessage::Inactivity(notice) => match notice.phase {
                ActivePhase::Climbing { .. } => "climbing",
                ActivePhase::Comparing { .. } => "comparing",
                ActivePhase::Merging { .. } => "merging",
            },
        };
        writeln!(out, "\n### {phase}\n")?;
        blockquote(&mut out, message.render().as_str());
    }

    Ok(out)
}
