use crate::state::{CmdResult, CommandFailure, ControllerEndpoint, SharedState};
use anyhow::{Context as _, Result, anyhow};
use axum::extract::ws::{Message as AxumMessage, WebSocket};
use futures_util::{SinkExt as _, StreamExt as _};
use http::Method;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde_json::{Value as JsonValue, json};
use tokio_tungstenite::tungstenite::Message as TsMessage;

const PATH_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'?')
    .add(b'{')
    .add(b'}')
    .add(b'/')
    .add(b'%')
    .add(b'+')
    .add(b'&')
    .add(b'=')
    .add(b'@')
    .add(b':');

fn enc(segment: &str) -> String {
    utf8_percent_encode(segment, PATH_ENCODE_SET).to_string()
}

pub async fn mihomo_request(
    state: &SharedState,
    endpoint: &ControllerEndpoint,
    method: Method,
    path: &str,
    query: &[(&str, String)],
    body: Option<JsonValue>,
) -> Result<JsonValue> {
    let url = if query.is_empty() {
        format!("{}{path}", endpoint.base_url())
    } else {
        url::Url::parse_with_params(&format!("{}{path}", endpoint.base_url()), query)
            .with_context(|| format!("build mihomo url {path}"))?
            .to_string()
    };
    let mut req = state.http_client.request(method, &url);
    if !endpoint.secret.is_empty() {
        req = req.bearer_auth(&endpoint.secret);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.with_context(|| format!("mihomo request {path}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!("mihomo {path} returned {status}: {text}"));
    }
    if text.trim().is_empty() {
        Ok(JsonValue::Null)
    } else {
        serde_json::from_str(&text).with_context(|| format!("parse mihomo response from {path}"))
    }
}

pub async fn require_endpoint(state: &SharedState) -> CmdResult<ControllerEndpoint> {
    state
        .controller_endpoint()
        .await
        .ok_or_else(|| CommandFailure::coded("CORE_NOT_RUNNING", "Mihomo core is not running"))
}

pub async fn get_json(state: &SharedState, path: &str) -> Result<JsonValue> {
    let endpoint = state
        .controller_endpoint()
        .await
        .ok_or_else(|| anyhow!("mihomo core is not running"))?;
    mihomo_request(state, &endpoint, Method::GET, path, &[], None).await
}

fn req_str<'a>(args: &'a JsonValue, key: &str) -> CmdResult<&'a str> {
    args.get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| CommandFailure::plain(format!("missing string argument: {key}")))
}

fn opt_str<'a>(args: &'a JsonValue, key: &str) -> Option<&'a str> {
    args.get(key).and_then(JsonValue::as_str)
}

fn map_err(err: anyhow::Error) -> CommandFailure {
    CommandFailure::plain(format!("{err:#}"))
}

