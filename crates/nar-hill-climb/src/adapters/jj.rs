use crate::diagnostics::Warning;
use nar_hill_climb_core::{
    BookmarkName, CommitId, CommitNode, CommitTree, CommitTreeError, InvalidIdentifier,
    WorkspaceName,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub const DEFAULT_JJ_BIN: &str = "jj";

#[derive(Debug, thiserror::Error)]
pub enum JjError {
    #[error("Choose a single starting revision. `{revision}` selected {count} commits.")]
    Revision { revision: String, count: usize },
    #[error("Choose a new bookmark name. `{bookmark}` already exists.")]
    BookmarkInUse { bookmark: BookmarkName },
    #[error("Use a bookmark name such as `hill-climb/parser`. Received `{bookmark}`.")]
    InvalidBookmark { bookmark: BookmarkName },
    #[error("Could not run `{bin}` in `{cwd}` ({detail})")]
    Spawn {
        bin: String,
        cwd: PathBuf,
        detail: String,
    },
    #[error("`{bin} {args}` failed ({status}).\n{output}")]
    Command {
        bin: String,
        args: String,
        status: String,
        output: String,
    },
    #[error("jj returned an invalid identifier. {0}")]
    EmptyOutput(#[from] InvalidIdentifier),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, thiserror::Error)]
pub enum ReadClimberTreeError {
    #[error(transparent)]
    Jj(#[from] JjError),
    #[error(transparent)]
    CommitTree(#[from] CommitTreeError),
}

#[derive(Debug, thiserror::Error)]
pub enum LandWinnerError {
    #[error(
        "Could not find the winning commit `{winning_commit}`. Check the repository history with `jj op log`."
    )]
    MissingWinner { winning_commit: CommitId },
    #[error(
        "Could not find the result of rebasing `{winning_commit}` onto `{starting_commit}`. Check the repository history with `jj op log`."
    )]
    MissingRebase {
        winning_commit: CommitId,
        starting_commit: CommitId,
    },
    #[error(transparent)]
    Jj(#[from] JjError),
}

#[derive(Debug, thiserror::Error)]
pub enum ResolveBookmarkError {
    #[error(
        "Point `{bookmark}` at one merged commit above the starting revision, then call `report_step_done` again."
    )]
    MissingBookmark { bookmark: BookmarkName },
    #[error(transparent)]
    Jj(#[from] JjError),
}

#[derive(Debug, thiserror::Error)]
pub enum JjVersionError {
    #[error(
        "Could not run `{bin}` ({detail}). Install jj or set `jj_bin` under [installation] in your global config."
    )]
    Spawn { bin: String, detail: String },
    #[error("`{bin} --version` failed ({status}): {stderr}")]
    Failed {
        bin: String,
        status: String,
        stderr: String,
    },
}

#[derive(Debug)]
pub struct JjRepo {
    path: PathBuf,
    jj_bin: String,
}

