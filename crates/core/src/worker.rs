use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::AgentTarget;
use crate::id::{BookmarkName, ClimbId, CommitId, StepToken};
use crate::nonempty::NonEmpty;
use crate::scale::Gap;

#[derive(
    strum::Display, strum::VariantArray, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum WorkerRole {
    Climber,
    Comparer,
    Merger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadPlacement {
    Repository,
    Scratch,
}

impl ThreadPlacement {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Repository => "repository",
            Self::Scratch => "scratch",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PromptContext<'a> {
    pub climb_id: &'a ClimbId,
    pub principles: &'a NonEmpty<String>,
    pub scope: Option<&'a str>,
    pub round: usize,
    pub worker: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerSpec {
    Climber {
        workspace: PathBuf,
        starting_commit: CommitId,
    },
    Comparer {
        path_a: PathBuf,
        path_b: PathBuf,
    },
    Merger {
        workspace: PathBuf,
        starting_commit: CommitId,
        winning_commits: Vec<CommitId>,
        bookmark: BookmarkName,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerRequest {
    role: WorkerRole,
    placement: ThreadPlacement,
    title: String,
    prompt: String,
    target: AgentTarget,
}

impl WorkerRequest {
    #[must_use]
    pub const fn role(&self) -> WorkerRole {
        self.role
    }

    #[must_use]
    pub const fn placement(&self) -> ThreadPlacement {
        self.placement
    }

    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    #[must_use]
    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    #[must_use]
    pub const fn target(&self) -> &AgentTarget {
        &self.target
    }
}

impl WorkerSpec {
    #[must_use]
    pub const fn role(&self) -> WorkerRole {
        match self {
            Self::Climber { .. } => WorkerRole::Climber,
            Self::Comparer { .. } => WorkerRole::Comparer,
            Self::Merger { .. } => WorkerRole::Merger,
        }
    }

    #[must_use]
    pub fn build_request(
        &self,
        ctx: PromptContext<'_>,
        token: &StepToken,
        target: AgentTarget,
    ) -> WorkerRequest {
        let PromptContext {
            climb_id,
            principles,
            scope,
            round,
            worker,
        } = ctx;
        let principles = principles
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        match self {
            Self::Climber {
                workspace,
                starting_commit,
            } => WorkerRequest {
                role: WorkerRole::Climber,
                placement: ThreadPlacement::Repository,
                title: format!("Round {round} · Climber {worker} · {}", target.name()),
                prompt: render_climb_prompt(
                    &scoped_path(workspace, scope).to_string_lossy(),
                    &principles,
                    starting_commit,
                    climb_id,
                    token,
                ),
                target,
            },
            Self::Comparer { path_a, path_b } => WorkerRequest {
                role: WorkerRole::Comparer,
                placement: ThreadPlacement::Scratch,
                title: format!("Blind comparison {worker} · {}", target.name()),
                prompt: render_compare_prompt(
                    &scoped_path(path_a, scope).to_string_lossy(),
                    &scoped_path(path_b, scope).to_string_lossy(),
                    &principles,
                    climb_id,
                    token,
                ),
                target,
            },
            Self::Merger {
                workspace,
                starting_commit,
                winning_commits,
                bookmark,
            } => WorkerRequest {
                role: WorkerRole::Merger,
                placement: ThreadPlacement::Repository,
                title: format!("Round {round} · Merger · {}", target.name()),
                prompt: render_merge_prompt(
                    &workspace.to_string_lossy(),
                    starting_commit,
                    winning_commits,
                    bookmark,
                    climb_id,
                    token,
                ),
                target,
            },
        }
    }
}

#[must_use]
pub fn scoped_path(root: &Path, target_path: Option<&str>) -> PathBuf {
    match target_path {
        Some(rel) if !rel.trim().is_empty() => root.join(rel),
        _ => root.to_path_buf(),
    }
}

fn render_climb_prompt(
    target_path: &str,
    principles: &str,
    starting_commit: &CommitId,
    climb_id: &ClimbId,
    step_token: &StepToken,
) -> String {
    format!(
        "\
Work in `{target_path}` and run all file edits, checks, and `jj` commands inside that directory. Climb the code there by these principles: {principles}.

There is something here to improve, and your job is to find it.

Make as many changes as you can, each in its own jj commit. Aim for the changes with the highest impact, and avoid anything that would only be a sliver or that you would have to stretch a principle to justify.

Each change is judged on its own, against its parent. If a change gets thrown out, everything stacked on it goes too. So if a change does not depend on an earlier commit, do not stack it on that commit. Your working copy `@` starts as a fresh commit on top of `{starting_commit}`; describe it when done, and start each next change with `jj new <parent>` where `<parent>` is either `{starting_commit}` or an earlier commit of yours that this one depends on. Your changes end up forming a tree rooted at `{starting_commit}`.

Make sure every commit has a short description (`jj describe -m \"...\"`), passes existing checks, and leaves no empty trailing commit if you made changes.

When you are finished with all of your changes, call the MCP tool `report_step_done` with:
- `climb_id`: \"{climb_id}\"
- `step_token`: \"{step_token}\""
    )
}

fn render_compare_prompt(
    path_a: &str,
    path_b: &str,
    principles: &str,
    climb_id: &ClimbId,
    step_token: &StepToken,
) -> String {
    let scale_lines = Gap::instructions();
    format!(
        "\
This is an eye exam. \"Better with one, or two?\" You look through two lenses and say which one shows you more clearly, and by how much. Picking the next lens and deciding when the exam is over belong to someone else.

The two lenses are two versions of the same work:
- A is in {path_a}
- B is in {path_b}

Judge them by these principles: {principles}.

Each principle describes the biggest change it could make. Measure the gap between A and B against that, not against how different they look. Pick the gap name from this scale:
{scale_lines}

Submit your verdict by calling the MCP tool `report_comparison` with:
- `climb_id`: \"{climb_id}\"
- `step_token`: \"{step_token}\"
- `winner`: \"A\" or \"B\"
- `gap`: one of the gap names listed above

Do not modify either folder. Call `report_comparison` once and stop."
    )
}

fn render_merge_prompt(
    workspace_path: &str,
    starting_commit: &CommitId,
    winning_commits: &[CommitId],
    bookmark: &BookmarkName,
    climb_id: &ClimbId,
    step_token: &StepToken,
) -> String {
    let winning_commits = winning_commits
        .iter()
        .map(CommitId::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "\
Each of these jj changes won a blind comparison against the change it was built on: {winning_commits}.

Together they branch out from starting commit `{starting_commit}`. Work in `{workspace_path}` (run all edits, checks, and `jj` commands inside that directory) and bring every one of those winning changes into one clean linear line on top of `{starting_commit}` that passes the repository's checks, with jj bookmark `{bookmark}` pointing at the final commit.

Do not add unrelated refactors or extra features beyond resolving conflicts and keeping checks green.

When the bookmark `{bookmark}` is in place and checks pass, call the MCP tool `report_step_done` with:
- `climb_id`: \"{climb_id}\"
- `step_token`: \"{step_token}\""
    )
}
