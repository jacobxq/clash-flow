use crate::backup;
use crate::config::{self, DNS_CONFIG_FILE};
use crate::core;
use crate::mihomo;
use crate::profiles;
use crate::proxy_view;
use crate::state::{CmdResult, CommandFailure, SharedState};
use clash_verge_profile::{PrfOption, PrfSelected};
use http::Method;
use network_interface::{NetworkInterface, NetworkInterfaceConfig as _};
use serde_json::{Value as JsonValue, json};
use serde_yaml_ng::{Mapping, Value as YamlValue};
use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::str::FromStr as _;
use std::time::Duration;
use tokio::fs;
use tristr::alias::String as ViewString;

fn ok_json<T: serde::Serialize>(val: T) -> CmdResult<JsonValue> {
    serde_json::to_value(val).map_err(|e| CommandFailure::plain(format!("serialize response: {e}")))
}

fn req_str<'a>(args: &'a JsonValue, key: &str) -> CmdResult<&'a str> {
    args.get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CommandFailure::plain(format!("missing string argument: {key}")))
}

fn opt_str<'a>(args: &'a JsonValue, key: &str) -> Option<&'a str> {
    args.get(key).and_then(JsonValue::as_str)
}

fn unsupported(cmd: &str) -> CmdResult<JsonValue> {
    Err(CommandFailure::coded(
        "UNSUPPORTED_IN_WEB",
        format!("{cmd} is not available in headless web mode"),
    ))
}

pub async fn handle_command(state: &SharedState, cmd: &str, args: JsonValue) -> CmdResult<JsonValue> {
    if let Some(mihomo_cmd) = cmd.strip_prefix("plugin:mihomo|") {
        return mihomo::dispatch_mihomo_command(state, mihomo_cmd, &args).await;
    }
    if let Some(res) = handle_system_command(state, cmd).await {
        return res;
    }
    if let Some(res) = handle_profile_command(state, cmd, &args).await {
        return res;
    }
    if let Some(res) = handle_backup_command(state, cmd, &args).await {
        return res;
    }
    if let Some(res) = handle_runtime_and_dns_command(state, cmd, &args).await {
        return res;
    }
    handle_core_and_misc_command(state, cmd, &args).await
}

async fn handle_system_command(state: &SharedState, cmd: &str) -> Option<CmdResult<JsonValue>> {
    let out = match cmd {
        "get_system_info" => ok_json(json!({
            "system_name": std::env::consts::OS,
            "system_version": read_os_version(),
        })),
        "get_app_uptime" => Ok(json!(state.started_at.elapsed().as_millis() as u64)),
        "get_runtime_state" => Ok(state.run_state_json()),
        "get_pending_failures"
        | "get_installed_apps"
        | "get_default_proxy_domains"
        | "get_process_catalog"
        | "get_app_proxy_logs" => Ok(json!([])),
        "get_sidecar_failure" => Ok(json!({ "revision": 0, "detail": null })),
        "get_core_startup_error" => {
            let err = state.runtime.read().await.core_error.clone();
            Ok(err.map_or(
                JsonValue::Null,
                |detail| json!({ "kind": "startFailed", "detail": detail }),
            ))
        }
        "take_dns_override_notice" | "take_service_repair_notice" => Ok(json!(false)),
        "take_service_fallback_notice" | "take_service_owner_notice" => Ok(JsonValue::Null),
        "take_discarded_keys_notice" => Ok(state.runtime.write().await.discarded_keys.take().into()),
        "get_network_interfaces" => Ok(json!(list_interface_names())),
        "get_network_interfaces_info" => ok_json(list_interfaces_info()),
        "get_system_hostname" => Ok(json!(gethostname::gethostname().to_string_lossy().into_owned())),
        "get_app_dir" => Ok(json!(state.data_dir.to_string_lossy().into_owned())),
        "get_sys_proxy" => get_sys_proxy(state).await,
        "get_auto_proxy" => Ok(json!({ "enable": false, "url": "" })),
        "get_embedded_server_port" => Ok(json!(state.bind_port)),
        "get_clash_logs" => Ok(json!(state.get_core_logs())),
        "copy_clash_env"
        | "continue_with_sidecar"
        | "open_devtools"
        | "cancel_update_download"
        | "entry_lightweight_mode"
        | "view_profile"
        | "export_diagnostic_info" => Ok(JsonValue::Null),
        "restart_app" => {
            let state_clone = std::sync::Arc::clone(state);
            tokio::spawn(async move {
                let _ = core::restart_core(&state_clone).await;
            });
            Ok(JsonValue::Null)
        }
        "exit_app"
        | "install_service"
        | "uninstall_service"
        | "reinstall_service"
        | "repair_service"
        | "open_app_dir"
        | "open_logs_dir"
        | "open_core_dir"
        | "invoke_uwp_tool"
        | "install_update"
        | "copy_icon_file"
        | "export_local_backup" => unsupported(cmd),
        _ => return None,
    };
    Some(out)
}

