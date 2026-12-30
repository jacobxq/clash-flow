use crate::config::{
    self, ITEM_GROUPS_TEMPLATE, ITEM_LOCAL_TEMPLATE, ITEM_MERGE_TEMPLATE, ITEM_PROXIES_TEMPLATE, ITEM_RULES_TEMPLATE,
};
use crate::core;
use crate::state::{CmdResult, CommandFailure, SharedState};
use anyhow::{Context as _, Result, bail};
use clash_verge_config_render::ITEM_SCRIPT;
use clash_verge_profile::{PrfExtra, PrfItem, PrfOption, SubscriptionSchedule};
use clash_verge_subscription::decode_subscription;
use serde_json::{Value as JsonValue, json};
use tokio::fs;
use tristr::alias::String as ViewString;
use url::Url;

fn map_err(code: &str, err: anyhow::Error) -> CommandFailure {
    CommandFailure::coded(code, format!("{err:#}"))
}

async fn write_companion_item(
    state: &SharedState,
    prefix: &str,
    itype: &str,
    ext: &str,
    body: &str,
) -> Result<ViewString> {
    let uid = config::new_uid(prefix);
    let file = format!("{uid}.{ext}");
    fs::write(state.data_dir.join("profiles").join(&file), body).await?;
    let item = PrfItem {
        uid: Some(ViewString::from(uid.as_str())),
        itype: Some(ViewString::from(itype)),
        file: Some(ViewString::from(file.as_str())),
        updated: Some(chrono::Local::now().timestamp().max(0) as usize),
        ..PrfItem::default()
    };
    state.profiles.write().await.append_item(&item);
    Ok(ViewString::from(uid))
}

async fn ensure_companions(state: &SharedState, source: Option<&PrfOption>) -> Result<PrfOption> {
    let mut opt = source.cloned().unwrap_or_default();
    if opt.merge.is_none() {
        opt.merge = Some(write_companion_item(state, "m", "merge", "yaml", ITEM_MERGE_TEMPLATE).await?);
    }
    if opt.script.is_none() {
        opt.script = Some(write_companion_item(state, "s", "script", "js", ITEM_SCRIPT).await?);
    }
    if opt.rules.is_none() {
        opt.rules = Some(write_companion_item(state, "r", "rules", "yaml", ITEM_RULES_TEMPLATE).await?);
    }
    if opt.proxies.is_none() {
        opt.proxies = Some(write_companion_item(state, "p", "proxies", "yaml", ITEM_PROXIES_TEMPLATE).await?);
    }
    if opt.groups.is_none() {
        opt.groups = Some(write_companion_item(state, "g", "groups", "yaml", ITEM_GROUPS_TEMPLATE).await?);
    }
    Ok(opt)
}

async fn download_subscription(
    state: &SharedState,
    raw_url: &str,
    option: Option<&PrfOption>,
) -> Result<(String, Option<String>, Option<PrfExtra>, Option<u64>, Option<String>)> {
    let parsed_url = Url::parse(raw_url.trim()).with_context(|| format!("invalid subscription URL: {raw_url}"))?;
    let timeout_secs = option.and_then(|o| o.timeout_seconds).unwrap_or(60);
    let accept_invalid = option.and_then(|o| o.danger_accept_invalid_certs).unwrap_or(false);
    let use_proxy =
        option.and_then(|o| o.self_proxy).unwrap_or(false) || option.and_then(|o| o.with_proxy).unwrap_or(false);
    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let client = state.build_proxy_client(use_proxy, mixed_port, accept_invalid, timeout_secs)?;
    let user_agent = option
        .and_then(|o| o.user_agent.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("clash-verge/v2.6.0");

    let resp = client
        .get(parsed_url.clone())
        .header(http::header::USER_AGENT, user_agent)
        .send()
        .await
        .with_context(|| format!("failed to fetch subscription {raw_url}"))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("subscription request returned HTTP {status}");
    }
    let headers = resp.headers().clone();
    let body = resp.text().await.context("read subscription response body")?;
    let doc = decode_subscription(&parsed_url, &headers, &body)?;
    let extra = doc.usage.map(|u| PrfExtra {
        upload: u.upload,
        download: u.download,
        total: u.total,
        expire: u.expire,
    });
    Ok((
        doc.body.to_owned(),
        doc.filename,
        extra,
        doc.update_interval_minutes,
        doc.home,
    ))
}

