mod chain;

use self::chain::load_chain_item;
use crate::config::dns::{DnsOverrideState, dns_override_source};
use crate::core::handle::Handle;
use crate::core::notify::NoticeStatus;
use crate::utils::dirs;
use crate::{
    config::{AppProxyApp, Config, IProfiles, IVerge, PrfItem, profiles::current_mapping},
    constants,
    utils::tmpl,
};
use anyhow::{Context as _, Result, bail};
use clash_verge_config_render::{
    ChainItem, ChainType, RenderProfile, RenderSettings, RenderedConfig, ResultLog, SeqMap, render,
};
use clash_verge_logging::{Type, logging};
use parking_lot::Mutex;
use serde_yaml_ng::{Mapping, Sequence, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use tokio::fs;
use tristr::alias::String;

struct ConfigValues {
    render: RenderSettings,
    app_proxy_apps: Vec<AppProxyApp>,
    app_proxy_domains: Vec<String>,
    app_proxy_processes: Vec<String>,
    app_proxy_direct: Vec<String>,
    enable_dns_settings: bool,
    dns_override_confirmation: Option<String>,
}

fn default_profile() -> RenderProfile {
    RenderProfile {
        config: Default::default(),
        profile_name: Default::default(),
        merge_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Merge(Mapping::new()),
        }),
        script_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Script(tmpl::ITEM_SCRIPT.into()),
        }),
        rules_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Rules(SeqMap::default()),
        }),
        proxies_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Proxies(SeqMap::default()),
        }),
        groups_item: Arc::new(ChainItem {
            uid: "".into(),
            data: ChainType::Groups(SeqMap::default()),
        }),
        global_merge: Arc::new(ChainItem {
            uid: "Merge".into(),
            data: ChainType::Merge(Mapping::new()),
        }),
        global_script: Arc::new(ChainItem {
            uid: "Script".into(),
            data: ChainType::Script(tmpl::ITEM_SCRIPT.into()),
        }),
    }
}

async fn chain_item_or_default(
    item: Option<&PrfItem>,
    default_item: impl FnOnce() -> Arc<ChainItem>,
) -> Arc<ChainItem> {
    if let Some(item) = item {
        load_chain_item(item).await.unwrap_or_else(default_item)
    } else {
        default_item()
    }
}

async fn get_config_values(profile_uid: &str) -> ConfigValues {
    let clash = Config::clash().await;
    let clash_arc = clash.latest_arc();
    let clash_config = clash_arc.0.clone();
    drop(clash_arc);
    drop(clash);

    let verge = Config::verge().await;

    let verge_arc = verge.latest_arc();
    let IVerge {
        ref enable_tun_mode,
        ref app_proxy_apps,
        ref app_proxy_domains,
        ref app_proxy_processes,
        ref app_proxy_direct,
        ref enable_builtin_enhanced,
        ref verge_socks_enabled,
        ref verge_http_enabled,
        ref enable_external_controller,
        ..
    } = **verge_arc;
    let enable_external_controller = enable_external_controller.unwrap_or(false);
    let app_proxy_apps = app_proxy_apps.clone().unwrap_or_default();
    let app_proxy_domains = app_proxy_domains.clone().unwrap_or_default();
    let app_proxy_processes = app_proxy_processes.clone().unwrap_or_default();
    let app_proxy_direct = app_proxy_direct.clone().unwrap_or_default();
    let dns_settings = verge_arc.dns_settings_for(profile_uid);
    let dns_override_confirmation = dns_settings.confirmation;

    let (enable_tun, enable_builtin, socks_enabled, http_enabled, enable_dns_settings) = (
        enable_tun_mode.unwrap_or(false),
        enable_builtin_enhanced.unwrap_or(true),
        verge_socks_enabled.unwrap_or(false),
        verge_http_enabled.unwrap_or(false),
        dns_settings.enabled,
    );

    #[cfg(not(target_os = "windows"))]
    let redir_enabled = if cfg!(target_os = "android") {
        false
    } else {
        verge_arc.verge_redir_enabled.unwrap_or(false)
    };

    #[cfg(target_os = "linux")]
    let tproxy_enabled = verge_arc.verge_tproxy_enabled.unwrap_or(false);

    drop(verge_arc);
    drop(verge);

    ConfigValues {
        render: RenderSettings {
            clash_config,
            enable_tun,
            enable_builtin,
            socks_enabled,
            http_enabled,
            enable_external_controller,
            #[cfg(not(target_os = "windows"))]
            redir_enabled,
            #[cfg(target_os = "linux")]
            tproxy_enabled,
        },
        app_proxy_apps,
        app_proxy_domains,
        app_proxy_processes,
        app_proxy_direct,
        enable_dns_settings,
        dns_override_confirmation,
    }
}