async fn get_sys_proxy(state: &SharedState) -> CmdResult<JsonValue> {
    let verge = state.verge.read().await.clone();
    let clash = state.clash.read().await;
    let mixed_port = config::mixed_port_of(&clash, &verge);
    drop(clash);
    let host = verge.proxy_host.as_deref().unwrap_or("127.0.0.1");
    let bypass = verge.system_proxy_bypass.as_deref().unwrap_or("");
    Ok(json!({
        "enable": verge.enable_system_proxy.unwrap_or(false),
        "server": format!("{host}:{mixed_port}"),
        "bypass": bypass,
    }))
}

async fn handle_profile_command(state: &SharedState, cmd: &str, args: &JsonValue) -> Option<CmdResult<JsonValue>> {
    let out = match cmd {
        "get_profiles" => ok_json(state.profiles.read().await.clone()),
        "enhance_profiles" => core::apply_runtime_config(state)
            .await
            .map_err(|e| CommandFailure::coded("PROFILE_ENHANCE_FAILED", format!("{e:#}")))
            .and_then(ok_json),
        "patch_profiles_config" => patch_profiles_config(state, args).await,
        "create_profile" => {
            let item = args.get("item").cloned().unwrap_or(JsonValue::Null);
            profiles::create_profile(state, &item, opt_str(args, "fileData")).await
        }
        "import_profile" => match req_str(args, "url") {
            Ok(url) => {
                let option: Option<PrfOption> = args
                    .get("option")
                    .filter(|v| !v.is_null())
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                profiles::import_profile(state, url, option).await
            }
            Err(err) => Err(err),
        },
        "reorder_profile" => reorder_profile_cmd(state, args).await,
        "update_profile" => match req_str(args, "index") {
            Ok(uid) => {
                let option: Option<PrfOption> = args
                    .get("option")
                    .filter(|v| !v.is_null())
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                profiles::update_remote_profile(state, uid, option).await
            }
            Err(err) => Err(err),
        },
        "patch_profile" => match req_str(args, "index") {
            Ok(uid) => {
                let patch = args.get("profile").cloned().unwrap_or(JsonValue::Null);
                profiles::patch_profile(state, uid, &patch).await
            }
            Err(err) => Err(err),
        },
        "delete_profile" => match req_str(args, "index") {
            Ok(uid) => profiles::delete_profile(state, uid).await,
            Err(err) => Err(err),
        },
        "read_profile_file" => match req_str(args, "index") {
            Ok(uid) => profiles::read_profile_file(state, uid).await.and_then(ok_json),
            Err(err) => Err(err),
        },
        "save_profile_file" => match req_str(args, "index") {
            Ok(uid) => profiles::save_profile_file(state, uid, opt_str(args, "fileData").unwrap_or(""))
                .await
                .and_then(ok_json),
            Err(err) => Err(err),
        },
        "get_next_update_time" => match req_str(args, "uid") {
            Ok(uid) => Ok(json!(profiles::get_next_update_time(state, uid).await)),
            Err(err) => Err(err),
        },
        _ => return None,
    };
    Some(out)
}

