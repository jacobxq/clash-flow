use anyhow::{Context as _, Result, bail};
use clash_verge_config_render::ITEM_SCRIPT;
use clash_verge_profile::{IProfiles, PrfItem, PrfOption};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use tokio::fs;
use tristr::alias::String as ViewString;

pub const APP_ID: &str = "com.clashflow.desktop";
pub const VERGE_CONFIG_FILE: &str = "verge.yaml";
pub const CLASH_CONFIG_FILE: &str = "config.yaml";
pub const PROFILES_CONFIG_FILE: &str = "profiles.yaml";
pub const DNS_CONFIG_FILE: &str = "dns_config.yaml";
pub const RUNTIME_CONFIG_FILE: &str = "clash-verge.yaml";
pub const DEFAULT_MIXED_PORT: u16 = 7897;
pub const DEFAULT_SOCKS_PORT: u16 = 7898;
pub const DEFAULT_HTTP_PORT: u16 = 7899;
pub const DEFAULT_REDIR_PORT: u16 = 7895;
pub const DEFAULT_TPROXY_PORT: u16 = 7896;
pub const DEFAULT_EXTERNAL_CONTROLLER: &str = "127.0.0.1:9097";

pub const ITEM_LOCAL_TEMPLATE: &str =
    "# Profile Template for Clash-Flow\n\nproxies: []\n\nproxy-groups: []\n\nrules: []\n";
pub const ITEM_MERGE_TEMPLATE: &str = "# Profile Enhancement Merge Template for Clash-Flow\n";
pub const ITEM_RULES_TEMPLATE: &str = "prepend: []\nappend: []\ndelete: []\n";
pub const ITEM_PROXIES_TEMPLATE: &str = "prepend: []\nappend: []\ndelete: []\n";
pub const ITEM_GROUPS_TEMPLATE: &str = "prepend: []\nappend: []\ndelete: []\n";

#[derive(Default, Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ProfileDnsSettings {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct VergeConfig {
    pub app_log_level: Option<String>,
    pub app_log_max_size: Option<u64>,
    pub app_log_max_count: Option<usize>,
    pub language: Option<String>,
    pub theme_mode: Option<String>,
    pub tray_event: Option<String>,
    pub env_type: Option<String>,
    pub start_page: Option<String>,
    pub startup_script: Option<String>,
    pub traffic_graph: Option<bool>,
    pub enable_memory_usage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_group_icon: Option<bool>,
    pub pause_render_traffic_stats_on_blur: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub common_tray_icon: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu_icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu_order: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_group_tools_position: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice_position: Option<String>,
    pub collapse_navbar: Option<bool>,
    pub sysproxy_tray_icon: Option<bool>,
    pub tun_tray_icon: Option<bool>,
    pub enable_tun_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_proxy_apps: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_proxy_domains: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_proxy_processes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_proxy_direct: Option<Vec<String>>,
    pub enable_auto_launch: Option<bool>,
    pub enable_silent_start: Option<bool>,
    pub enable_system_proxy: Option<bool>,
    pub enable_proxy_guard: Option<bool>,
    pub enable_bypass_check: Option<bool>,
    pub enable_dns_settings: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profile_dns_settings: BTreeMap<String, ProfileDnsSettings>,
    pub use_default_bypass: Option<bool>,
    pub system_proxy_bypass: Option<String>,
    pub proxy_guard_duration: Option<u64>,
    pub proxy_auto_config: Option<bool>,
    pub pac_file_content: Option<String>,
    pub proxy_host: Option<String>,
    pub theme_setting: Option<serde_json::Value>,
    pub web_ui_list: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clash_core: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkeys: Option<Vec<String>>,
    pub enable_global_hotkey: Option<bool>,
    pub home_cards: Option<serde_json::Value>,
    pub auto_close_connection: Option<bool>,
    pub auto_switch_selector_group: Option<bool>,
    pub auto_check_update: Option<bool>,
    pub default_latency_test: Option<String>,
    pub default_latency_timeout: Option<i16>,
    pub enable_auto_delay_detection: Option<bool>,
    pub auto_delay_detection_interval_minutes: Option<u64>,
    pub enable_builtin_enhanced: Option<bool>,
    pub proxy_layout_column: Option<u8>,
    pub test_list: Option<Vec<serde_json::Value>>,
    pub auto_log_clean: Option<i32>,
    pub enable_auto_backup_schedule: Option<bool>,
    pub auto_backup_interval_hours: Option<u64>,
    pub auto_backup_on_change: Option<bool>,
    pub verge_redir_port: Option<u16>,
    pub verge_redir_enabled: Option<bool>,
    pub verge_tproxy_port: Option<u16>,
    pub verge_tproxy_enabled: Option<bool>,
    pub verge_mixed_port: Option<u16>,
    pub verge_socks_port: Option<u16>,
    pub verge_socks_enabled: Option<bool>,
    pub verge_port: Option<u16>,
    pub verge_http_enabled: Option<bool>,
    pub webdav_url: Option<String>,
    pub webdav_username: Option<String>,
    pub webdav_password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_proxy_groups_display_mode: Option<String>,
    pub tray_inline_outbound_modes: Option<bool>,
    pub enable_auto_light_weight_mode: Option<bool>,
    pub auto_light_weight_minutes: Option<u64>,
    pub enable_hover_jump_navigator: Option<bool>,
    pub hover_jump_navigator_delay: Option<u64>,
    pub enable_external_controller: Option<bool>,
    #[serde(flatten)]
    pub extra: Mapping,
}