#[allow(clippy::cognitive_complexity)]
async fn collect_profile_items(profiles: &IProfiles) -> Result<RenderProfile> {
    let current_profile_uid = match profiles.current.clone() {
        Some(uid) => uid,
        None => return Ok(default_profile()),
    };

    let current = current_mapping(profiles)
        .await
        .with_context(|| format!("failed to read current profile \"{current_profile_uid}\""))?;

    let current_item = match profiles.get_item(&current_profile_uid) {
        Ok(item) => item,
        Err(err) => {
            return Err(err).with_context(|| format!("failed to get current profile \"{current_profile_uid}\""));
        }
    };

    let merge_uid = current_item.current_merge().cloned().unwrap_or_else(|| "Merge".into());
    let script_uid = current_item
        .current_script()
        .cloned()
        .unwrap_or_else(|| "Script".into());
    let rules_uid = current_item.current_rules().cloned().unwrap_or_else(|| "Rules".into());
    let proxies_uid = current_item
        .current_proxies()
        .cloned()
        .unwrap_or_else(|| "Proxies".into());
    let groups_uid = current_item
        .current_groups()
        .cloned()
        .unwrap_or_else(|| "Groups".into());

    let name = current_item.name.clone().unwrap_or_default();

    let RenderProfile {
        merge_item: default_merge,
        script_item: default_script,
        rules_item: default_rules,
        proxies_item: default_proxies,
        groups_item: default_groups,
        global_merge: default_global_merge,
        global_script: default_global_script,
        ..
    } = default_profile();

    let (merge_item, script_item, rules_item, proxies_item, groups_item, global_merge, global_script) = tokio::join!(
        chain_item_or_default(profiles.get_item(&merge_uid).ok(), || default_merge,),
        chain_item_or_default(profiles.get_item(&script_uid).ok(), || default_script,),
        chain_item_or_default(profiles.get_item(&rules_uid).ok(), || default_rules,),
        chain_item_or_default(profiles.get_item(&proxies_uid).ok(), || default_proxies,),
        chain_item_or_default(profiles.get_item(&groups_uid).ok(), || default_groups,),
        chain_item_or_default(profiles.get_item("Merge").ok(), || default_global_merge,),
        chain_item_or_default(profiles.get_item("Script").ok(), || default_global_script,),
    );

    Ok(RenderProfile {
        config: current,
        merge_item,
        script_item,
        rules_item,
        proxies_item,
        groups_item,
        global_merge,
        global_script,
        profile_name: name,
    })
}

struct DiscardedKeysNotice {
    pending: Option<String>,
    last: Vec<String>,
}

static DISCARDED_KEYS_NOTICE: Mutex<DiscardedKeysNotice> = Mutex::new(DiscardedKeysNotice {
    pending: None,
    last: Vec::new(),
});

pub(crate) fn take_discarded_keys_notice() -> Option<String> {
    DISCARDED_KEYS_NOTICE.lock().pending.take()
}

/// One notice per distinct set, so regenerations with unchanged extensions stay quiet.
fn notify_discarded_keys(keys: Vec<String>) {
    let mut notice = DISCARDED_KEYS_NOTICE.lock();
    if notice.last == keys {
        return;
    }
    let should_notify = !keys.is_empty();
    if should_notify {
        notice.pending = Some(keys.join(", ").into());
    }
    notice.last = keys;
    drop(notice);

    if should_notify {
        Handle::notice(NoticeStatus::EnhanceDiscardedKeys, "");
    }
}