async fn reorder_profile_cmd(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let active = req_str(args, "activeId")?;
    let over = req_str(args, "overId")?;
    let snapshot = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        profiles.reorder(active, over);
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::coded("PROFILE_REORDER_FAILED", format!("{e:#}")))?;
    Ok(JsonValue::Null)
}

async fn handle_backup_command(state: &SharedState, cmd: &str, args: &JsonValue) -> Option<CmdResult<JsonValue>> {
    let out = match cmd {
        "create_local_backup" => backup::create_local_backup(state).await,
        "list_local_backup" => backup::list_local_backup(state).await.and_then(ok_json),
        "delete_local_backup" => match req_str(args, "filename") {
            Ok(f) => backup::delete_local_backup(state, f).await,
            Err(e) => Err(e),
        },
        "restore_local_backup" => match req_str(args, "filename") {
            Ok(f) => backup::restore_local_backup(state, f).await,
            Err(e) => Err(e),
        },
        "import_local_backup" => match req_str(args, "source") {
            Ok(s) => backup::import_local_backup(state, s).await.and_then(ok_json),
            Err(e) => Err(e),
        },
        "save_webdav_config" => save_webdav_config(state, args).await,
        "create_webdav_backup" => backup::create_webdav_backup(state).await,
        "list_webdav_backup" => backup::list_webdav_backup(state).await.and_then(ok_json),
        "delete_webdav_backup" => match req_str(args, "filename") {
            Ok(f) => backup::delete_webdav_backup(state, f).await,
            Err(e) => Err(e),
        },
        "restore_webdav_backup" => match req_str(args, "filename") {
            Ok(f) => backup::restore_webdav_backup(state, f).await,
            Err(e) => Err(e),
        },
        _ => return None,
    };
    Some(out)
}

async fn handle_runtime_and_dns_command(
    state: &SharedState,
    cmd: &str,
    args: &JsonValue,
) -> Option<CmdResult<JsonValue>> {
    let out = match cmd {
        "sync_runtime_providers" | "update_proxy_chain_config_in_runtime" => core::apply_runtime_config(state)
            .await
            .map_err(|e| CommandFailure::plain(format!("{e:#}")))
            .and_then(ok_json),
        "get_runtime_config" => {
            let cfg = state.runtime.read().await.config.clone();
            match cfg {
                Some(map) => ok_json(map),
                None => Ok(JsonValue::Null),
            }
        }
        "get_runtime_yaml" => {
            let cfg = state.runtime.read().await.config.clone();
            match cfg {
                Some(cfg) => serde_yaml_ng::to_string(&cfg)
                    .map(|y| json!(y))
                    .map_err(CommandFailure::plain),
                None => Err(CommandFailure::plain("runtime config is not available")),
            }
        }
        "get_runtime_logs" => ok_json(state.runtime.read().await.chain_logs.clone()),
        "get_runtime_proxy_chain_config" => match req_str(args, "proxyChainExitNode") {
            Ok(node) => get_runtime_proxy_chain_config(state, node).await,
            Err(e) => Err(e),
        },
        "save_dns_config" => save_dns_config(state, args).await,
        "apply_dns_config" => {
            if args.get("apply").and_then(JsonValue::as_bool).unwrap_or(false) {
                let _ = core::apply_runtime_config(state).await;
            }
            Ok(JsonValue::Null)
        }
        "set_dns_override" => set_dns_override(state, args).await,
        "get_dns_config_content" => {
            let path = state.data_dir.join(DNS_CONFIG_FILE);
            if path.is_file() {
                fs::read_to_string(&path)
                    .await
                    .map(|t| json!(t))
                    .map_err(CommandFailure::plain)
            } else {
                Ok(JsonValue::Null)
            }
        }
        "validate_dns_config" => {
            let path = state.data_dir.join(DNS_CONFIG_FILE);
            if !path.is_file() {
                ok_json(core::ValidationOutcome::Valid)
            } else {
                match fs::read_to_string(&path).await {
                    Ok(text) => ok_json(core::validate_yaml_mapping(&text)),
                    Err(e) => Err(CommandFailure::plain(e)),
                }
            }
        }
        _ => return None,
    };
    Some(out)
}

