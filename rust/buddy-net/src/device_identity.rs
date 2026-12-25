//! Optional private-device identity exchange over the existing authenticated
//! personal recordings connection. Game IDs and archive paths never change.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    device_name: String,
}

pub fn normalize(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        !name.is_empty()
            && name.chars().count() <= 48
            && !name
                .chars()
                .any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Device name must be 1–48 printable characters"
    );
    Ok(name.into())
}
pub fn default_name() -> String {
    normalize(&gethostname::gethostname().to_string_lossy()).unwrap_or_else(|_| "Device".into())
}
pub fn encode(name: &str) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&Wire {
        device_name: normalize(name)?,
    })?)
}
/// None means an existing archive request, Some(Err) malformed profile.
pub fn decode(bytes: &[u8]) -> Option<Result<String>> {
    if bytes.len() > 1024 {
        return None;
    }
    serde_json::from_slice::<Wire>(bytes)
        .ok()
        .map(|wire| normalize(&wire.device_name))
}
pub async fn exchange(net: &crate::Transport, peer: &str, name: &str) -> Result<String> {
    // Older builds don't recognize this optional RPC. Give up quickly; do not
    // change the recordings protocol or wait for its normal long timeout.
    let bytes =
        tokio::time::timeout(Duration::from_secs(3), net.request(peer, encode(name)?)).await??;
    decode(&bytes).ok_or_else(|| anyhow::anyhow!("Device names unsupported"))?
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_names_and_does_not_consume_archive_requests() {
        assert_eq!(
            decode(&encode("  My MacBook  ").unwrap()).unwrap().unwrap(),
            "My MacBook"
        );
        assert!(normalize("   ").is_err());
        assert!(normalize("test\nname").is_err());
        assert!(normalize(&"a".repeat(49)).is_err());
        assert!(decode(br#"{"List":null}"#).is_none());
        assert!(decode(br#""LiveList""#).is_none());
        assert!(!default_name().is_empty());
    }
}
