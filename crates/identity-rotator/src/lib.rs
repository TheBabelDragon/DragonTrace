//! Cryptographically random ephemeral encounter token generation and rotation.
//!
//! Tokens are never derived from device identifiers. Rotation is forced on
//! TTL expiry. Expired tokens are rejected for any new correlation.

use chrono::{DateTime, Duration, Utc};
use dragontrace_types::{EncounterToken, TypeError, DEFAULT_TOKEN_TTL_SECS};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RotatorError {
    #[error("token expired at {0}")]
    Expired(DateTime<Utc>),
    #[error("type error: {0}")]
    Type(#[from] TypeError),
}

/// Configuration for token lifetime and rotation policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotatorConfig {
    /// Token time-to-live in seconds.
    pub ttl_secs: u64,
    /// Minimum rotation interval (prevents thrashing).
    pub min_rotation_secs: u64,
}

impl Default for RotatorConfig {
    fn default() -> Self {
        Self {
            ttl_secs: DEFAULT_TOKEN_TTL_SECS,
            min_rotation_secs: 30,
        }
    }
}

/// Generates and rotates ephemeral encounter tokens.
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

    /// Generate a fresh cryptographically random token.
    pub fn generate(&self, now: DateTime<Utc>) -> EncounterToken {
        let mut bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut bytes);
        let expires_at = now + Duration::seconds(self.config.ttl_secs as i64);
        EncounterToken::new(bytes, expires_at)
    }

    /// Return the current valid token, rotating if necessary.
    pub fn current_token(&self, now: DateTime<Utc>) -> EncounterToken {
        let mut guard = self.current.lock().expect("rotator lock");
        let needs_rotation = match &*guard {
            None => true,
            Some(t) if t.is_expired(now) => true,
            Some(_) => false,
        };

        if needs_rotation {
            let token = self.generate(now);
            *self.last_rotation.lock().expect("last_rotation lock") = now;
            *guard = Some(token.clone());
            token
        } else {
            guard.as_ref().unwrap().clone()
        }
    }

    /// Force an immediate rotation.
    pub fn force_rotate(&self, now: DateTime<Utc>) -> EncounterToken {
        let token = self.generate(now);
        *self.current.lock().expect("rotator lock") = Some(token.clone());
        *self.last_rotation.lock().expect("last_rotation lock") = now;
        token
    }

    /// Validate that a token is still usable for correlation.
    /// Expired tokens must be rejected — this is a hard privacy invariant.
    pub fn validate_for_correlation(
        &self,
        token: &EncounterToken,
        now: DateTime<Utc>,
    ) -> Result<(), RotatorError> {
        if token.is_expired(now) {
            return Err(RotatorError::Expired(token.expires_at));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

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
        let mut config = RotatorConfig::default();
        config.ttl_secs = 5;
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
}
