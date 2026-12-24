use std::sync::Arc;


use crate::ssh::pool::{self, AppState};

pub async fn sftp_open(state: &Arc<AppState>, session_id: u32) -> Result<(), String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_open(state, &session).await
}

pub async fn sftp_list(
    state: &Arc<AppState>,
    session_id: u32,
    path: String,
) -> Result<Vec<crate::store::models::FileEntry>, String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_list(&session, &path).await
}

/// The login directory on the server — where a shell would start.
pub async fn sftp_home(state: &Arc<AppState>, session_id: u32) -> Result<String, String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_home(&session).await
}

pub async fn sftp_mkdir(state: &Arc<AppState>, session_id: u32, path: String) -> Result<(), String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_mkdir(&session, &path).await
}

pub async fn sftp_remove(
    state: &Arc<AppState>,
    session_id: u32,
    path: String,
    is_dir: bool,
) -> Result<(), String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_remove(&session, &path, is_dir).await
}

pub async fn sftp_rename(
    state: &Arc<AppState>,
    session_id: u32,
    from: String,
    to: String,
) -> Result<(), String> {
    let session = pool_session(state, session_id)?;
    pool::sftp_rename(&session, &from, &to).await
}

pub async fn sftp_upload(
    state: &Arc<AppState>,
    session_id: u32,
    local_path: String,
    remote_path: String,
) -> Result<u32, String> {
    let app_state = state.clone();
    let session = pool_session(state, session_id)?;
    let transfer_id = app_state.next_transfer_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

    tokio::spawn(async move {
        pool::run_upload(app_state, session, transfer_id, local_path, remote_path).await;
    });
    Ok(transfer_id)
}

pub async fn sftp_download(
    state: &Arc<AppState>,
    session_id: u32,
    remote_path: String,
    local_path: String,
) -> Result<u32, String> {
    let app_state = state.clone();
    let session = pool_session(state, session_id)?;
    let transfer_id = app_state.next_transfer_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

    tokio::spawn(async move {
        pool::run_download(app_state, session, transfer_id, remote_path, local_path).await;
    });
    Ok(transfer_id)
}

pub async fn sftp_cancel_transfer(state: &Arc<AppState>, session_id: u32, transfer_id: u32) -> Result<(), String> {
    pool::cancel_transfer(state, session_id, transfer_id);
    Ok(())
}

/// Copy a file from one SSH session to another (different servers),
/// routed through a local temp file. Reported as a single transfer.
pub async fn sftp_cross_transfer(
    state: &Arc<AppState>,
    src_session_id: u32,
    src_path: String,
    dst_session_id: u32,
    dst_dir: String,
) -> Result<u32, String> {
    let app_state = state.clone();
    let src = pool_session(&app_state, src_session_id)?;
    let dst = pool_session(&app_state, dst_session_id)?;
    if src.id == dst.id {
        return Err("Source and destination are the same session — use move instead".into());
    }
    let transfer_id = app_state.next_transfer_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

    tokio::spawn(async move {
        pool::run_cross_transfer(app_state.clone(), src.clone(), dst, transfer_id, src_path, dst_dir).await;
    });
    Ok(transfer_id)
}

fn pool_session(state: &AppState, session_id: u32) -> Result<std::sync::Arc<pool::SshSession>, String> {
    state
        .sessions
        .lock()
        .unwrap()
        .get(&session_id)
        .cloned()
        .ok_or_else(|| "Session not found".into())
}
