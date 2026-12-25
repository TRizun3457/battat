use battat_xray::config::{
    InboundObject, InboundPort, LogObject, OutboundObject, RoutingObject, RuleObject,
    SniffingObject, XrayConfig, inbounds::InboundProtocol, outbounds::OutboundProtocol,
};

use crate::{
    adaptive::{AdaptiveConfig, apply_adaptive_profile},
    error::AppError,
    storage::settings::{BattatSettings, RoutingOrder, RoutingSettings},
};

fn inject_api(config: &mut XrayConfig) {
    config.api = None;
}

fn inject_logging(config: &mut XrayConfig) {
    config.log = Some(LogObject {
        log_level: Some("info".to_string()),
        ..Default::default()
    });
}

fn sniffing() -> SniffingObject {
    SniffingObject {
        enabled: Some(true),
        dest_override: Some(vec![
            "http".to_string(),
            "tls".to_string(),
            "quic".to_string(),
        ]),
        ..Default::default()
    }
}

const LOOPBACK_LISTEN: &str = "127.0.0.1";
const HTTP_INBOUND_TAG: &str = "http-in";
const SOCKS_INBOUND_TAG: &str = "socks-in";

fn is_injected_inbound(inbound: &InboundObject) -> bool {
    inbound
        .tag
        .as_deref()
        .is_some_and(|tag| tag == HTTP_INBOUND_TAG || tag == SOCKS_INBOUND_TAG)
}

fn inject_inbounds(config: &mut XrayConfig, settings: &BattatSettings) {
    let mut inbounds = config.inbounds.take().unwrap_or_default();
    inbounds.retain(|inbound| !is_injected_inbound(inbound));

    if let Some(http_port) = settings.http_inbound_port {
        inbounds.push(InboundObject {
            listen: Some(LOOPBACK_LISTEN.to_string()),
            port: Some(InboundPort::Number(http_port)),
            protocol: Some(InboundProtocol::Http),
            tag: Some(HTTP_INBOUND_TAG.to_string()),
            sniffing: Some(sniffing()),
            ..Default::default()
        });
    }

    if let Some(socks_port) = settings.socks_inbound_port {
        inbounds.push(InboundObject {
            listen: Some(LOOPBACK_LISTEN.to_string()),
            port: Some(InboundPort::Number(socks_port)),
            protocol: Some(InboundProtocol::Socks),
            tag: Some(SOCKS_INBOUND_TAG.to_string()),
            sniffing: Some(sniffing()),
            ..Default::default()
        });
    }

    config.inbounds = Some(inbounds);
}

fn rule(domain: Option<Vec<String>>, ip: Option<Vec<String>>, outbound_tag: &str) -> RuleObject {
    RuleObject {
        domain,
        ip,
        outbound_tag: Some(outbound_tag.to_string()),
        ..Default::default()
    }
}

fn extract_rules(routing_settings: &RoutingSettings) -> Vec<RuleObject> {
    let proxy = &routing_settings.proxy;
    let block = &routing_settings.block;
    let direct = &routing_settings.direct;

    let proxy_domain = rule(Some(proxy.domain.clone()), None, "proxy");
    let proxy_ip = rule(None, Some(proxy.ip.clone()), "proxy");
    let block_domain = rule(Some(block.domain.clone()), None, "block");
    let block_ip = rule(None, Some(block.ip.clone()), "block");
    let direct_domain = rule(Some(direct.domain.clone()), None, "direct");
    let direct_ip = rule(None, Some(direct.ip.clone()), "direct");

    let rules = match routing_settings.order {
        RoutingOrder::ProxyBlockDirect => {
            vec![
                proxy_domain,
                proxy_ip,
                block_domain,
                block_ip,
                direct_domain,
                direct_ip,
            ]
        }
        RoutingOrder::ProxyDirectBlock => {
            vec![
                proxy_domain,
                proxy_ip,
                direct_domain,
                direct_ip,
                block_domain,
                block_ip,
            ]
        }
        RoutingOrder::DirectProxyBlock => {
            vec![
                direct_domain,
                direct_ip,
                proxy_domain,
                proxy_ip,
                block_domain,
                block_ip,
            ]
        }
        RoutingOrder::DirectBlockProxy => {
            vec![
                direct_domain,
                direct_ip,
                block_domain,
                block_ip,
                proxy_domain,
                proxy_ip,
            ]
        }
        RoutingOrder::BlockProxyDirect => {
            vec![
                block_domain,
                block_ip,
                proxy_domain,
                proxy_ip,
                direct_domain,
                direct_ip,
            ]
        }
        RoutingOrder::BlockDirectProxy => {
            vec![
                block_domain,
                block_ip,
                direct_domain,
                direct_ip,
                proxy_domain,
                proxy_ip,
            ]
        }
    };

    rules
        .into_iter()
        .filter(|rule| {
            if let Some(ips) = &rule.ip
                && ips.is_empty()
            {
                return false;
            }

            if let Some(domains) = &rule.domain
                && domains.is_empty()
            {
                return false;
            }

            true
        })
        .collect()
}