type MihomoSpec = (Method, String, Vec<(&'static str, String)>, Option<JsonValue>);

fn build_mihomo_spec(cmd: &str, args: &JsonValue) -> CmdResult<MihomoSpec> {
    let spec = match cmd {
        "get_version" => (Method::GET, "/version".into(), vec![], None),
        "flush_fakeip" => (Method::POST, "/cache/fakeip/flush".into(), vec![], None),
        "flush_dns" => (Method::POST, "/cache/dns/flush".into(), vec![], None),
        "get_connections" => (Method::GET, "/connections".into(), vec![], None),
        "close_all_connections" => (Method::DELETE, "/connections".into(), vec![], None),
        "close_connection" => (
            Method::DELETE,
            format!("/connections/{}", enc(req_str(args, "connectionId")?)),
            vec![],
            None,
        ),
        "get_groups" => (Method::GET, "/group".into(), vec![], None),
        "get_group_by_name" => (
            Method::GET,
            format!("/group/{}", enc(req_str(args, "groupName")?)),
            vec![],
            None,
        ),
        "delay_group" => delay_group_spec(args)?,
        "get_proxy_providers" => (Method::GET, "/providers/proxies".into(), vec![], None),
        "get_proxy_provider_by_name" => (
            Method::GET,
            format!("/providers/proxies/{}", enc(req_str(args, "providerName")?)),
            vec![],
            None,
        ),
        "update_proxy_provider" => (
            Method::PUT,
            format!("/providers/proxies/{}", enc(req_str(args, "providerName")?)),
            vec![],
            None,
        ),
        "healthcheck_proxy_provider" => (
            Method::GET,
            format!("/providers/proxies/{}/healthcheck", enc(req_str(args, "providerName")?)),
            vec![],
            None,
        ),
        "healthcheck_node_in_provider" => healthcheck_node_spec(args)?,
        "get_proxies" => (Method::GET, "/proxies".into(), vec![], None),
        "get_proxy_by_name" => {
            let name = opt_str(args, "proxiesName")
                .or_else(|| opt_str(args, "proxyName"))
                .ok_or_else(|| CommandFailure::plain("missing string argument: proxiesName"))?;
            (Method::GET, format!("/proxies/{}", enc(name)), vec![], None)
        }
        "select_node_for_group" => (
            Method::PUT,
            format!("/proxies/{}", enc(req_str(args, "groupName")?)),
            vec![],
            Some(json!({ "name": req_str(args, "node")? })),
        ),
        "unfixed_proxy" => (
            Method::DELETE,
            format!("/proxies/{}", enc(req_str(args, "groupName")?)),
            vec![],
            None,
        ),
        "delay_proxy_by_name" => delay_proxy_spec(args)?,
        "get_rules" => (Method::GET, "/rules".into(), vec![], None),
        "get_rule_providers" => (Method::GET, "/providers/rules".into(), vec![], None),
        "update_rule_provider" => (
            Method::PUT,
            format!("/providers/rules/{}", enc(req_str(args, "providerName")?)),
            vec![],
            None,
        ),
        "get_base_config" => (Method::GET, "/configs".into(), vec![], None),
        "reload_config" => reload_config_spec(args)?,
        "patch_base_config" => (
            Method::PATCH,
            "/configs".into(),
            vec![],
            Some(args.get("data").cloned().unwrap_or_else(|| json!({}))),
        ),
        "update_geo" | "upgrade_geo" => (Method::POST, "/configs/geo".into(), vec![], None),
        "restart" => (Method::POST, "/restart".into(), vec![], None),
        "upgrade_core" => upgrade_core_spec(args),
        "upgrade_ui" => (Method::POST, "/upgrade/ui".into(), vec![], None),
        other => return Err(CommandFailure::plain(format!("unsupported mihomo command: {other}"))),
    };
    Ok(spec)
}

fn delay_group_spec(args: &JsonValue) -> CmdResult<MihomoSpec> {
    let name = req_str(args, "groupName")?;
    let url = req_str(args, "testUrl")?;
    let timeout = args.get("timeout").and_then(JsonValue::as_u64).unwrap_or(5000);
    let mut query = vec![("url", url.to_owned()), ("timeout", timeout.to_string())];
    if args.get("keepFixed").and_then(JsonValue::as_bool).unwrap_or(false) {
        query.push(("keep-fixed", "true".to_owned()));
    }
    Ok((Method::GET, format!("/group/{}/delay", enc(name)), query, None))
}

fn healthcheck_node_spec(args: &JsonValue) -> CmdResult<MihomoSpec> {
    let provider = req_str(args, "providerName")?;
    let proxy = req_str(args, "proxyName")?;
    let url = req_str(args, "testUrl")?;
    let timeout = args.get("timeout").and_then(JsonValue::as_u64).unwrap_or(5000);
    Ok((
        Method::GET,
        format!("/providers/proxies/{}/{}/healthcheck", enc(provider), enc(proxy)),
        vec![("url", url.to_owned()), ("timeout", timeout.to_string())],
        None,
    ))
}

fn delay_proxy_spec(args: &JsonValue) -> CmdResult<MihomoSpec> {
    let name = req_str(args, "proxyName")?;
    let url = req_str(args, "testUrl")?;
    let timeout = args.get("timeout").and_then(JsonValue::as_u64).unwrap_or(5000);
    Ok((
        Method::GET,
        format!("/proxies/{}/delay", enc(name)),
        vec![("url", url.to_owned()), ("timeout", timeout.to_string())],
        None,
    ))
}

fn reload_config_spec(args: &JsonValue) -> CmdResult<MihomoSpec> {
    let force = args.get("force").and_then(JsonValue::as_bool).unwrap_or(false);
    let config_path = req_str(args, "configPath")?;
    Ok((
        Method::PUT,
        "/configs".into(),
        vec![("force", force.to_string())],
        Some(json!({ "path": config_path })),
    ))
}

fn upgrade_core_spec(args: &JsonValue) -> MihomoSpec {
    let channel = opt_str(args, "channel").unwrap_or("auto");
    let force = args.get("force").and_then(JsonValue::as_bool).unwrap_or(false);
    let mut query = vec![("force", force.to_string())];
    if channel != "auto" {
        query.push(("channel", channel.to_owned()));
    }
    (Method::POST, "/upgrade".into(), query, None)
}

fn kebab_to_camel(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper_next = false;
    for ch in key.chars() {
        if ch == '-' {
            upper_next = true;
        } else if upper_next {
            out.push(ch.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Converts mihomo's kebab-case `/configs` payload to the camelCase `BaseConfig` shape
/// emitted by `tauri-plugin-mihomo`.
fn normalize_base_config(value: JsonValue) -> JsonValue {
    match value {
        JsonValue::Object(map) => JsonValue::Object(
            map.into_iter()
                .map(|(k, v)| (kebab_to_camel(&k), normalize_base_config(v)))
                .collect(),
        ),
        JsonValue::Array(items) => JsonValue::Array(items.into_iter().map(normalize_base_config).collect()),
        other => other,
    }
}

pub async fn dispatch_mihomo_command(state: &SharedState, cmd: &str, args: &JsonValue) -> CmdResult<JsonValue> {
    if matches!(cmd, "clear_all_ws_connections" | "update_controller" | "update_secret") {
        return Ok(JsonValue::Null);
    }
    let endpoint = require_endpoint(state).await?;
    let (method, path, query, body) = build_mihomo_spec(cmd, args)?;
    let resp = mihomo_request(state, &endpoint, method, &path, &query, body)
        .await
        .map_err(map_err)?;
    Ok(if cmd == "get_base_config" {
        normalize_base_config(resp)
    } else {
        resp
    })
}

pub async fn bridge_mihomo_ws(mut client: WebSocket, state: SharedState, kind: String, level: Option<String>) {
    let Some(endpoint) = state.controller_endpoint().await else {
        let _ = client.close().await;
        return;
    };

    let upstream_path = match kind.as_str() {
        "traffic" => "/traffic".to_owned(),
        "memory" => "/memory".to_owned(),
        "connections" | "connections_count" => "/connections".to_owned(),
        "logs" => {
            let lvl = level.unwrap_or_else(|| "info".to_owned()).to_ascii_lowercase();
            format!("/logs?level={}", enc(&lvl))
        }
        _ => {
            let _ = client.close().await;
            return;
        }
    };

    let count_only = kind == "connections_count";
    let upstream_url = endpoint.ws_url(&upstream_path);
    let Ok((upstream, _)) = tokio_tungstenite::connect_async(&upstream_url).await else {
        let _ = client.close().await;
        return;
    };

    let (mut client_tx, mut client_rx) = client.split();
    let (mut up_tx, mut up_rx) = upstream.split();

    loop {
        tokio::select! {
            msg = up_rx.next() => {
                match msg {
                    Some(Ok(TsMessage::Text(text))) => {
                        let out = if count_only {
                            let count = serde_json::from_str::<JsonValue>(&text)
                                .ok()
                                .and_then(|v| v.get("connections").and_then(JsonValue::as_array).map(Vec::len))
                                .unwrap_or(0);
                            json!({ "count": count }).to_string()
                        } else {
                            text.to_string()
                        };
                        if client_tx.send(AxumMessage::Text(out.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(TsMessage::Ping(data))) => {
                        let _ = up_tx.send(TsMessage::Pong(data)).await;
                    }
                    Some(Ok(TsMessage::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
            msg = client_rx.next() => {
                match msg {
                    Some(Ok(AxumMessage::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }

    let _ = up_tx.send(TsMessage::Close(None)).await;
    let _ = client_tx.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_config_keys_to_camel_case() {
        let raw = json!({
            "mixed-port": 7897,
            "allow-lan": false,
            "bind-address": "*",
            "geox-url": { "geo-ip": "a", "geo-site": "b" },
            "tun": { "dns-hijack": ["any:53"], "auto-detect-interface": true }
        });
        let out = normalize_base_config(raw);
        assert_eq!(out["mixedPort"], 7897);
        assert_eq!(out["allowLan"], false);
        assert_eq!(out["bindAddress"], "*");
        assert_eq!(out["geoxUrl"]["geoIp"], "a");
        assert_eq!(out["geoxUrl"]["geoSite"], "b");
        assert_eq!(out["tun"]["autoDetectInterface"], true);
    }
}
