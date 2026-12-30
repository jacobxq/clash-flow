mod backup;
mod commands;
mod config;
mod core;
mod mihomo;
mod profiles;
mod proxy_view;
mod server;
mod state;

use crate::state::{AppState, RuntimeSnapshot};
use anyhow::{Context as _, Result};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr as _;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock, broadcast};

struct CliArgs {
    bind: String,
    data_dir: Option<PathBuf>,
    web_dir: PathBuf,
    core_bin: Option<PathBuf>,
    resources_dir: Option<PathBuf>,
}

fn parse_args() -> Result<CliArgs> {
    let mut bind = std::env::var("CLASH_FLOW_WEB_BIND").unwrap_or_else(|_| "127.0.0.1:9098".to_owned());
    let mut data_dir = std::env::var_os("CLASH_FLOW_DATA_DIR").map(PathBuf::from);
    let mut web_dir = std::env::var_os("CLASH_FLOW_WEB_DIR").map_or_else(|| PathBuf::from("./dist-web"), PathBuf::from);
    let mut core_bin = std::env::var_os("CLASH_FLOW_CORE_BIN").map(PathBuf::from);
    let mut resources_dir = std::env::var_os("CLASH_FLOW_RESOURCES_DIR").map(PathBuf::from);

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut take_val =
            |name: &str| -> Result<String> { args.next().with_context(|| format!("missing value for {name}")) };
        match flag.as_str() {
            "--bind" => bind = take_val("--bind")?,
            "--data-dir" => data_dir = Some(PathBuf::from(take_val("--data-dir")?)),
            "--web-dir" => web_dir = PathBuf::from(take_val("--web-dir")?),
            "--core-bin" => core_bin = Some(PathBuf::from(take_val("--core-bin")?)),
            "--resources-dir" => resources_dir = Some(PathBuf::from(take_val("--resources-dir")?)),
            "-h" | "--help" => {
                println!(
                    "clash-flow-web [--bind 127.0.0.1:9098] [--data-dir PATH] [--web-dir ./dist-web] [--core-bin PATH] [--resources-dir PATH]"
                );
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument: {other}"),
        }
    }

    Ok(CliArgs {
        bind,
        data_dir,
        web_dir,
        core_bin,
        resources_dir,
    })
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = parse_args()?;
    let bind_addr = SocketAddr::from_str(&cli.bind).with_context(|| format!("invalid bind address: {}", cli.bind))?;
    let data_dir = match cli.data_dir {
        Some(dir) => dir,
        None => config::default_data_dir()?,
    };
    config::ensure_dirs(&data_dir).await?;

    let verge = config::load_verge_config(&data_dir).await;
    let clash = config::load_clash_config(&data_dir).await;
    let profiles = config::load_profiles(&data_dir).await?;
    let (events_tx, _) = broadcast::channel(128);
    let http_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .context("build internal http client")?;

    let state = Arc::new(AppState {
        data_dir,
        web_dir: cli.web_dir,
        bind_port: bind_addr.port(),
        core_bin_override: cli.core_bin,
        resources_dir_override: cli.resources_dir,
        started_at: Instant::now(),
        verge: RwLock::new(verge),
        clash: RwLock::new(clash),
        profiles: RwLock::new(profiles),
        runtime: RwLock::new(RuntimeSnapshot::default()),
        core: Mutex::new(Default::default()),
        core_running: AtomicBool::new(false),
        core_op_in_flight: AtomicBool::new(false),
        core_logs: parking_lot::Mutex::new(Default::default()),
        profile_write_lock: Mutex::new(()),
        events_tx,
        http_client,
    });

    core::bootstrap_geo_assets(&state).await;
    if let Err(err) = core::start_core(&state).await {
        eprintln!("[clash-flow-web] warning: core failed to start: {err:#}");
    }
    core::spawn_auto_update_task(Arc::clone(&state));

    let app = server::build_router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("failed to bind {bind_addr}"))?;
    println!(
        "[clash-flow-web] listening on http://{bind_addr} (data_dir={}, web_dir={})",
        state.data_dir.display(),
        state.web_dir.display()
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("web server exited with error")?;

    println!("[clash-flow-web] shutting down mihomo core...");
    core::stop_core(&state).await;
    Ok(())
}
