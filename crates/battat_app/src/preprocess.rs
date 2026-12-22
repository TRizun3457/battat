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

fn inject_inbounds(config: &mut XrayConfig, settings: &BattatSettings) {
    let mut inbounds = Vec::with_capacity(2);

    if let Some(http_port) = settings.http_inbound_port {
        inbounds.push(InboundObject {
            port: Some(InboundPort::Number(http_port)),
            protocol: Some(InboundProtocol::Http),
            tag: Some("http-in".to_string()),
            sniffing: Some(sniffing()),
            ..Default::default()
        });
    }

    if let Some(socks_port) = settings.socks_inbound_port {
        inbounds.push(InboundObject {
            port: Some(InboundPort::Number(socks_port)),
            protocol: Some(InboundProtocol::Socks),
            tag: Some("socks-in".to_string()),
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

    let proxy_domain = rule(Some(proxy.domain.clone()), None, "proxy");
    let proxy_ip = rule(None, Some(proxy.ip.clone()), "proxy");
    let block_domain = rule(Some(proxy.domain.clone()), None, "block");
    let block_ip = rule(None, Some(proxy.ip.clone()), "block");
    let direct_domain = rule(Some(proxy.domain.clone()), Some(proxy.ip.clone()), "direct");
    let direct_ip = rule(None, Some(proxy.ip.clone()), "direct");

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
