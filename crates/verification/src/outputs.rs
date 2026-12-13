use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use nar_hill_climb::adapters::config::FileConfig;
use nar_hill_climb::app::config_inspection::ConfigInspection;
use nar_hill_climb::entrypoints::cli::help_text;
use nar_hill_climb::entrypoints::history::{
    ClimbOverview, ListClimbsOutput, RoundDetail, StatusText,
};
use nar_hill_climb::entrypoints::mcp::{STEP_RECORDED, StartClimbToolOutput, VERDICT_RECORDED};
use nar_hill_climb_core::{ClimbStatus, ClimbSummary, FinishReason};
use serde::Serialize;
use serde_json::json;
use strum::VariantArray;

use crate::document::{Report, blockquote, heading};
use crate::sample::Samples;

pub fn render(registered_tools: &BTreeSet<String>, samples: &Samples) -> Report<String> {
    let mut out = heading("Tool outputs");
    out.push_str(
        "Example replies to the agent that starts a climb and the workers that report back. The sample climbs use fictional commits, thread links and times.\n",
    );
    let mut covered = BTreeSet::new();
    let mut section = |tool: &str| {
        covered.insert(tool.to_owned());
        format!("\n## `{tool}`\n")
    };

    out.push_str(&section("start_climb"));
    write_json(&mut out, &StartClimbToolOutput::from(samples.start.clone()))?;
    let mut detached = samples.start.clone();
    detached.will_notify = false;
    write_json_subsection(
        &mut out,
        "Without an originating thread",
        &StartClimbToolOutput::from(detached),
    )?;
    out.push_str(&section("climb_config"));
    write_config_replies(&mut out)?;
    out.push_str(&section("list_climbs"));
    write_json(&mut out, &ListClimbsOutput::new(&samples.list, None))?;
    out.push_str(&section("climb_status"));
    write_status(&mut out, &samples.active)?;
    write_status(&mut out, &samples.finished)?;
    write_json_subsection(
        &mut out,
        "With `round = 1`",
        &RoundDetail::new(&samples.finished, 1)?,
    )?;
    write_json_subsection(
        &mut out,
        "Possible values of `finish_reason`",
        &FinishReason::VARIANTS,
    )?;
    out.push_str(&section("report_step_done"));
    blockquote(&mut out, STEP_RECORDED);
    out.push_str(&section("report_comparison"));
    blockquote(&mut out, VERDICT_RECORDED);
    out.push_str(&section("cancel_climb"));
    write_json(&mut out, &samples.canceled)?;

    out.push_str("\n## Terminal output\n");
    out.push_str("\n```text\n$ nar-hill-climb\n");
    for line in help_text().lines() {
        writeln!(out, "{}", line.trim_end())?;
    }
    out.push_str("```\n");
    writeln!(
        out,
        "\n```text\n$ nar-hill-climb list\n{}```",
        ListClimbsOutput::new(&samples.list, None)
    )?;
    for sample in [&samples.active, &samples.finished] {
        writeln!(
            out,
            "\n```text\n$ nar-hill-climb status {}\n{}```",
            sample.climb_id,
            StatusText(sample)
        )?;
    }
    writeln!(
        out,
        "\n```text\n$ nar-hill-climb status {} --round 1\n{}```",
        samples.finished.climb_id,
        RoundDetail::new(&samples.finished, 1)?
    )?;

    if &covered != registered_tools {
        return Err(format!(
            "TOOL_OUTPUTS tool list mismatch: documented {covered:?}, registered {registered_tools:?}"
        ).into());
    }
    Ok(out)
}

fn write_status(out: &mut String, summary: &ClimbSummary) -> Report<()> {
    let title = match summary.status {
        ClimbStatus::Climbing { .. } => "Climbing",
        ClimbStatus::Comparing { .. } => "Comparing",
        ClimbStatus::Merging { .. } => "Merging",
        ClimbStatus::Finished { .. } => "Finished",
    };
    write_json_subsection(out, title, &ClimbOverview::new(summary))
}

fn write_config_replies(out: &mut String) -> Report<()> {
    let global_path = Path::new("<global_config_path>");
    let empty = ConfigInspection::resolve((global_path, None), None, false)?;
    let global: FileConfig = serde_json::from_value(json!({
        "defaults": {
            "models": [
                {"providerInstanceId": "codex", "model": "gpt-5", "name": "gpt", "options": {"reasoningEffort": "high"}},
                {"providerInstanceId": "claudeAgent", "model": "claude-opus", "name": "opus"}
            ],
            "principles": ["principles/code-quality.md"]
        }
    }))?;
    let repo = serde_json::from_value(json!({
        "rotation": [{"climbers": ["opus", "opus"], "comparers": ["gpt"]}],
        "max_rounds": 2
    }))?;
    let defaults = ConfigInspection::resolve((global_path, Some(global.clone())), None, true)?;
    let overrides = ConfigInspection::resolve(
        (global_path, Some(global)),
        Some((Path::new("<repo_config_path>"), Some(repo))),
        true,
    )?;
    write_json_subsection(out, "Before setup", &empty)?;
    write_json_subsection(out, "Automatic rotation with two models", &defaults)?;
    write_json_subsection(
        out,
        "Project overrides the rotation and round limit",
        &overrides,
    )
}

fn write_json_subsection<T: Serialize>(out: &mut String, title: &str, value: &T) -> Report<()> {
    writeln!(out, "\n### {title}")?;
    write_json(out, value)
}

fn write_json<T: Serialize>(out: &mut String, value: &T) -> Report<()> {
    writeln!(
        out,
        "\n```json\n{}\n```",
        serde_json::to_string_pretty(value)?
    )?;
    Ok(())
}