async fn read_dns_settings(enabled: bool) -> Option<Mapping> {
    if !enabled {
        return None;
    }

    let dns_path = dirs::app_home_dir().ok()?.join(constants::files::DNS_CONFIG);
    if !dns_path.exists() {
        return None;
    }
    let yaml = fs::read_to_string(&dns_path).await.ok()?;
    serde_yaml_ng::from_str(&yaml).ok()
}

/// Returns the enhanced profile, its original keys, script logs, and DNS override decision.
pub async fn render_runtime_config(
    profiles: &IProfiles,
) -> Result<(Mapping, HashSet<String>, HashMap<String, ResultLog>, DnsOverrideState)> {
    let profile_uid = profiles.current.as_deref().unwrap_or_default();
    let settings = get_config_values(profile_uid).await;
    let profile = collect_profile_items(profiles).await?;
    let dns_override = DnsOverrideState::new(
        profile_uid,
        dns_override_source(profile_uid, &profile.config)?,
        settings.enable_dns_settings,
        settings.dns_override_confirmation,
    );
    let dns_config = read_dns_settings(dns_override.enabled).await;
    let RenderedConfig {
        config,
        exists_keys,
        logs,
        discarded_keys,
    } = render(
        profile,
        settings.render,
        dns_config,
        clash_verge_profile_script::execute,
    )
    .await;
    notify_discarded_keys(discarded_keys);
    let config = if profile_uid.is_empty() {
        #[cfg(target_os = "android")]
        let _ = (
            &settings.app_proxy_apps,
            &settings.app_proxy_processes,
            &settings.app_proxy_domains,
            &settings.app_proxy_direct,
        );
        config
    } else {
        #[cfg(target_os = "android")]
        {
            let _ = (&settings.app_proxy_apps, &settings.app_proxy_processes);
            apply_app_proxy_rules(
                config,
                &[],
                &settings.app_proxy_domains,
                &[],
                &settings.app_proxy_direct,
            )?
        }
        #[cfg(not(target_os = "android"))]
        {
            apply_app_proxy_rules(
                config,
                &settings.app_proxy_apps,
                &settings.app_proxy_domains,
                &settings.app_proxy_processes,
                &settings.app_proxy_direct,
            )?
        }
    };

    Ok((config, exists_keys, logs, dns_override))
}

const LAN_DIRECT_IPV4_CIDRS: &[&str] = &[
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
];

const LAN_DIRECT_IPV6_CIDRS: &[&str] = &["::1/128", "fc00::/7", "fe80::/10"];

fn is_non_proxy_policy(policy: &str) -> bool {
    let policy = policy.trim();
    let upper = policy.to_ascii_uppercase();
    upper == "DIRECT"
        || upper.starts_with("DIRECT-")
        || upper == "REJECT"
        || upper.starts_with("REJECT-")
        || upper == "PASS"
        || upper == "PASS-RULE"
        || upper == "COMPATIBLE"
}

fn regex_escape(value: &str) -> std::string::String {
    value
        .chars()
        .flat_map(|ch| {
            if "\\.+*?()|[]{}".contains(ch) {
                vec!['\\', ch]
            } else {
                vec![ch]
            }
        })
        .collect()
}

fn is_usable_proxy_policy(policy: &str) -> bool {
    let policy = policy.trim();
    !policy.is_empty() && !policy.contains(',') && !is_non_proxy_policy(policy)
}

/// The subscription's own default outbound, taken from its last `MATCH` rule. Selected apps
/// and whitelisted domains follow it, so they use the subscription's groups and whichever
/// node the user picked there.
fn subscription_default_policy(config: &Mapping) -> Option<std::string::String> {
    let rules = config.get("rules")?.as_sequence()?;
    rules.iter().rev().filter_map(Value::as_str).find_map(|rule| {
        let mut parts = rule.split(',').map(str::trim);
        if !parts.next()?.eq_ignore_ascii_case("MATCH") {
            return None;
        }
        let policy = parts.next()?;
        is_usable_proxy_policy(policy).then(|| policy.to_owned())
    })
}

