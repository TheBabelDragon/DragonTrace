//! Authenticated, idempotent node-to-node synchronization.
//!
//! - Ed25519 authentication
//! - Explicit authorization registry
//! - Replay protection via nonces / sequence windows
//! - Bounded message sizes
//! - Offline-capable; no permanent third-party identifiers are ever synced

use chrono::{DateTime, Utc};
use dragontrace_types::{EncounterEvent, NodeId};
use node_identity::{verify_signature, AuthorizationRegistry, NodeKeypair};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use thiserror::Error;

/// Maximum events per sync message (bound message size).
pub const MAX_EVENTS_PER_MESSAGE: usize = 64;
/// Maximum age of a sync message before it is rejected (seconds).
pub const MAX_MESSAGE_AGE_SECS: i64 = 300;
/// Ed25519 signature length in bytes.
pub const SIGNATURE_LEN: usize = 64;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("unauthorized node")]
    Unauthorized,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("malformed signature: expected {expected} bytes, got {got}")]
    MalformedSignature { expected: usize, got: usize },
    #[error("replay detected")]
    Replay,
    #[error("message too large")]
    MessageTooLarge,
    #[error("message expired")]
    MessageExpired,
    #[error("serialization: {0}")]
    Serialization(String),
    #[error("identity error: {0}")]
    Identity(String),
}

/// Fixed-size Ed25519 signature with Serde that rejects wrong lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureBytes(pub [u8; SIGNATURE_LEN]);

impl SignatureBytes {
    pub fn from_bytes(bytes: [u8; SIGNATURE_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; SIGNATURE_LEN] {
        &self.0
    }

    /// Reject any byte sequence that is not exactly 64 bytes.
    pub fn try_from_slice(bytes: &[u8]) -> Result<Self, SyncError> {
        if bytes.len() != SIGNATURE_LEN {
            return Err(SyncError::MalformedSignature {
                expected: SIGNATURE_LEN,
                got: bytes.len(),
            });
        }
        let mut arr = [0u8; SIGNATURE_LEN];
        arr.copy_from_slice(bytes);
        Ok(Self(arr))
    }
}

impl Serialize for SignatureBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for SignatureBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = <Vec<u8>>::deserialize(deserializer)?;
        SignatureBytes::try_from_slice(&bytes).map_err(serde::de::Error::custom)
    }
}

impl Default for SignatureBytes {
    fn default() -> Self {
        Self([0u8; SIGNATURE_LEN])
    }
}

/// A signed synchronization message carrying canonical events only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncMessage {
    pub from_node: NodeId,
    pub to_node: Option<NodeId>,
    pub sent_at: DateTime<Utc>,
    pub nonce: [u8; 16],
    pub events: Vec<EncounterEvent>,
    /// Ed25519 signature over the canonical payload (excluding the signature itself).
    pub signature: SignatureBytes,
}

impl SyncMessage {
    fn payload_bytes(&self) -> Result<Vec<u8>, SyncError> {
        #[derive(Serialize)]
        struct Signable<'a> {
            from_node: &'a NodeId,
            to_node: &'a Option<NodeId>,
            sent_at: DateTime<Utc>,
            nonce: &'a [u8; 16],
            events: &'a [EncounterEvent],
        }
        let s = Signable {
            from_node: &self.from_node,
            to_node: &self.to_node,
            sent_at: self.sent_at,
            nonce: &self.nonce,
            events: &self.events,
        };
        bincode::serialize(&s).map_err(|e| SyncError::Serialization(e.to_string()))
    }

    pub fn sign(keypair: &NodeKeypair, mut msg: SyncMessage) -> Result<SyncMessage, SyncError> {
        let bytes = msg.payload_bytes()?;
        let sig = keypair.sign(&bytes);
        msg.signature = SignatureBytes::from_bytes(sig.to_bytes());
        Ok(msg)
    }

    pub fn verify(&self) -> Result<(), SyncError> {
        let bytes = self.payload_bytes()?;
        verify_signature(
            &self.from_node.public_key,
            &bytes,
            self.signature.as_bytes(),
        )
        .map_err(|_| SyncError::InvalidSignature)
    }
}

