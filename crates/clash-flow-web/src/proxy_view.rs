use clash_verge_proxy_view::{
    DelayHistory, GroupScope, ProviderSnapshot, ProxyCapabilities, ProxyProviderVehicleType, ProxySnapshot,
    ProxySubscriptionInfo, ProxyViewInput, ProxyViewV1,
};
use serde_json::Value as JsonValue;
use serde_yaml_ng::Mapping;
use std::collections::{BTreeMap, HashMap};
use tristr::alias::String as ViewString;

pub fn build_proxy_view(
    config: Option<&Mapping>,
    proxies_json: &JsonValue,
    providers_json: Option<&JsonValue>,
) -> ProxyViewV1 {
    let (runtime_group_order, group_scopes) = runtime_groups(config);
    let proxies = proxies_json
        .get("proxies")
        .and_then(JsonValue::as_object)
        .map_or_default(|map| {
            map.iter()
                .filter_map(|(name, value)| {
                    proxy_snapshot(name, value).map(|snap| (ViewString::from(name.as_str()), snap))
                })
                .collect::<HashMap<_, _>>()
        });

    let providers = providers_json
        .and_then(|json| json.get("providers"))
        .and_then(JsonValue::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(name, value)| {
                    provider_snapshot(value).map(|snap| (ViewString::from(name.as_str()), snap))
                })
                .collect::<BTreeMap<_, _>>()
        });

    ProxyViewInput {
        runtime_group_order,
        group_scopes,
        proxies,
        providers,
    }
    .into_view()
}

fn runtime_groups(config: Option<&Mapping>) -> (Vec<ViewString>, BTreeMap<ViewString, GroupScope>) {
    let mut order = Vec::new();
    let mut scopes = BTreeMap::new();
    let Some(config) = config else {
        return (order, scopes);
    };
    let Some(groups) = config.get("proxy-groups").and_then(|g| g.as_sequence()) else {
        return (order, scopes);
    };
    let mut all_providers = None;
    let flag = |group: &Mapping, key: &str| group.get(key).and_then(|v| v.as_bool()) == Some(true);

    for group in groups.iter().filter_map(|g| g.as_mapping()) {
        let Some(name) = group.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let name = ViewString::from(name);
        let providers = if flag(group, "include-all") || flag(group, "include-all-providers") {
            all_providers
                .get_or_insert_with(|| {
                    let mut names = config
                        .get("proxy-providers")
                        .and_then(|p| p.as_mapping())
                        .into_iter()
                        .flat_map(|p| p.keys())
                        .filter_map(|n| n.as_str())
                        .map(ViewString::from)
                        .collect::<Vec<_>>();
                    names.sort();
                    names
                })
                .clone()
        } else {
            group
                .get("use")
                .and_then(|p| p.as_sequence())
                .into_iter()
                .flatten()
                .filter_map(|p| p.as_str())
                .map(ViewString::from)
                .collect()
        };
        let exclude_types = group
            .get("exclude-type")
            .and_then(|t| t.as_str())
            .filter(|t| !t.is_empty())
            .map_or_default(|t| t.split('|').map(ViewString::from).collect());
        let scope = GroupScope {
            providers,
            exclude_types,
        };
        if scopes.insert(name.clone(), scope).is_none() && !name.is_empty() && name != "GLOBAL" {
            order.push(name);
        }
    }
    (order, scopes)
}

fn proxy_snapshot(fallback_name: &str, value: &JsonValue) -> Option<ProxySnapshot> {
    let obj = value.as_object()?;
    let name = obj.get("name").and_then(JsonValue::as_str).unwrap_or(fallback_name);
    let proxy_type = obj.get("type").and_then(JsonValue::as_str).unwrap_or("Unknown");
    let bool_field = |k: &str| obj.get(k).and_then(JsonValue::as_bool).unwrap_or(false);
    let str_field = |k: &str| obj.get(k).and_then(JsonValue::as_str).map(ViewString::from);

    let all = obj
        .get("all")
        .and_then(JsonValue::as_array)
        .map(|arr| arr.iter().filter_map(JsonValue::as_str).map(ViewString::from).collect());
    let history = obj.get("history").and_then(JsonValue::as_array).map_or_default(|arr| {
        arr.iter()
            .filter_map(|entry| {
                let time = entry.get("time").and_then(JsonValue::as_str)?;
                let delay = entry.get("delay").and_then(JsonValue::as_u64).unwrap_or(0);
                Some(DelayHistory {
                    time: ViewString::from(time),
                    delay: u16::try_from(delay).unwrap_or(u16::MAX),
                })
            })
            .collect()
    });

    Some(ProxySnapshot {
        name: ViewString::from(name),
        proxy_type: ViewString::from(proxy_type),
        all,
        fixed: str_field("fixed"),
        hidden: obj.get("hidden").and_then(JsonValue::as_bool),
        icon: str_field("icon"),
        now: str_field("now"),
        test_url: str_field("testUrl"),
        id: str_field("id"),
        history,
        capabilities: ProxyCapabilities {
            udp: bool_field("udp"),
            xudp: bool_field("xudp"),
            tfo: bool_field("tfo"),
            mptcp: bool_field("mptcp"),
            smux: bool_field("smux"),
        },
    })
}

fn provider_snapshot(value: &JsonValue) -> Option<ProviderSnapshot> {
    let obj = value.as_object()?;
    let vehicle_type = match obj.get("vehicleType").and_then(JsonValue::as_str)? {
        "HTTP" => ProxyProviderVehicleType::Http,
        "File" => ProxyProviderVehicleType::File,
        "Inline" => ProxyProviderVehicleType::Inline,
        _ => return None,
    };
    let proxies = obj
        .get("proxies")
        .and_then(JsonValue::as_array)
        .map_or_default(|arr| arr.iter().filter_map(|p| proxy_snapshot("", p)).collect());
    let subscription_info = obj.get("subscriptionInfo").and_then(JsonValue::as_object).map(|info| {
        let i64_field = |k: &str| info.get(k).and_then(JsonValue::as_i64).unwrap_or(0);
        ProxySubscriptionInfo {
            upload: i64_field("Upload").max(i64_field("upload")),
            download: i64_field("Download").max(i64_field("download")),
            total: i64_field("Total").max(i64_field("total")),
            expire: i64_field("Expire").max(i64_field("expire")),
        }
    });

    Some(ProviderSnapshot {
        vehicle_type,
        proxies,
        updated_at: obj.get("updatedAt").and_then(JsonValue::as_str).map(ViewString::from),
        subscription_info,
    })
}