fn normalize_proxy_domain(raw: &str) -> Option<std::string::String> {
    let mut domain = raw.trim();
    if let Some(rest) = domain
        .strip_prefix("https://")
        .or_else(|| domain.strip_prefix("HTTPS://"))
        .or_else(|| domain.strip_prefix("http://"))
        .or_else(|| domain.strip_prefix("HTTP://"))
    {
        domain = rest;
    } else if let Some(pos) = domain.find("://") {
        let scheme = &domain[..pos];
        if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") {
            domain = &domain[pos + 3..];
        }
    }

    if let Some((host, _)) = domain.split_once('/') {
        domain = host;
    }
    if let Some((host, _)) = domain.split_once(':') {
        domain = host;
    }

    loop {
        if let Some(rest) = domain.strip_prefix("*.") {
            domain = rest;
        } else if let Some(rest) = domain.strip_prefix('.') {
            domain = rest;
        } else {
            break;
        }
    }

    let domain = domain.trim().to_ascii_lowercase();
    if domain.is_empty() || domain.contains(',') || domain.chars().any(char::is_whitespace) {
        return None;
    }
    Some(domain)
}

fn proxy_domain_rule(domain: &str, policy: &str) -> std::string::String {
    if let Some(stem) = domain.strip_suffix(".com")
        && !stem.is_empty()
    {
        let escaped_stem = regex_escape(stem);
        return format!("DOMAIN-REGEX,(?i)(^|\\.){escaped_stem}\\.(com(\\.[a-z]{{2}})?|co\\.[a-z]{{2}})$,{policy}");
    }

    for tld in ["net", "org"] {
        let suffix = format!(".{tld}");
        if let Some(stem) = domain.strip_suffix(&suffix)
            && !stem.is_empty()
        {
            let escaped_stem = regex_escape(stem);
            return format!("DOMAIN-REGEX,(?i)(^|\\.){escaped_stem}\\.{tld}(\\.[a-z]{{2}})?$,{policy}");
        }
    }

    format!("DOMAIN-SUFFIX,{domain},{policy}")
}

/// A forced-direct entry: an address range when it parses as one, otherwise a domain.
fn direct_entry_rule(raw: &str) -> Option<std::string::String> {
    let entry = raw.trim();
    if entry.is_empty() || entry.contains(',') || entry.chars().any(char::is_whitespace) {
        return None;
    }

    let address = entry.split('/').next().unwrap_or(entry);
    if address.parse::<std::net::Ipv4Addr>().is_ok() {
        // No `no-resolve`: fake-ip connections only reach an address rule after the core
        // resolves the domain, which is what makes "this IP stays direct" hold.
        return Some(format!("IP-CIDR,{entry},DIRECT"));
    }
    if address.parse::<std::net::Ipv6Addr>().is_ok() {
        return Some(format!("IP-CIDR6,{entry},DIRECT"));
    }

    normalize_proxy_domain(entry).map(|domain| format!("DOMAIN-SUFFIX,{domain},DIRECT"))
}

/// Outbound names an app rule can target: every proxy and proxy group in the profile plus
/// the core's built-in policies.
fn config_outbound_names(config: &Mapping) -> HashSet<String> {
    const BUILTIN_OUTBOUNDS: &[&str] = &[
        "DIRECT",
        "REJECT",
        "REJECT-DROP",
        "PASS",
        "PASS-RULE",
        "COMPATIBLE",
        "GLOBAL",
    ];

    let mut names: HashSet<String> = BUILTIN_OUTBOUNDS.iter().map(|name| (*name).into()).collect();

    if let Some(proxies) = config.get("proxies").and_then(Value::as_sequence) {
        for proxy in proxies {
            let name = match proxy {
                Value::Mapping(map) => map.get("name").and_then(Value::as_str),
                Value::String(name) => Some(name.as_str()),
                _ => None,
            };
            if let Some(name) = name {
                names.insert(name.into());
            }
        }
    }

    if let Some(groups) = config.get("proxy-groups").and_then(Value::as_sequence) {
        for group in groups {
            if let Some(name) = group
                .as_mapping()
                .and_then(|map| map.get("name"))
                .and_then(Value::as_str)
            {
                names.insert(name.into());
            }
        }
    }

    names
}

fn default_outbound(default_policy: &Option<std::string::String>) -> Result<&str> {
    default_policy.as_deref().ok_or_else(|| {
        anyhow::anyhow!(
            "the subscription has no MATCH rule pointing at a proxy group, so selected apps and whitelisted domains have no outbound to follow"
        )
    })
}

