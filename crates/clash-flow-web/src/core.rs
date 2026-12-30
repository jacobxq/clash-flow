use crate::config::{self, RUNTIME_CONFIG_FILE, VergeConfig};
use crate::mihomo;
use crate::state::{ControllerEndpoint, SharedState};
use anyhow::{Context as _, Result, anyhow, bail};
use clash_verge_config_render::{ChainItem, ChainType, RenderProfile, RenderSettings, SeqMap};
use clash_verge_profile::{IProfiles, PrfItem, SubscriptionSchedule};
use clash_verge_profile_script::MainDeclaration;
use clash_verge_runtime_bundle::{GEO_ASSETS, resolve_provider_path_conflicts};
use http::Method;
use serde::Serialize;
use serde_json::{Value as JsonValue, json};
use serde_yaml_ng::{Mapping, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::str::FromStr as _;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::net::TcpListener;
use tokio::process::Command;
use tristr::alias::String as ViewString;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum ValidationOutcome {
    Valid,
    Invalid { kind: &'static str, message: String },
}

impl ValidationOutcome {
    pub const fn is_valid(&self) -> bool {
        matches!(self, Self::Valid)
    }
}

pub fn classify_validation_error(message: &str) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if lower.contains("file not found") {
        "fileMissing"
    } else if lower.contains("failed to read") {
        "fileRead"
    } else if lower.contains("script must contain a main function") {
        "scriptMissingMain"
    } else if lower.contains("script syntax error") {
        "scriptSyntax"
    } else if lower.contains("mapping values are not allowed")
        || lower.contains("failed to transform to yaml mapping")
        || lower.contains("failed to apply merge")
    {
        "yamlMapping"
    } else if lower.contains("yaml syntax error") || lower.contains("did not find expected key") {
        "yamlSyntax"
    } else if lower.contains("timeout") {
        "timeout"
    } else if lower.contains("terminated") {
        "processTerminated"
    } else {
        "coreRejected"
    }
}

pub async fn bootstrap_geo_assets(state: &SharedState) {
    let mut candidates = Vec::new();
    if let Some(dir) = &state.resources_dir_override {
        candidates.push(dir.clone());
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("src-tauri/resources"));
        candidates.push(cwd.join("resources"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("resources"));
    }

    for asset in GEO_ASSETS {
        let dest = state.data_dir.join(asset);
        if dest.exists() {
            continue;
        }
        for dir in &candidates {
            let src = dir.join(asset);
            if src.is_file() {
                if let Err(err) = tokio::fs::copy(&src, &dest).await {
                    log::warn!(
                        "failed to copy geo asset {} -> {}: {err}",
                        src.display(),
                        dest.display()
                    );
                } else {
                    log::info!("copied geo asset {} -> {}", src.display(), dest.display());
                }
                break;
            }
        }
    }
}

pub fn resolve_core_binary(state: &SharedState, core_name: &str) -> Result<PathBuf> {
    if let Some(path) = &state.core_bin_override {
        if path.is_file() {
            return Ok(path.clone());
        }
        bail!("configured core binary does not exist: {}", path.display());
    }

    let mut search_dirs = vec![state.data_dir.clone()];
    if let Ok(cwd) = std::env::current_dir() {
        search_dirs.push(cwd.join("src-tauri/sidecar"));
        search_dirs.push(cwd.join("sidecar"));
        search_dirs.push(cwd.join("bin"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        search_dirs.push(dir.to_path_buf());
        search_dirs.push(dir.join("sidecar"));
    }

    let arch_tag = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("linux", "arm") => "armv7-unknown-linux-gnueabihf",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        _ => "",
    };

    for dir in &search_dirs {
        let exact = dir.join(core_name);
        if exact.is_file() {
            return Ok(exact);
        }
        if !arch_tag.is_empty() {
            let suffixed = dir.join(format!("{core_name}-{arch_tag}"));
            if suffixed.is_file() {
                return Ok(suffixed);
            }
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            let prefix = format!("{core_name}-");
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with(&prefix)
                    && (core_name == "verge-mihomo-alpha" || !name_str.starts_with("verge-mihomo-alpha-"))
                    && entry.path().is_file()
                {
                    return Ok(entry.path());
                }
            }
        }
    }

    if let Some(path_env) = std::env::var_os("PATH") {
        for name in [core_name, "verge-mihomo", "mihomo"] {
            for dir in std::env::split_paths(&path_env) {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    bail!("failed to locate mihomo core binary ({core_name}); pass --core-bin or run pnpm run prebuild")
}

async fn read_profile_text(profiles_dir: &Path, item: Option<&PrfItem>) -> Option<String> {
    let file = item?.file.as_deref()?;
    if config::validate_single_filename(file).is_err() {
        return None;
    }
    tokio::fs::read_to_string(profiles_dir.join(file)).await.ok()
}

async fn read_mapping_item(profiles_dir: &Path, item: Option<&PrfItem>) -> Mapping {
    let Some(text) = read_profile_text(profiles_dir, item).await else {
        return Mapping::new();
    };
    serde_yaml_ng::from_str::<Mapping>(&text).unwrap_or_default()
}

async fn read_seq_item(profiles_dir: &Path, item: Option<&PrfItem>) -> SeqMap {
    let Some(text) = read_profile_text(profiles_dir, item).await else {
        return SeqMap::default();
    };
    serde_yaml_ng::from_str::<SeqMap>(&text).unwrap_or_default()
}

async fn read_script_item(profiles_dir: &Path, item: Option<&PrfItem>) -> ViewString {
    read_profile_text(profiles_dir, item)
        .await
        .map_or_default(ViewString::from)
}

fn find_item<'a>(profiles: &'a IProfiles, uid: &str) -> Option<&'a PrfItem> {
    profiles.items.as_ref()?.iter().find(|i| i.uid.as_deref() == Some(uid))
}

fn empty_merge_item(uid: &str) -> Arc<ChainItem> {
    Arc::new(ChainItem {
        uid: ViewString::from(uid),
        data: ChainType::Merge(Mapping::new()),
    })
}

fn empty_script_item(uid: &str) -> Arc<ChainItem> {
    Arc::new(ChainItem {
        uid: ViewString::from(uid),
        data: ChainType::Script(ViewString::new()),
    })
}

fn empty_seq_item(uid: &str, kind: fn(SeqMap) -> ChainType) -> Arc<ChainItem> {
    Arc::new(ChainItem {
        uid: ViewString::from(uid),
        data: kind(SeqMap::default()),
    })
}

async fn load_merge_chain(profiles_dir: &Path, profiles: &IProfiles, uid: Option<&str>) -> Arc<ChainItem> {
    match uid.and_then(|u| find_item(profiles, u)) {
        Some(item) => Arc::new(ChainItem {
            uid: ViewString::from(item.uid.as_deref().unwrap_or("")),
            data: ChainType::Merge(read_mapping_item(profiles_dir, Some(item)).await),
        }),
        None => empty_merge_item(""),
    }
}

async fn load_script_chain(profiles_dir: &Path, profiles: &IProfiles, uid: Option<&str>) -> Arc<ChainItem> {
    match uid.and_then(|u| find_item(profiles, u)) {
        Some(item) => Arc::new(ChainItem {
            uid: ViewString::from(item.uid.as_deref().unwrap_or("")),
            data: ChainType::Script(read_script_item(profiles_dir, Some(item)).await),
        }),
        None => empty_script_item(""),
    }
}

async fn load_seq_chain(
    profiles_dir: &Path,
    profiles: &IProfiles,
    uid: Option<&str>,
    kind: fn(SeqMap) -> ChainType,
) -> Arc<ChainItem> {
    match uid.and_then(|u| find_item(profiles, u)) {
        Some(item) => Arc::new(ChainItem {
            uid: ViewString::from(item.uid.as_deref().unwrap_or("")),
            data: kind(read_seq_item(profiles_dir, Some(item)).await),
        }),
        None => empty_seq_item("", kind),
    }
}

async fn collect_render_profile(data_dir: &Path, profiles: &IProfiles) -> RenderProfile {
    let profiles_dir = data_dir.join("profiles");
    let global_merge_item = find_item(profiles, "Merge");
    let global_script_item = find_item(profiles, "Script");
    let global_merge = Arc::new(ChainItem {
        uid: ViewString::from("Merge"),
        data: ChainType::Merge(read_mapping_item(&profiles_dir, global_merge_item).await),
    });
    let global_script = Arc::new(ChainItem {
        uid: ViewString::from("Script"),
        data: ChainType::Script(read_script_item(&profiles_dir, global_script_item).await),
    });

    let Some(current_uid) = profiles.current.as_deref() else {
        return RenderProfile {
            config: Mapping::new(),
            merge_item: empty_merge_item(""),
            script_item: empty_script_item(""),
            rules_item: empty_seq_item("", ChainType::Rules),
            proxies_item: empty_seq_item("", ChainType::Proxies),
            groups_item: empty_seq_item("", ChainType::Groups),
            global_merge,
            global_script,
            profile_name: String::new().into(),
        };
    };

    let current = find_item(profiles, current_uid);
    let config = read_mapping_item(&profiles_dir, current).await;
    let profile_name = current
        .and_then(|i| i.name.as_deref())
        .unwrap_or(current_uid)
        .to_owned();

    let merge_uid = current.and_then(|i| i.current_merge().map(ViewString::as_str));
    let script_uid = current.and_then(|i| i.current_script().map(ViewString::as_str));
    let rules_uid = current.and_then(|i| i.current_rules().map(ViewString::as_str));
    let proxies_uid = current.and_then(|i| i.current_proxies().map(ViewString::as_str));
    let groups_uid = current.and_then(|i| i.current_groups().map(ViewString::as_str));

    let merge_item = if merge_uid == Some("Merge") {
        Arc::clone(&global_merge)
    } else {
        load_merge_chain(&profiles_dir, profiles, merge_uid).await
    };
    let script_item = if script_uid == Some("Script") {
        Arc::clone(&global_script)
    } else {
        load_script_chain(&profiles_dir, profiles, script_uid).await
    };

    RenderProfile {
        config,
        merge_item,
        script_item,
        rules_item: load_seq_chain(&profiles_dir, profiles, rules_uid, ChainType::Rules).await,
        proxies_item: load_seq_chain(&profiles_dir, profiles, proxies_uid, ChainType::Proxies).await,
        groups_item: load_seq_chain(&profiles_dir, profiles, groups_uid, ChainType::Groups).await,
        global_merge,
        global_script,
        profile_name: profile_name.into(),
    }
}

fn build_render_settings(clash: &Mapping, verge: &VergeConfig) -> RenderSettings {
    let mut clash_config = clash.clone();
    if let Some(port) = verge.verge_mixed_port {
        clash_config.insert("mixed-port".into(), port.into());
    }
    if let Some(port) = verge.verge_socks_port {
        clash_config.insert("socks-port".into(), port.into());
    }
    if let Some(port) = verge.verge_port {
        clash_config.insert("port".into(), port.into());
    }
    #[cfg(not(target_os = "windows"))]
    if let Some(port) = verge.verge_redir_port {
        clash_config.insert("redir-port".into(), port.into());
    }
    #[cfg(target_os = "linux")]
    if let Some(port) = verge.verge_tproxy_port {
        clash_config.insert("tproxy-port".into(), port.into());
    }

    RenderSettings {
        clash_config,
        enable_tun: verge.enable_tun_mode.unwrap_or(false),
        enable_builtin: verge.enable_builtin_enhanced.unwrap_or(true),
        socks_enabled: verge.verge_socks_enabled.unwrap_or(false),
        http_enabled: verge.verge_http_enabled.unwrap_or(false),
        enable_external_controller: verge.enable_external_controller.unwrap_or(false),
        #[cfg(not(target_os = "windows"))]
        redir_enabled: verge.verge_redir_enabled.unwrap_or(false),
        #[cfg(target_os = "linux")]
        tproxy_enabled: verge.verge_tproxy_enabled.unwrap_or(false),
    }
}

async fn pick_free_loopback_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    Ok(listener.local_addr()?.port())
}

async fn resolve_internal_controller(
    config: &mut Mapping,
    verge: &VergeConfig,
    existing: Option<&ControllerEndpoint>,
) -> Result<ControllerEndpoint> {
    if verge.enable_external_controller.unwrap_or(false)
        && let Some(raw) = config.get("external-controller").and_then(Value::as_str)
    {
        let normalized = if raw.starts_with(':') {
            format!("127.0.0.1{raw}")
        } else {
            raw.trim().to_owned()
        };
        if let Ok(addr) = SocketAddr::from_str(&normalized) {
            let secret = config.get("secret").and_then(Value::as_str).unwrap_or("").to_owned();
            return Ok(ControllerEndpoint {
                port: addr.port(),
                secret,
            });
        }
    }

    // Keep internal controller stable across reloads so open WS streams survive.
    let endpoint = match existing {
        Some(prev) => prev.clone(),
        None => ControllerEndpoint {
            port: pick_free_loopback_port().await?,
            secret: nanoid::nanoid!(32),
        },
    };
    config.insert(
        "external-controller".into(),
        format!("127.0.0.1:{}", endpoint.port).into(),
    );
    config.insert("secret".into(), endpoint.secret.clone().into());
    Ok(endpoint)
}

pub async fn render_runtime(state: &SharedState) -> Result<(Mapping, ControllerEndpoint)> {
    let verge = state.verge.read().await.clone();
    let clash = state.clash.read().await.clone();
    let profiles = state.profiles.read().await.clone();

    let render_profile = collect_render_profile(&state.data_dir, &profiles).await;
    let settings = build_render_settings(&clash, &verge);
    let dns_config = match profiles.current.as_deref() {
        Some(uid) if verge.dns_enabled_for(uid) => config::load_dns_config(&state.data_dir).await,
        _ => None,
    };

    let mut rendered = clash_verge_config_render::render(
        render_profile,
        settings,
        dns_config,
        clash_verge_profile_script::execute,
    )
    .await;

    let _ = resolve_provider_path_conflicts(&mut rendered.config, &state.data_dir);

    let existing_endpoint = state.controller_endpoint().await;
    let endpoint = resolve_internal_controller(&mut rendered.config, &verge, existing_endpoint.as_ref()).await?;

    {
        let mut runtime = state.runtime.write().await;
        runtime.config = Some(rendered.config.clone());
        runtime.chain_logs = rendered.logs;
        if !rendered.discarded_keys.is_empty() {
            runtime.discarded_keys = Some(rendered.discarded_keys.join(", "));
        }
    }

    Ok((rendered.config, endpoint))
}

pub fn validate_script_content(content: &str) -> ValidationOutcome {
    match clash_verge_profile_script::validate(content) {
        Ok(MainDeclaration::Present) => ValidationOutcome::Valid,
        Ok(MainDeclaration::Missing) => ValidationOutcome::Invalid {
            kind: "scriptMissingMain",
            message: "Script must contain a main function".to_owned(),
        },
        Err(err) => ValidationOutcome::Invalid {
            kind: "scriptSyntax",
            message: format!("Script syntax error: {err}"),
        },
    }
}

pub fn validate_yaml_mapping(content: &str) -> ValidationOutcome {
    match serde_yaml_ng::from_str::<Mapping>(content) {
        Ok(_) => ValidationOutcome::Valid,
        Err(err) => {
            let msg = err.to_string();
            ValidationOutcome::Invalid {
                kind: classify_validation_error(&msg),
                message: msg,
            }
        }
    }
}

pub async fn validate_config_file(state: &SharedState, path: &Path) -> ValidationOutcome {
    let core_name = state.verge.read().await.valid_clash_core().to_owned();
    let binary = match resolve_core_binary(state, &core_name) {
        Ok(bin) => bin,
        Err(err) => {
            return ValidationOutcome::Invalid {
                kind: "fileMissing",
                message: err.to_string(),
            };
        }
    };

    let output = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new(&binary)
            .arg("-t")
            .arg("-d")
            .arg(&state.data_dir)
            .arg("-f")
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await;

    match output {
        Ok(Ok(out)) if out.status.success() => ValidationOutcome::Valid,
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let msg = if !stderr.trim().is_empty() {
                stderr.trim().to_owned()
            } else {
                stdout.trim().to_owned()
            };
            ValidationOutcome::Invalid {
                kind: classify_validation_error(&msg),
                message: msg,
            }
        }
        Ok(Err(err)) => ValidationOutcome::Invalid {
            kind: "coreRejected",
            message: format!("failed to run core validator: {err}"),
        },
        Err(_) => ValidationOutcome::Invalid {
            kind: "timeout",
            message: "config validation timed out after 5s".to_owned(),
        },
    }
}

