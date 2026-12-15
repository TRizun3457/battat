use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysproxyInfo {
    pub mode: SysproxyMode,
    pub bypass: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualProxyEntry {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
}

// TODO: proper IPv6 display
impl fmt::Display for ManualProxyEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}", self.scheme, self.host)?;

        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }

        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptProxy(pub String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManualProxy(pub Vec<ManualProxyEntry>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SysproxyMode {
    None,
    Manual(ManualProxy),
    Script(ScriptProxy),
    Detect,
}