/// Latest app proxy rule summary surfaced in the UI logs page; replaced on every apply.
static APP_PROXY_LOGS: LazyLock<Mutex<Vec<AppProxyLogEntry>>> = LazyLock::new(|| Mutex::new(Vec::new()));

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct AppProxyLogEntry {
    pub time: std::string::String,
    pub level: std::string::String,
    pub payload: std::string::String,
}

pub(crate) fn app_proxy_logs() -> Vec<AppProxyLogEntry> {
    APP_PROXY_LOGS.lock().clone()
}

fn app_proxy_log_entry(level: &str, payload: std::string::String) -> AppProxyLogEntry {
    AppProxyLogEntry {
        time: chrono::Local::now().format("%m-%d %H:%M:%S").to_string(),
        level: level.to_owned(),
        payload,
    }
}

/// Put the app proxy rules in front of the subscription's own rules and keep everything the
/// subscription configured: forced-direct entries -> DIRECT, LAN -> DIRECT, selected apps
/// (each on its own outbound, or the subscription's default policy when unset), processes
/// and whitelisted domains -> the subscription's default policy, then the subscription rules
/// unchanged.
fn apply_app_proxy_rules(
    mut config: Mapping,
    apps: &[AppProxyApp],
    proxy_domains: &[String],
    proxy_processes: &[String],
    direct_entries: &[String],
) -> Result<Mapping> {
    let default_policy = subscription_default_policy(&config);
    let outbound_names = config_outbound_names(&config);
    // Provider nodes only exist after the core downloads them, so the static name set is
    // authoritative only for profiles without proxy-providers; the core rejects the rest.
    let static_outbounds_complete = !config.contains_key("proxy-providers");

    let mut rules = Sequence::new();

    let mut seen_direct = HashSet::new();
    for raw_entry in direct_entries {
        if let Some(rule) = direct_entry_rule(raw_entry)
            && seen_direct.insert(rule.clone())
        {
            rules.push(Value::String(rule));
        }
    }

    for cidr in LAN_DIRECT_IPV4_CIDRS {
        rules.push(Value::String(format!("IP-CIDR,{cidr},DIRECT,no-resolve")));
    }
    for cidr in LAN_DIRECT_IPV6_CIDRS {
        rules.push(Value::String(format!("IP-CIDR6,{cidr},DIRECT,no-resolve")));
    }

    let mut ui_logs: Vec<AppProxyLogEntry> = Vec::new();

    let app_rule_start = rules.len();
    for app in apps.iter().filter(|app| app.enabled) {
        let label = if app.name.trim().is_empty() {
            app.process.as_str()
        } else {
            app.name.as_str()
        };
        let outbound = app.outbound.trim();
        let policy = if outbound.is_empty() {
            default_outbound(&default_policy)?
        } else if outbound.contains(',') || (static_outbounds_complete && !outbound_names.contains(outbound)) {
            let message = format!(
                "app proxy: {label} is set to outbound `{outbound}`, which the current profile does not define"
            );
            logging!(error, Type::Config, "{message}");
            *APP_PROXY_LOGS.lock() = vec![app_proxy_log_entry("error", message)];
            bail!("app `{label}` is set to outbound `{outbound}`, which the current profile does not define");
        } else {
            outbound
        };

        let path = app.path.trim().trim_end_matches('/');
        if !path.is_empty() && !path.contains(',') {
            let escaped = regex_escape(path);
            rules.push(Value::String(format!("PROCESS-PATH-REGEX,(?i)^{escaped}/,{policy}")));
            let message = format!("app proxy: {label} ({path}) -> {policy}");
            logging!(info, Type::Config, "{message}");
            ui_logs.push(app_proxy_log_entry("info", message));
            continue;
        }

        let process = app.process.trim();
        if process.is_empty() || process.contains(',') {
            let message = format!("app proxy: {label} has neither a usable path nor process name, skipped");
            logging!(warn, Type::Config, "{message}");
            ui_logs.push(app_proxy_log_entry("warning", message));
            continue;
        }
        let escaped = regex_escape(process);
        // No trailing anchor: Electron helpers append suffixes to the bundle process name.
        rules.push(Value::String(format!("PROCESS-NAME-REGEX,(?i)^{escaped},{policy}")));
        let message = format!("app proxy: {label} ({process}) -> {policy}");
        logging!(info, Type::Config, "{message}");
        ui_logs.push(app_proxy_log_entry("info", message));
    }
    let app_rule_count = rules.len() - app_rule_start;

    // Selected apps reach the network through processes outside their bundle, such as
    // `git-remote-https` or WebKit's networking process; those need their own rules.
    let process_rule_start = rules.len();
    let mut seen_processes = HashSet::new();
    for raw_process in proxy_processes {
        let process = raw_process.trim();
        if process.is_empty() || process.contains(',') {
            continue;
        }
        if !seen_processes.insert(process.to_ascii_lowercase()) {
            continue;
        }
        let policy = default_outbound(&default_policy)?;
        let escaped = regex_escape(process);
        rules.push(Value::String(format!("PROCESS-NAME-REGEX,(?i)^{escaped},{policy}")));
        let message = format!("app proxy: process {process} -> {policy}");
        logging!(info, Type::Config, "{message}");
        ui_logs.push(app_proxy_log_entry("info", message));
    }
    let process_rule_count = rules.len() - process_rule_start;

    let domain_rule_start = rules.len();
    let mut seen_domains = HashSet::new();
    for raw_domain in proxy_domains {
        if let Some(domain) = normalize_proxy_domain(raw_domain)
            && seen_domains.insert(domain.clone())
        {
            let policy = default_outbound(&default_policy)?;
            rules.push(Value::String(proxy_domain_rule(&domain, policy)));
        }
    }
    let domain_rule_count = rules.len() - domain_rule_start;

    if let Some(Value::Sequence(subscription_rules)) = config.get("rules") {
        rules.extend(subscription_rules.clone());
    }

    let default_label = default_policy.as_deref().unwrap_or("(none)");
    let message = format!(
        "app proxy rules applied: default outbound `{default_label}`, {app_rule_count} app rule(s), {process_rule_count} process rule(s), {domain_rule_count} domain rule(s)"
    );
    logging!(info, Type::Config, "{message}");
    ui_logs.push(app_proxy_log_entry("info", message));
    *APP_PROXY_LOGS.lock() = ui_logs;

    config.insert("rules".into(), Value::Sequence(rules));
    config.insert("find-process-mode".into(), Value::String("always".into()));
    Ok(config)
}