async fn write_runtime_yaml(state: &SharedState, config: &Mapping) -> Result<PathBuf> {
    let path = state.data_dir.join(RUNTIME_CONFIG_FILE);
    config::write_yaml(&path, config).await?;
    Ok(path)
}

async fn wait_for_controller(state: &SharedState, endpoint: &ControllerEndpoint) -> Result<()> {
    for _ in 0..50 {
        if mihomo::mihomo_request(state, endpoint, Method::GET, "/version", &[], None)
            .await
            .is_ok()
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(anyhow!(
        "timed out waiting for mihomo controller at {}",
        endpoint.base_url()
    ))
}

pub async fn start_core(state: &SharedState) -> Result<()> {
    state.core_op_in_flight.store(true, Ordering::Release);
    let result = start_core_inner(state).await;
    state.core_op_in_flight.store(false, Ordering::Release);
    match &result {
        Ok(()) => {
            state.runtime.write().await.core_error = None;
            state.emit_run_state();
            state.emit("verge://refresh-clash-config", JsonValue::Null);
            let state_clone = Arc::clone(state);
            tokio::spawn(async move {
                restore_selected_nodes(&state_clone).await;
            });
        }
        Err(err) => {
            state.core_running.store(false, Ordering::Release);
            state.runtime.write().await.core_error = Some(format!("{err:#}"));
            state.emit_run_state();
            state.emit("verge://notice-message", json!(["core_start::error", ""]));
        }
    }
    result
}

async fn start_core_inner(state: &SharedState) -> Result<()> {
    let (config, endpoint) = render_runtime(state).await?;
    let runtime_path = write_runtime_yaml(state, &config).await?;
    let core_name = state.verge.read().await.valid_clash_core().to_owned();
    let binary = resolve_core_binary(state, &core_name)?;

    stop_core_inner(state).await;

    let mut cmd = Command::new(&binary);
    cmd.arg("-d")
        .arg(&state.data_dir)
        .arg("-f")
        .arg(&runtime_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn mihomo core: {}", binary.display()))?;

    if let Some(stdout) = child.stdout.take() {
        let state_log = Arc::clone(state);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                state_log.push_core_log(line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let state_log = Arc::clone(state);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                state_log.push_core_log(line);
            }
        });
    }

    {
        let mut guard = state.core.lock().await;
        guard.child = Some(child);
        guard.endpoint = Some(endpoint.clone());
        guard.binary_path = Some(binary);
    }

    wait_for_controller(state, &endpoint).await?;
    state.core_running.store(true, Ordering::Release);
    log::info!("mihomo core started, controller on 127.0.0.1:{}", endpoint.port);
    Ok(())
}