pub async fn import_profile(state: &SharedState, url: &str, option: Option<PrfOption>) -> CmdResult<JsonValue> {
    let (body, suggested_name, extra, update_interval, home) = download_subscription(state, url, option.as_ref())
        .await
        .map_err(|e| map_err("PROFILE_IMPORT_FAILED", e))?;

    let _lock = state.profile_write_lock.lock().await;
    let uid = config::new_uid("R");
    let file = format!("{uid}.yaml");
    fs::write(state.data_dir.join("profiles").join(&file), &body)
        .await
        .map_err(|e| map_err("PROFILE_IMPORT_FAILED", e.into()))?;

    let mut prepared_opt = ensure_companions(state, option.as_ref())
        .await
        .map_err(|e| map_err("PROFILE_IMPORT_FAILED", e))?;
    if prepared_opt.update_interval.is_none() {
        prepared_opt.update_interval = update_interval;
    }
    prepared_opt.allow_auto_update.get_or_insert(true);

    let item = PrfItem {
        uid: Some(ViewString::from(uid.as_str())),
        itype: Some(ViewString::from("remote")),
        name: Some(ViewString::from(
            suggested_name.unwrap_or_else(|| "Remote Profile".to_owned()),
        )),
        file: Some(ViewString::from(file.as_str())),
        url: Some(ViewString::from(url.trim())),
        extra,
        home: home.map(ViewString::from),
        option: Some(prepared_opt),
        updated: Some(chrono::Local::now().timestamp().max(0) as usize),
        ..PrfItem::default()
    };

    let snapshot = {
        let mut profiles = state.profiles.write().await;
        profiles.append_item(&item);
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| map_err("PROFILE_IMPORT_FAILED", e))?;
    drop(_lock);

    state.emit("profile-changed", json!(uid));
    state.emit("verge://refresh-profiles", JsonValue::Null);
    Ok(JsonValue::Null)
}

pub async fn create_profile(
    state: &SharedState,
    item_json: &JsonValue,
    file_data: Option<&str>,
) -> CmdResult<JsonValue> {
    let itype = item_json.get("type").and_then(JsonValue::as_str).unwrap_or("local");
    let option: Option<PrfOption> = item_json
        .get("option")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    if itype == "remote" {
        let url = item_json
            .get("url")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| CommandFailure::plain("missing url for remote profile"))?;
        return import_profile(state, url, option).await;
    }

    let name = item_json
        .get("name")
        .and_then(JsonValue::as_str)
        .unwrap_or("Local File");
    let desc = item_json.get("desc").and_then(JsonValue::as_str).unwrap_or("");
    let content = file_data.unwrap_or(ITEM_LOCAL_TEMPLATE);

    let _lock = state.profile_write_lock.lock().await;
    let uid = config::new_uid("L");
    let file = format!("{uid}.yaml");
    fs::write(state.data_dir.join("profiles").join(&file), content)
        .await
        .map_err(|e| map_err("PROFILE_CREATE_FAILED", e.into()))?;

    let prepared_opt = ensure_companions(state, option.as_ref())
        .await
        .map_err(|e| map_err("PROFILE_CREATE_FAILED", e))?;
    let item = PrfItem {
        uid: Some(ViewString::from(uid.as_str())),
        itype: Some(ViewString::from("local")),
        name: Some(ViewString::from(name)),
        desc: Some(ViewString::from(desc)),
        file: Some(ViewString::from(file.as_str())),
        option: Some(prepared_opt),
        updated: Some(chrono::Local::now().timestamp().max(0) as usize),
        ..PrfItem::default()
    };

    let snapshot = {
        let mut profiles = state.profiles.write().await;
        profiles.append_item(&item);
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| map_err("PROFILE_CREATE_FAILED", e))?;
    drop(_lock);

    state.emit("verge://refresh-profiles", JsonValue::Null);
    Ok(JsonValue::Null)
}

pub async fn update_remote_profile(state: &SharedState, uid: &str, option: Option<PrfOption>) -> CmdResult<JsonValue> {
    let (url, merged_opt, file, is_current) = {
        let profiles = state.profiles.read().await;
        let item = profiles
            .get_item(uid)
            .map_err(|e| CommandFailure::coded("PROFILE_UPDATE_FAILED", e))?;
        let url = item
            .url
            .as_deref()
            .ok_or_else(|| CommandFailure::coded("PROFILE_UPDATE_FAILED", "profile has no url"))?
            .to_owned();
        let file = item
            .file
            .as_deref()
            .ok_or_else(|| CommandFailure::coded("PROFILE_UPDATE_FAILED", "profile has no file"))?
            .to_owned();
        let merged = PrfOption::merge(item.option.as_ref(), option.as_ref());
        let is_current = profiles.current.as_deref() == Some(uid);
        drop(profiles);
        (url, merged, file, is_current)
    };

    config::validate_single_filename(&file).map_err(|e| map_err("PROFILE_UPDATE_FAILED", e))?;
    state.emit("profile-update-started", json!({ "uid": uid }));

    let fetched = download_subscription(state, &url, merged_opt.as_ref()).await;
    let (body, _name, extra, update_interval, home) = match fetched {
        Ok(res) => res,
        Err(err) => {
            state.emit("profile-update-completed", json!({ "uid": uid }));
            return Err(map_err("PROFILE_UPDATE_FAILED", err));
        }
    };

    fs::write(state.data_dir.join("profiles").join(&file), &body)
        .await
        .map_err(|e| map_err("PROFILE_UPDATE_FAILED", e.into()))?;

    let snapshot = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        if let Ok(item) = profiles.get_item_mut(uid) {
            item.updated = Some(chrono::Local::now().timestamp().max(0) as usize);
            if extra.is_some() {
                item.extra = extra;
            }
            if home.is_some() {
                item.home = home.map(ViewString::from);
            }
            if let Some(opt) = item.option.as_mut()
                && opt.update_interval.is_none()
            {
                opt.update_interval = update_interval;
            }
        }
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| map_err("PROFILE_UPDATE_FAILED", e))?;

    state.emit("profile-update-completed", json!({ "uid": uid }));
    state.emit("verge://timer-updated", json!(uid));

    if is_current {
        let _ = core::apply_runtime_config(state).await;
    }
    Ok(JsonValue::Null)
}