async fn handle_core_and_misc_command(state: &SharedState, cmd: &str, args: &JsonValue) -> CmdResult<JsonValue> {
    match cmd {
        "get_verge_config" => ok_json(state.verge.read().await.clone()),
        "patch_verge_config" => patch_verge_config(state, args).await,
        "get_clash_info" => get_clash_info(state).await,
        "patch_clash_config" => patch_clash_config(state, args).await,
        "patch_clash_mode" => patch_clash_mode(state, req_str(args, "payload")?).await,
        "get_clash_mode" => {
            let mode = state
                .clash
                .read()
                .await
                .get("mode")
                .and_then(YamlValue::as_str)
                .map(str::to_owned);
            Ok(json!(mode))
        }
        "restart_core" => {
            core::restart_core(state)
                .await
                .map_err(|e| CommandFailure::coded("CORE_RESTART_FAILED", format!("{e:#}")))?;
            Ok(JsonValue::Null)
        }
        "change_clash_core" => change_clash_core(state, req_str(args, "clashCore")?).await,
        "upgrade_clash_core" => {
            let force = args.get("force").and_then(JsonValue::as_bool).unwrap_or(false);
            let _ = mihomo::dispatch_mihomo_command(state, "upgrade_core", &json!({ "force": force })).await?;
            state.emit("verge://refresh-clash-config", JsonValue::Null);
            Ok(json!({ "upgraded": true }))
        }
        "probe_listener" => Ok(probe_listener(args)),
        "save_proxy_ports" => save_proxy_ports(state, args).await,
        "test_delay" => test_delay(state, req_str(args, "url")?).await,
        "get_proxy_view" => get_proxy_view(state).await,
        "record_selected_node" => {
            record_selected_node(state, req_str(args, "groupName")?, req_str(args, "node")?).await
        }
        "switch_proxy_node" => switch_proxy_node(state, args).await,
        "download_icon_cache" => download_icon_cache(state, req_str(args, "url")?, req_str(args, "name")?).await,
        "get_unlock_items" => ok_json(clash_verge_media_unlock::default_unlock_items()),
        "check_media_unlock" => check_media_unlock(state).await,
        "check_media_unlock_item" => check_media_unlock_item(state, req_str(args, "name")?).await,
        other => unsupported(other),
    }
}

fn read_os_version() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                return val.trim_matches('"').to_owned();
            }
        }
    }
    std::env::consts::ARCH.to_owned()
}

fn list_interface_names() -> Vec<String> {
    NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .map(|iface| iface.name)
        .collect()
}

fn list_interfaces_info() -> Vec<JsonValue> {
    NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .map(|iface| {
            let addrs: Vec<JsonValue> = iface
                .addr
                .into_iter()
                .map(|addr| match addr {
                    network_interface::Addr::V4(v4) => json!({ "V4": { "ip": v4.ip.to_string() } }),
                    network_interface::Addr::V6(v6) => json!({ "V6": { "ip": v6.ip.to_string() } }),
                })
                .collect();
            json!({
                "name": iface.name,
                "addr": addrs,
                "mac_addr": iface.mac_addr,
            })
        })
        .collect()
}

async fn get_clash_info(state: &SharedState) -> CmdResult<JsonValue> {
    let verge = state.verge.read().await;
    let clash = state.clash.read().await;
    let server = clash
        .get("external-controller")
        .and_then(YamlValue::as_str)
        .unwrap_or(config::DEFAULT_EXTERNAL_CONTROLLER)
        .to_owned();
    let secret = clash.get("secret").and_then(YamlValue::as_str).map(str::to_owned);
    let mixed_port = config::mixed_port_of(&clash, &verge);
    let socks_port = config::socks_port_of(&clash, &verge);
    let port = config::http_port_of(&clash, &verge);
    drop(clash);
    drop(verge);
    Ok(json!({
        "mixed_port": mixed_port,
        "socks_port": socks_port,
        "port": port,
        "server": server,
        "secret": secret,
    }))
}