fn inject_routing(config: &mut XrayConfig, settings: &BattatSettings) {
    let rules = extract_rules(&settings.routing);

    config.routing = Some(RoutingObject {
        domain_strategy: Some("AsIs".to_string()),
        rules: Some(rules),
        ..Default::default()
    });
}

fn process_outbounds(config: &mut XrayConfig, settings: &BattatSettings) -> Result<(), AppError> {
    let outbounds = config
        .outbounds
        .clone()
        .ok_or(AppError::InvalidConfigError("config has no outbounds"))?;

    let mut proxy = outbounds
        .first()
        .ok_or(AppError::InvalidConfigError("config has no outbounds"))?
        .clone();

    if proxy.tag.as_deref().is_none_or(str::is_empty) {
        proxy.tag = Some("proxy".to_string());
    }

    let direct = OutboundObject {
        protocol: Some(OutboundProtocol::Freedom),
        tag: Some("direct".to_string()),
        ..Default::default()
    };

    let block = OutboundObject {
        protocol: Some(OutboundProtocol::Blackhole),
        tag: Some("block".to_string()),
        ..Default::default()
    };

    config.outbounds = Some(match settings.routing.order {
        RoutingOrder::ProxyBlockDirect => {
            vec![direct, block, proxy]
        }
        RoutingOrder::ProxyDirectBlock => {
            vec![block, direct, proxy]
        }
        RoutingOrder::DirectProxyBlock => {
            vec![block, proxy, direct]
        }
        RoutingOrder::DirectBlockProxy => {
            vec![proxy, block, direct]
        }
        RoutingOrder::BlockProxyDirect => {
            vec![direct, proxy, block]
        }
        RoutingOrder::BlockDirectProxy => {
            vec![proxy, direct, block]
        }
    });

    Ok(())
}

