use crate::diagnostics::Warning;
use crate::infra::paths::AppPaths;
use crate::infra::time;
use nar_hill_climb_core::{ClimbId, EnvironmentId, OriginMessage, ThreadId};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::adapters::store::{ClimbStore, ReadClimbError, StoreWriteError};
use crate::adapters::t3::{T3Error, T3McpClient};

const CALLER_REPLY_GRACE: Duration = Duration::from_millis(500);
const TURN_SETTLE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const TURN_SETTLE_MAX_POLLS: usize = 30;

#[derive(Debug, thiserror::Error)]
pub enum BackgroundTaskError {
    #[error(transparent)]
    Read(#[from] ReadClimbError),
    #[error(transparent)]
    Write(#[from] StoreWriteError),
    #[error(transparent)]
    T3(#[from] T3Error),
}

pub fn spawn_watchdog(
    climb_id: &ClimbId,
    state_dir_override: Option<&PathBuf>,
) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    if let Some(state_dir) = state_dir_override {
        cmd.arg("--state-dir").arg(state_dir);
    }
    cmd.arg("watchdog")
        .arg(climb_id.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _child = cmd.spawn()?;
    Ok(())
}

pub fn spawn_deferred_archive(
    thread_ids: &[ThreadId],
    environment_id: Option<&EnvironmentId>,
    state_dir_override: Option<&PathBuf>,
) -> std::io::Result<()> {
    if thread_ids.is_empty() {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    if let Some(state_dir) = state_dir_override {
        cmd.arg("--state-dir").arg(state_dir);
    }
    cmd.arg("archive-threads");
    if let Some(env_id) = environment_id {
        cmd.arg("--environment-id").arg(env_id.as_str());
    }
    for tid in thread_ids {
        cmd.arg(tid.as_str());
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _child = cmd.spawn()?;
    Ok(())
}

pub async fn run_deferred_archive(
    paths: AppPaths,
    environment_id: Option<EnvironmentId>,
    thread_ids: Vec<ThreadId>,
) -> Result<(), BackgroundTaskError> {
    tokio::time::sleep(CALLER_REPLY_GRACE).await;
    let t3 = T3McpClient::from_stored_credentials(paths.oauth_file)?;
    for thread_id in thread_ids {
        wait_for_turn_to_settle(&t3, &thread_id, environment_id.as_ref()).await;
        if let Err(err) = t3.archive_thread(&thread_id, environment_id.as_ref()).await {
            Warning::archive_finished(thread_id, err).emit();
        }
    }
    Ok(())
}

async fn wait_for_turn_to_settle(
    t3: &T3McpClient,
    thread_id: &ThreadId,
    environment_id: Option<&EnvironmentId>,
) {
    for _ in 0..TURN_SETTLE_MAX_POLLS {
        match t3.thread_is_running(thread_id, environment_id).await {
            Ok(true) => tokio::time::sleep(TURN_SETTLE_POLL_INTERVAL).await,
            Ok(false) | Err(_) => break,
        }
    }
}

pub async fn run_watchdog(paths: AppPaths, climb_id: ClimbId) -> Result<(), BackgroundTaskError> {
    let store = ClimbStore::new(paths.clone());

    loop {
        let session = match store.read(&climb_id) {
            Ok(session) => session,
            Err(ReadClimbError::ClimbNotFound { .. }) => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        let Some(deadline) = session.inactivity_deadline() else {
            return Ok(());
        };
        let now = time::now();
        if now < deadline {
            let sleep_secs = u64::try_from(deadline.saturating_secs_since(now))
                .unwrap_or(1)
                .min(5);
            tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
            continue;
        }

        let (origin, notice) = {
            let locked_climb = store.lock(&climb_id)?;
            let mut rechecked = locked_climb.read()?;
            if rechecked.inactivity_deadline().is_none() {
                return Ok(());
            }
            let Some(notice) = rechecked.take_due_check_in(time::now()) else {
                continue;
            };
            locked_climb.write(&rechecked)?;
            (rechecked.origin.clone(), notice)
        };

        if let Some(origin_thread) = origin {
            let t3 = T3McpClient::from_stored_credentials(paths.oauth_file)?;
            let message = OriginMessage::Inactivity(notice).render();
            t3.send_message(
                &origin_thread.thread_id,
                origin_thread.environment_id.as_ref(),
                &message,
            )
            .await?;
        }
        return Ok(());
    }
}
