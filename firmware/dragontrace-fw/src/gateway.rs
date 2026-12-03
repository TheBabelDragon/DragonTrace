//! S3 phone-facing gateway: aggregate-only HTTP/WebSocket API surface.
//!
//! Privacy: never expose raw encounter tokens, private keys, third-party MACs,
//! or individual movement histories. Aggregate operational metrics only.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const API_VERSION: &str = "v1";
pub const SESSION_TTL_SECS: i64 = 3600;
pub const MAX_AUTH_ATTEMPTS_PER_MIN: u32 = 10;
pub const PAIRING_CODE_LEN: usize = 6;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GatewayError {
    #[error("unauthorized")]
    Unauthorized,
    #[error("forbidden")]
    Forbidden,
    #[error("rate limited")]
    RateLimited,
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("not paired")]
    NotPaired,
    #[error("pairing expired")]
    PairingExpired,
    #[error("unavailable")]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Disconnected,
    Pairing,
    Connected,
    Demo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeStatus {
    pub node_id_short: String,
    pub role: String,
    pub platform: String,
    pub online: bool,
    pub firmware_version: String,
    pub ble_advertise_ok: bool,
    pub ble_scan_ok: bool,
    pub open_encounters: u32,
    pub journal_len: u32,
    pub journal_capacity: u32,
    pub journal_integrity_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AggregateStatus {
    pub api_version: String,
    pub connection: ConnectionState,
    pub gateway_role: String,
    pub firmware_version: String,
    pub uptime_secs: u64,
    pub wifi_connected: bool,
    pub wifi_ssid_present: bool,
    pub total_encounters: u64,
    pub immediate_count: u64,
    pub near_count: u64,
    pub far_count: u64,
    pub distant_count: u64,
    pub unknown_count: u64,
    pub events_per_minute: f64,
    pub nodes: Vec<NodeStatus>,
    pub sync_ok: bool,
    pub journal_integrity_ok: bool,
    pub observed_at: DateTime<Utc>,
}

impl AggregateStatus {
    pub fn disconnected(firmware_version: &str) -> Self {
        Self {
            api_version: API_VERSION.into(),
            connection: ConnectionState::Disconnected,
            gateway_role: "esp32-s3-gateway".into(),
            firmware_version: firmware_version.into(),
            uptime_secs: 0,
            wifi_connected: false,
            wifi_ssid_present: false,
            total_encounters: 0,
            immediate_count: 0,
            near_count: 0,
            far_count: 0,
            distant_count: 0,
            unknown_count: 0,
            events_per_minute: 0.0,
            nodes: vec![],
            sync_ok: false,
            journal_integrity_ok: false,
            observed_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone)]
struct Session {
    token_hash: [u8; 32],
    expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
struct PairingChallenge {
    code_hash: [u8; 32],
    expires_at: DateTime<Utc>,
}

pub struct GatewayState {
    pub firmware_version: String,
    pub boot_at: DateTime<Utc>,
    paired: bool,
    pairing: Option<PairingChallenge>,
    sessions: Vec<Session>,
    auth_attempts: Vec<DateTime<Utc>>,
    pub live: Option<AggregateStatus>,
}

impl GatewayState {
    pub fn new(firmware_version: impl Into<String>) -> Self {
        Self {
            firmware_version: firmware_version.into(),
            boot_at: Utc::now(),
            paired: false,
            pairing: None,
            sessions: Vec::new(),
            auth_attempts: Vec::new(),
            live: None,
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        (Utc::now() - self.boot_at).num_seconds().max(0) as u64
    }

    fn hash_secret(s: &str) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(s.as_bytes());
        let out = h.finalize();
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&out);
        arr
    }

    fn rate_limit(&mut self, now: DateTime<Utc>) -> Result<(), GatewayError> {
        let window = now - Duration::seconds(60);
        self.auth_attempts.retain(|t| *t > window);
        if self.auth_attempts.len() as u32 >= MAX_AUTH_ATTEMPTS_PER_MIN {
            return Err(GatewayError::RateLimited);
        }
        self.auth_attempts.push(now);
        Ok(())
    }

    pub fn begin_pairing(&mut self, now: DateTime<Utc>) -> String {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let code: String = (0..PAIRING_CODE_LEN)
            .map(|_| char::from(b'0' + rng.gen_range(0..10)))
            .collect();
        self.pairing = Some(PairingChallenge {
            code_hash: Self::hash_secret(&code),
            expires_at: now + Duration::seconds(300),
        });
        code
    }

    pub fn complete_pairing(
        &mut self,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<String, GatewayError> {
        self.rate_limit(now)?;
        let challenge = self.pairing.as_ref().ok_or(GatewayError::NotPaired)?;
        if now > challenge.expires_at {
            self.pairing = None;
            return Err(GatewayError::PairingExpired);
        }
        if Self::hash_secret(code) != challenge.code_hash {
            return Err(GatewayError::Unauthorized);
        }
        self.pairing = None;
        self.paired = true;
        self.issue_session(now)
    }

    pub fn issue_session(&mut self, now: DateTime<Utc>) -> Result<String, GatewayError> {
        if !self.paired {
            return Err(GatewayError::NotPaired);
        }
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let token: String = (0..32)
            .map(|_| {
                let n: u8 = rng.gen_range(0..16);
                char::from(b'a' + n)
            })
            .collect();
        self.sessions.push(Session {
            token_hash: Self::hash_secret(&token),
            expires_at: now + Duration::seconds(SESSION_TTL_SECS),
        });
        Ok(token)
    }

    pub fn authorize(&mut self, token: &str, now: DateTime<Utc>) -> Result<(), GatewayError> {
        let hash = Self::hash_secret(token);
        self.sessions.retain(|s| s.expires_at > now);
        if self.sessions.iter().any(|s| s.token_hash == hash) {
            Ok(())
        } else {
            Err(GatewayError::Unauthorized)
        }
    }

    pub fn is_paired(&self) -> bool {
        self.paired
    }

    pub fn set_live(&mut self, status: AggregateStatus) {
        self.live = Some(status);
    }

    pub fn clear_live(&mut self) {
        self.live = None;
    }
}

pub struct GatewayApi;

impl GatewayApi {
    pub fn status(state: &GatewayState) -> AggregateStatus {
        match &state.live {
            Some(s) => s.clone(),
            None => {
                let mut s = AggregateStatus::disconnected(&state.firmware_version);
                s.uptime_secs = state.uptime_secs();
                s
            }
        }
    }

    pub fn metrics(state: &GatewayState) -> Result<AggregateStatus, GatewayError> {
        state.live.clone().ok_or(GatewayError::Unavailable)
    }

    pub fn nodes(state: &GatewayState) -> Result<Vec<NodeStatus>, GatewayError> {
        Ok(Self::metrics(state)?.nodes)
    }

    pub fn require_auth(
        state: &mut GatewayState,
        token: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), GatewayError> {
        let t = token.ok_or(GatewayError::Unauthorized)?;
        state.authorize(t, now)
    }
}

pub struct GatewayAuth;

impl GatewayAuth {
    pub fn validate_session_header(header: Option<&str>) -> Result<&str, GatewayError> {
        let h = header.ok_or(GatewayError::Unauthorized)?;
        let token = h
            .strip_prefix("Bearer ")
            .ok_or(GatewayError::InvalidInput("expected Bearer token".into()))?;
        if token.is_empty() || token.len() > 128 {
            return Err(GatewayError::InvalidInput("token length".into()));
        }
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_and_session_flow() {
        let mut g = GatewayState::new("0.1.0");
        let now = Utc::now();
        let code = g.begin_pairing(now);
        assert_eq!(code.len(), PAIRING_CODE_LEN);
        let token = g.complete_pairing(&code, now).unwrap();
        assert!(g.authorize(&token, now).is_ok());
        assert!(g.authorize("bogus", now).is_err());
    }

    #[test]
    fn wrong_code_rejected() {
        let mut g = GatewayState::new("0.1.0");
        let now = Utc::now();
        let _ = g.begin_pairing(now);
        assert_eq!(
            g.complete_pairing("000000", now).unwrap_err(),
            GatewayError::Unauthorized
        );
    }

    #[test]
    fn metrics_unavailable_without_live() {
        let g = GatewayState::new("0.1.0");
        assert_eq!(
            GatewayApi::metrics(&g).unwrap_err(),
            GatewayError::Unavailable
        );
        let status = GatewayApi::status(&g);
        assert_eq!(status.connection, ConnectionState::Disconnected);
        assert_eq!(status.total_encounters, 0);
    }

    #[test]
    fn rate_limit_auth() {
        let mut g = GatewayState::new("0.1.0");
        let now = Utc::now();
        let _ = g.begin_pairing(now);
        for _ in 0..MAX_AUTH_ATTEMPTS_PER_MIN {
            let _ = g.complete_pairing("999999", now);
        }
        assert_eq!(
            g.complete_pairing("999999", now).unwrap_err(),
            GatewayError::RateLimited
        );
    }

    #[test]
    fn bearer_header_validation() {
        assert!(GatewayAuth::validate_session_header(None).is_err());
        assert!(GatewayAuth::validate_session_header(Some("Bearer abc")).is_ok());
        assert!(GatewayAuth::validate_session_header(Some("abc")).is_err());
    }
}