impl Default for VergeConfig {
    fn default() -> Self {
        Self {
            app_log_level: Some("info".into()),
            app_log_max_size: Some(128),
            app_log_max_count: Some(8),
            language: Some("zh".into()),
            theme_mode: Some("system".into()),
            tray_event: Some("main_window".into()),
            env_type: Some("bash".into()),
            start_page: Some("/".into()),
            startup_script: Some(String::new()),
            traffic_graph: Some(true),
            enable_memory_usage: Some(true),
            enable_group_icon: Some(true),
            pause_render_traffic_stats_on_blur: Some(false),
            common_tray_icon: Some(false),
            menu_icon: Some("monochrome".into()),
            menu_order: None,
            proxy_group_tools_position: Some("top".into()),
            notice_position: Some("top-right".into()),
            collapse_navbar: Some(false),
            sysproxy_tray_icon: Some(false),
            tun_tray_icon: Some(false),
            enable_tun_mode: Some(false),
            app_proxy_apps: None,
            app_proxy_domains: None,
            app_proxy_processes: None,
            app_proxy_direct: None,
            enable_auto_launch: Some(false),
            enable_silent_start: Some(false),
            enable_system_proxy: Some(false),
            enable_proxy_guard: Some(false),
            enable_bypass_check: Some(true),
            enable_dns_settings: Some(false),
            profile_dns_settings: BTreeMap::new(),
            use_default_bypass: Some(true),
            system_proxy_bypass: Some(String::new()),
            proxy_guard_duration: Some(30),
            proxy_auto_config: Some(false),
            pac_file_content: None,
            proxy_host: Some("127.0.0.1".into()),
            theme_setting: None,
            web_ui_list: None,
            clash_core: Some("verge-mihomo".into()),
            hotkeys: None,
            enable_global_hotkey: Some(false),
            home_cards: None,
            auto_close_connection: Some(false),
            auto_switch_selector_group: Some(true),
            auto_check_update: Some(false),
            default_latency_test: Some("https://www.gstatic.com/generate_204".into()),
            default_latency_timeout: Some(5000),
            enable_auto_delay_detection: Some(false),
            auto_delay_detection_interval_minutes: Some(5),
            enable_builtin_enhanced: Some(true),
            proxy_layout_column: Some(6),
            test_list: None,
            auto_log_clean: Some(2),
            enable_auto_backup_schedule: Some(false),
            auto_backup_interval_hours: Some(24),
            auto_backup_on_change: Some(false),
            verge_redir_port: Some(DEFAULT_REDIR_PORT),
            verge_redir_enabled: Some(false),
            verge_tproxy_port: Some(DEFAULT_TPROXY_PORT),
            verge_tproxy_enabled: Some(false),
            verge_mixed_port: Some(DEFAULT_MIXED_PORT),
            verge_socks_port: Some(DEFAULT_SOCKS_PORT),
            verge_socks_enabled: Some(false),
            verge_port: Some(DEFAULT_HTTP_PORT),
            verge_http_enabled: Some(false),
            webdav_url: None,
            webdav_username: None,
            webdav_password: None,
            tray_proxy_groups_display_mode: Some("default".into()),
            tray_inline_outbound_modes: Some(false),
            enable_auto_light_weight_mode: Some(false),
            auto_light_weight_minutes: Some(10),
            enable_hover_jump_navigator: Some(false),
            hover_jump_navigator_delay: Some(280),
            enable_external_controller: Some(false),
            extra: Mapping::new(),
        }
    }
}

impl VergeConfig {
    pub fn apply_patch(&mut self, patch: &serde_json::Value) -> Result<()> {
        let mut current = serde_json::to_value(&*self).context("serialize verge config")?;
        if let (Some(base), Some(updates)) = (current.as_object_mut(), patch.as_object()) {
            for (key, value) in updates {
                if !value.is_null() {
                    base.insert(key.clone(), value.clone());
                } else if key == "home_cards" || key == "theme_setting" {
                    base.insert(key.clone(), serde_json::Value::Null);
                }
            }
        }
        *self = serde_json::from_value(current).context("deserialize patched verge config")?;
        Ok(())
    }

