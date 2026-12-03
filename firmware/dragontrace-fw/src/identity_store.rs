//! Persistent authorized node identity (Ed25519 seed).
//! Never stores encounter tokens. Fail-closed on storage/corruption errors.
//! Never silently regenerates identity after a storage error.

use node_identity::NodeKeypair;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IdentityStoreError {
    #[error("nvs read/write failure: {0}")]
    Storage(String),
    #[error("corrupt identity blob")]
    Corrupt,
    #[error("not available on this target")]
    Unavailable,
    #[error("identity missing; reset required")]
    Missing,
}

pub trait IdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError>;
    fn reset(&mut self) -> Result<NodeKeypair, IdentityStoreError>;
    fn clear(&mut self) -> Result<(), IdentityStoreError>;
}

pub struct MemoryIdentityStore {
    seed: Option<[u8; 32]>,
}

impl MemoryIdentityStore {
    pub fn new() -> Self {
        Self { seed: None }
    }

    pub fn with_seed(seed: [u8; 32]) -> Self {
        Self { seed: Some(seed) }
    }
}

impl Default for MemoryIdentityStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityStore for MemoryIdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        if let Some(seed) = self.seed {
            return Ok(NodeKeypair::from_bytes(seed));
        }
        use rand::rngs::OsRng;
        use rand::RngCore;
        let mut seed = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut seed)
            .map_err(|e| IdentityStoreError::Storage(e.to_string()))?;
        self.seed = Some(seed);
        Ok(NodeKeypair::from_bytes(seed))
    }

    fn reset(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        self.seed = None;
        self.load_or_create()
    }

    fn clear(&mut self) -> Result<(), IdentityStoreError> {
        if let Some(ref mut s) = self.seed {
            for b in s.iter_mut() {
                *b = 0;
            }
        }
        self.seed = None;
        Ok(())
    }
}

pub struct NvsIdentityStore {
    pub create_if_missing: bool,
    cached: Option<[u8; 32]>,
    fault: bool,
}

impl NvsIdentityStore {
    pub fn new() -> Self {
        Self {
            create_if_missing: true,
            cached: None,
            fault: false,
        }
    }

    pub fn with_test_seed(seed: [u8; 32]) -> Self {
        Self {
            create_if_missing: true,
            cached: Some(seed),
            fault: false,
        }
    }

    pub fn inject_fault(&mut self) {
        self.fault = true;
    }
}

impl Default for NvsIdentityStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityStore for NvsIdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        if self.fault {
            return Err(IdentityStoreError::Storage("injected fault".into()));
        }
        if let Some(seed) = self.cached {
            if seed.iter().all(|b| *b == 0) {
                return Err(IdentityStoreError::Corrupt);
            }
            return Ok(NodeKeypair::from_bytes(seed));
        }
        if !self.create_if_missing {
            return Err(IdentityStoreError::Missing);
        }
        use rand::rngs::OsRng;
        use rand::RngCore;
        let mut seed = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut seed)
            .map_err(|e| IdentityStoreError::Storage(e.to_string()))?;
        if seed.iter().all(|b| *b == 0) {
            return Err(IdentityStoreError::Corrupt);
        }
        self.cached = Some(seed);
        Ok(NodeKeypair::from_bytes(seed))
    }

    fn reset(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        self.clear()?;
        self.create_if_missing = true;
        self.load_or_create()
    }

    fn clear(&mut self) -> Result<(), IdentityStoreError> {
        if self.fault {
            return Err(IdentityStoreError::Storage("injected fault".into()));
        }
        if let Some(ref mut s) = self.cached {
            for b in s.iter_mut() {
                *b = 0;
            }
        }
        self.cached = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_stable_seed() {
        let mut store = MemoryIdentityStore::with_seed([9u8; 32]);
        let a = store.load_or_create().unwrap();
        let b = store.load_or_create().unwrap();
        assert_eq!(a.node_id(), b.node_id());
    }

    #[test]
    fn nvs_host_csprng_not_fixed_d7() {
        let mut store = NvsIdentityStore::new();
        let a = store.load_or_create().unwrap();
        let b = store.load_or_create().unwrap();
        assert_eq!(a.node_id(), b.node_id());
        let fixed = NodeKeypair::from_bytes([0xD7u8; 32]);
        assert_ne!(a.node_id(), fixed.node_id());
    }

    #[test]
    fn storage_fault_fail_closed() {
        let mut store = NvsIdentityStore::new();
        store.inject_fault();
        assert!(matches!(
            store.load_or_create(),
            Err(IdentityStoreError::Storage(_))
        ));
    }

    #[test]
    fn corrupt_all_zero_seed() {
        let mut store = NvsIdentityStore::with_test_seed([0u8; 32]);
        assert!(matches!(
            store.load_or_create(),
            Err(IdentityStoreError::Corrupt)
        ));
    }

    #[test]
    fn explicit_reset_changes_identity() {
        let mut store = NvsIdentityStore::with_test_seed([3u8; 32]);
        let a = store.load_or_create().unwrap();
        let b = store.reset().unwrap();
        assert_ne!(a.node_id(), b.node_id());
    }
}
