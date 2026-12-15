use crate::sysproxy::{common::SysproxyInfo, error::SysproxyError};

pub fn get_proxy() -> Result<SysproxyInfo, SysproxyError> {
    // TODO
    Err(SysproxyError::NotImplemented(
        "linux system proxy via network manager".to_string(),
    ))
}

#[expect(unused_variables, reason = "not yet implemented")]
pub fn set_proxy(proxy: &SysproxyInfo) -> Result<(), SysproxyError> {
    // TODO
    Err(SysproxyError::NotImplemented(
        "linux system proxy via network manager".to_string(),
    ))
}