    pub fn valid_clash_core(&self) -> &str {
        match self.clash_core.as_deref() {
            Some("verge-mihomo-alpha") => "verge-mihomo-alpha",
            _ => "verge-mihomo",
        }
    }

    pub fn dns_enabled_for(&self, profile_uid: &str) -> bool {
        if let Some(entry) = self.profile_dns_settings.get(profile_uid) {
            return entry.enabled;
        }
        self.enable_dns_settings.unwrap_or(false)
    }
}

pub fn default_clash_config() -> Mapping {
    let mut map = Mapping::new();
    let mut tun = Mapping::new();
    tun.insert("enable".into(), false.into());
    tun.insert("stack".into(), "gvisor".into());
    tun.insert("auto-route".into(), true.into());
    tun.insert("strict-route".into(), false.into());
    tun.insert("auto-detect-interface".into(), true.into());
    tun.insert("dns-hijack".into(), Value::Sequence(vec!["any:53".into()]));

    map.insert("redir-port".into(), DEFAULT_REDIR_PORT.into());
    map.insert("tproxy-port".into(), DEFAULT_TPROXY_PORT.into());
    map.insert("mixed-port".into(), DEFAULT_MIXED_PORT.into());
    map.insert("socks-port".into(), DEFAULT_SOCKS_PORT.into());
    map.insert("port".into(), DEFAULT_HTTP_PORT.into());
    map.insert("log-level".into(), "info".into());
    map.insert("allow-lan".into(), false.into());
    map.insert("ipv6".into(), true.into());
    map.insert("mode".into(), "rule".into());
    map.insert("external-controller".into(), DEFAULT_EXTERNAL_CONTROLLER.into());
    map.insert("secret".into(), "".into());
    map.insert("unified-delay".into(), true.into());
    map.insert("tun".into(), Value::Mapping(tun));
    map
}

pub fn default_data_dir() -> Result<PathBuf> {
    dirs::data_dir()
        .map(|root| root.join(APP_ID))
        .context("failed to determine default data directory")
}

pub fn validate_single_filename(name: &str) -> Result<()> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        bail!("invalid filename: {name}");
    }
    let path = Path::new(name);
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => bail!("invalid filename: {name}"),
    }
}

pub async fn ensure_dirs(data_dir: &Path) -> Result<()> {
    for sub in ["profiles", "icons", "backups", "logs"] {
        fs::create_dir_all(data_dir.join(sub))
            .await
            .with_context(|| format!("create directory {}", data_dir.join(sub).display()))?;
    }
    Ok(())
}

pub async fn read_yaml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path)
        .await
        .with_context(|| format!("read {}", path.display()))?;
    serde_yaml_ng::from_str(&text).with_context(|| format!("parse yaml {}", path.display()))
}

pub async fn write_yaml<T: Serialize + Sync>(path: &Path, value: &T) -> Result<()> {
    let yaml = serde_yaml_ng::to_string(value).context("serialize yaml")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await?;
    }
    let tmp = path.with_extension("yaml.tmp");
    fs::write(&tmp, yaml)
        .await
        .with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path)
        .await
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}

pub async fn load_verge_config(data_dir: &Path) -> VergeConfig {
    let path = data_dir.join(VERGE_CONFIG_FILE);
    match read_yaml::<VergeConfig>(&path).await {
        Ok(cfg) => cfg,
        Err(err) if path.exists() => {
            log::warn!("failed to load {}: {err:#}; using defaults", path.display());
            VergeConfig::default()
        }
        Err(_) => VergeConfig::default(),
    }
}

pub async fn save_verge_config(data_dir: &Path, cfg: &VergeConfig) -> Result<()> {
    write_yaml(&data_dir.join(VERGE_CONFIG_FILE), cfg).await
}

pub async fn load_clash_config(data_dir: &Path) -> Mapping {
    let path = data_dir.join(CLASH_CONFIG_FILE);
    let mut cfg = default_clash_config();
    if let Ok(existing) = read_yaml::<Mapping>(&path).await {
        for (k, v) in existing {
            cfg.insert(k, v);
        }
    }
    cfg
}

pub async fn save_clash_config(data_dir: &Path, cfg: &Mapping) -> Result<()> {
    write_yaml(&data_dir.join(CLASH_CONFIG_FILE), cfg).await
}

pub async fn load_dns_config(data_dir: &Path) -> Option<Mapping> {
    let path = data_dir.join(DNS_CONFIG_FILE);
    if !path.exists() {
        return None;
    }
    read_yaml::<Mapping>(&path).await.ok()
}