pub fn preprocess_xray_config(
    config: &mut XrayConfig,
    settings: &BattatSettings,
) -> Result<(), AppError> {
    inject_api(config);
    inject_logging(config);
    inject_inbounds(config, settings);
    inject_routing(config, settings);
    process_outbounds(config, settings)?;

    let value = serde_json::to_value(&*config)?;
    let adapted = apply_adaptive_profile(value, &AdaptiveConfig::default())?;
    *config = serde_json::from_value(adapted)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        adaptive::BALANCER_TAG,
        storage::settings::{LOCAL_IPS, RoutingEntry},
    };
    use serde_json::{Value, json};

    fn base_config() -> XrayConfig {
        serde_json::from_value(json!({
            "outbounds": [
                {
                    "tag": "proxy",
                    "protocol": "vless"
                }
            ]
        }))
        .expect("base xray config should deserialize")
    }

    fn preprocess_to_json(mut config: XrayConfig, settings: &BattatSettings) -> Value {
        preprocess_xray_config(&mut config, settings).expect("config should preprocess");
        serde_json::to_value(config).expect("preprocessed config should serialize")
    }

    fn inbound_by_tag<'a>(config: &'a Value, tag: &str) -> &'a Value {
        config["inbounds"]
            .as_array()
            .expect("inbounds should serialize as an array")
            .iter()
            .find(|inbound| inbound["tag"].as_str() == Some(tag))
            .expect("requested inbound should exist")
    }

    fn routing_rules(config: &Value) -> &[Value] {
        config["routing"]["rules"]
            .as_array()
            .expect("routing rules should serialize as an array")
    }

    fn distinct_routing(order: RoutingOrder) -> RoutingSettings {
        RoutingSettings {
            order,
            proxy: RoutingEntry {
                domain: vec!["proxy.example".to_string()],
                ip: vec!["192.0.2.10".to_string()],
            },
            block: RoutingEntry {
                domain: vec!["blocked.example".to_string()],
                ip: vec!["198.51.100.10".to_string()],
            },
            direct: RoutingEntry {
                domain: vec!["direct.example".to_string()],
                ip: vec!["203.0.113.10".to_string()],
            },
        }
    }

    fn expected_rule(name: &str) -> Value {
        match name {
            "proxy_domain" => json!({
                "domain": ["proxy.example"],
                "balancerTag": BALANCER_TAG
            }),
            "proxy_ip" => json!({
                "ip": ["192.0.2.10"],
                "balancerTag": BALANCER_TAG
            }),
            "block_domain" => json!({
                "domain": ["blocked.example"],
                "outboundTag": "block"
            }),
            "block_ip" => json!({
                "ip": ["198.51.100.10"],
                "outboundTag": "block"
            }),
            "direct_domain" => json!({
                "domain": ["direct.example"],
                "outboundTag": "direct"
            }),
            "direct_ip" => json!({
                "ip": ["203.0.113.10"],
                "outboundTag": "direct"
            }),
            other => panic!("unexpected routing rule name: {other}"),
        }
    }

    #[test]
    fn default_injected_inbounds_listen_on_loopback() {
        let mut config = base_config();
        preprocess_xray_config(&mut config, &BattatSettings::default())
            .expect("config should preprocess");
        let serialized = serde_json::to_string(&config).expect("config should serialize");
        let value: Value = serde_json::from_str(&serialized).expect("config should be valid JSON");

        assert_eq!(serialized.matches("\"listen\":\"127.0.0.1\"").count(), 2);

        let http = inbound_by_tag(&value, HTTP_INBOUND_TAG);
        assert_eq!(http["listen"], json!(LOOPBACK_LISTEN));
        assert_eq!(http["port"], json!(10809));
        assert_eq!(http["protocol"], json!("http"));
        assert_eq!(
            http["sniffing"],
            json!({
                "enabled": true,
                "destOverride": ["http", "tls", "quic"]
            })
        );

        let socks = inbound_by_tag(&value, SOCKS_INBOUND_TAG);
        assert_eq!(socks["listen"], json!(LOOPBACK_LISTEN));
        assert_eq!(socks["port"], json!(10808));
        assert_eq!(socks["protocol"], json!("socks"));
        assert_eq!(
            socks["sniffing"],
            json!({
                "enabled": true,
                "destOverride": ["http", "tls", "quic"]
            })
        );
    }

    #[test]
    fn injected_inbounds_preserve_unrelated_inbounds() {
        let custom_inbound = json!({
            "listen": "192.0.2.25",
            "port": 23456,
            "protocol": "socks",
            "tag": "custom-in",
            "settings": {
                "udp": true
            }
        });
        let stale_injected_inbound = json!({
            "listen": "0.0.0.0",
            "port": 10808,
            "protocol": "socks",
            "tag": SOCKS_INBOUND_TAG
        });
        let config: XrayConfig = serde_json::from_value(json!({
            "inbounds": [custom_inbound.clone(), stale_injected_inbound],
            "outbounds": [
                {
                    "tag": "proxy",
                    "protocol": "vless"
                }
            ]
        }))
        .expect("config with user-defined inbound should deserialize");

        let value = preprocess_to_json(config, &BattatSettings::default());
        let inbounds = value["inbounds"]
            .as_array()
            .expect("inbounds should serialize as an array");

        assert_eq!(inbounds.len(), 3);
        assert_eq!(inbound_by_tag(&value, "custom-in"), &custom_inbound);
        assert_eq!(
            inbounds
                .iter()
                .filter(|inbound| inbound["tag"].as_str() == Some(SOCKS_INBOUND_TAG))
                .count(),
            1
        );

        let http = inbound_by_tag(&value, HTTP_INBOUND_TAG);
        assert_eq!(http["listen"], json!(LOOPBACK_LISTEN));
        assert_eq!(http["port"], json!(10809));

        let socks = inbound_by_tag(&value, SOCKS_INBOUND_TAG);
        assert_eq!(socks["listen"], json!(LOOPBACK_LISTEN));
        assert_eq!(socks["port"], json!(10808));
    }

    #[test]
    fn distinct_routing_entries_use_their_own_lists_and_preserve_order() {
        let orders: [(RoutingOrder, [&str; 6]); 6] = [
            (
                RoutingOrder::ProxyBlockDirect,
                [
                    "proxy_domain",
                    "proxy_ip",
                    "block_domain",
                    "block_ip",
                    "direct_domain",
                    "direct_ip",
                ],
            ),
            (
                RoutingOrder::ProxyDirectBlock,
                [
                    "proxy_domain",
                    "proxy_ip",
                    "direct_domain",
                    "direct_ip",
                    "block_domain",
                    "block_ip",
                ],
            ),
            (
                RoutingOrder::DirectProxyBlock,
                [
                    "direct_domain",
                    "direct_ip",
                    "proxy_domain",
                    "proxy_ip",
                    "block_domain",
                    "block_ip",
                ],
            ),
            (
                RoutingOrder::DirectBlockProxy,
                [
                    "direct_domain",
                    "direct_ip",
                    "block_domain",
                    "block_ip",
                    "proxy_domain",
                    "proxy_ip",
                ],
            ),
            (
                RoutingOrder::BlockProxyDirect,
                [
                    "block_domain",
                    "block_ip",
                    "proxy_domain",
                    "proxy_ip",
                    "direct_domain",
                    "direct_ip",
                ],
            ),
            (
                RoutingOrder::BlockDirectProxy,
                [
                    "block_domain",
                    "block_ip",
                    "direct_domain",
                    "direct_ip",
                    "proxy_domain",
                    "proxy_ip",
                ],
            ),
        ];

        for (order, expected_order) in orders {
            let settings = BattatSettings {
                routing: distinct_routing(order),
                ..BattatSettings::default()
            };

            let value = preprocess_to_json(base_config(), &settings);
            let rules = routing_rules(&value);

            // Adaptive routing rewrites proxy rules to its balancer. Orders that
            // end with a proxy rule already end with that balancer tag, so the
            // adaptive profile does not append a separate catch-all rule.
            let expects_fallback = !expected_order[5].starts_with("proxy_");
            let expected_len = if expects_fallback { 7 } else { 6 };
            assert_eq!(
                rules.len(),
                expected_len,
                "unexpected rule count for {order:?}"
            );

            for (index, name) in expected_order.iter().enumerate() {
                let expected = expected_rule(name);
                assert_eq!(
                    &rules[index], &expected,
                    "unexpected rule at index {index} for {order:?}"
                );
            }

            if expects_fallback {
                assert_eq!(
                    rules[6],
                    json!({
                        "balancerTag": BALANCER_TAG
                    }),
                    "missing adaptive fallback for {order:?}"
                );
            }
        }
    }

    #[test]
    fn empty_routing_lists_are_filtered() {
        let settings = BattatSettings {
            routing: RoutingSettings {
                order: RoutingOrder::ProxyBlockDirect,
                proxy: RoutingEntry {
                    domain: vec!["proxy.example".to_string()],
                    ip: Vec::new(),
                },
                block: RoutingEntry::default(),
                direct: RoutingEntry {
                    domain: Vec::new(),
                    ip: vec!["203.0.113.10".to_string()],
                },
            },
            ..BattatSettings::default()
        };

        let value = preprocess_to_json(base_config(), &settings);
        let rules = routing_rules(&value);

        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0], expected_rule("proxy_domain"));
        assert_eq!(
            rules[1],
            json!({
                "ip": ["203.0.113.10"],
                "outboundTag": "direct"
            })
        );
        assert_eq!(rules[2], json!({ "balancerTag": BALANCER_TAG }));

        let settings = BattatSettings {
            routing: RoutingSettings {
                order: RoutingOrder::ProxyBlockDirect,
                proxy: RoutingEntry::default(),
                block: RoutingEntry::default(),
                direct: RoutingEntry::default(),
            },
            ..BattatSettings::default()
        };

        let value = preprocess_to_json(base_config(), &settings);
        let rules = routing_rules(&value);

        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0], json!({ "balancerTag": BALANCER_TAG }));
    }

    #[test]
    fn default_local_ips_remain_routed_directly() {
        let value = preprocess_to_json(base_config(), &BattatSettings::default());
        let rules = routing_rules(&value);
        let expected_ips: Vec<String> = LOCAL_IPS.iter().map(ToString::to_string).collect();

        assert_eq!(rules.len(), 2);
        assert_eq!(
            rules[0],
            json!({
                "ip": expected_ips,
                "outboundTag": "direct"
            })
        );
        assert!(rules[0].get("domain").is_none());
        assert_eq!(rules[1], json!({ "balancerTag": BALANCER_TAG }));
    }
}