pub async fn patch_profile(state: &SharedState, uid: &str, patch: &JsonValue) -> CmdResult<JsonValue> {
    let snapshot = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        let item = profiles
            .get_item_mut(uid)
            .map_err(|e| CommandFailure::coded("PROFILE_PATCH_FAILED", e))?;
        if let Some(name) = patch.get("name").and_then(JsonValue::as_str) {
            item.name = Some(ViewString::from(name));
        }
        if let Some(desc) = patch.get("desc").and_then(JsonValue::as_str) {
            item.desc = Some(ViewString::from(desc));
        }
        if let Some(url) = patch.get("url").and_then(JsonValue::as_str) {
            item.url = Some(ViewString::from(url));
        }
        if let Some(selected_val) = patch.get("selected").filter(|v| !v.is_null())
            && let Ok(selected) = serde_json::from_value(selected_val.clone())
        {
            item.selected = Some(selected);
        }
        if let Some(opt_val) = patch.get("option").filter(|v| !v.is_null())
            && let Ok(opt) = serde_json::from_value::<PrfOption>(opt_val.clone())
        {
            item.option = PrfOption::merge(item.option.as_ref(), Some(&opt));
        }
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| map_err("PROFILE_PATCH_FAILED", e))?;
    state.emit("verge://refresh-profiles", JsonValue::Null);
    Ok(JsonValue::Null)
}

pub async fn delete_profile(state: &SharedState, uid: &str) -> CmdResult<JsonValue> {
    let (plan, snapshot) = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        let plan = profiles
            .plan_delete_item(uid)
            .map_err(|e| CommandFailure::coded("PROFILE_DELETE_FAILED", e))?;
        (plan, profiles.clone())
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| map_err("PROFILE_DELETE_FAILED", e))?;

    let profiles_dir = state.data_dir.join("profiles");
    for file in plan.files {
        if config::validate_single_filename(&file).is_ok() {
            let _ = fs::remove_file(profiles_dir.join(file.as_str())).await;
        }
    }

    state.emit("verge://refresh-profiles", JsonValue::Null);
    if plan.deleting_current {
        let _ = core::apply_runtime_config(state).await;
    }
    Ok(JsonValue::Null)
}

pub async fn read_profile_file(state: &SharedState, uid: &str) -> CmdResult<String> {
    let file = {
        let profiles = state.profiles.read().await;
        profiles
            .get_item(uid)
            .map_err(CommandFailure::plain)?
            .file
            .as_deref()
            .ok_or_else(|| CommandFailure::plain("profile has no file"))?
            .to_owned()
    };
    config::validate_single_filename(&file).map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    fs::read_to_string(state.data_dir.join("profiles").join(file))
        .await
        .map_err(CommandFailure::plain)
}

pub async fn save_profile_file(state: &SharedState, uid: &str, content: &str) -> CmdResult<core::ValidationOutcome> {
    let (file, is_script) = {
        let profiles = state.profiles.read().await;
        let item = profiles.get_item(uid).map_err(CommandFailure::plain)?;
        let file = item
            .file
            .as_deref()
            .ok_or_else(|| CommandFailure::plain("profile has no file"))?
            .to_owned();
        let is_script = item.itype.as_deref() == Some("script") || file.ends_with(".js");
        drop(profiles);
        (file, is_script)
    };
    config::validate_single_filename(&file).map_err(|e| CommandFailure::plain(format!("{e:#}")))?;

    let validation = if is_script {
        core::validate_script_content(content)
    } else {
        core::validate_yaml_mapping(content)
    };
    if !validation.is_valid() {
        return Ok(validation);
    }

    let path = state.data_dir.join("profiles").join(&file);
    let prev = fs::read_to_string(&path).await.ok();
    fs::write(&path, content).await.map_err(CommandFailure::plain)?;

    let outcome = core::apply_runtime_config(state)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    if !outcome.is_valid() {
        if let Some(old) = prev {
            let _ = fs::write(&path, old).await;
        }
        return Ok(outcome);
    }
    Ok(outcome)
}

pub async fn get_next_update_time(state: &SharedState, uid: &str) -> Option<i64> {
    let (interval, updated) = {
        let profiles = state.profiles.read().await;
        let item = profiles.get_item(uid).ok()?;
        let interval = item.option.as_ref()?.update_interval.filter(|v| *v > 0)?;
        let updated = item.updated;
        drop(profiles);
        (interval, updated)
    };
    SubscriptionSchedule::reported_deadline(interval, updated)
}
