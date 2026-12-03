//! Deterministic encounter normalization, deduplication and duration tracking.
//!
//! Observations (RSSI samples) update an open encounter in place.
//! A stable `encounter_id` is assigned at first sighting and retained through
//! the lifecycle. Each emitted snapshot gets a unique immutable `event_id`.
//! Final duration is set on timeout/closure.
//! Closed encounters are retained in a bounded buffer (`max_closed`).

use chrono::{DateTime, Duration, Utc};
use dragontrace_types::{
    EncounterEvent, EncounterId, EncounterToken, EventId, NodeId, ProximityBand, RawObservation,
    RssiSample, MAX_RSSI_SAMPLES, SCHEMA_VERSION,
};
use identity_rotator::{IdentityRotator, RotatorError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EncounterError {
    #[error("token expired — cannot correlate")]
    TokenExpired,
    #[error("rotator error: {0}")]
    Rotator(#[from] RotatorError),
    #[error("encounter not found")]
    NotFound,
}

#[derive(Debug, Clone)]
struct OpenEncounter {
    token: EncounterToken,
    node_id: NodeId,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    samples: Vec<RssiSample>,
    /// Stable across all snapshots of this open encounter.
    encounter_id: EncounterId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncounterConfig {
    pub timeout_secs: u64,
    pub max_open: usize,
    pub max_closed: usize,
    pub retention_secs: u64,
}

impl Default for EncounterConfig {
    fn default() -> Self {
        Self {
            timeout_secs: 30,
            max_open: 64,
            max_closed: 256,
            retention_secs: 86_400,
        }
    }
}

pub struct EncounterEngine {
    config: EncounterConfig,
    open: HashMap<[u8; 16], OpenEncounter>,
    closed: Vec<EncounterEvent>,
    next_seq: u64,
}

impl EncounterEngine {
    pub fn new(config: EncounterConfig) -> Self {
        Self {
            config,
            open: HashMap::new(),
            closed: Vec::new(),
            next_seq: 1,
        }
    }

    pub fn ingest(
        &mut self,
        obs: RawObservation,
        rotator: &IdentityRotator,
        now: DateTime<Utc>,
    ) -> Result<Option<EncounterEvent>, EncounterError> {
        let token = EncounterToken::new(obs.token_bytes, obs.token_expires_at);
        rotator.validate_for_correlation(&token, now)?;

        let key = obs.token_bytes;

        if self.open.contains_key(&key) {
            let snapshot = {
                let enc = self.open.get_mut(&key).expect("key present");
                enc.last_seen = obs.observed_at;
                if enc.samples.len() < MAX_RSSI_SAMPLES {
                    enc.samples.push(RssiSample {
                        rssi_dbm: obs.rssi_dbm,
                        observed_at: obs.observed_at,
                    });
                }
                enc.clone()
            };
            let event = self.make_event(&snapshot, now, None);
            return Ok(Some(event));
        }

        if self.open.len() >= self.config.max_open {
            if let Some(oldest_key) = self
                .open
                .iter()
                .min_by_key(|(_, e)| e.first_seen)
                .map(|(k, _)| *k)
            {
                if let Some(old) = self.open.remove(&oldest_key) {
                    let duration_ms =
                        (old.last_seen - old.first_seen).num_milliseconds().max(0) as u64;
                    let event = self.make_event(&old, now, Some(duration_ms));
                    self.push_closed(event);
                }
            }
        }

        let enc = OpenEncounter {
            token,
            node_id: obs.node_id,
            first_seen: obs.observed_at,
            last_seen: obs.observed_at,
            samples: vec![RssiSample {
                rssi_dbm: obs.rssi_dbm,
                observed_at: obs.observed_at,
            }],
            encounter_id: EncounterId::new(),
        };
        let event = self.make_event(&enc, now, None);
        self.open.insert(key, enc);
        Ok(Some(event))
    }

    pub fn tick(&mut self, now: DateTime<Utc>) -> Vec<EncounterEvent> {
        let timeout = Duration::seconds(self.config.timeout_secs as i64);
        let mut closed_keys = Vec::new();
        for (k, enc) in &self.open {
            if now - enc.last_seen >= timeout {
                closed_keys.push(*k);
            }
        }
        let mut events = Vec::new();
        for k in closed_keys {
            if let Some(enc) = self.open.remove(&k) {
                let duration_ms = (enc.last_seen - enc.first_seen).num_milliseconds().max(0) as u64;
                let event = self.make_event(&enc, now, Some(duration_ms));
                self.push_closed(event.clone());
                events.push(event);
            }
        }
        events
    }

    fn make_event(
        &mut self,
        enc: &OpenEncounter,
        ingested_at: DateTime<Utc>,
        duration_ms: Option<u64>,
    ) -> EncounterEvent {
        let avg_rssi = if enc.samples.is_empty() {
            -128
        } else {
            let sum: i32 = enc.samples.iter().map(|s| s.rssi_dbm as i32).sum();
            (sum / enc.samples.len() as i32) as i8
        };
        let band = ProximityBand::from_rssi(avg_rssi);
        let seq = self.next_seq;
        self.next_seq += 1;

        EncounterEvent {
            schema_version: SCHEMA_VERSION,
            // Each emitted snapshot gets a fresh immutable event_id.
            event_id: EventId::new(),
            encounter_id: enc.encounter_id.clone(),
            node_id: enc.node_id.clone(),
            encounter_token: enc.token.clone(),
            observed_at: enc.first_seen,
            ingested_at,
            rssi_samples: enc.samples.clone(),
            encounter_duration_ms: duration_ms,
            proximity_band: band,
            expiration_time: ingested_at + Duration::seconds(self.config.retention_secs as i64),
            provenance: "local".into(),
            sequence: seq,
        }
    }

    fn push_closed(&mut self, event: EncounterEvent) {
        self.closed.push(event);
        while self.closed.len() > self.config.max_closed {
            self.closed.remove(0);
        }
    }

    pub fn open_count(&self) -> usize {
        self.open.len()
    }

    pub fn closed_events(&self) -> &[EncounterEvent] {
        &self.closed
    }

    pub fn take_closed(&mut self) -> Vec<EncounterEvent> {
        std::mem::take(&mut self.closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use identity_rotator::RotatorConfig;

    fn make_obs(token: [u8; 16], rssi: i8, at: DateTime<Utc>, node: NodeId) -> RawObservation {
        RawObservation {
            token_bytes: token,
            token_expires_at: at + Duration::seconds(300),
            rssi_dbm: rssi,
            observed_at: at,
            node_id: node,
        }
    }

    #[test]
    fn deduplication_same_token() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let mut eng = EncounterEngine::new(EncounterConfig::default());
        let node = NodeId::from_bytes([1u8; 32]);
        let now = Utc::now();
        let token = [5u8; 16];
        let e1 = eng
            .ingest(make_obs(token, -55, now, node.clone()), &rotator, now)
            .unwrap()
            .unwrap();
        let e2 = eng
            .ingest(
                make_obs(token, -60, now + Duration::seconds(2), node),
                &rotator,
                now + Duration::seconds(2),
            )
            .unwrap()
            .unwrap();
        assert_eq!(e1.encounter_id, e2.encounter_id);
        assert_ne!(e1.event_id, e2.event_id);
        assert_eq!(eng.open_count(), 1);
    }

    #[test]
    fn expired_token_cannot_correlate() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let mut eng = EncounterEngine::new(EncounterConfig::default());
        let node = NodeId::from_bytes([1u8; 32]);
        let now = Utc::now();
        let obs = RawObservation {
            token_bytes: [9u8; 16],
            token_expires_at: now - Duration::seconds(1),
            rssi_dbm: -50,
            observed_at: now,
            node_id: node,
        };
        let result = eng.ingest(obs, &rotator, now);
        assert!(matches!(
            result,
            Err(EncounterError::TokenExpired) | Err(EncounterError::Rotator(_))
        ));
    }

    #[test]
    fn timeout_closes_encounter() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let config = EncounterConfig {
            timeout_secs: 5,
            ..EncounterConfig::default()
        };
        let mut eng = EncounterEngine::new(config);
        let node = NodeId::from_bytes([1u8; 32]);
        let now = Utc::now();
        let token = [7u8; 16];
        eng.ingest(make_obs(token, -50, now, node), &rotator, now)
            .unwrap();
        assert_eq!(eng.open_count(), 1);
        let later = now + Duration::seconds(6);
        let closed = eng.tick(later);
        assert_eq!(closed.len(), 1);
        assert!(closed[0].encounter_duration_ms.is_some());
        assert_eq!(eng.open_count(), 0);
    }

    #[test]
    fn rssi_aggregation_and_band() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let mut eng = EncounterEngine::new(EncounterConfig::default());
        let node = NodeId::from_bytes([1u8; 32]);
        let now = Utc::now();
        let token = [3u8; 16];
        eng.ingest(make_obs(token, -45, now, node.clone()), &rotator, now)
            .unwrap();
        let e = eng
            .ingest(
                make_obs(token, -48, now + Duration::seconds(1), node),
                &rotator,
                now + Duration::seconds(1),
            )
            .unwrap()
            .unwrap();
        assert_eq!(e.proximity_band, ProximityBand::Immediate);
    }

    #[test]
    fn update_path_emits_new_event_id_same_encounter_id() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let mut eng = EncounterEngine::new(EncounterConfig::default());
        let node = NodeId::from_bytes([1u8; 32]);
        let now = Utc::now();
        let token = [11u8; 16];
        let e1 = eng
            .ingest(make_obs(token, -55, now, node.clone()), &rotator, now)
            .unwrap()
            .unwrap();
        let e2 = eng
            .ingest(
                make_obs(token, -58, now + Duration::seconds(1), node),
                &rotator,
                now + Duration::seconds(1),
            )
            .unwrap()
            .unwrap();
        assert_eq!(e1.encounter_id, e2.encounter_id);
        assert_ne!(e1.event_id, e2.event_id);
        assert_eq!(e2.rssi_samples.len(), 2);
        assert!(e2.encounter_duration_ms.is_none());
        assert_eq!(eng.open_count(), 1);
    }
}
