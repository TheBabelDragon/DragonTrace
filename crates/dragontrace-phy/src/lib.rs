//! Portable BLE PHY abstraction for DragonTrace.
//!
//! Hardware-specific ESP32 implementations sit behind these traits so that
//! the same event pipeline is shared by simulation and physical nodes.
//!
//! RSSI is never treated as precise distance; only relative proximity bands
//! with documented uncertainty are exposed.

use chrono::{DateTime, Utc};
use dragontrace_types::{NodeId, RawObservation};
use identity_rotator::IdentityRotator;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PhyError {
    #[error("ble subsystem failure: {0}")]
    BleFailure(String),
    #[error("invalid advertisement packet")]
    InvalidPacket,
    #[error("not supported on this target")]
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhyConfig {
    pub adv_interval_ms: u32,
    pub scan_interval_ms: u32,
    pub scan_window_ms: u32,
    pub concurrent: bool,
    pub rssi_floor_dbm: i8,
}

impl Default for PhyConfig {
    fn default() -> Self {
        Self {
            adv_interval_ms: 200,
            scan_interval_ms: 100,
            scan_window_ms: 50,
            concurrent: true,
            rssi_floor_dbm: -95,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvertisementPayload {
    pub token_bytes: [u8; 16],
    pub token_expires_at: DateTime<Utc>,
    pub version: u8,
}

pub const DT_ADV_MAGIC: u8 = 0xD7;
pub const DT_ADV_VERSION: u8 = 1;

impl AdvertisementPayload {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(1 + 1 + 16 + 8);
        buf.push(DT_ADV_MAGIC);
        buf.push(self.version);
        buf.extend_from_slice(&self.token_bytes);
        let millis = self.token_expires_at.timestamp_millis();
        buf.extend_from_slice(&millis.to_le_bytes());
        buf
    }

    pub fn decode(data: &[u8]) -> Result<Self, PhyError> {
        if data.len() < 26 {
            return Err(PhyError::InvalidPacket);
        }
        if data[0] != DT_ADV_MAGIC || data[1] != DT_ADV_VERSION {
            return Err(PhyError::InvalidPacket);
        }
        let mut token = [0u8; 16];
        token.copy_from_slice(&data[2..18]);
        let mut ts_bytes = [0u8; 8];
        ts_bytes.copy_from_slice(&data[18..26]);
        let millis = i64::from_le_bytes(ts_bytes);
        let expires_at = DateTime::from_timestamp_millis(millis).ok_or(PhyError::InvalidPacket)?;
        Ok(Self {
            token_bytes: token,
            token_expires_at: expires_at,
            version: data[1],
        })
    }
}

pub trait BlePhy {
    fn start(&mut self, config: &PhyConfig) -> Result<(), PhyError>;
    fn stop(&mut self) -> Result<(), PhyError>;
    fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError>;
    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError>;
    fn is_healthy(&self) -> bool;
}

pub fn to_raw_observation(
    payload: &AdvertisementPayload,
    rssi: i8,
    observed_at: DateTime<Utc>,
    node_id: NodeId,
    config: &PhyConfig,
) -> Option<RawObservation> {
    if rssi < config.rssi_floor_dbm {
        return None;
    }
    Some(RawObservation {
        token_bytes: payload.token_bytes,
        token_expires_at: payload.token_expires_at,
        rssi_dbm: rssi,
        observed_at,
        node_id,
    })
}

pub fn refresh_advertisement(
    rotator: &IdentityRotator,
    now: DateTime<Utc>,
) -> AdvertisementPayload {
    let token = rotator.current_token(now);
    AdvertisementPayload {
        token_bytes: token.bytes,
        token_expires_at: token.expires_at,
        version: DT_ADV_VERSION,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn payload_roundtrip() {
        let now = Utc::now();
        let payload = AdvertisementPayload {
            token_bytes: [0xABu8; 16],
            token_expires_at: now + Duration::seconds(300),
            version: DT_ADV_VERSION,
        };
        let encoded = payload.encode();
        let decoded = AdvertisementPayload::decode(&encoded).unwrap();
        assert_eq!(payload.token_bytes, decoded.token_bytes);
        assert_eq!(payload.version, decoded.version);
    }

    #[test]
    fn invalid_magic_rejected() {
        let mut data = vec![0u8; 26];
        data[0] = 0x00;
        assert!(AdvertisementPayload::decode(&data).is_err());
    }

    #[test]
    fn rssi_floor_filters() {
        let config = PhyConfig {
            rssi_floor_dbm: -80,
            ..Default::default()
        };
        let payload = AdvertisementPayload {
            token_bytes: [1u8; 16],
            token_expires_at: Utc::now() + Duration::seconds(60),
            version: 1,
        };
        let node = NodeId::from_bytes([0u8; 32]);
        assert!(to_raw_observation(&payload, -90, Utc::now(), node.clone(), &config).is_none());
        assert!(to_raw_observation(&payload, -70, Utc::now(), node, &config).is_some());
    }
}
