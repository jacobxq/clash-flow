use crate::config::VergeConfig;
use clash_verge_profile::IProfiles;
use serde::Serialize;
use serde_json::Value as JsonValue;
use serde_yaml_ng::Mapping;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::process::Child;
use tokio::sync::{Mutex, RwLock, broadcast};
use tristr::alias::String as ViewString;

pub const MAX_LOG_LINES: usize = 500;

#[derive(Debug, Clone, Serialize)]
pub struct CommandFailure {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<String>,
}

impl CommandFailure {
    pub fn coded(code: &str, detail: impl std::fmt::Display) -> Self {
        Self {
            code: Some(code.to_owned()),
            detail: detail.to_string(),
            operation: None,
        }
    }

    pub fn plain(detail: impl std::fmt::Display) -> Self {
        Self {
            code: None,
            detail: detail.to_string(),
            operation: None,
        }
    }
}

pub type CmdResult<T = JsonValue> = Result<T, CommandFailure>;

#[derive(Debug, Clone, Serialize)]
pub struct ServerEvent {
    pub event: String,
    pub payload: JsonValue,
}

#[derive(Debug, Clone)]
pub struct ControllerEndpoint {
    pub port: u16,
    pub secret: String,
}

impl ControllerEndpoint {
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn ws_url(&self, path: &str) -> String {
        if self.secret.is_empty() {
            format!("ws://127.0.0.1:{}{path}", self.port)
        } else {
            let sep = if path.contains('?') { '&' } else { '?' };
            let encoded = percent_encoding::utf8_percent_encode(&self.secret, percent_encoding::NON_ALPHANUMERIC);
            format!("ws://127.0.0.1:{}{path}{sep}token={encoded}", self.port)
        }
    }
}

#[derive(Default)]
pub struct RuntimeSnapshot {
    pub config: Option<Mapping>,
    pub chain_logs: HashMap<ViewString, Vec<(ViewString, ViewString)>>,
    pub discarded_keys: Option<String>,
    pub core_error: Option<String>,
}

#[derive(Default)]
pub struct CoreProcess {
    pub child: Option<Child>,
    pub endpoint: Option<ControllerEndpoint>,
    pub binary_path: Option<PathBuf>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub web_dir: PathBuf,
    pub bind_port: u16,
    pub core_bin_override: Option<PathBuf>,
    pub resources_dir_override: Option<PathBuf>,
    pub started_at: Instant,
    pub verge: RwLock<VergeConfig>,
    pub clash: RwLock<Mapping>,
    pub profiles: RwLock<IProfiles>,
    pub runtime: RwLock<RuntimeSnapshot>,
    pub core: Mutex<CoreProcess>,
    pub core_running: AtomicBool,
    pub core_op_in_flight: AtomicBool,
    pub core_logs: parking_lot::Mutex<VecDeque<String>>,
    pub profile_write_lock: Mutex<()>,
    pub events_tx: broadcast::Sender<ServerEvent>,
    pub http_client: reqwest::Client,
}

impl AppState {
    pub fn emit(&self, event: impl Into<String>, payload: JsonValue) {
        let _ = self.events_tx.send(ServerEvent {
            event: event.into(),
            payload,
        });
    }

    pub fn push_core_log(&self, line: String) {
        let mut logs = self.core_logs.lock();
        if logs.len() >= MAX_LOG_LINES {
            logs.pop_front();
        }
        logs.push_back(line);
    }

    pub fn get_core_logs(&self) -> Vec<String> {
        self.core_logs.lock().iter().cloned().collect()
    }

    pub fn is_core_running(&self) -> bool {
        self.core_running.load(Ordering::Acquire)
    }

    pub fn run_state_json(&self) -> JsonValue {
        let running = self.is_core_running();
        let is_admin = is_root_user();
        serde_json::json!({
            "mode": if running { "Sidecar" } else { "NotRunning" },
            "service": "notInstalled",
            "serviceUnavailableReason": null,
            "pendingAction": null,
            "sidecarAllowed": true,
            "isAdmin": is_admin,
            "opInFlight": self.core_op_in_flight.load(Ordering::Acquire),
            "serviceUsable": false,
            "tunCapable": is_admin,
            "serviceNeedsAttention": false,
        })
    }

    pub fn emit_run_state(&self) {
        self.emit("verge://run-state-changed", self.run_state_json());
    }

    pub async fn controller_endpoint(&self) -> Option<ControllerEndpoint> {
        self.core.lock().await.endpoint.clone()
    }

    pub fn build_proxy_client(
        &self,
        use_proxy: bool,
        mixed_port: u16,
        accept_invalid_certs: bool,
        timeout_secs: u64,
    ) -> anyhow::Result<reqwest::Client> {
        let mut builder = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs.max(1)))
            .danger_accept_invalid_certs(accept_invalid_certs);
        if use_proxy && self.is_core_running() {
            builder = builder.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}"))?);
        } else {
            builder = builder.no_proxy();
        }
        Ok(builder.build()?)
    }
}

pub type SharedState = Arc<AppState>;

#[cfg(unix)]
fn is_root_user() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
fn is_root_user() -> bool {
    false
}