#[cfg(test)]
#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "tests assert by panicking")]
mod app_proxy_rule_tests {
    use super::{AppProxyApp, Mapping, Value, apply_app_proxy_rules, normalize_proxy_domain};
    use tristr::alias::String;

    fn app(process: &str) -> AppProxyApp {
        AppProxyApp {
            uid: "uid".into(),
            name: "name".into(),
            process: process.into(),
            path: "".into(),
            enabled: true,
            outbound: "".into(),
        }
    }

    fn app_with_path(process: &str, path: &str) -> AppProxyApp {
        AppProxyApp {
            path: path.into(),
            ..app(process)
        }
    }

    fn app_on_outbound(process: &str, path: &str, outbound: &str) -> AppProxyApp {
        AppProxyApp {
            path: path.into(),
            outbound: outbound.into(),
            ..app(process)
        }
    }

    fn rule_strings(config: &Mapping) -> Vec<&str> {
        config
            .get("rules")
            .and_then(|v| v.as_sequence())
            .expect("rules should be a sequence")
            .iter()
            .filter_map(|rule| rule.as_str())
            .collect()
    }

    const SUBSCRIPTION: &str = r"
sub-rules:
  sub:
    - DOMAIN,sub.example,节点选择
rule-providers:
  gfw:
    type: http
    url: https://example.com/gfw.yaml
proxy-groups:
  - name: 节点选择
    type: select
    proxies:
      - 自动选择
      - 节点A
  - name: 自动选择
    type: url-test
    proxies:
      - 节点A
proxies:
  - name: 节点A
    type: ss
rules:
  - DOMAIN-SUFFIX,noise.example,节点选择
  - GEOIP,CN,DIRECT,no-resolve
  - MATCH,节点选择
";

