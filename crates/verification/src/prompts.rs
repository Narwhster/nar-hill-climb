use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use nar_hill_climb_core::{
    AgentTarget, ModelId, NonEmpty, PromptContext, ProviderInstanceId, WorkerRole, WorkerSpec,
};
use strum::VariantArray;

use crate::document::{Report, blockquote, heading};
use crate::main_helpers::{bookmark, climb_id, commit_id, step_token};

pub fn render() -> Report<String> {
    let mut out = heading("Worker prompts");
    out.push_str(
        "Built-in worker instructions produced directly by `WorkerSpec::build_request` (the only constructor of `WorkerRequest`).\n",
    );

    let climb = climb_id(0x1111_2222);
    let principles = NonEmpty::from_one("<principles>".to_owned());
    let ctx = PromptContext {
        climb_id: &climb,
        principles: &principles,
        scope: None,
        round: 1,
        worker: 1,
    };
    let token = step_token(0xaaaa_bbbb_cccc_dddd_1111_2222_3333_4444);
    let target = AgentTarget {
        provider_instance_id: ProviderInstanceId::parse("<provider>")?,
        model: ModelId::parse("<model>")?,
        options: BTreeMap::new(),
        name: None,
        family: None,
    };

    for &role in WorkerRole::VARIANTS {
        let spec = match role {
            WorkerRole::Climber => WorkerSpec::Climber {
                workspace: PathBuf::from("<workspace>"),
                starting_commit: commit_id(0x1000_0001),
            },
            WorkerRole::Comparer => WorkerSpec::Comparer {
                path_a: PathBuf::from("<lens_a>"),
                path_b: PathBuf::from("<lens_b>"),
            },
            WorkerRole::Merger => WorkerSpec::Merger {
                workspace: PathBuf::from("<workspace>"),
                starting_commit: commit_id(0x1000_0001),
                winning_commits: vec![commit_id(0x2000_0001), commit_id(0x2000_0002)],
                bookmark: bookmark(0x1111_2222),
            },
        };

        let title_heading = match &spec {
            WorkerSpec::Climber { .. } => "Climber",
            WorkerSpec::Comparer { .. } => "Comparer",
            WorkerSpec::Merger { .. } => "Merger",
        };

        let request = spec.build_request(ctx, &token, target.clone());
        writeln!(
            out,
            "\n## {title_heading}\n\n- Title: `{}`\n- Placement: `{}`\n",
            request.title(),
            request.placement().as_str(),
        )?;
        blockquote(&mut out, request.prompt());
    }

    Ok(out)
}
