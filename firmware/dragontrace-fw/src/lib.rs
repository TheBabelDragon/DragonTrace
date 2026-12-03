//! Shared DragonTrace firmware runtime.
//!
//! Host builds exercise state machines, NVS abstraction, BLE adapter traits,
//! and journal recovery under `cargo test`. ESP-IDF builds (`feature = "esp-idf"`)
//! wire real NimBLE, NVS, and TRNG adapters.
//!
//! Privacy: never persist third-party BLE MACs; encounter tokens are ephemeral
//! and independent of authorized node identity.

#![allow(dead_code)]

use chrono::{DateTime, Utc};
use dragontrace_phy::{AdvertisementPayload, BlePhy, PhyConfig};
use dragontrace_types::{NodeId, SCHEMA_VERSION};
use encounter_core::{EncounterConfig, EncounterEngine};
use hardware_profile::{NodeCapabilities, Platform};
use identity_rotator::{IdentityRotator, RotatorConfig};
use node_identity::{AuthorizationRegistry, NodeKeypair};
use thiserror::Error;
use trace_sync::SyncEngine;

pub mod ble;
pub mod identity_store;
pub mod journal_store;
pub mod phase;
pub mod rng;
pub mod gateway;
pub mod gateway_http;
pub mod fs_mount;

pub use ble::{BleCapability, BleDutyMode, EspBleAdapter, HostBleAdapter};
pub use identity_store::{IdentityStore, IdentityStoreError, MemoryIdentityStore, NvsIdentityStore};
pub use journal_store::{FileJournalBackend, JournalBackend, MemoryJournalBackend};
pub use phase::AppPhase;
pub use rng::{FirmwareRng, HostRng};
pub use gateway::{AggregateStatus, ConnectionState, GatewayApi, GatewayAuth, GatewayState, NodeStatus};
pub use gateway_http::{GatewayHttpError, GatewayHttpServer};
pub use fs_mount::{ensure_journal_fs, FsMountError};

#[derive(Debug, Error)]
pub enum FirmwareError {
    #[error("identity initialization failed: {0}")]
    Identity(String),
    #[error("journal integrity failed: {0}")]
    Journal(String),
    #[error("ble failure: {0}")]
    Ble(String),
    #[error("configuration: {0}")]
    Config(String),
    #[error("fault closed: {0}")]
    FaultClosed(String),
}

#[derive(Debug, Clone)]
pub struct BoardProfile {
    pub name: &'static str,
    pub platform: Platform,
    pub max_open_encounters: usize,
    pub journal_buffer_capacity: usize,
    pub accepts_sync: bool,
    pub initiates_sync: bool,
    pub adv_interval_ms: u32,
    pub scan_interval_ms: u32,
    pub scan_window_ms: u32,
    pub concurrent_ble: bool,
    pub rssi_floor_dbm: i8,
}

impl BoardProfile {
    pub fn esp32_c3_field() -> Self {
        Self {
            name: "esp32-c3-field",
            platform: Platform::Esp32C3,
            max_open_encounters: 16,
            journal_buffer_capacity: 32,
            accepts_sync: false,
            initiates_sync: true,
            adv_interval_ms: 300,
            scan_interval_ms: 150,
            scan_window_ms: 50,
            concurrent_ble: true,
            rssi_floor_dbm: -95,
        }
    }

    pub fn esp32_s3_gateway() -> Self {
        Self {
            name: "esp32-s3-gateway",
            platform: Platform::Esp32S3,
            max_open_encounters: 64,
            journal_buffer_capacity: 256,
            accepts_sync: true,
            initiates_sync: true,
            adv_interval_ms: 200,
            scan_interval_ms: 100,
            scan_window_ms: 50,
            concurrent_ble: true,
            rssi_floor_dbm: -95,
        }
    }

    pub fn capabilities(&self) -> NodeCapabilities {
        match self.platform {
            Platform::Esp32C3 => NodeCapabilities::esp32_c3_field(),
            Platform::Esp32S3 => NodeCapabilities::esp32_s3_gateway(),
            _ => NodeCapabilities::esp32_c3_field(),
        }
    }

    pub fn phy_config(&self) -> PhyConfig {
        PhyConfig {
            adv_interval_ms: self.adv_interval_ms,
            scan_interval_ms: self.scan_interval_ms,
            scan_window_ms: self.scan_window_ms,
            concurrent: self.concurrent_ble,
            rssi_floor_dbm: self.rssi_floor_dbm,
        }
    }

    pub fn encounter_config(&self) -> EncounterConfig {
        EncounterConfig {
            timeout_secs: 30,
            max_open: self.max_open_encounters,
            max_closed: self.journal_buffer_capacity,
            retention_secs: 86_400,
        }
    }
}

