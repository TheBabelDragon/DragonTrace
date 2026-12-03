//! Authenticated, idempotent node-to-node synchronization.
//!
//! Security properties:
//! - Ed25519 authentication of the full payload (excluding the signature)
//! - Explicit authorization registry (unauthorized senders rejected)
//! - CSPRNG 128-bit nonces per message (not derived from time/pubkey)
//! - Time-aware bounded replay protection (never clears the full set)
//! - Accept-path validates auth → signature → age → recipient → size
//!   before consuming the nonce
//! - Event origin is preserved; receivers do not rewrite node_id
//! - Provenance is annotated as forwarded-from sender, never as local

use chrono::{DateTime, Duration, Utc};
use dragontrace_types::{EncounterEvent, NodeId};
use node_identity::{verify_signature, AuthorizationRegistry, NodeKeypair};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use thiserror::Error;

pub const MAX_EVENTS_PER_MESSAGE: usize = 64;
pub const MAX_MESSAGE_AGE_SECS: i64 = 300;
pub const MAX_CLOCK_SKEW_SECS: i64 = 30;
pub const SIGNATURE_LEN: usize = 64;
pub const DEFAULT_REPLAY_CAPACITY: usize = 4096;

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
    #[error("replay cache full; refuse new nonces until entries expire")]
    ReplayCacheFull,
    #[error("message too large")]
    MessageTooLarge,
    #[error("message expired")]
    MessageExpired,
    #[error("event origin mismatch: event.node_id does not match sender")]
    OriginMismatch,
    #[error("entropy source failure: {0}")]
    Entropy(String),
    #[error("serialization: {0}")]
    Serialization(String),
    #[error("identity error: {0}")]
    Identity(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureBytes(pub [u8; SIGNATURE_LEN]);

impl SignatureBytes {
    pub fn from_bytes(bytes: [u8; SIGNATURE_LEN]) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8; SIGNATURE_LEN] {
        &self.0
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncMessage {
    pub from_node: NodeId,
    pub to_node: Option<NodeId>,
    pub sent_at: DateTime<Utc>,
    pub nonce: [u8; 16],
    pub events: Vec<EncounterEvent>,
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
    seen: HashMap<[u8; 16], DateTime<Utc>>,
    capacity: usize,
    retention: Duration,
}

impl ReplayGuard {
    pub fn new(capacity: usize) -> Self {
        Self {
            seen: HashMap::with_capacity(capacity.min(DEFAULT_REPLAY_CAPACITY)),
            capacity,
            retention: Duration::seconds(MAX_MESSAGE_AGE_SECS + MAX_CLOCK_SKEW_SECS + 60),
        }
    }

    fn expire_stale(&mut self, now: DateTime<Utc>) {
        self.seen
            .retain(|_, accepted_at| now - *accepted_at < self.retention);
    }

    pub fn check_and_insert(
        &mut self,
        nonce: [u8; 16],
        now: DateTime<Utc>,
    ) -> Result<(), SyncError> {
        self.expire_stale(now);
        if self.seen.contains_key(&nonce) {
            return Err(SyncError::Replay);
        }
        if self.seen.len() >= self.capacity {
            return Err(SyncError::ReplayCacheFull);
        }
        self.seen.insert(nonce, now);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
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
            replay: ReplayGuard::new(DEFAULT_REPLAY_CAPACITY),
        }
    }

    pub fn with_replay_capacity(
        keypair: NodeKeypair,
        auth: AuthorizationRegistry,
        capacity: usize,
    ) -> Self {
        Self {
            keypair,
            auth,
            replay: ReplayGuard::new(capacity),
        }
    }

    pub fn node_id(&self) -> NodeId {
        self.keypair.node_id()
    }

    pub fn auth_mut(&mut self) -> &mut AuthorizationRegistry {
        &mut self.auth
    }

    fn fresh_nonce() -> Result<[u8; 16], SyncError> {
        let mut nonce = [0u8; 16];
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|e| SyncError::Entropy(e.to_string()))?;
        Ok(nonce)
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
        for e in &events {
            if e.node_id != self.keypair.node_id() && !e.provenance.starts_with("sync:") {
                return Err(SyncError::OriginMismatch);
            }
        }
        let nonce = Self::fresh_nonce()?;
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
        if !((-MAX_CLOCK_SKEW_SECS)..=MAX_MESSAGE_AGE_SECS).contains(&age) {
            return Err(SyncError::MessageExpired);
        }
        if let Some(ref to) = msg.to_node {
            if to != &self.keypair.node_id() {
                return Err(SyncError::Unauthorized);
            }
        }
        if msg.events.len() > MAX_EVENTS_PER_MESSAGE {
            return Err(SyncError::MessageTooLarge);
        }
        for e in &msg.events {
            if e.node_id != msg.from_node && !e.provenance.starts_with("sync:") {
                return Err(SyncError::OriginMismatch);
            }
        }
        self.replay.check_and_insert(msg.nonce, now)?;

        let events: Vec<EncounterEvent> = msg
            .events
            .iter()
            .map(|e| {
                let mut e = e.clone();
                if !e.provenance.starts_with("sync:") {
                    e.provenance = format!("sync:{}", msg.from_node.short());
                }
                e
            })
            .collect();
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dragontrace_types::{
        EncounterId, EncounterToken, EventId, ProximityBand, RssiSample, SCHEMA_VERSION,
    };
    use node_identity::AuthorizedNode;

    fn sample_event(node: NodeId, now: DateTime<Utc>) -> EncounterEvent {
        EncounterEvent {
            schema_version: SCHEMA_VERSION,
            event_id: EventId::new(),
            encounter_id: EncounterId::new(),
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

    fn authorized_pair() -> (SyncEngine, SyncEngine) {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let mut auth_b = AuthorizationRegistry::new();
        auth_b.authorize(AuthorizedNode::from_keypair(&kp_a, "node-a"));
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let eng_b = SyncEngine::new(kp_b, auth_b);
        (eng_a, eng_b)
    }

    #[test]
    fn authenticated_sync_roundtrip() {
        let (eng_a, mut eng_b) = authorized_pair();
        let now = Utc::now();
        let msg = eng_a
            .create_message(
                vec![sample_event(eng_a.node_id(), now)],
                Some(eng_b.node_id()),
                now,
            )
            .unwrap();
        let accepted = eng_b.accept(&msg, now).unwrap();
        assert_eq!(accepted.len(), 1);
        assert!(accepted[0].provenance.starts_with("sync:"));
        assert_eq!(accepted[0].node_id, eng_a.node_id());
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
        assert!(matches!(
            eng_b.accept(&msg, now),
            Err(SyncError::Unauthorized)
        ));
    }

    #[test]
    fn replay_protection() {
        let (eng_a, mut eng_b) = authorized_pair();
        let now = Utc::now();
        let msg = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        assert!(eng_b.accept(&msg, now).is_ok());
        assert!(matches!(eng_b.accept(&msg, now), Err(SyncError::Replay)));
    }

    #[test]
    fn signature_tamper_detected() {
        let (eng_a, mut eng_b) = authorized_pair();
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
    fn csprng_nonce_unique_same_timestamp() {
        let (eng_a, _) = authorized_pair();
        let now = Utc::now();
        let mut nonces = std::collections::HashSet::new();
        for _ in 0..32 {
            let msg = eng_a
                .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
                .unwrap();
            assert!(
                nonces.insert(msg.nonce),
                "duplicate nonce at identical timestamp"
            );
        }
    }

    #[test]
    fn replay_cache_full_rejects_rather_than_clearing() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let mut auth = AuthorizationRegistry::new();
        auth.authorize(AuthorizedNode::from_keypair(&kp_a, "a"));
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::with_replay_capacity(kp_b, auth, 2);
        let now = Utc::now();
        let m1 = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        let m2 = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        let m3 = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        assert!(eng_b.accept(&m1, now).is_ok());
        assert!(eng_b.accept(&m2, now).is_ok());
        assert!(matches!(
            eng_b.accept(&m3, now),
            Err(SyncError::ReplayCacheFull)
        ));
        assert!(matches!(eng_b.accept(&m1, now), Err(SyncError::Replay)));
    }

    #[test]
    fn accept_does_not_consume_nonce_on_auth_failure() {
        let kp_a = NodeKeypair::generate();
        let kp_b = NodeKeypair::generate();
        let eng_a = SyncEngine::new(kp_a, AuthorizationRegistry::new());
        let mut eng_b = SyncEngine::with_replay_capacity(kp_b, AuthorizationRegistry::new(), 4);
        let now = Utc::now();
        let msg = eng_a
            .create_message(vec![sample_event(eng_a.node_id(), now)], None, now)
            .unwrap();
        assert!(matches!(
            eng_b.accept(&msg, now),
            Err(SyncError::Unauthorized)
        ));
        assert_eq!(eng_b.replay.len(), 0);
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
        assert!(SignatureBytes::try_from_slice(&[0u8; 64]).is_ok());
    }

    #[test]
    fn signature_serde_roundtrip() {
        let original = SignatureBytes::from_bytes([0xABu8; 64]);
        let encoded = bincode::serialize(&original).unwrap();
        let decoded: SignatureBytes = bincode::deserialize(&encoded).unwrap();
        assert_eq!(original, decoded);
    }

    #[test]
    fn sync_message_serde_roundtrip() {
        let (eng, _) = authorized_pair();
        let now = Utc::now();
        let msg = eng
            .create_message(vec![sample_event(eng.node_id(), now)], None, now)
            .unwrap();
        let encoded = bincode::serialize(&msg).unwrap();
        let decoded: SyncMessage = bincode::deserialize(&encoded).unwrap();
        assert_eq!(msg.from_node, decoded.from_node);
        decoded.verify().unwrap();
    }
}