pub struct ReplayGuard {
    seen: HashSet<[u8; 16]>,
    capacity: usize,
}

impl ReplayGuard {
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: HashSet::with_capacity(capacity),
            capacity,
        }
    }

    pub fn check_and_insert(&mut self, nonce: [u8; 16]) -> Result<(), SyncError> {
        if self.seen.contains(&nonce) {
            return Err(SyncError::Replay);
        }
        if self.seen.len() >= self.capacity {
            self.seen.clear();
        }
        self.seen.insert(nonce);
        Ok(())
    }
}

pub struct SyncEngine {
    keypair: NodeKeypair,
    auth: AuthorizationRegistry,
    replay: ReplayGuard,
}

impl SyncEngine {
    pub fn new(keypair: NodeKeypair, auth: AuthorizationRegistry) -> Self {
        Self {
            keypair,
            auth,
            replay: ReplayGuard::new(4096),
        }
    }

    pub fn node_id(&self) -> NodeId {
        self.keypair.node_id()
    }

    pub fn auth_mut(&mut self) -> &mut AuthorizationRegistry {
        &mut self.auth
    }

    pub fn create_message(
        &self,
        events: Vec<EncounterEvent>,
        to: Option<NodeId>,
        now: DateTime<Utc>,
    ) -> Result<SyncMessage, SyncError> {
        if events.len() > MAX_EVENTS_PER_MESSAGE {
            return Err(SyncError::MessageTooLarge);
        }
        let mut nonce = [0u8; 16];
        let mut hasher = Sha256::new();
        hasher.update(now.timestamp_millis().to_le_bytes());
        hasher.update(self.keypair.public_key_bytes());
        let digest = hasher.finalize();
        nonce.copy_from_slice(&digest[..16]);

        let msg = SyncMessage {
            from_node: self.keypair.node_id(),
            to_node: to,
            sent_at: now,
            nonce,
            events,
            signature: SignatureBytes::default(),
        };
        SyncMessage::sign(&self.keypair, msg)
    }

    pub fn accept(
        &mut self,
        msg: &SyncMessage,
        now: DateTime<Utc>,
    ) -> Result<Vec<EncounterEvent>, SyncError> {
        if !self.auth.is_authorized(&msg.from_node) {
            return Err(SyncError::Unauthorized);
        }
        msg.verify()?;
        let age = (now - msg.sent_at).num_seconds();
        if !(-30..=MAX_MESSAGE_AGE_SECS).contains(&age) {
            return Err(SyncError::MessageExpired);
        }
        self.replay.check_and_insert(msg.nonce)?;
        if msg.events.len() > MAX_EVENTS_PER_MESSAGE {
            return Err(SyncError::MessageTooLarge);
        }
        if let Some(ref to) = msg.to_node {
            if to != &self.keypair.node_id() {
                return Err(SyncError::Unauthorized);
            }
        }
        let events: Vec<EncounterEvent> = msg
            .events
            .iter()
            .map(|e| {
                let mut e = e.clone();
                e.provenance = format!("sync:{}", msg.from_node.short());
                e
            })
            .collect();
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use dragontrace_types::{
        EncounterToken, EventId, ProximityBand, RssiSample, SCHEMA_VERSION,
    };
    use node_identity::AuthorizedNode;

    fn sample_event(node: NodeId, now: DateTime<Utc>) -> EncounterEvent {
        EncounterEvent {
            schema_version: SCHEMA_VERSION,
            event_id: EventId::new(),
            node_id: node,
            encounter_token: EncounterToken::new([9u8; 16], now + Duration::seconds(300)),
            observed_at: now,
            ingested_at: now,
            rssi_samples: vec![RssiSample {
                rssi_dbm: -60,
                observed_at: now,
            }],
            encounter_duration_ms: Some(500),
            proximity_band: ProximityBand::Near,
            expiration_time: now + Duration::hours(1),
            provenance: "local".into(),
            sequence: 1,
        }
    }

    #[test]
    fn authenticated_sync_roundtrip() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let mut auth_b = AuthorizationRegistry::new();
        auth_b.authorize(AuthorizedNode::from_keypair(&kp_a, "node-a"));
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::new(kp_b, auth_b);
        let now = Utc::now();
        let events = vec![sample_event(eng_a.node_id(), now)];
        let msg = eng_a
            .create_message(events, Some(eng_b.node_id()), now)
            .unwrap();
        let accepted = eng_b.accept(&msg, now).unwrap();
        assert_eq!(accepted.len(), 1);
        assert!(accepted[0].provenance.starts_with("sync:"));
    }

