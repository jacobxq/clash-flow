use crate::config::{self, CLASH_CONFIG_FILE, DNS_CONFIG_FILE, PROFILES_CONFIG_FILE, VERGE_CONFIG_FILE};
use crate::core;
use crate::state::{CmdResult, CommandFailure, SharedState};
use anyhow::{Context as _, Result};
use clash_verge_backup_archive::BackupWriter;
use reqwest_dav::{Auth, ClientBuilder, Depth};
use serde::Serialize;
use serde_json::Value as JsonValue;
use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;
use tokio::fs;
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize)]
pub struct LocalBackupFile {
    pub filename: String,
    pub path: String,
    pub last_modified: String,
    pub content_length: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WebDavFile {
    pub href: String,
    pub last_modified: String,
}

fn map_err(err: anyhow::Error) -> CommandFailure {
    CommandFailure::plain(format!("{err:#}"))
}

fn build_backup_bytes(data_dir: &Path) -> Result<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    let mut writer = BackupWriter::new(&mut cursor)?;
    for file in [
        VERGE_CONFIG_FILE,
        CLASH_CONFIG_FILE,
        PROFILES_CONFIG_FILE,
        DNS_CONFIG_FILE,
    ] {
        let path = data_dir.join(file);
        if path.is_file() {
            let bytes = std::fs::read(&path)?;
            writer.start_file(file)?.write_all(&bytes)?;
        }
    }
    let profiles_dir = data_dir.join("profiles");
    if profiles_dir.is_dir() {
        for entry in std::fs::read_dir(&profiles_dir)?.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
            {
                let bytes = std::fs::read(&path)?;
                writer.start_profile(name)?.write_all(&bytes)?;
            }
        }
    }
    writer.finish()?;
    Ok(cursor.into_inner())
}

fn restore_backup_bytes(data_dir: &Path, bytes: &[u8]) -> Result<()> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let profiles_dir = data_dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir)?;
    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name()?.into_owned();
        let target = if let Some(rel) = name.strip_prefix("profiles/") {
            if config::validate_single_filename(rel).is_err() {
                continue;
            }
            profiles_dir.join(rel)
        } else if matches!(
            name.as_str(),
            VERGE_CONFIG_FILE | CLASH_CONFIG_FILE | PROFILES_CONFIG_FILE | DNS_CONFIG_FILE
        ) {
            data_dir.join(&name)
        } else {
            continue;
        };
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        std::fs::write(&target, buf)?;
    }
    Ok(())
}

async fn reload_all_from_disk(state: &SharedState) -> Result<()> {
    let verge = config::load_verge_config(&state.data_dir).await;
    let clash = config::load_clash_config(&state.data_dir).await;
    let profiles = config::load_profiles(&state.data_dir).await?;
    *state.verge.write().await = verge;
    *state.clash.write().await = clash;
    *state.profiles.write().await = profiles;
    state.emit("verge://refresh-verge-config", JsonValue::Null);
    state.emit("verge://refresh-profiles", JsonValue::Null);
    let _ = core::apply_runtime_config(state).await?;
    Ok(())
}

fn backup_filename() -> String {
    format!("clash-flow-backup-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S"))
}

pub async fn create_local_backup(state: &SharedState) -> CmdResult<JsonValue> {
    let data_dir = state.data_dir.clone();
    let bytes = tokio::task::spawn_blocking(move || build_backup_bytes(&data_dir))
        .await
        .map_err(CommandFailure::plain)?
        .map_err(map_err)?;
    let dest = state.data_dir.join("backups").join(backup_filename());
    fs::write(&dest, bytes).await.map_err(CommandFailure::plain)?;
    Ok(JsonValue::Null)
}

pub async fn list_local_backup(state: &SharedState) -> CmdResult<Vec<LocalBackupFile>> {
    let dir = state.data_dir.join("backups");
    let mut entries = fs::read_dir(&dir).await.map_err(CommandFailure::plain)?;
    let mut items = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if !name.ends_with(".zip") || name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .map_or_default(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339());
        items.push(LocalBackupFile {
            filename: name,
            path: path.to_string_lossy().to_string(),
            last_modified: modified,
            content_length: meta.len(),
        });
    }
    items.sort_by(|a, b| b.last_modified.cmp(&a.last_modified));
    Ok(items)
}

pub async fn delete_local_backup(state: &SharedState, filename: &str) -> CmdResult<JsonValue> {
    config::validate_single_filename(filename).map_err(map_err)?;
    fs::remove_file(state.data_dir.join("backups").join(filename))
        .await
        .map_err(CommandFailure::plain)?;
    Ok(JsonValue::Null)
}

