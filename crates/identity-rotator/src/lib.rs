//! Cryptographically random ephemeral encounter token generation and rotation.
//!
//! Tokens are never derived from device identifiers. Rotation is forced on
//! TTL expiry. Optional proactive rotation respects `min_rotation_secs`.
//! Expired tokens are rejected for any new correlation.
//!
//! RNG: `rand::rngs::OsRng` (getrandom) — works on host and ESP-IDF when
//! the platform entropy source is available.

use chrono::{DateTime, Duration, Utc};
use dragontrace_types::{EncounterToken, TypeError, DEFAULT_TOKEN_TTL_SECS};

/// Absolute upper bound on token lifetime accepted from any peer (seconds).
pub const MAX_TOKEN_TTL_SECS: i64 = 3600;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RotatorError {
    #[error("token expired at {0}")]
    Expired(DateTime<Utc>),
    #[error("token lifetime exceeds maximum permitted TTL ({0}s)")]
    ExcessiveTtl(i64),
    #[error("token expires too far in the future relative to receiver clock")]
    FutureDated,
    #[error("type error: {0}")]
    Type(#[from] TypeError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotatorConfig {
    pub ttl_secs: u64,
    pub min_rotation_secs: u64,
    pub proactive_rotation: bool,
}

impl Default for RotatorConfig {
    fn default() -> Self {
        Self {
            ttl_secs: DEFAULT_TOKEN_TTL_SECS,
            min_rotation_secs: 30,
            proactive_rotation: false,
        }
    }
}

pub struct IdentityRotator {
    config: RotatorConfig,
    current: Mutex<Option<EncounterToken>>,
    last_rotation: Mutex<DateTime<Utc>>,
}

impl IdentityRotator {
    pub fn new(config: RotatorConfig) -> Self {
        Self {
            config,
            current: Mutex::new(None),
            last_rotation: Mutex::new(Utc::now() - Duration::hours(1)),
        }
    }

    fn fill_random(bytes: &mut [u8; 16]) {
        OsRng.fill_bytes(bytes);
    }

    pub fn generate(&self, now: DateTime<Utc>) -> EncounterToken {
        let mut bytes = [0u8; 16];
        Self::fill_random(&mut bytes);
        let expires_at = now + Duration::seconds(self.config.ttl_secs as i64);
        EncounterToken::new(bytes, expires_at)
    }

    pub fn current_token(&self, now: DateTime<Utc>) -> EncounterToken {
        let mut guard = self.current.lock().expect("rotator lock");
        let last = *self.last_rotation.lock().expect("last_rotation lock");
        let min_interval = Duration::seconds(self.config.min_rotation_secs as i64);

        let needs_rotation = match &*guard {
            None => true,
            Some(t) if t.is_expired(now) => true,
            Some(_) if self.config.proactive_rotation && (now - last) >= min_interval => true,
            Some(_) => false,
        };

        if needs_rotation {
            if guard.is_some() && (now - last) < min_interval {
                if let Some(t) = guard.as_ref() {
                    if !t.is_expired(now) {
                        return t.clone();
                    }
                }
            }
            let token = self.generate(now);
            *self.last_rotation.lock().expect("last_rotation lock") = now;
            *guard = Some(token.clone());
            token
        } else {
            guard.as_ref().unwrap().clone()
        }
    }

    pub fn force_rotate(&self, now: DateTime<Utc>) -> EncounterToken {
        let token = self.generate(now);
        *self.current.lock().expect("rotator lock") = Some(token.clone());
        *self.last_rotation.lock().expect("last_rotation lock") = now;
        token
    }

    pub fn validate_for_correlation(
        &self,
        token: &EncounterToken,
        now: DateTime<Utc>,
    ) -> Result<(), RotatorError> {
        // Receiver-time expiry check — sender-provided timestamp is not proof.
        if token.is_expired(now) {
            return Err(RotatorError::Expired(token.expires_at));
        }
        // Bound remaining lifetime against the absolute maximum.
        let remaining = (token.expires_at - now).num_seconds();
        if remaining > MAX_TOKEN_TTL_SECS {
            return Err(RotatorError::ExcessiveTtl(remaining));
        }
        // Reject absurdly future-dated tokens (beyond max TTL from now).
        if token.expires_at > now + Duration::seconds(MAX_TOKEN_TTL_SECS + 60) {
            return Err(RotatorError::FutureDated);
        }
        Ok(())
    }

    pub fn config(&self) -> &RotatorConfig {
        &self.config
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn generate_unique_tokens() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let t1 = rotator.generate(now);
        let t2 = rotator.generate(now);
        assert_ne!(t1.bytes, t2.bytes);
        assert!(!t1.is_expired(now));
    }

    #[test]
    fn rotation_on_expiry() {
        let config = RotatorConfig {
            ttl_secs: 5,
            min_rotation_secs: 0,
            ..RotatorConfig::default()
        };
        let rotator = IdentityRotator::new(config);
        let now = Utc::now();
        let t1 = rotator.current_token(now);
        let later = now + Duration::seconds(6);
        let t2 = rotator.current_token(later);
        assert_ne!(t1.bytes, t2.bytes);
        assert!(t1.is_expired(later));
        assert!(!t2.is_expired(later));
    }

    #[test]
    fn min_rotation_interval_respected_when_not_expired() {
        let config = RotatorConfig {
            ttl_secs: 300,
            min_rotation_secs: 60,
            proactive_rotation: true,
        };
        let rotator = IdentityRotator::new(config);
        let now = Utc::now();
        let t1 = rotator.current_token(now);
        let t2 = rotator.current_token(now + Duration::seconds(10));
        assert_eq!(t1.bytes, t2.bytes);
        let t3 = rotator.current_token(now + Duration::seconds(61));
        assert_ne!(t1.bytes, t3.bytes);
    }

    #[test]
    fn expired_token_rejected_for_correlation() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let expired = EncounterToken::new([9u8; 16], now - Duration::seconds(1));
        let result = rotator.validate_for_correlation(&expired, now);
        assert!(matches!(result, Err(RotatorError::Expired(_))));
    }

    #[test]
    fn valid_token_accepted() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let token = rotator.generate(now);
        assert!(rotator.validate_for_correlation(&token, now).is_ok());
    }

    #[test]
    fn force_rotate_changes_token() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let t1 = rotator.current_token(now);
        let t2 = rotator.force_rotate(now);
        assert_ne!(t1.bytes, t2.bytes);
    }

    #[test]
    fn concurrent_access_is_safe() {
        let rotator = Arc::new(IdentityRotator::new(RotatorConfig {
            ttl_secs: 60,
            min_rotation_secs: 0,
            proactive_rotation: false,
        }));
        let mut handles = vec![];
        for _ in 0..8 {
            let r = Arc::clone(&rotator);
            handles.push(thread::spawn(move || {
                let now = Utc::now();
                for _ in 0..50 {
                    let _ = r.current_token(now);
                    let t = r.generate(now);
                    let _ = r.validate_for_correlation(&t, now);
                }
            }));
        }
        for h in handles {
            h.join().expect("thread panicked");
        }
    }

    #[test]
    fn excessive_ttl_rejected() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let far = EncounterToken::new([1u8; 16], now + Duration::seconds(MAX_TOKEN_TTL_SECS + 120));
        assert!(matches!(
            rotator.validate_for_correlation(&far, now),
            Err(RotatorError::ExcessiveTtl(_)) | Err(RotatorError::FutureDated)
        ));
    }

    #[test]
    fn max_ttl_boundary_accepted() {
        let rotator = IdentityRotator::new(RotatorConfig::default());
        let now = Utc::now();
        let ok = EncounterToken::new([1u8; 16], now + Duration::seconds(MAX_TOKEN_TTL_SECS));
        assert!(rotator.validate_for_correlation(&ok, now).is_ok());
    }
}