    #[test]
    fn keeps_subscription_rules_groups_and_providers_behind_the_app_proxy_rules() {
        let config: Mapping = serde_yaml_ng::from_str(SUBSCRIPTION).expect("Failed to parse test yaml");
        let domains: Vec<String> = vec!["google.com".into(), "https://GOOGLE.com/path".into()];
        let config = apply_app_proxy_rules(
            config,
            &[app_with_path("Antigravity", "/Applications/Antigravity.app")],
            &domains,
            &[],
            &[],
        )
        .expect("subscription has a usable MATCH policy");

        // Nothing the subscription configured is dropped.
        assert!(config.contains_key("sub-rules"));
        assert!(config.contains_key("rule-providers"));
        assert_eq!(
            config
                .get("proxy-groups")
                .and_then(Value::as_sequence)
                .map(|groups| groups.len()),
            Some(2)
        );
        assert_eq!(config.get("find-process-mode").and_then(Value::as_str), Some("always"));

        let rules = rule_strings(&config);
        assert_eq!(rules[0], "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve");
        assert_eq!(
            rules[8],
            "PROCESS-PATH-REGEX,(?i)^/Applications/Antigravity\\.app/,节点选择"
        );
        assert_eq!(
            rules[9],
            r"DOMAIN-REGEX,(?i)(^|\.)google\.(com(\.[a-z]{2})?|co\.[a-z]{2})$,节点选择"
        );
        // The subscription's own rules follow unchanged, MATCH included.
        assert_eq!(rules[10], "DOMAIN-SUFFIX,noise.example,节点选择");
        assert_eq!(rules[11], "GEOIP,CN,DIRECT,no-resolve");
        assert_eq!(rules.last().copied(), Some("MATCH,节点选择"));
        assert_eq!(rules.len(), 13);
    }

    #[test]
    fn forced_direct_entries_come_before_every_other_rule() {
        let config: Mapping = serde_yaml_ng::from_str(SUBSCRIPTION).expect("Failed to parse test yaml");
        let direct: Vec<String> = vec![
            "bilibili.com".into(),
            " 1.2.3.4 ".into(),
            "2001:db8::/32".into(),
            "".into(),
            "bad,entry".into(),
        ];
        let config = apply_app_proxy_rules(config, &[app("Safari")], &["google.com".into()], &[], &direct)
            .expect("subscription has a usable MATCH policy");

        let rules = rule_strings(&config);
        assert_eq!(rules[0], "DOMAIN-SUFFIX,bilibili.com,DIRECT");
        assert_eq!(rules[1], "IP-CIDR,1.2.3.4,DIRECT");
        assert_eq!(rules[2], "IP-CIDR6,2001:db8::/32,DIRECT");
        // LAN, apps and the whitelist all sit behind the override.
        assert_eq!(rules[3], "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve");
        assert_eq!(rules[11], "PROCESS-NAME-REGEX,(?i)^Safari,节点选择");
    }

    #[test]
    fn routes_selected_processes_that_run_outside_the_app_bundle() {
        let config: Mapping = serde_yaml_ng::from_str(SUBSCRIPTION).expect("Failed to parse test yaml");
        let processes: Vec<String> = vec![
            "git".into(),
            " node ".into(),
            "".into(),
            "bad,name".into(),
            "GIT".into(),
        ];
        let config = apply_app_proxy_rules(
            config,
            &[app_with_path("Antigravity", "/Applications/Antigravity.app")],
            &[],
            &processes,
            &[],
        )
        .expect("subscription has a usable MATCH policy");

        let rules = rule_strings(&config);
        assert_eq!(
            rules[8],
            "PROCESS-PATH-REGEX,(?i)^/Applications/Antigravity\\.app/,节点选择"
        );
        assert_eq!(rules[9], "PROCESS-NAME-REGEX,(?i)^git,节点选择");
        assert_eq!(rules[10], "PROCESS-NAME-REGEX,(?i)^node,节点选择");
        // Blank, comma-bearing and case-duplicate entries never reach the core.
        assert_eq!(rules[11], "DOMAIN-SUFFIX,noise.example,节点选择");
    }

