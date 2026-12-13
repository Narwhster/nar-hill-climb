use std::collections::VecDeque;

use nar_hill_climb::adapters::config::{PartialClimbConfig, resolve_settings};
use nar_hill_climb::adapters::store::ClimbStore;
use nar_hill_climb::app::orchestrator::{Orchestrator, StartClimbOutput};
use nar_hill_climb::infra::paths::AppPaths;
use nar_hill_climb_core::{
    Action, ClimbSession, ClimbSummary, ClimberLaunch, CommitId, CommitNode, CommitTree,
    FinishedClimbSummary, Gap, IdSource, Lens, OriginMessage, OriginThread, StepToken,
    UnixTimestamp, WorkspaceName,
};
use serde_json::json;

use crate::document::Report;
use crate::main_helpers::{bookmark, climb_id, commit_id, step_token, thread_id};

pub struct Samples {
    pub start: StartClimbOutput,
    pub list: Vec<ClimbSummary>,
    pub active: ClimbSummary,
    pub finished: ClimbSummary,
    pub canceled: FinishedClimbSummary,
    pub messages: Vec<OriginMessage>,
}

pub fn collect() -> Report<Samples> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let paths = AppPaths {
        config_file: root.join("config.toml"),
        climbs_dir: root.join("climbs"),
        oauth_file: root.join("oauth.json"),
        workspaces_dir: root.join("workspaces"),
        comparisons_dir: root.join("comparisons"),
    };
    let store = ClimbStore::new(paths.clone());
    let app = Orchestrator::new(paths.clone(), None, None);
    let mut messages = Vec::new();

    let mut climbing = Run::start(&paths, 0x1111_2222, 1_700_000_000)?;
    let start = StartClimbOutput::from_session(&climbing.session);
    climbing.save(&store)?;
    let active = app.status(&start.climb_id)?;
    messages.push(climbing.check_in()?);

    let mut empty = climbing.clone();
    empty.submit(Vec::new())?;
    messages.push(empty.notification()?);
    let (failure, _) = climbing.session.clone().fail(
        climbing.now(),
        "Could not start a comparer. T3 Code stopped responding.".into(),
    )?;
    messages.push(OriginMessage::FinalSummary(failure));
    let (canceled, _) = climbing
        .session
        .cancel(climbing.now().saturating_add_secs(1))?;

    let mut comparing = Run::start(&paths, 0x2222_3333, 1_699_999_960)?;
    comparing.submit(candidates())?;
    comparing.save(&store)?;
    messages.push(comparing.check_in()?);

    let mut rejected = comparing.clone();
    rejected.vote(&[])?;
    messages.push(rejected.notification()?);
    comparing.vote(&[commit_id(0x2000_0001)])?;
    comparing.land()?;
    messages.push(comparing.notification()?);

    let mut merging = Run::start(&paths, 0x3333_4444, 1_699_999_920)?;
    merging.submit(candidates())?;
    let winners = [commit_id(0x2000_0001), commit_id(0x2000_0002)];
    merging.vote(&winners)?;
    merging.save(&store)?;
    messages.push(merging.check_in()?);

    let mut merged = Run::start(&paths, 0x4444_5555, 1_699_999_880)?;
    merged.submit(candidates())?;
    merged.vote(&winners)?;
    merged.land()?;
    merged.save(&store)?;
    let finished = app.status(&merged.session.climb_id)?;
    messages.push(merged.notification()?);

    Ok(Samples {
        start,
        list: app.list()?,
        active,
        finished,
        canceled,
        messages,
    })
}

fn candidates() -> Vec<CommitNode> {
    let root = 0x1000_0001;
    [
        (0x2000_0001, root, "Extract shared config parser"),
        (0x2000_0002, root, "Simplify retry loop"),
        (0x2000_0003, root, "Inline helper function"),
        (0x2000_0004, 0x2000_0003, "Rename helper variables"),
    ]
    .into_iter()
    .map(|(id, parent, description)| CommitNode {
        id: commit_id(id),
        parent: commit_id(parent),
        description: description.into(),
    })
    .collect()
}

#[derive(Clone)]
struct Run {
    session: ClimbSession,
    ids: Ids,
    pending: VecDeque<Action>,
}