const CORE_RESTART_KEYS: &[&str] = &[
    "enable_tun_mode",
    "enable_dns_settings",
    "enable_builtin_enhanced",
    "enable_external_controller",
    "verge_mixed_port",
    "verge_socks_port",
    "verge_socks_enabled",
    "verge_port",
    "verge_http_enabled",
    "verge_redir_port",
    "verge_redir_enabled",
    "verge_tproxy_port",
    "verge_tproxy_enabled",
];

async fn patch_verge_config(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let patch = args.get("payload").cloned().unwrap_or_else(|| json!({}));
    let needs_apply = patch
        .as_object()
        .is_some_and(|obj| obj.keys().any(|k| CORE_RESTART_KEYS.contains(&k.as_str())));

    let snapshot = {
        let mut verge = state.verge.write().await;
        verge
            .apply_patch(&patch)
            .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
        verge.clone()
    };
    config::save_verge_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    state.emit("verge://refresh-verge-config", JsonValue::Null);
    if needs_apply {
        let _ = core::apply_runtime_config(state).await;
    }
    Ok(JsonValue::Null)
}

async fn patch_clash_config(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let payload = args.get("payload").cloned().unwrap_or_else(|| json!({}));
    let patch_yaml: Mapping = serde_json::from_value(payload.clone())
        .map_err(|e| CommandFailure::coded("CLASH_CONFIG_UPDATE_FAILED", format!("invalid yaml mapping: {e}")))?;

    let needs_restart = patch_yaml.keys().filter_map(YamlValue::as_str).any(|k| {
        matches!(
            k,
            "secret" | "external-controller" | "tun" | "mixed-port" | "socks-port" | "port"
        )
    });

    let snapshot = {
        let mut clash = state.clash.write().await;
        for (k, v) in patch_yaml {
            if k.as_str() == Some("tun")
                && let YamlValue::Mapping(patch_tun) = v
            {
                let mut tun = clash
                    .get("tun")
                    .and_then(YamlValue::as_mapping)
                    .cloned()
                    .unwrap_or_default();
                for (tk, tv) in patch_tun {
                    tun.insert(tk, tv);
                }
                clash.insert(k, YamlValue::Mapping(tun));
            } else {
                clash.insert(k, v);
            }
        }
        clash.clone()
    };
    config::save_clash_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::coded("CLASH_CONFIG_UPDATE_FAILED", format!("{e:#}")))?;

    if needs_restart {
        let _ = core::apply_runtime_config(state).await;
    } else if state.is_core_running() {
        let _ = mihomo::dispatch_mihomo_command(state, "patch_base_config", &json!({ "data": payload })).await;
    }
    state.emit("verge://refresh-clash-config", JsonValue::Null);
    Ok(JsonValue::Null)
}

async fn patch_clash_mode(state: &SharedState, mode: &str) -> CmdResult<JsonValue> {
    let snapshot = {
        let mut clash = state.clash.write().await;
        clash.insert("mode".into(), YamlValue::String(mode.to_owned()));
        clash.clone()
    };
    config::save_clash_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::coded("CLASH_MODE_UPDATE_FAILED", format!("{e:#}")))?;
    if state.is_core_running() {
        let _ = mihomo::dispatch_mihomo_command(state, "patch_base_config", &json!({ "data": { "mode": mode } })).await;
    }
    state.emit("verge://refresh-clash-config", JsonValue::Null);
    Ok(JsonValue::Null)
}

