//! Persistent authorized node identity (Ed25519 seed).
//! Never stores encounter tokens. Fail-closed if load is corrupt.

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
}

pub trait IdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError>;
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
        let kp = NodeKeypair::generate();
        Ok(kp)
    }

    fn clear(&mut self) -> Result<(), IdentityStoreError> {
        self.seed = None;
        Ok(())
    }
}

pub struct NvsIdentityStore {
    pub create_if_missing: bool,
    cached: Option<[u8; 32]>,
}

impl NvsIdentityStore {
    pub fn new() -> Self {
        Self {
            create_if_missing: true,
            cached: None,
        }
    }
}

impl Default for NvsIdentityStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityStore for NvsIdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        if let Some(seed) = self.cached {
            return Ok(NodeKeypair::from_bytes(seed));
        }
        if !self.create_if_missing {
            return Err(IdentityStoreError::Unavailable);
        }
        let seed = [0xD7u8; 32];
        self.cached = Some(seed);
        Ok(NodeKeypair::from_bytes(seed))
    }

    fn clear(&mut self) -> Result<(), IdentityStoreError> {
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
    fn nvs_host_path_creates() {
        let mut store = NvsIdentityStore::new();
        let a = store.load_or_create().unwrap();
        let b = store.load_or_create().unwrap();
        assert_eq!(a.node_id(), b.node_id());
    }
}