async fn ensure_global_merge(profiles_dir: &Path, items: &mut Vec<PrfItem>) -> Result<bool> {
    if items.iter().any(|item| item.uid.as_deref() == Some("Merge")) {
        return Ok(false);
    }
    let file = "Merge.yaml";
    let path = profiles_dir.join(file);
    if !path.exists() {
        fs::write(&path, ITEM_MERGE_TEMPLATE).await?;
    }
    items.insert(
        0,
        PrfItem {
            uid: Some(ViewString::from("Merge")),
            itype: Some(ViewString::from("merge")),
            name: Some(ViewString::from("Global Merge")),
            file: Some(ViewString::from(file)),
            updated: Some(chrono::Local::now().timestamp().max(0) as usize),
            ..PrfItem::default()
        },
    );
    Ok(true)
}

async fn ensure_global_script(profiles_dir: &Path, items: &mut Vec<PrfItem>) -> Result<bool> {
    if items.iter().any(|item| item.uid.as_deref() == Some("Script")) {
        return Ok(false);
    }
    let file = "Script.js";
    let path = profiles_dir.join(file);
    if !path.exists() {
        fs::write(&path, ITEM_SCRIPT).await?;
    }
    items.push(PrfItem {
        uid: Some(ViewString::from("Script")),
        itype: Some(ViewString::from("script")),
        name: Some(ViewString::from("Global Script")),
        file: Some(ViewString::from(file)),
        updated: Some(chrono::Local::now().timestamp().max(0) as usize),
        ..PrfItem::default()
    });
    Ok(true)
}

pub async fn ensure_global_profile_items(data_dir: &Path, profiles: &mut IProfiles) -> Result<bool> {
    let profiles_dir = data_dir.join("profiles");
    let items = profiles.items.get_or_insert_with(Vec::new);
    let mut changed = false;
    changed |= ensure_global_merge(&profiles_dir, items).await?;
    changed |= ensure_global_script(&profiles_dir, items).await?;

    for item in items.iter_mut() {
        if item.itype.as_deref() == Some("remote") {
            item.option
                .get_or_insert_with(PrfOption::default)
                .allow_auto_update
                .get_or_insert(true);
        }
    }

    Ok(changed)
}

pub async fn load_profiles(data_dir: &Path) -> Result<IProfiles> {
    let path = data_dir.join(PROFILES_CONFIG_FILE);
    let mut profiles = if path.exists() {
        read_yaml::<IProfiles>(&path).await.unwrap_or_default()
    } else {
        IProfiles::default()
    };
    if ensure_global_profile_items(data_dir, &mut profiles).await? {
        save_profiles(data_dir, &profiles).await?;
    }
    Ok(profiles)
}

pub async fn save_profiles(data_dir: &Path, profiles: &IProfiles) -> Result<()> {
    write_yaml(&data_dir.join(PROFILES_CONFIG_FILE), profiles).await
}

pub fn mixed_port_of(clash_config: &Mapping, verge: &VergeConfig) -> u16 {
    verge
        .verge_mixed_port
        .or_else(|| {
            clash_config
                .get("mixed-port")
                .and_then(Value::as_u64)
                .and_then(|v| u16::try_from(v).ok())
        })
        .unwrap_or(DEFAULT_MIXED_PORT)
}

pub fn socks_port_of(clash_config: &Mapping, verge: &VergeConfig) -> u16 {
    verge
        .verge_socks_port
        .or_else(|| {
            clash_config
                .get("socks-port")
                .and_then(Value::as_u64)
                .and_then(|v| u16::try_from(v).ok())
        })
        .unwrap_or(DEFAULT_SOCKS_PORT)
}

pub fn http_port_of(clash_config: &Mapping, verge: &VergeConfig) -> u16 {
    verge
        .verge_port
        .or_else(|| {
            clash_config
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|v| u16::try_from(v).ok())
        })
        .unwrap_or(DEFAULT_HTTP_PORT)
}

pub fn new_uid(prefix: &str) -> String {
    format!("{prefix}{}", nanoid::nanoid!(11))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_filenames() {
        assert!(validate_single_filename("backup.zip").is_ok());
        assert!(validate_single_filename("").is_err());
        assert!(validate_single_filename("..").is_err());
        assert!(validate_single_filename("../etc/passwd").is_err());
        assert!(validate_single_filename("a/b.zip").is_err());
        assert!(validate_single_filename("a\\b.zip").is_err());
    }

    #[test]
    fn verge_config_preserves_unknown_fields() -> Result<()> {
        let yaml = "language: en\ncustom_desktop_key: hello\n";
        let mut cfg: VergeConfig = serde_yaml_ng::from_str(yaml)?;
        cfg.apply_patch(&serde_json::json!({ "theme_mode": "dark" }))?;
        assert_eq!(cfg.language.as_deref(), Some("en"));
        assert_eq!(cfg.theme_mode.as_deref(), Some("dark"));
        assert_eq!(
            cfg.extra.get("custom_desktop_key").and_then(Value::as_str),
            Some("hello")
        );
        Ok(())
    }
}