    #[test]
    fn routes_each_app_through_its_selected_outbound() {
        let config: Mapping = serde_yaml_ng::from_str(SUBSCRIPTION).expect("Failed to parse test yaml");
        let apps = [
            app_on_outbound("Gemini", "/Applications/Gemini.app", "节点A"),
            app_on_outbound("workbuddy", "", "自动选择"),
            app("Safari"),
        ];
        let config = apply_app_proxy_rules(config, &apps, &["google.com".into()], &[], &[])
            .expect("subscription defines both outbounds and a default policy");

        let rules = rule_strings(&config);
        assert_eq!(rules[8], "PROCESS-PATH-REGEX,(?i)^/Applications/Gemini\\.app/,节点A");
        assert_eq!(rules[9], "PROCESS-NAME-REGEX,(?i)^workbuddy,自动选择");
        // An app without its own outbound keeps following the subscription default.
        assert_eq!(rules[10], "PROCESS-NAME-REGEX,(?i)^Safari,节点选择");
        assert_eq!(
            rules[11],
            r"DOMAIN-REGEX,(?i)(^|\.)google\.(com(\.[a-z]{2})?|co\.[a-z]{2})$,节点选择"
        );
    }

    #[test]
    fn rejects_an_app_outbound_missing_from_the_profile() {
        let config: Mapping = serde_yaml_ng::from_str(SUBSCRIPTION).expect("Failed to parse test yaml");
        let mut gemini = app_on_outbound("Gemini", "", "不存在的节点");
        gemini.name = "Gemini".into();
        let error = apply_app_proxy_rules(config, &[gemini], &[], &[], &[])
            .expect_err("an unknown outbound cannot reach the core");
        let message = error.to_string();
        assert!(message.contains("不存在的节点"), "{message}");
        assert!(message.contains("Gemini"), "{message}");
    }

    #[test]
    fn accepts_a_provider_node_as_an_app_outbound() {
        let config_str = r"
proxy-providers:
  airport:
    type: http
    url: https://example.com/airport.yaml
proxy-groups:
  - name: 节点选择
    type: select
    use:
      - airport
rules:
  - MATCH,节点选择
";
        let config: Mapping = serde_yaml_ng::from_str(config_str).expect("Failed to parse test yaml");
        let config = apply_app_proxy_rules(
            config,
            &[app_on_outbound("Gemini", "", "美国-US-3-流量倍率:1")],
            &[],
            &[],
            &[],
        )
        .expect("provider nodes are only known to the core, so the name is passed through");

        assert!(rule_strings(&config).contains(&"PROCESS-NAME-REGEX,(?i)^Gemini,美国-US-3-流量倍率:1"));
    }

    #[test]
    fn an_explicit_outbound_does_not_need_a_subscription_default_policy() {
        let config_str = r"
proxies:
  - name: 节点A
    type: ss
rules:
  - MATCH,DIRECT
";
        let config: Mapping = serde_yaml_ng::from_str(config_str).expect("Failed to parse test yaml");
        let config = apply_app_proxy_rules(config, &[app_on_outbound("Gemini", "", "节点A")], &[], &[], &[])
            .expect("an app with its own outbound does not depend on the MATCH policy");

        assert!(rule_strings(&config).contains(&"PROCESS-NAME-REGEX,(?i)^Gemini,节点A"));
    }

    #[test]
    fn reports_a_subscription_without_a_usable_default_policy() {
        let config_str = r"
proxies:
  - name: 节点A
    type: ss
rules:
  - DOMAIN-SUFFIX,example.com,DIRECT
  - MATCH,DIRECT
";
        let config: Mapping = serde_yaml_ng::from_str(config_str).expect("Failed to parse test yaml");
        let error = apply_app_proxy_rules(config, &[app("Safari")], &[], &[], &[])
            .expect_err("a subscription defaulting to DIRECT has no proxy group to follow");
        assert!(error.to_string().contains("MATCH"));
    }

    #[test]
    fn normalizes_and_validates_custom_domains() {
        assert_eq!(
            normalize_proxy_domain("  HTTPS://Sub.Example.COM:443/a/b "),
            Some("sub.example.com".to_owned())
        );
        assert_eq!(normalize_proxy_domain("*.openai.com"), Some("openai.com".to_owned()));
        assert_eq!(normalize_proxy_domain("bad,domain.com"), None);
        assert_eq!(normalize_proxy_domain("   "), None);
    }
}