async fn change_clash_core(state: &SharedState, clash_core: &str) -> CmdResult<JsonValue> {
    if let Err(err) = core::resolve_core_binary(state, clash_core) {
        return ok_json(Some(CommandFailure::coded("CORE_CHANGE_FAILED", format!("{err:#}"))));
    }
    let snapshot = {
        let mut verge = state.verge.write().await;
        verge.clash_core = Some(clash_core.to_owned());
        verge.clone()
    };
    config::save_verge_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::coded("CORE_CHANGE_FAILED", format!("{e:#}")))?;
    match core::restart_core(state).await {
        Ok(()) => {
            state.emit(
                "verge://notice-message",
                json!(["config_core::change_success", clash_core]),
            );
            Ok(JsonValue::Null)
        }
        Err(err) => {
            let msg = format!("{err:#}");
            state.emit("verge://notice-message", json!(["config_core::change_error", msg]));
            ok_json(Some(CommandFailure::coded("CORE_CHANGE_FAILED", msg)))
        }
    }
}

fn probe_listener(args: &JsonValue) -> JsonValue {
    let Some(req) = args.get("request") else {
        return json!({ "status": "invalid", "message": "missing request" });
    };
    let address = req.get("address").and_then(JsonValue::as_str).unwrap_or("");
    let Ok(addr) = SocketAddr::from_str(address) else {
        return json!({ "status": "invalid", "message": format!("invalid address: {address}") });
    };
    let transports = req
        .get("transports")
        .and_then(JsonValue::as_array)
        .map_or_default(|a| a.iter().filter_map(JsonValue::as_str).collect::<Vec<_>>());

    for transport in transports {
        let busy = match transport {
            "tcp" => TcpListener::bind(addr).is_err(),
            "udp" => UdpSocket::bind(addr).is_err(),
            _ => false,
        };
        if busy {
            return json!({
                "status": "conflict",
                "port": addr.port(),
                "transport": transport,
            });
        }
    }
    json!({ "status": "available" })
}

