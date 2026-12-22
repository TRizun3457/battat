use serde_json::{Map, Value, json};

pub const FAST_TAG: &str = "adaptive-fast";
pub const STEALTH_TAG: &str = "adaptive-stealth";
pub const BALANCER_TAG: &str = "adaptive-balancer";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdaptiveConfig {
    pub enabled: bool,
    pub probe_interval: String,
    pub probe_url: String,
    pub tlshello_length: String,
    pub tlshello_interval: String,
    pub max_rtt: u64,
}

impl Default for AdaptiveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            probe_interval: "30s".to_string(),
            probe_url: "https://www.google.com/generate_204".to_string(),
            tlshello_length: "100-200".to_string(),
            tlshello_interval: "10-20".to_string(),
            max_rtt: 1000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdaptivePatchError {
    #[error("no suitable proxy outbound found")]
    NoProxyOutbound,

    #[error("invalid xray config: {0}")]
    InvalidConfig(&'static str),
}

fn tag_of(value: &Value) -> Option<&str> {
    value.get("tag").and_then(Value::as_str)
}

fn is_proxy_outbound(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };

    let tag = obj.get("tag").and_then(Value::as_str);
    if matches!(tag, Some("direct" | "block" | FAST_TAG | STEALTH_TAG)) {
        return false;
    }

    let protocol = obj
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();

    !matches!(protocol.as_str(), "freedom" | "blackhole")
}

fn strip_fragment(outbound: &mut Value) {
    let Some(stream) = outbound
        .get_mut("streamSettings")
        .and_then(Value::as_object_mut)
    else {
        return;
    };

    let Some(finalmask_value) = stream.get_mut("finalmask") else {
        return;
    };

    let Some(finalmask) = finalmask_value.as_object_mut() else {
        stream.remove("finalmask");
        return;
    };

    if let Some(tcp) = finalmask.get_mut("tcp").and_then(Value::as_array_mut) {
        tcp.retain(|mask| mask.get("type").and_then(Value::as_str) != Some("fragment"));
        if tcp.is_empty() {
            finalmask.remove("tcp");
        }
    }

    if finalmask.is_empty() {
        stream.remove("finalmask");
    }
}

fn apply_tlshello_fragment(
    outbound: &mut Value,
    cfg: &AdaptiveConfig,
) -> Result<(), AdaptivePatchError> {
    let obj = outbound
        .as_object_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "outbound must be an object",
        ))?;

    let stream_value = obj.entry("streamSettings").or_insert_with(|| json!({}));
    let stream = stream_value
        .as_object_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "streamSettings must be an object",
        ))?;

    let mut finalmask = stream
        .get("finalmask")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    finalmask.insert(
        "tcp".to_string(),
        json!([
            {
                "type": "fragment",
                "settings": {
                    "packets": "tlshello",
                    "lengths": [cfg.tlshello_length],
                    "delays": [cfg.tlshello_interval],
                }
            }
        ]),
    );

    stream.insert("finalmask".to_string(), Value::Object(finalmask));

    Ok(())
}

fn rewrite_proxy_rules(config: &mut Value, original_tag: &str) {
    let Some(rules) = config
        .get_mut("routing")
        .and_then(|routing| routing.get_mut("rules"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };

    for rule in rules {
        let Some(obj) = rule.as_object_mut() else {
            continue;
        };

        if obj.get("outboundTag").and_then(Value::as_str) == Some(original_tag) {
            obj.remove("outboundTag");
            obj.insert("balancerTag".to_string(), json!(BALANCER_TAG));
        }
    }
}

fn inject_observatory(root: &mut Map<String, Value>, cfg: &AdaptiveConfig) {
    root.insert(
        "observatory".to_string(),
        json!({
            "subjectSelector": [FAST_TAG, STEALTH_TAG],
            "probeUrl": cfg.probe_url,
            "probeInterval": cfg.probe_interval,
            "enableConcurrency": true,
        }),
    );
}

fn inject_routing(root: &mut Map<String, Value>) -> Result<(), AdaptivePatchError> {
    let routing_value = root.entry("routing").or_insert_with(|| json!({}));
    let routing = routing_value
        .as_object_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "routing must be an object",
        ))?;

    let balancers_value = routing.entry("balancers").or_insert_with(|| json!([]));
    if !balancers_value.is_array() {
        *balancers_value = json!([]);
    }
    let balancers = balancers_value
        .as_array_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "routing.balancers must be an array",
        ))?;

    let balancer = json!({
        "tag": BALANCER_TAG,
        "selector": [FAST_TAG, STEALTH_TAG],
        "strategy": { "type": "leastPing" },
        "fallbackTag": FAST_TAG,
    });

    if let Some(existing) = balancers
        .iter_mut()
        .find(|item| item.get("tag").and_then(Value::as_str) == Some(BALANCER_TAG))
    {
        *existing = balancer;
    } else {
        balancers.push(balancer);
    }

    let rules_value = routing.entry("rules").or_insert_with(|| json!([]));
    if !rules_value.is_array() {
        *rules_value = json!([]);
    }
    let rules = rules_value
        .as_array_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "routing.rules must be an array",
        ))?;

    let already_has_fallback = rules
        .last()
        .is_some_and(|rule| rule.get("balancerTag").and_then(Value::as_str) == Some(BALANCER_TAG));

    if !already_has_fallback {
        rules.push(json!({ "balancerTag": BALANCER_TAG }));
    }

    Ok(())
}

