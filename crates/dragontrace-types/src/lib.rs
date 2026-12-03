//! DragonTrace canonical types and event schema.
//! Privacy: no permanent third-party device identifiers; ephemeral tokens; separate node identities.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use thiserror::Error;
use uuid::Uuid;

/// Current event schema version (v2 adds `encounter_id`).
pub const SCHEMA_VERSION: u32 = 2;
pub const MAX_RSSI_SAMPLES: usize = 32;
pub const DEFAULT_TOKEN_TTL_SECS: u64 = 300;
pub const DEFAULT_RETENTION_SECS: u64 = 86_400;

#[derive(Debug, Error)]
pub enum TypeError {
    #[error("invalid proximity band")]
    InvalidProximityBand,
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("integrity check failed")]
    IntegrityFailed,
    #[error("token expired")]
    TokenExpired,
    #[error("schema version mismatch: expected {expected}, got {got}")]
    SchemaMismatch { expected: u32, got: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProximityBand {
    Immediate,
    Near,
    Far,
    Distant,
    Unknown,
}

impl ProximityBand {
    pub fn from_rssi(rssi: i8) -> Self {
        match rssi {
            r if r >= -50 => ProximityBand::Immediate,
            r if r >= -70 => ProximityBand::Near,
            r if r >= -90 => ProximityBand::Far,
            r if r > -128 => ProximityBand::Distant,
            _ => ProximityBand::Unknown,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            ProximityBand::Immediate => "immediate",
            ProximityBand::Near => "near",
            ProximityBand::Far => "far",
            ProximityBand::Distant => "distant",
            ProximityBand::Unknown => "unknown",
        }
    }
}

impl fmt::Display for ProximityBand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EncounterToken {
    pub bytes: [u8; 16],
    pub expires_at: DateTime<Utc>,
}

impl EncounterToken {
    pub fn new(bytes: [u8; 16], expires_at: DateTime<Utc>) -> Self {
        Self { bytes, expires_at }
    }
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }
    pub fn to_hex(&self) -> String {
        hex::encode(self.bytes)
    }
    pub fn from_hex(s: &str, expires_at: DateTime<Utc>) -> Result<Self, TypeError> {
        let decoded = hex::decode(s).map_err(|_| TypeError::Serialization("invalid hex".into()))?;
        if decoded.len() != 16 {
            return Err(TypeError::Serialization("token must be 16 bytes".into()));
        }
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&decoded);
        Ok(Self { bytes, expires_at })
    }
}

impl fmt::Display for EncounterToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_hex())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeId {
    pub public_key: [u8; 32],
}

impl NodeId {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self { public_key: bytes }
    }
    pub fn to_hex(&self) -> String {
        hex::encode(self.public_key)
    }
    pub fn short(&self) -> String {
        let h = self.to_hex();
        format!("{}…{}", &h[..8], &h[h.len() - 4..])
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.short())
    }
}

/// Unique event identifier (UUID v4) — immutable per lifecycle snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EventId(pub Uuid);

impl EventId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for EventId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier for an encounter across lifecycle snapshots.
/// Multiple `EncounterEvent` records may share one `EncounterId` while each
/// snapshot carries a unique immutable `EventId`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EncounterId(pub Uuid);

impl EncounterId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for EncounterId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for EncounterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RssiSample {
    pub rssi_dbm: i8,
    pub observed_at: DateTime<Utc>,
}

/// Canonical DragonTrace encounter event (schema v2).
///
/// - `event_id`: unique and immutable per emitted lifecycle snapshot
/// - `encounter_id`: stable across all snapshots of the same encounter
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncounterEvent {
    pub schema_version: u32,
    pub event_id: EventId,
    /// Stable across snapshots of the same continuous encounter.
    pub encounter_id: EncounterId,
    pub node_id: NodeId,
    pub encounter_token: EncounterToken,
    pub observed_at: DateTime<Utc>,
    pub ingested_at: DateTime<Utc>,
    pub rssi_samples: Vec<RssiSample>,
    pub encounter_duration_ms: Option<u64>,
    pub proximity_band: ProximityBand,
    pub expiration_time: DateTime<Utc>,
    pub provenance: String,
    pub sequence: u64,
}

impl EncounterEvent {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, TypeError> {
        bincode::serialize(self).map_err(|e| TypeError::Serialization(e.to_string()))
    }
    pub fn integrity_hash(&self) -> Result<[u8; 32], TypeError> {
        let bytes = self.canonical_bytes()?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let result = hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&result);
        Ok(out)
    }
    pub fn verify_schema(&self) -> Result<(), TypeError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(TypeError::SchemaMismatch {
                expected: SCHEMA_VERSION,
                got: self.schema_version,
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawObservation {
    pub token_bytes: [u8; 16],
    pub token_expires_at: DateTime<Utc>,
    pub rssi_dbm: i8,
    pub observed_at: DateTime<Utc>,
    pub node_id: NodeId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeHealth {
    pub node_id: NodeId,
    pub last_seen: DateTime<Utc>,
    pub active: bool,
    pub journal_seq: u64,
    pub pending_sync: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AggregateMetrics {
    pub total_encounters: u64,
    pub active_encounters: u64,
    pub immediate_count: u64,
    pub near_count: u64,
    pub far_count: u64,
    pub distant_count: u64,
    pub unknown_count: u64,
    pub avg_duration_ms: f64,
    pub events_per_minute: f64,
    pub journal_integrity_ok: bool,
    pub nodes_online: u32,
    pub expired_records_purged: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn proximity_band_from_rssi() {
        assert_eq!(ProximityBand::from_rssi(-40), ProximityBand::Immediate);
        assert_eq!(ProximityBand::from_rssi(-60), ProximityBand::Near);
        assert_eq!(ProximityBand::from_rssi(-80), ProximityBand::Far);
        assert_eq!(ProximityBand::from_rssi(-100), ProximityBand::Distant);
    }

    #[test]
    fn token_expiration() {
        let now = Utc::now();
        let token = EncounterToken::new([1u8; 16], now + Duration::seconds(10));
        assert!(!token.is_expired(now));
        assert!(token.is_expired(now + Duration::seconds(11)));
    }

    #[test]
    fn event_integrity_roundtrip() {
        let now = Utc::now();
        let event = EncounterEvent {
            schema_version: SCHEMA_VERSION,
            event_id: EventId::new(),
            encounter_id: EncounterId::new(),
            node_id: NodeId::from_bytes([2u8; 32]),
            encounter_token: EncounterToken::new([3u8; 16], now + Duration::seconds(300)),
            observed_at: now,
            ingested_at: now,
            rssi_samples: vec![RssiSample {
                rssi_dbm: -55,
                observed_at: now,
            }],
            encounter_duration_ms: Some(1200),
            proximity_band: ProximityBand::Near,
            expiration_time: now + Duration::hours(24),
            provenance: "test".into(),
            sequence: 1,
        };
        let hash1 = event.integrity_hash().unwrap();
        let bytes = event.canonical_bytes().unwrap();
        let event2: EncounterEvent = bincode::deserialize(&bytes).unwrap();
        let hash2 = event2.integrity_hash().unwrap();
        assert_eq!(hash1, hash2);
        assert_eq!(event.encounter_id, event2.encounter_id);
    }
}