pub async fn stop_core(state: &SharedState) {
    stop_core_inner(state).await;
    state.emit_run_state();
}

async fn stop_core_inner(state: &SharedState) {
    state.core_running.store(false, Ordering::Release);
    let mut guard = state.core.lock().await;
    if let Some(mut child) = guard.child.take() {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
    }
}

pub async fn restart_core(state: &SharedState) -> Result<()> {
    stop_core_inner(state).await;
    start_core(state).await
}

pub async fn apply_runtime_config(state: &SharedState) -> Result<ValidationOutcome> {
    let prev_endpoint = state.controller_endpoint().await;
    let (config, endpoint) = render_runtime(state).await?;
    let runtime_path = state.data_dir.join(RUNTIME_CONFIG_FILE);
    let tmp_path = state.data_dir.join("clash-verge.validate.yaml");
    config::write_yaml(&tmp_path, &config).await?;
    let outcome = validate_config_file(state, &tmp_path).await;
    if !outcome.is_valid() {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Ok(outcome);
    }
    tokio::fs::rename(&tmp_path, &runtime_path).await?;

    let same_endpoint = prev_endpoint
        .as_ref()
        .is_some_and(|p| p.port == endpoint.port && p.secret == endpoint.secret);

    if state.is_core_running() && same_endpoint {
        let reload = mihomo::mihomo_request(
            state,
            &endpoint,
            Method::PUT,
            "/configs",
            &[("force", "true".to_owned())],
            Some(json!({ "path": runtime_path.to_string_lossy() })),
        )
        .await;
        if reload.is_ok() {
            state.emit("verge://refresh-clash-config", JsonValue::Null);
            let state_clone = Arc::clone(state);
            tokio::spawn(async move {
                restore_selected_nodes(&state_clone).await;
            });
            return Ok(ValidationOutcome::Valid);
        }
        log::warn!("hot reload failed, restarting core: {reload:?}");
    }

    restart_core(state).await?;
    Ok(ValidationOutcome::Valid)
}