pub async fn restore_local_backup(state: &SharedState, filename: &str) -> CmdResult<JsonValue> {
    config::validate_single_filename(filename).map_err(map_err)?;
    let bytes = fs::read(state.data_dir.join("backups").join(filename))
        .await
        .map_err(CommandFailure::plain)?;
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || restore_backup_bytes(&data_dir, &bytes))
        .await
        .map_err(CommandFailure::plain)?
        .map_err(map_err)?;
    reload_all_from_disk(state).await.map_err(map_err)?;
    Ok(JsonValue::Null)
}

pub async fn import_local_backup(state: &SharedState, source: &str) -> CmdResult<String> {
    let src_path = Path::new(source);
    let backups_dir = state
        .data_dir
        .join("backups")
        .canonicalize()
        .map_err(CommandFailure::plain)?;
    let canon = src_path.canonicalize().map_err(CommandFailure::plain)?;
    if !canon.starts_with(&backups_dir) {
        return Err(CommandFailure::plain("backup source must be inside backups directory"));
    }
    let filename = backup_filename();
    let dest = backups_dir.join(&filename);
    fs::copy(&canon, &dest).await.map_err(CommandFailure::plain)?;
    if canon
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with(".upload-"))
    {
        let _ = fs::remove_file(&canon).await;
    }
    Ok(filename)
}

async fn webdav_client(state: &SharedState) -> Result<reqwest_dav::Client> {
    let (url, username, password) = {
        let verge = state.verge.read().await;
        let url = verge
            .webdav_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .context("WebDAV URL is not configured")?
            .trim()
            .trim_end_matches('/')
            .to_owned();
        let username = verge.webdav_username.as_deref().unwrap_or("").to_owned();
        let password = verge.webdav_password.as_deref().unwrap_or("").to_owned();
        drop(verge);
        (url, username, password)
    };
    let client = ClientBuilder::new()
        .set_host(url)
        .set_auth(Auth::Basic(username, password))
        .build()
        .context("build WebDAV client")?;
    Ok(client)
}

pub async fn create_webdav_backup(state: &SharedState) -> CmdResult<JsonValue> {
    let client = webdav_client(state).await.map_err(map_err)?;
    let data_dir = state.data_dir.clone();
    let bytes = tokio::task::spawn_blocking(move || build_backup_bytes(&data_dir))
        .await
        .map_err(CommandFailure::plain)?
        .map_err(map_err)?;
    let name = backup_filename();
    client
        .put(&name, bytes)
        .await
        .map_err(|e| CommandFailure::plain(format!("WebDAV upload failed: {e}")))?;
    Ok(JsonValue::Null)
}

pub async fn list_webdav_backup(state: &SharedState) -> CmdResult<Vec<WebDavFile>> {
    let client = webdav_client(state).await.map_err(map_err)?;
    let list = client
        .list("", Depth::Number(1))
        .await
        .map_err(|e| CommandFailure::plain(format!("WebDAV list failed: {e}")))?;
    let files = list
        .into_iter()
        .filter_map(|item| match item {
            reqwest_dav::list_cmd::ListEntity::File(f) if f.href.ends_with(".zip") => Some(WebDavFile {
                href: f.href,
                last_modified: f.last_modified.to_rfc3339(),
            }),
            _ => None,
        })
        .collect();
    Ok(files)
}

pub async fn delete_webdav_backup(state: &SharedState, filename: &str) -> CmdResult<JsonValue> {
    let client = webdav_client(state).await.map_err(map_err)?;
    client
        .delete(filename)
        .await
        .map_err(|e| CommandFailure::plain(format!("WebDAV delete failed: {e}")))?;
    Ok(JsonValue::Null)
}

pub async fn restore_webdav_backup(state: &SharedState, filename: &str) -> CmdResult<JsonValue> {
    let client = webdav_client(state).await.map_err(map_err)?;
    let resp = client
        .get(filename)
        .await
        .map_err(|e| CommandFailure::plain(format!("WebDAV download failed: {e}")))?;
    let bytes = resp.bytes().await.map_err(CommandFailure::plain)?;
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || restore_backup_bytes(&data_dir, &bytes))
        .await
        .map_err(CommandFailure::plain)?
        .map_err(map_err)?;
    reload_all_from_disk(state).await.map_err(map_err)?;
    Ok(JsonValue::Null)
}