impl Run {
    fn start(paths: &AppPaths, seed: u32, now: i64) -> Report<Self> {
        let overrides: PartialClimbConfig = serde_json::from_value(json!({
            "principles": ["principles.md"],
            "models": [
                {"providerInstanceId": "codex", "model": "gpt-5"},
                {"providerInstanceId": "claudeAgent", "model": "claude-opus"}
            ],
            "max_rounds": 1
        }))?;
        let (_, settings) = resolve_settings(
            paths,
            std::path::Path::new("<repository>"),
            None,
            bookmark(seed),
            overrides,
        )?;
        let mut ids = Ids(seed);
        let (session, launches) = ClimbSession::start(
            climb_id(seed),
            settings,
            commit_id(0x1000_0001),
            Some(OriginThread {
                thread_id: thread_id(0x1000_0001),
                environment_id: None,
            }),
            UnixTimestamp::from_unix_secs(now),
            &mut ids,
        );
        let mut run = Self {
            session,
            ids,
            pending: VecDeque::new(),
        };
        run.receive(launches.into_iter().map(Action::from).collect())?;
        Ok(run)
    }

    fn now(&self) -> UnixTimestamp {
        self.session.last_activity_at_unix_secs
    }

    fn receive(&mut self, actions: Vec<Action>) -> Report<()> {
        for action in actions {
            match &action {
                Action::LaunchClimber(ClimberLaunch { token, .. })
                | Action::LaunchComparer { token, .. }
                | Action::LaunchMerger { token, .. } => {
                    let id = thread_id(self.ids.next());
                    self.session
                        .record_launched(token, id.clone(), Some(format!("<{id}>")))?;
                }
                Action::LandSingleWinner { .. } | Action::NotifyOrigin(_) => {}
                Action::ArchiveThread { .. } | Action::Cleanup(_) => continue,
            }
            self.pending.push_back(action);
        }
        Ok(())
    }

    fn submit(&mut self, changes: Vec<CommitNode>) -> Report<()> {
        let Some(Action::LaunchClimber(ClimberLaunch {
            token,
            starting_commit,
            ..
        })) = self.pending.pop_front()
        else {
            return Err("expected a climber to submit the example changes".into());
        };
        let tree = CommitTree::new(starting_commit, changes)?;
        let actions = self.session.report_climber_done(
            &token,
            tree,
            self.now().saturating_add_secs(1),
            &mut self.ids,
        )?;
        self.receive(actions)
    }

    fn vote(&mut self, preferred: &[CommitId]) -> Report<()> {
        while let Some(Action::LaunchComparer {
            token,
            child_commit,
            assignment,
            ..
        }) = self.pending.front()
        {
            let child = preferred.contains(child_commit);
            let winner = if assignment.a_is_child == child {
                Lens::A
            } else {
                Lens::B
            };
            let gap = if child { Gap::RealPiece } else { Gap::Sliver };
            let actions = self.session.report_comparison(
                token,
                winner,
                gap,
                self.now().saturating_add_secs(1),
                &mut self.ids,
            )?;
            self.pending.pop_front();
            self.receive(actions)?;
        }
        Ok(())
    }

    fn land(&mut self) -> Report<()> {
        let (token, commit) = match self.pending.pop_front() {
            Some(Action::LandSingleWinner {
                token,
                winning_commit,
                ..
            }) => (token, winning_commit),
            Some(Action::LaunchMerger { token, .. }) => (token, commit_id(0x3000_0001)),
            other => return Err(format!("expected a landing action, got {other:?}").into()),
        };
        let actions = self.session.report_merger_done(
            &token,
            commit,
            self.now().saturating_add_secs(1),
            &mut self.ids,
        )?;
        self.receive(actions)
    }

    fn check_in(&self) -> Report<OriginMessage> {
        let mut idle = self.session.clone();
        let due = idle
            .inactivity_deadline()
            .ok_or("missing inactivity deadline")?;
        Ok(OriginMessage::Inactivity(
            idle.take_due_check_in(due).ok_or("missing check-in")?,
        ))
    }

    fn notification(self) -> Report<OriginMessage> {
        self.pending
            .into_iter()
            .find_map(notification)
            .ok_or_else(|| "missing final notification".into())
    }

    fn save(&self, store: &ClimbStore) -> Report<()> {
        store.lock(&self.session.climb_id)?.write(&self.session)?;
        Ok(())
    }
}

fn notification(action: Action) -> Option<OriginMessage> {
    if let Action::NotifyOrigin(summary) = action {
        Some(OriginMessage::FinalSummary(summary))
    } else {
        None
    }
}

#[derive(Clone)]
struct Ids(u32);

impl Ids {
    fn next(&mut self) -> u32 {
        self.0 += 1;
        self.0
    }
}

impl IdSource for Ids {
    fn next_step_token(&mut self) -> StepToken {
        step_token(u128::from(self.next()))
    }

    fn next_workspace_name(&mut self) -> WorkspaceName {
        WorkspaceName::from_seed(u128::from(self.next()) << 96)
    }

    fn flip_a_is_child(&mut self) -> bool {
        true
    }
}