    #[test]
    fn unauthorized_rejected() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::new(kp_b, AuthorizationRegistry::new());
        let now = Utc::now();
        let msg = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        assert!(matches!(eng_b.accept(&msg, now), Err(SyncError::Unauthorized)));
    }

    #[test]
    fn replay_protection() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let mut auth = AuthorizationRegistry::new();
        auth.authorize(AuthorizedNode::from_keypair(&kp_a, "a"));
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::new(kp_b, auth);
        let now = Utc::now();
        let msg = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        assert!(eng_b.accept(&msg, now).is_ok());
        assert!(matches!(eng_b.accept(&msg, now), Err(SyncError::Replay)));
    }

    #[test]
    fn signature_tamper_detected() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let mut auth = AuthorizationRegistry::new();
        auth.authorize(AuthorizedNode::from_keypair(&kp_a, "a"));
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::new(kp_b, auth);
        let now = Utc::now();
        let mut msg = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        msg.signature.0[0] ^= 0xff;
        assert!(matches!(
            eng_b.accept(&msg, now),
            Err(SyncError::InvalidSignature)
        ));
    }

    #[test]
    fn malformed_signature_length_rejected() {
        assert!(matches!(
            SignatureBytes::try_from_slice(&[0u8; 32]),
            Err(SyncError::MalformedSignature {
                expected: 64,
                got: 32
            })
        ));
        assert!(matches!(
            SignatureBytes::try_from_slice(&[0u8; 65]),
            Err(SyncError::MalformedSignature {
                expected: 64,
                got: 65
            })
        ));
        assert!(SignatureBytes::try_from_slice(&[0u8; 64]).is_ok());
    }

    #[test]
    fn signature_serde_roundtrip() {
        let original = SignatureBytes::from_bytes([0xABu8; 64]);
        let encoded = bincode::serialize(&original).unwrap();
        let decoded: SignatureBytes = bincode::deserialize(&encoded).unwrap();
        assert_eq!(original, decoded);

        let json = serde_json::to_string(&original).unwrap();
        let decoded_json: SignatureBytes = serde_json::from_str(&json).unwrap();
        assert_eq!(original, decoded_json);
    }

    #[test]
    fn signature_serde_rejects_wrong_length() {
        let bad: Vec<u8> = vec![0u8; 10];
        let encoded = bincode::serialize(&bad).unwrap();
        let result: Result<SignatureBytes, _> = bincode::deserialize(&encoded);
        assert!(result.is_err());
    }

    #[test]
    fn sync_message_serde_roundtrip() {
        let kp = NodeKeypair::generate();
        let eng = SyncEngine::new(kp, AuthorizationRegistry::new());
        let now = Utc::now();
        let msg = eng
            .create_message(vec![sample_event(eng.node_id(), now)], None, now)
            .unwrap();
        let encoded = bincode::serialize(&msg).unwrap();
        let decoded: SyncMessage = bincode::deserialize(&encoded).unwrap();
        assert_eq!(msg.from_node, decoded.from_node);
        assert_eq!(msg.signature, decoded.signature);
        assert_eq!(msg.events.len(), decoded.events.len());
        decoded.verify().unwrap();
    }
}