pub fn apply_adaptive_profile(
    mut xray_config: Value,
    cfg: &AdaptiveConfig,
) -> Result<Value, AdaptivePatchError> {
    if !cfg.enabled {
        return Ok(xray_config);
    }

    if !xray_config.is_object() {
        return Err(AdaptivePatchError::InvalidConfig(
            "config root must be an object",
        ));
    }

    let outbounds = xray_config
        .get("outbounds")
        .and_then(Value::as_array)
        .ok_or(AdaptivePatchError::NoProxyOutbound)?;

    let proxy_index = outbounds.iter().position(is_proxy_outbound);
    let fast_index = outbounds
        .iter()
        .position(|item| tag_of(item) == Some(FAST_TAG));
    let stealth_index = outbounds
        .iter()
        .position(|item| tag_of(item) == Some(STEALTH_TAG));

    let idempotent = proxy_index.is_none() && fast_index.is_some() && stealth_index.is_some();
    let base_index = match (proxy_index, idempotent) {
        (Some(index), _) => index,
        (None, true) => fast_index.ok_or(AdaptivePatchError::NoProxyOutbound)?,
        (None, false) => return Err(AdaptivePatchError::NoProxyOutbound),
    };

    let base = outbounds
        .get(base_index)
        .cloned()
        .ok_or(AdaptivePatchError::NoProxyOutbound)?;
    let original_tag = tag_of(&base).map(ToString::to_string);

    let mut fast = base;
    {
        let fast_obj = fast
            .as_object_mut()
            .ok_or(AdaptivePatchError::InvalidConfig(
                "proxy outbound must be an object",
            ))?;
        fast_obj.insert("tag".to_string(), json!(FAST_TAG));
    }
    strip_fragment(&mut fast);

    let mut stealth = fast.clone();
    {
        let stealth_obj = stealth
            .as_object_mut()
            .ok_or(AdaptivePatchError::InvalidConfig(
                "proxy outbound must be an object",
            ))?;
        stealth_obj.insert("tag".to_string(), json!(STEALTH_TAG));
    }
    apply_tlshello_fragment(&mut stealth, cfg)?;

    {
        let outbounds = xray_config
            .get_mut("outbounds")
            .and_then(Value::as_array_mut)
            .ok_or(AdaptivePatchError::NoProxyOutbound)?;

        if idempotent {
            let fast_idx = fast_index.ok_or(AdaptivePatchError::NoProxyOutbound)?;
            let stealth_idx = stealth_index.ok_or(AdaptivePatchError::NoProxyOutbound)?;
            outbounds[fast_idx] = fast;
            outbounds[stealth_idx] = stealth;
        } else {
            outbounds[base_index] = fast;
            outbounds.insert(base_index + 1, stealth);
        }
    }

    if let Some(tag) = original_tag
        && !idempotent
        && tag != FAST_TAG
        && tag != STEALTH_TAG
    {
        rewrite_proxy_rules(&mut xray_config, &tag);
    }

    let root = xray_config
        .as_object_mut()
        .ok_or(AdaptivePatchError::InvalidConfig(
            "config root must be an object",
        ))?;

    inject_observatory(root, cfg);
    inject_routing(root)?;

    Ok(xray_config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> Value {
        json!({
            "outbounds": [
                {
                    "tag": "proxy",
                    "protocol": "vless",
                    "settings": {
                        "vnext": []
                    },
                    "streamSettings": {
                        "network": "tcp",
                        "security": "tls",
                        "tlsSettings": {
                            "serverName": "example.com"
                        }
                    }
                },
                {
                    "tag": "direct",
                    "protocol": "freedom"
                },
                {
                    "tag": "block",
                    "protocol": "blackhole"
                }
            ],
            "routing": {
                "domainStrategy": "AsIs",
                "rules": [
                    {
                        "domain": ["blocked.example"],
                        "outboundTag": "block"
                    },
                    {
                        "ip": ["192.168.0.0/16"],
                        "outboundTag": "direct"
                    },
                    {
                        "domain": ["proxy.example"],
                        "outboundTag": "proxy"
                    }
                ]
            }
        })
    }

    fn outbound_by_tag<'a>(config: &'a Value, tag: &str) -> &'a Value {
        config["outbounds"]
            .as_array()
            .expect("outbounds must be an array")
            .iter()
            .find(|outbound| outbound["tag"] == tag)
            .expect("outbound with tag must exist")
    }

    fn fragment_mask(outbound: &Value) -> Option<&Value> {
        outbound["streamSettings"]["finalmask"]["tcp"]
            .as_array()?
            .iter()
            .find(|mask| mask["type"] == "fragment")
    }

    #[test]
    fn disabled_keeps_config_unchanged() {
        let config = sample_config();
        let cfg = AdaptiveConfig {
            enabled: false,
            ..Default::default()
        };

        let result = apply_adaptive_profile(config.clone(), &cfg).expect("patch should succeed");

        assert_eq!(result, config);
    }

    #[test]
    fn enabled_creates_fast_and_stealth_pair() {
        let config = sample_config();
        let cfg = AdaptiveConfig {
            enabled: true,
            ..Default::default()
        };

        let result = apply_adaptive_profile(config, &cfg).expect("patch should succeed");

        let fast = outbound_by_tag(&result, FAST_TAG);
        let stealth = outbound_by_tag(&result, STEALTH_TAG);

        assert!(fragment_mask(fast).is_none());
        assert_eq!(fast["protocol"], "vless");
        assert_eq!(fast["streamSettings"]["security"], "tls");

        let fragment = fragment_mask(stealth).expect("stealth outbound must have fragment mask");
        assert_eq!(fragment["settings"]["packets"], "tlshello");
        assert_eq!(
            fragment["settings"]["lengths"][0],
            json!(cfg.tlshello_length)
        );
        assert_eq!(
            fragment["settings"]["delays"][0],
            json!(cfg.tlshello_interval)
        );
        assert_eq!(stealth["protocol"], "vless");
        assert_eq!(stealth["streamSettings"]["security"], "tls");

        let tags: Vec<&str> = result["outbounds"]
            .as_array()
            .expect("outbounds must be an array")
            .iter()
            .filter_map(|outbound| outbound["tag"].as_str())
            .collect();
        assert!(tags.contains(&FAST_TAG));
        assert!(tags.contains(&STEALTH_TAG));
        assert!(tags.contains(&"direct"));
        assert!(tags.contains(&"block"));
    }

    #[test]
    fn enabled_adds_observatory_and_least_ping_balancer() {
        let config = sample_config();
        let cfg = AdaptiveConfig {
            enabled: true,
            ..Default::default()
        };

        let result = apply_adaptive_profile(config, &cfg).expect("patch should succeed");

        let observatory = &result["observatory"];
        assert_eq!(observatory["probeUrl"], json!(cfg.probe_url));
        assert_eq!(observatory["probeInterval"], json!(cfg.probe_interval));
        assert_eq!(observatory["enableConcurrency"], true);
        assert_eq!(
            observatory["subjectSelector"],
            json!([FAST_TAG, STEALTH_TAG])
        );

        let balancers = result["routing"]["balancers"]
            .as_array()
            .expect("balancers must be an array");
        let balancer = balancers
            .iter()
            .find(|item| item["tag"] == BALANCER_TAG)
            .expect("adaptive balancer must exist");
        assert_eq!(balancer["strategy"]["type"], "leastPing");
        assert_eq!(balancer["selector"], json!([FAST_TAG, STEALTH_TAG]));

        let rules = result["routing"]["rules"]
            .as_array()
            .expect("rules must be an array");
        assert_eq!(
            rules.last().expect("rules must not be empty")["balancerTag"],
            BALANCER_TAG
        );

        assert!(rules.iter().any(|rule| rule["outboundTag"] == "block"));
        assert!(rules.iter().any(|rule| rule["outboundTag"] == "direct"));
    }

    #[test]
    fn missing_proxy_outbound_returns_error() {
        let config = json!({
            "outbounds": [
                { "tag": "direct", "protocol": "freedom" },
                { "tag": "block", "protocol": "blackhole" }
            ],
            "routing": {
                "rules": []
            }
        });
        let cfg = AdaptiveConfig {
            enabled: true,
            ..Default::default()
        };

        let result = apply_adaptive_profile(config, &cfg);

        assert_eq!(result, Err(AdaptivePatchError::NoProxyOutbound));
    }

    #[test]
    fn no_outbounds_returns_error() {
        let config = json!({});
        let cfg = AdaptiveConfig {
            enabled: true,
            ..Default::default()
        };

        let result = apply_adaptive_profile(config, &cfg);

        assert_eq!(result, Err(AdaptivePatchError::NoProxyOutbound));
    }
}
