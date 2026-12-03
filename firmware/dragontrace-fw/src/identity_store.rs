//! Persistent authorized node identity (Ed25519 seed).
//! Never stores encounter tokens. Fail-closed. No silent regeneration after establish.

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
            s.fill(0);
        }
        self.seed = None;
        Ok(())
    }
}

const NVS_NS: &str = "dragontrace";
const NVS_KEY: &str = "node_seed";
const SEED_LEN: usize = 32;

pub struct NvsIdentityStore {
    pub create_if_missing: bool,
    cached: Option<[u8; 32]>,
    fault: bool,
    established: bool,
}

impl NvsIdentityStore {
    pub fn new() -> Self {
        Self {
            create_if_missing: true,
            cached: None,
            fault: false,
            established: false,
        }
    }
    pub fn with_test_seed(seed: [u8; 32]) -> Self {
        Self {
            create_if_missing: true,
            cached: Some(seed),
            fault: false,
            established: true,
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

#[cfg(not(feature = "esp-idf"))]
impl IdentityStore for NvsIdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        if self.fault {
            return Err(IdentityStoreError::Storage("injected fault".into()));
        }
        if let Some(seed) = self.cached {
            if seed.iter().all(|b| *b == 0) {
                return Err(IdentityStoreError::Corrupt);
            }
            self.established = true;
            return Ok(NodeKeypair::from_bytes(seed));
        }
        if self.established {
            return Err(IdentityStoreError::Missing);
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
        self.established = true;
        Ok(NodeKeypair::from_bytes(seed))
    }
    fn reset(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        self.clear()?;
        self.established = false;
        self.create_if_missing = true;
        self.load_or_create()
    }
    fn clear(&mut self) -> Result<(), IdentityStoreError> {
        if self.fault {
            return Err(IdentityStoreError::Storage("injected fault".into()));
        }
        if let Some(ref mut s) = self.cached {
            s.fill(0);
        }
        self.cached = None;
        Ok(())
    }
}

#[cfg(feature = "esp-idf")]
impl IdentityStore for NvsIdentityStore {
    fn load_or_create(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs};

        let partition = EspDefaultNvsPartition::take()
            .map_err(|e| IdentityStoreError::Storage(format!("nvs partition: {e:?}")))?;
        let mut nvs = EspNvs::new(partition, NVS_NS, true)
            .map_err(|e| IdentityStoreError::Storage(format!("nvs open: {e:?}")))?;

        let mut buf = [0u8; SEED_LEN];
        match nvs.get_blob(NVS_KEY, &mut buf) {
            Ok(Some(data)) if data.len() == SEED_LEN => {
                let mut seed = [0u8; SEED_LEN];
                seed.copy_from_slice(data);
                if seed.iter().all(|b| *b == 0) {
                    return Err(IdentityStoreError::Corrupt);
                }
                self.established = true;
                self.cached = Some(seed);
                return Ok(NodeKeypair::from_bytes(seed));
            }
            Ok(Some(_)) => return Err(IdentityStoreError::Corrupt),
            Ok(None) => {
                if self.established {
                    return Err(IdentityStoreError::Missing);
                }
                if !self.create_if_missing {
                    return Err(IdentityStoreError::Missing);
                }
            }
            Err(e) => return Err(IdentityStoreError::Storage(format!("nvs get: {e:?}"))),
        }

        use rand::rngs::OsRng;
        use rand::RngCore;
        let mut seed = [0u8; SEED_LEN];
        OsRng
            .try_fill_bytes(&mut seed)
            .map_err(|e| IdentityStoreError::Storage(e.to_string()))?;
        if seed.iter().all(|b| *b == 0) {
            return Err(IdentityStoreError::Corrupt);
        }
        nvs.set_blob(NVS_KEY, &seed)
            .map_err(|e| IdentityStoreError::Storage(format!("nvs set: {e:?}")))?;
        let mut verify = [0u8; SEED_LEN];
        match nvs.get_blob(NVS_KEY, &mut verify) {
            Ok(Some(data)) if data == seed.as_slice() => {}
            _ => {
                return Err(IdentityStoreError::Storage(
                    "nvs write verify failed".into(),
                ))
            }
        }
        self.cached = Some(seed);
        self.established = true;
        Ok(NodeKeypair::from_bytes(seed))
    }

    fn reset(&mut self) -> Result<NodeKeypair, IdentityStoreError> {
        self.clear()?;
        self.established = false;
        self.create_if_missing = true;
        self.load_or_create()
    }

    fn clear(&mut self) -> Result<(), IdentityStoreError> {
        use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs};
        let partition = EspDefaultNvsPartition::take()
            .map_err(|e| IdentityStoreError::Storage(format!("nvs partition: {e:?}")))?;
        let mut nvs = EspNvs::new(partition, NVS_NS, true)
            .map_err(|e| IdentityStoreError::Storage(format!("nvs open: {e:?}")))?;
        let _ = nvs.remove(NVS_KEY);
        if let Some(ref mut s) = self.cached {
            s.fill(0);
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
        assert_eq!(
            store.load_or_create().unwrap().node_id(),
            store.load_or_create().unwrap().node_id()
        );
    }

    #[test]
    fn nvs_host_csprng_not_fixed_d7() {
        let mut store = NvsIdentityStore::new();
        let a = store.load_or_create().unwrap();
        assert_eq!(a.node_id(), store.load_or_create().unwrap().node_id());
        assert_ne!(a.node_id(), NodeKeypair::from_bytes([0xD7u8; 32]).node_id());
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
        assert_ne!(a.node_id(), store.reset().unwrap().node_id());
    }

    #[test]
    fn established_not_silently_regenerated() {
        let mut store = NvsIdentityStore::with_test_seed([4u8; 32]);
        let _ = store.load_or_create().unwrap();
        store.cached = None;
        assert!(matches!(
            store.load_or_create(),
            Err(IdentityStoreError::Missing)
        ));
    }
}