async fn save_proxy_ports(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let Some(settings) = args.get("settings") else {
        return Err(CommandFailure::plain("missing settings"));
    };
    let mixed = settings
        .get("mixedPort")
        .and_then(JsonValue::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .unwrap_or(config::DEFAULT_MIXED_PORT);

    let read_toggle = |key: &str| {
        let obj = settings.get(key);
        let enabled = obj
            .and_then(|o| o.get("enabled"))
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        let port = obj
            .and_then(|o| o.get("port"))
            .and_then(JsonValue::as_u64)
            .and_then(|v| u16::try_from(v).ok());
        (enabled, port)
    };

    let (socks_en, socks_port) = read_toggle("socks");
    let (http_en, http_port) = read_toggle("http");
    let (redir_en, redir_port) = read_toggle("redir");
    let (tproxy_en, tproxy_port) = read_toggle("tproxy");

    let snapshot = {
        let mut verge = state.verge.write().await;
        verge.verge_mixed_port = Some(mixed);
        verge.verge_socks_enabled = Some(socks_en);
        if let Some(p) = socks_port {
            verge.verge_socks_port = Some(p);
        }
        verge.verge_http_enabled = Some(http_en);
        if let Some(p) = http_port {
            verge.verge_port = Some(p);
        }
        verge.verge_redir_enabled = Some(redir_en);
        if let Some(p) = redir_port {
            verge.verge_redir_port = Some(p);
        }
        verge.verge_tproxy_enabled = Some(tproxy_en);
        if let Some(p) = tproxy_port {
            verge.verge_tproxy_port = Some(p);
        }
        verge.clone()
    };
    config::save_verge_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let _ = core::apply_runtime_config(state).await;
    state.emit("verge://refresh-verge-config", JsonValue::Null);
    state.emit("verge://refresh-clash-config", JsonValue::Null);
    Ok(json!({ "status": "saved" }))
}

async fn test_delay(state: &SharedState, url: &str) -> CmdResult<JsonValue> {
    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let client = state
        .build_proxy_client(true, mixed_port, false, 10)
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let started = std::time::Instant::now();
    let res = tokio::time::timeout(Duration::from_secs(10), client.get(url).send()).await;
    match res {
        Ok(Ok(_)) => Ok(json!(started.elapsed().as_millis().min(60_000) as u32)),
        Ok(Err(err)) => Err(CommandFailure::plain(format!("delay test failed: {err}"))),
        Err(_) => Err(CommandFailure::plain("delay test timed out")),
    }
}

async fn get_proxy_view(state: &SharedState) -> CmdResult<JsonValue> {
    let (proxies, providers) = tokio::join!(
        mihomo::get_json(state, "/proxies"),
        mihomo::get_json(state, "/providers/proxies")
    );
    let proxies = proxies.map_err(|e| CommandFailure::coded("CORE_NOT_RUNNING", format!("{e:#}")))?;
    let runtime_cfg = state.runtime.read().await.config.clone();
    let view = proxy_view::build_proxy_view(runtime_cfg.as_ref(), &proxies, providers.ok().as_ref());
    ok_json(view)
}

async fn record_selected_node(state: &SharedState, group_name: &str, node: &str) -> CmdResult<JsonValue> {
    let snapshot = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        let Some(current_uid) = profiles.current.clone() else {
            return Ok(JsonValue::Null);
        };
        if let Ok(item) = profiles.get_item_mut(current_uid.as_str()) {
            let selected = item.selected.get_or_insert_with(Vec::new);
            if let Some(existing) = selected.iter_mut().find(|s| s.name.as_deref() == Some(group_name)) {
                existing.now = Some(ViewString::from(node));
            } else {
                selected.push(PrfSelected {
                    name: Some(ViewString::from(group_name)),
                    now: Some(ViewString::from(node)),
                });
            }
        }
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    Ok(JsonValue::Null)
}

async fn switch_proxy_node(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let group_name = req_str(args, "groupName")?;
    let proxy_name = req_str(args, "proxyName")?;
    let unfix = args.get("unfix").and_then(JsonValue::as_bool).unwrap_or(false);
    let endpoint = mihomo::require_endpoint(state).await?;
    let encoded = percent_encoding::utf8_percent_encode(group_name, percent_encoding::NON_ALPHANUMERIC);
    if unfix {
        let _ = mihomo::mihomo_request(
            state,
            &endpoint,
            Method::DELETE,
            &format!("/proxies/{encoded}"),
            &[],
            None,
        )
        .await;
    } else {
        mihomo::mihomo_request(
            state,
            &endpoint,
            Method::PUT,
            &format!("/proxies/{encoded}"),
            &[],
            Some(json!({ "name": proxy_name })),
        )
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    }
    record_selected_node(state, group_name, proxy_name).await?;
    state.emit("verge://refresh-proxy-config", JsonValue::Null);
    Ok(JsonValue::Null)
}

async fn patch_profiles_config(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let current = args
        .get("profiles")
        .and_then(|p| p.get("current"))
        .and_then(JsonValue::as_str);
    let snapshot = {
        let _lock = state.profile_write_lock.lock().await;
        let mut profiles = state.profiles.write().await;
        let next = current.map(ViewString::from);
        profiles.patch_current(next.as_ref());
        profiles.clone()
    };
    config::save_profiles(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let outcome = core::apply_runtime_config(state)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    if let Some(uid) = current {
        state.emit("profile-changed", json!(uid));
    }
    state.emit("verge://refresh-profiles", JsonValue::Null);
    ok_json(outcome)
}

async fn get_runtime_proxy_chain_config(state: &SharedState, exit_node: &str) -> CmdResult<JsonValue> {
    let cfg = state
        .runtime
        .read()
        .await
        .config
        .clone()
        .ok_or_else(|| CommandFailure::plain("runtime config unavailable"))?;
    let Some(YamlValue::Sequence(proxies)) = cfg.get("proxies") else {
        return Err(CommandFailure::plain("failed to get proxies"));
    };
    let mut name = Some(exit_node);
    let mut chain = Vec::new();
    while let Some(proxy) = proxies.iter().find(|p| {
        p.as_mapping()
            .is_some_and(|m| m.get("name").and_then(YamlValue::as_str) == name && m.get("dialer-proxy").is_some())
    }) {
        chain.push(proxy);
        name = proxy.get("dialer-proxy").and_then(YamlValue::as_str);
    }
    if let Some(entry) = proxies
        .iter()
        .find(|p| p.as_mapping().and_then(|m| m.get("name")).and_then(YamlValue::as_str) == name)
        && !chain.is_empty()
    {
        chain.push(entry);
    }
    chain.reverse();
    let mut out = HashMap::new();
    out.insert("proxies", chain);
    let yaml = serde_yaml_ng::to_string(&out).map_err(CommandFailure::plain)?;
    Ok(json!(yaml))
}

async fn save_dns_config(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let dns_val = args.get("dnsConfig").cloned().unwrap_or_else(|| json!({}));
    let mapping: Mapping =
        serde_json::from_value(dns_val).map_err(|e| CommandFailure::plain(format!("invalid dns config: {e}")))?;
    config::write_yaml(&state.data_dir.join(DNS_CONFIG_FILE), &mapping)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    Ok(JsonValue::Null)
}

async fn set_dns_override(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let uid = req_str(args, "profileUid")?;
    let enabled = args.get("enabled").and_then(JsonValue::as_bool).unwrap_or(false);
    let confirmation = opt_str(args, "confirmation").map(str::to_owned);
    let snapshot = {
        let mut verge = state.verge.write().await;
        verge
            .profile_dns_settings
            .insert(uid.to_owned(), config::ProfileDnsSettings { enabled, confirmation });
        verge.clone()
    };
    config::save_verge_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let _ = core::apply_runtime_config(state).await;
    state.emit("verge://refresh-verge-config", JsonValue::Null);
    Ok(json!({ "status": "applied" }))
}

async fn save_webdav_config(state: &SharedState, args: &JsonValue) -> CmdResult<JsonValue> {
    let url = req_str(args, "url")?;
    let username = req_str(args, "username")?;
    let password = req_str(args, "password")?;
    let snapshot = {
        let mut verge = state.verge.write().await;
        verge.webdav_url = Some(url.to_owned());
        verge.webdav_username = Some(username.to_owned());
        verge.webdav_password = Some(password.to_owned());
        verge.clone()
    };
    config::save_verge_config(&state.data_dir, &snapshot)
        .await
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    state.emit("verge://refresh-verge-config", JsonValue::Null);
    Ok(JsonValue::Null)
}

async fn download_icon_cache(state: &SharedState, url: &str, name: &str) -> CmdResult<JsonValue> {
    let safe_name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    config::validate_single_filename(&safe_name).map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let dest = state.data_dir.join("icons").join(&safe_name);
    if dest.is_file() {
        return Ok(json!(dest.to_string_lossy().into_owned()));
    }
    let parsed = url::Url::parse(url).map_err(|e| CommandFailure::plain(format!("invalid icon url: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CommandFailure::plain("only http/https icon URLs are allowed"));
    }
    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let client = state
        .build_proxy_client(state.is_core_running(), mixed_port, false, 15)
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let bytes = client
        .get(parsed)
        .send()
        .await
        .map_err(CommandFailure::plain)?
        .bytes()
        .await
        .map_err(CommandFailure::plain)?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(CommandFailure::plain("icon file exceeds 2 MiB limit"));
    }
    fs::write(&dest, &bytes).await.map_err(CommandFailure::plain)?;
    Ok(json!(dest.to_string_lossy().into_owned()))
}

async fn check_media_unlock(state: &SharedState) -> CmdResult<JsonValue> {
    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let client = state
        .build_proxy_client(state.is_core_running(), mixed_port, false, 15)
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let items = clash_verge_media_unlock::check_media_unlock(&client, |_| {}).await;
    ok_json(items)
}

async fn check_media_unlock_item(state: &SharedState, name: &str) -> CmdResult<JsonValue> {
    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let client = state
        .build_proxy_client(state.is_core_running(), mixed_port, false, 15)
        .map_err(|e| CommandFailure::plain(format!("{e:#}")))?;
    let item = clash_verge_media_unlock::check_media_unlock_item(&client, name)
        .await
        .map_err(CommandFailure::plain)?;
    ok_json(item)
}