impl JjRepo {
    #[must_use]
    pub fn new(path: PathBuf, jj_bin: Option<String>) -> Self {
        Self {
            path,
            jj_bin: jj_bin.unwrap_or_else(|| DEFAULT_JJ_BIN.to_owned()),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    async fn run(&self, cwd: &Path, args: &[&str]) -> Result<String, JjError> {
        let output = Command::new(&self.jj_bin)
            .current_dir(cwd)
            .arg("--no-pager")
            .arg("--color")
            .arg("never")
            .args(args)
            .output()
            .await
            .map_err(|err| JjError::Spawn {
                bin: self.jj_bin.clone(),
                cwd: cwd.to_path_buf(),
                detail: err.to_string(),
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            return Err(JjError::Command {
                bin: self.jj_bin.clone(),
                args: args.join(" "),
                status: output.status.to_string(),
                output: if stderr.is_empty() { stdout } else { stderr },
            });
        }

        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub async fn ensure_colocated(&self) -> Result<(), JjError> {
        if self.path.join(".jj").is_dir() {
            return Ok(());
        }
        let _ = self.run(&self.path, &["git", "init", "--colocate"]).await?;
        Ok(())
    }

    pub async fn require_unused_bookmark(&self, bookmark: &BookmarkName) -> Result<(), JjError> {
        let name = bookmark.as_str();
        if name.starts_with('-')
            || name.starts_with('/')
            || name.ends_with('/')
            || name.contains("..")
            || name.contains("//")
            || name.contains("@{")
            || name.ends_with('.')
            || name
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\\"".contains(c))
        {
            return Err(JjError::InvalidBookmark {
                bookmark: bookmark.clone(),
            });
        }
        let revset = format!(r#"bookmarks(exact:"{name}")"#);
        let out = self
            .run(
                &self.path,
                &["log", "--no-graph", "-r", &revset, "-T", "commit_id"],
            )
            .await?;
        if !out.is_empty() {
            return Err(JjError::BookmarkInUse {
                bookmark: bookmark.clone(),
            });
        }
        Ok(())
    }

    pub async fn snapshot_starting_commit(
        &self,
        revision: Option<&str>,
    ) -> Result<CommitId, JjError> {
        if let Some(revision) = revision {
            let selected = self
                .run(
                    &self.path,
                    &[
                        "log",
                        "--no-graph",
                        "-r",
                        revision,
                        "-T",
                        r#"commit_id ++ "\n""#,
                    ],
                )
                .await?;
            let count = selected.lines().count();
            if count != 1 {
                return Err(JjError::Revision {
                    revision: revision.into(),
                    count,
                });
            }
            return Ok(CommitId::parse(selected.trim())?);
        }
        let current = self
            .run(
                &self.path,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    "@",
                    "-T",
                    r#"commit_id ++ "\t" ++ empty ++ "\n""#,
                ],
            )
            .await?;
        let line = current.lines().next().unwrap_or_default().trim();
        let mut parts = line.split('\t');
        let at_id = parts.next().unwrap_or_default().trim();
        let is_empty = parts.next().unwrap_or_default().trim() == "true";

        if is_empty
            && let Ok(parent_out) = self
                .run(
                    &self.path,
                    &[
                        "log",
                        "--no-graph",
                        "-r",
                        "@-",
                        "-T",
                        r#"commit_id ++ "\t" ++ root ++ "\n""#,
                    ],
                )
                .await
            && parent_out.lines().count() == 1
            && let Some(parent_line) = parent_out.lines().next()
        {
            let mut p_parts = parent_line.trim().split('\t');
            let parent_id = p_parts.next().unwrap_or_default().trim();
            let is_root = p_parts.next().unwrap_or_default().trim() == "true";
            if !is_root && !parent_id.is_empty() {
                return Ok(CommitId::parse(parent_id)?);
            }
        }

        Ok(CommitId::parse(at_id)?)
    }

    pub async fn create_climber_workspace(
        &self,
        workspace_name: &WorkspaceName,
        workspace_dir: &Path,
        starting_commit: &CommitId,
    ) -> Result<CommitId, JjError> {
        self.add_workspace(workspace_name.as_str(), workspace_dir, starting_commit)
            .await?;

        let base_id = self
            .pin_empty_climber_base(workspace_name, workspace_dir)
            .await?;
        let _ = self.run(workspace_dir, &["new", base_id.as_str()]).await?;
        Ok(base_id)
    }

    async fn pin_empty_climber_base(
        &self,
        workspace_name: &WorkspaceName,
        workspace_dir: &Path,
    ) -> Result<CommitId, JjError> {
        let marker = format!("nar-hill-climb climber base ({workspace_name})");
        let _ = self
            .run(workspace_dir, &["describe", "-m", &marker])
            .await?;
        let base_out = self
            .run(
                workspace_dir,
                &["log", "--no-graph", "-r", "@", "-T", r#"commit_id ++ "\n""#],
            )
            .await?;
        Ok(CommitId::parse(base_out.trim())?)
    }

    pub async fn create_merger_workspace(
        &self,
        workspace_name: &WorkspaceName,
        workspace_dir: &Path,
        starting_commit: &CommitId,
    ) -> Result<(), JjError> {
        self.add_workspace(workspace_name.as_str(), workspace_dir, starting_commit)
            .await
    }

    pub async fn cleanup_workspace(
        &self,
        workspace_name: &WorkspaceName,
        workspace_dir: &Path,
    ) -> Result<(), JjError> {
        let exists = workspace_dir.exists();
        if let Err(err) = self
            .run(
                &self.path,
                &["workspace", "forget", workspace_name.as_str()],
            )
            .await
            && exists
        {
            Warning::forget_workspace(workspace_name, err).emit();
        }
        if exists {
            std::fs::remove_dir_all(workspace_dir)?;
        }
        Ok(())
    }

    pub async fn read_climber_tree(
        &self,
        workspace_dir: &Path,
        round_root: &CommitId,
        climber_base: &CommitId,
    ) -> Result<CommitTree, ReadClimberTreeError> {
        self.run(workspace_dir, &["status"]).await?;

        let revset = format!("{0}:: & ~{0}", climber_base.as_str());
        let out = self
            .run(
                &self.path,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    &revset,
                    "-T",
                    r#"commit_id ++ "\t" ++ parents.map(|p| p.commit_id()).join(",") ++ "\t" ++ empty ++ "\t" ++ description.first_line() ++ "\n""#,
                ],
            )
            .await?;

        let mut raw_rows: Vec<RawCommitRow> = Vec::new();
        for line in out.lines() {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.trim().is_empty() {
                continue;
            }
            let mut cols = trimmed.splitn(4, '\t');
            let id_str = cols.next().unwrap_or_default().trim();
            let parents_str = cols.next().unwrap_or_default().trim();
            let empty_str = cols.next().unwrap_or_default().trim();
            let desc = cols.next().unwrap_or_default().trim().to_owned();
            if id_str.is_empty() {
                continue;
            }
            let first_parent = parents_str.split(',').next().unwrap_or_default().trim();
            if first_parent.is_empty() {
                continue;
            }
            raw_rows.push(RawCommitRow {
                id: CommitId::parse(id_str).map_err(JjError::from)?,
                parent: CommitId::parse(first_parent).map_err(JjError::from)?,
                empty: empty_str == "true",
                description: desc,
            });
        }

        let nodes = attach_to_round_root(trim_empty_leaves(raw_rows), climber_base, round_root);
        Ok(CommitTree::new(round_root.clone(), nodes)?)
    }

    pub async fn export_clean_snapshot(
        &self,
        commit: &CommitId,
        dest_dir: &Path,
    ) -> Result<(), JjError> {
        prepare_empty_target_dir(dest_dir)?;
        let ws_name = format!("nhc-export-{}", uuid::Uuid::new_v4().simple());
        let add_res = self
            .add_prepared_workspace(&ws_name, dest_dir, commit)
            .await;

        if let Err(err) = self
            .run(&self.path, &["workspace", "forget", &ws_name])
            .await
        {
            Warning::forget_export(ws_name, err).emit();
        }
        add_res?;

        remove_vcs_history(dest_dir)
    }

    pub async fn land_single_winner(
        &self,
        starting_commit: &CommitId,
        winning_commit: &CommitId,
        bookmark: &BookmarkName,
    ) -> Result<CommitId, LandWinnerError> {
        let change_id_out = self
            .run(
                &self.path,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    winning_commit.as_str(),
                    "-T",
                    r#"change_id ++ "\n""#,
                ],
            )
            .await?;
        let change_id = change_id_out.lines().next().unwrap_or_default().trim();
        if change_id.is_empty() {
            return Err(LandWinnerError::MissingWinner {
                winning_commit: winning_commit.clone(),
            });
        }

        let _ = self
            .run(
                &self.path,
                &[
                    "rebase",
                    "-r",
                    winning_commit.as_str(),
                    "-o",
                    starting_commit.as_str(),
                ],
            )
            .await?;

        let revset = format!("children({}) & {change_id}", starting_commit.as_str());
        let landed_out = self
            .run(
                &self.path,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    &revset,
                    "-T",
                    r#"commit_id ++ "\n""#,
                ],
            )
            .await?;
        let landed_str = landed_out.lines().next().unwrap_or_default().trim();
        if landed_str.is_empty() {
            return Err(LandWinnerError::MissingRebase {
                winning_commit: winning_commit.clone(),
                starting_commit: starting_commit.clone(),
            });
        }
        let landed_commit = CommitId::parse(landed_str).map_err(JjError::from)?;

        let _ = self
            .run(
                &self.path,
                &[
                    "bookmark",
                    "set",
                    bookmark.as_str(),
                    "-r",
                    landed_commit.as_str(),
                ],
            )
            .await?;

        Ok(landed_commit)
    }

    pub async fn resolve_bookmark(
        &self,
        workspace_dir: &Path,
        bookmark: &BookmarkName,
        starting_commit: &CommitId,
    ) -> Result<CommitId, ResolveBookmarkError> {
        self.run(workspace_dir, &["status"]).await?;
        let revset =
            format!(r#"bookmarks(exact:"{bookmark}") & descendants(children({starting_commit}))"#);
        let out = self
            .run(
                &self.path,
                &[
                    "log",
                    "--no-graph",
                    "-r",
                    &revset,
                    "-T",
                    r#"commit_id ++ "\n""#,
                ],
            )
            .await?;
        let commit_str = out.lines().next().unwrap_or_default().trim();
        if out.lines().count() != 1 || commit_str.is_empty() {
            return Err(ResolveBookmarkError::MissingBookmark {
                bookmark: bookmark.clone(),
            });
        }
        Ok(CommitId::parse(commit_str).map_err(JjError::from)?)
    }

    pub async fn abandon_climber_tree(&self, base: &CommitId) -> Result<(), JjError> {
        let revisions = format!("{base}::");
        self.run(&self.path, &["abandon", &revisions]).await?;
        Ok(())
    }

    pub async fn abandon_commits(&self, commits: &[CommitId]) -> Result<(), JjError> {
        if commits.is_empty() {
            return Ok(());
        }
        let mut args = vec!["abandon"];
        for commit in commits {
            args.push(commit.as_str());
        }
        self.run(&self.path, &args).await.map(|_| ())
    }

    async fn add_workspace(
        &self,
        name: &str,
        dir: &Path,
        revision: &CommitId,
    ) -> Result<(), JjError> {
        prepare_empty_target_dir(dir)?;
        self.add_prepared_workspace(name, dir, revision).await
    }

    async fn add_prepared_workspace(
        &self,
        name: &str,
        dir: &Path,
        revision: &CommitId,
    ) -> Result<(), JjError> {
        let dir = dir.to_string_lossy();
        self.run(
            &self.path,
            &[
                "workspace",
                "add",
                &dir,
                "--name",
                name,
                "-r",
                revision.as_str(),
            ],
        )
        .await?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct RawCommitRow {
    id: CommitId,
    parent: CommitId,
    empty: bool,
    description: String,
}

fn trim_empty_leaves(mut rows: Vec<RawCommitRow>) -> Vec<RawCommitRow> {
    loop {
        let parents_in_use: BTreeSet<CommitId> =
            rows.iter().map(|row| row.parent.clone()).collect();
        let before = rows.len();
        rows.retain(|row| !row.empty || parents_in_use.contains(&row.id));
        if rows.len() == before {
            return rows;
        }
    }
}

fn attach_to_round_root(
    rows: Vec<RawCommitRow>,
    climber_base: &CommitId,
    round_root: &CommitId,
) -> Vec<CommitNode> {
    rows.into_iter()
        .map(|row| CommitNode {
            id: row.id,
            parent: if &row.parent == climber_base {
                round_root.clone()
            } else {
                row.parent
            },
            description: row.description,
        })
        .collect()
}

fn remove_vcs_history(dir: &Path) -> Result<(), JjError> {
    for vcs_dir in [dir.join(".jj"), dir.join(".git")] {
        if vcs_dir.is_dir() {
            std::fs::remove_dir_all(&vcs_dir)?;
        } else if vcs_dir.is_file() {
            std::fs::remove_file(&vcs_dir)?;
        }
    }
    Ok(())
}

fn prepare_empty_target_dir(dest: &Path) -> Result<(), JjError> {
    if dest.exists() {
        std::fs::remove_dir_all(dest)?;
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub async fn check_version(jj_bin: Option<&str>) -> Result<String, JjVersionError> {
    let bin = jj_bin.unwrap_or(DEFAULT_JJ_BIN);
    let output = Command::new(bin)
        .arg("--version")
        .output()
        .await
        .map_err(|err| JjVersionError::Spawn {
            bin: bin.to_owned(),
            detail: err.to_string(),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(JjVersionError::Failed {
            bin: bin.to_owned(),
            status: output.status.to_string(),
            stderr,
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