pub async fn restore_selected_nodes(state: &SharedState) {
    let selected = {
        let profiles = state.profiles.read().await;
        let Some(current) = profiles.current.as_deref() else {
            return;
        };
        profiles
            .get_item(current)
            .ok()
            .and_then(|item| item.selected.clone())
            .unwrap_or_default()
    };
    if selected.is_empty() {
        return;
    }
    let Some(endpoint) = state.controller_endpoint().await else {
        return;
    };
    for entry in selected {
        let (Some(group), Some(node)) = (entry.name.as_deref(), entry.now.as_deref()) else {
            continue;
        };
        let encoded = percent_encoding::utf8_percent_encode(group, percent_encoding::NON_ALPHANUMERIC);
        let _ = mihomo::mihomo_request(
            state,
            &endpoint,
            Method::PUT,
            &format!("/proxies/{encoded}"),
            &[],
            Some(json!({ "name": node })),
        )
        .await;
    }
    state.emit("verge://refresh-proxy-config", JsonValue::Null);
}

fn collect_due_profile_uids(profiles: &IProfiles, now: i64) -> Vec<String> {
    let mut due = Vec::new();
    for item in profiles.items.iter().flatten() {
        let Some(uid) = item.uid.as_deref() else {
            continue;
        };
        if item.itype.as_deref() != Some("remote") {
            continue;
        }
        if SubscriptionSchedule::for_profile(item, false, now).is_some_and(|s| s.first_delay == Duration::ZERO) {
            due.push(uid.to_owned());
        }
    }
    due
}

pub fn spawn_auto_update_task(state: SharedState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let now = chrono::Local::now().timestamp();
            let due_uids = {
                let profiles = state.profiles.read().await;
                collect_due_profile_uids(&profiles, now)
            };
            for uid in due_uids {
                let _ = crate::profiles::update_remote_profile(&state, &uid, None).await;
            }
        }
    });
}
