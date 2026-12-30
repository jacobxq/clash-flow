use crate::commands;
use crate::config;
use crate::mihomo;
use crate::state::SharedState;
use axum::body::Bytes;
use axum::extract::ws::{Message as AxumMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use std::collections::HashMap;
use std::str::FromStr as _;
use tower_http::services::{ServeDir, ServeFile};

pub fn build_router(state: SharedState) -> Router {
    let index_file = state.web_dir.join("index.html");
    let static_service = ServeDir::new(&state.web_dir).fallback(ServeFile::new(index_file));

    Router::new()
        .route("/api/health", get(health))
        .route("/api/invoke/{command}", post(invoke_handler))
        .route("/api/proxy-fetch", post(proxy_fetch_handler))
        .route("/api/files/icons/{name}", get(icon_file_handler))
        .route("/api/backup/download/{filename}", get(backup_download_handler))
        .route("/api/backup/upload", post(backup_upload_handler))
        .route("/ws/events", get(ws_events_handler))
        .route("/ws/mihomo/{kind}", get(ws_mihomo_handler))
        .fallback_service(static_service)
        .with_state(state)
}

async fn health() -> Json<JsonValue> {
    Json(json!({ "status": "ok" }))
}

async fn invoke_handler(State(state): State<SharedState>, Path(command): Path<String>, body: Bytes) -> Response {
    let args: JsonValue = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(val) => val,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "code": "INVALID_JSON", "detail": format!("invalid request json: {err}") })),
                )
                    .into_response();
            }
        }
    };

    match commands::handle_command(&state, &command, args).await {
        Ok(val) => (StatusCode::OK, Json(val)).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, Json(err)).into_response(),
    }
}

#[derive(Deserialize)]
struct ProxyFetchRequest {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProxyFetchResponse {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    body: String,
}

async fn proxy_fetch_handler(State(state): State<SharedState>, Json(req): Json<ProxyFetchRequest>) -> Response {
    let Ok(parsed) = url::Url::parse(&req.url) else {
        return (StatusCode::BAD_REQUEST, "invalid URL").into_response();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return (StatusCode::BAD_REQUEST, "only http/https URLs are allowed").into_response();
    }

    let method = req
        .method
        .as_deref()
        .and_then(|m| http::Method::from_str(m).ok())
        .unwrap_or(http::Method::GET);

    let mixed_port = {
        let verge = state.verge.read().await;
        let clash = state.clash.read().await;
        config::mixed_port_of(&clash, &verge)
    };
    let Ok(client) = state.build_proxy_client(state.is_core_running(), mixed_port, false, 10) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "failed to create http client").into_response();
    };

    let mut builder = client.request(method, parsed);
    for (k, v) in req.headers {
        if let (Ok(name), Ok(val)) = (
            http::header::HeaderName::from_str(&k),
            http::header::HeaderValue::from_str(&v),
        ) {
            builder = builder.header(name, val);
        }
    }
    if let Some(body) = req.body {
        builder = builder.body(body);
    }

    let resp = match builder.send().await {
        Ok(r) => r,
        Err(err) => return (StatusCode::BAD_GATEWAY, format!("upstream request failed: {err}")).into_response(),
    };
    let status = resp.status();
    let status_text = status.canonical_reason().unwrap_or("").to_owned();
    let headers = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.as_str().to_owned(), s.to_owned())))
        .collect();
    let bytes = match resp.bytes().await {
        Ok(b) => b,
        Err(err) => return (StatusCode::BAD_GATEWAY, format!("read response failed: {err}")).into_response(),
    };
    if bytes.len() > 2 * 1024 * 1024 {
        return (StatusCode::BAD_GATEWAY, "upstream response exceeds 2 MiB limit").into_response();
    }
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Json(ProxyFetchResponse {
        status: status.as_u16(),
        status_text,
        headers,
        body,
    })
    .into_response()
}

fn guess_content_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".ico") {
        "image/x-icon"
    } else if lower.ends_with(".zip") {
        "application/zip"
    } else {
        "application/octet-stream"
    }
}

async fn icon_file_handler(State(state): State<SharedState>, Path(name): Path<String>) -> Response {
    if config::validate_single_filename(&name).is_err() {
        return (StatusCode::BAD_REQUEST, "invalid filename").into_response();
    }
    let path = state.data_dir.join("icons").join(&name);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(guess_content_type(&name)),
            );
            (StatusCode::OK, headers, bytes).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "icon not found").into_response(),
    }
}

async fn backup_download_handler(State(state): State<SharedState>, Path(filename): Path<String>) -> Response {
    if config::validate_single_filename(&filename).is_err() {
        return (StatusCode::BAD_REQUEST, "invalid filename").into_response();
    }
    let path = state.data_dir.join("backups").join(&filename);
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
            if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
                headers.insert(header::CONTENT_DISPOSITION, disp);
            }
            (StatusCode::OK, headers, bytes).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, "backup not found").into_response(),
    }
}

async fn backup_upload_handler(State(state): State<SharedState>, body: Bytes) -> Response {
    if body.is_empty() || body.len() > 32 * 1024 * 1024 {
        return (StatusCode::BAD_REQUEST, "backup file must be between 1 byte and 32 MiB").into_response();
    }
    let filename = format!(".upload-{}.zip", nanoid::nanoid!(12));
    let dest = state.data_dir.join("backups").join(&filename);
    if let Err(err) = tokio::fs::write(&dest, &body).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("failed to save upload: {err}"),
        )
            .into_response();
    }
    Json(json!({ "path": dest.to_string_lossy().into_owned() })).into_response()
}

async fn ws_events_handler(ws: WebSocketUpgrade, State(state): State<SharedState>) -> Response {
    ws.on_upgrade(move |socket| handle_events_socket(socket, state))
}

async fn handle_events_socket(socket: WebSocket, state: SharedState) {
    let mut rx = state.events_tx.subscribe();
    let (mut tx, mut client_rx) = socket.split();

    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(event) => {
                        if let Ok(text) = serde_json::to_string(&event)
                            && tx.send(AxumMessage::Text(text.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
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
}

#[derive(Deserialize)]
struct MihomoWsQuery {
    level: Option<String>,
}

async fn ws_mihomo_handler(
    ws: WebSocketUpgrade,
    State(state): State<SharedState>,
    Path(kind): Path<String>,
    Query(query): Query<MihomoWsQuery>,
) -> Response {
    ws.on_upgrade(move |socket| mihomo::bridge_mihomo_ws(socket, state, kind, query.level))
}
