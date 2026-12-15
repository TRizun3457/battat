use crate::config::XrayConfig;

impl XrayConfig {
    pub fn protocol_stack(&self) -> Option<String> {
        let outbound = self.outbounds.as_ref()?.first()?;
        let protocol = serde_plain::to_string(&outbound.protocol.as_ref()?)
            .ok()?
            .to_ascii_uppercase(); // TODO: add error
        let transport_type = outbound
            .stream_settings
            .as_ref()
            .map(|s| s.method)
            .and_then(|m| {
                serde_plain::to_string(&m)
                    .ok()
                    .map(|t| t.to_ascii_uppercase())
            });
        let security_type = outbound
            .stream_settings
            .as_ref()
            .map(|s| s.security)
            .and_then(|m| {
                serde_plain::to_string(&m)
                    .ok()
                    .map(|t| t.to_ascii_uppercase())
            });

        let mut stack = protocol.clone();

        if let Some(transport) = transport_type {
            stack += " / ";
            stack += &transport;
        }

        if let Some(security) = security_type {
            stack += " / ";
            stack += &security;
        }

        Some(stack)
    }
}