pub struct FirmwareApp<P: BlePhy, S: IdentityStore, J: JournalBackend> {
    pub profile: BoardProfile,
    pub phase: AppPhase,
    pub keypair: NodeKeypair,
    pub rotator: IdentityRotator,
    pub engine: EncounterEngine,
    pub sync: Option<SyncEngine>,
    pub phy: P,
    pub identity: S,
    pub journal: J,
    pub schema_version: u32,
}

impl<P: BlePhy, S: IdentityStore, J: JournalBackend> FirmwareApp<P, S, J> {
    pub fn boot(
        profile: BoardProfile,
        mut phy: P,
        mut identity: S,
        mut journal: J,
        auth: AuthorizationRegistry,
    ) -> Result<Self, FirmwareError> {
        let mut phase = AppPhase::Boot;

        let keypair = identity
            .load_or_create()
            .map_err(|e| FirmwareError::Identity(e.to_string()))?;
        phase = phase.transition(true);

        journal
            .verify_or_recover()
            .map_err(|e| FirmwareError::Journal(e.to_string()))?;

        let cfg = profile.phy_config();
        phy.start(&cfg)
            .map_err(|e| FirmwareError::Ble(e.to_string()))?;
        phase = phase.transition(true);

        let sync = if profile.accepts_sync || profile.initiates_sync {
            Some(SyncEngine::new(keypair.clone(), auth))
        } else {
            None
        };

        if profile.accepts_sync {
            phase = phase.transition(true);
            phase = phase.transition(true);
        } else {
            phase = AppPhase::Running;
        }

        let encounter_config = profile.encounter_config();
        Ok(Self {
            profile,
            phase,
            keypair,
            rotator: IdentityRotator::new(RotatorConfig::default()),
            engine: EncounterEngine::new(encounter_config),
            sync,
            phy,
            identity,
            journal,
            schema_version: SCHEMA_VERSION,
        })
    }

    pub fn node_id(&self) -> NodeId {
        self.keypair.node_id()
    }

    pub fn refresh_advertisement(&mut self, now: DateTime<Utc>) -> Result<(), FirmwareError> {
        let token = self.rotator.current_token(now);
        let payload = AdvertisementPayload {
            token_bytes: token.bytes,
            token_expires_at: token.expires_at,
            version: 1,
        };
        self.phy
            .set_advertisement(&payload)
            .map_err(|e| FirmwareError::Ble(e.to_string()))
    }

    pub fn tick(&mut self, now: DateTime<Utc>) -> Result<usize, FirmwareError> {
        if self.phase == AppPhase::Fault {
            return Err(FirmwareError::FaultClosed("app in fault state".into()));
        }
        let mut written = 0usize;
        self.refresh_advertisement(now)?;

        while let Ok(Some((payload, rssi))) = self.phy.poll_observation() {
            if let Some(obs) = dragontrace_phy::to_raw_observation(
                &payload,
                rssi,
                now,
                self.node_id(),
                &self.profile.phy_config(),
            ) {
                if let Ok(Some(event)) = self.engine.ingest(obs, &self.rotator, now) {
                    self.journal
                        .append_event(event)
                        .map_err(|e| FirmwareError::Journal(e.to_string()))?;
                    written += 1;
                }
            }
        }

        for event in self.engine.tick(now) {
            self.journal
                .append_event(event)
                .map_err(|e| FirmwareError::Journal(e.to_string()))?;
            written += 1;
        }
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ble::HostBleAdapter;
    use crate::identity_store::MemoryIdentityStore;
    use crate::journal_store::MemoryJournalBackend;
    use node_identity::AuthorizationRegistry;

    #[test]
    fn c3_boot_reaches_running() {
        let profile = BoardProfile::esp32_c3_field();
        let app = FirmwareApp::boot(
            profile,
            HostBleAdapter::new(),
            MemoryIdentityStore::new(),
            MemoryJournalBackend::new(32),
            AuthorizationRegistry::new(),
        )
        .unwrap();
        assert_eq!(app.phase, AppPhase::Running);
        assert_eq!(app.schema_version, SCHEMA_VERSION);
        assert!(!app.profile.accepts_sync);
        assert!(app.profile.initiates_sync);
        assert_eq!(app.profile.max_open_encounters, 16);
    }

    #[test]
    fn s3_boot_gateway_profile() {
        let profile = BoardProfile::esp32_s3_gateway();
        let app = FirmwareApp::boot(
            profile,
            HostBleAdapter::new(),
            MemoryIdentityStore::new(),
            MemoryJournalBackend::new(256),
            AuthorizationRegistry::new(),
        )
        .unwrap();
        assert_eq!(app.phase, AppPhase::Running);
        assert!(app.profile.accepts_sync);
        assert_eq!(app.profile.max_open_encounters, 64);
        assert_eq!(app.profile.journal_buffer_capacity, 256);
    }

    #[test]
    fn schema_shared_c3_s3() {
        let c3 = BoardProfile::esp32_c3_field().capabilities();
        let s3 = BoardProfile::esp32_s3_gateway().capabilities();
        assert!(c3.schema_compatible(&s3));
    }
}
