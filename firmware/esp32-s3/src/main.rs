//! DragonTrace ESP32-S3 gateway firmware.
//! Host default: host adapters. Target esp-idf: NimBLE + NVS + journal + Wi-Fi HTTP.
//! Host tests are not physical hardware validation.

use chrono::Utc;
use dragontrace_fw::{
    AggregateStatus, BoardProfile, ConnectionState, GatewayApi, GatewayState, NodeStatus,
};
use node_identity::AuthorizationRegistry;

#[cfg(feature = "esp-idf")]
use dragontrace_fw::{
    ensure_journal_fs, EspBleAdapter, FileJournalBackend, FirmwareApp, GatewayHttpServer,
    NvsIdentityStore,
};

#[cfg(not(feature = "esp-idf"))]
use dragontrace_fw::{FirmwareApp, HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend};

pub const PROFILE_NAME: &str = "esp32-s3-gateway";
pub const PLATFORM: &str = "esp32-s3";
pub const FIRMWARE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(feature = "esp-idf")]
const JOURNAL_PATH: &str = "/spiffs/dragontrace-journal.jsonl";

#[cfg(not(feature = "esp-idf"))]
fn build_host_app() -> FirmwareApp<HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend> {
    let profile = BoardProfile::esp32_s3_gateway();
    FirmwareApp::boot(
        profile,
        HostBleAdapter::new(),
        MemoryIdentityStore::new(),
        MemoryJournalBackend::new(256),
        AuthorizationRegistry::new(),
    )
    .expect("gateway boot failed — fail closed")
}

#[cfg(feature = "esp-idf")]
fn build_target_app() -> FirmwareApp<EspBleAdapter, NvsIdentityStore, FileJournalBackend> {
    let profile = BoardProfile::esp32_s3_gateway();
    ensure_journal_fs(JOURNAL_PATH).expect("SPIFFS mount failed — fail closed");
    let mut ble = EspBleAdapter::new();
    ble.configure_duty(profile.concurrent_ble, true);
    let journal = FileJournalBackend::open_or_create(JOURNAL_PATH, profile.journal_buffer_capacity)
        .expect("journal open/recover failed — fail closed");
    FirmwareApp::boot(
        profile,
        ble,
        NvsIdentityStore::new(),
        journal,
        AuthorizationRegistry::new(),
    )
    .expect("gateway boot failed — fail closed")
}

fn main() {
    #[cfg(not(feature = "esp-idf"))]
    {
        let mut app = build_host_app();
        let _ = app.tick(Utc::now());
        let gw = GatewayState::new(FIRMWARE_VERSION);
        assert!(GatewayApi::metrics(&gw).is_err());
        let _ = GatewayApi::status(&gw);
    }

    #[cfg(feature = "esp-idf")]
    {
        let mut app = build_target_app();
        let gw = GatewayState::new(FIRMWARE_VERSION);
        let http = GatewayHttpServer::start(gw).expect("gateway HTTP start failed — fail closed");
        let state = http.state();
        loop {
            let _ = app.tick(Utc::now());
            let _ = &state;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dragontrace_fw::AppPhase;
    use dragontrace_types::SCHEMA_VERSION;

    #[test]
    fn s3_profile_constants() {
        let p = BoardProfile::esp32_s3_gateway();
        assert_eq!(p.max_open_encounters, 64);
        assert_eq!(p.journal_buffer_capacity, 256);
        assert!(p.accepts_sync);
        assert_eq!(p.name, PROFILE_NAME);
    }

    #[test]
    fn boot_reaches_running() {
        #[cfg(not(feature = "esp-idf"))]
        {
            let app = build_host_app();
            assert_eq!(app.phase, AppPhase::Running);
            assert_eq!(app.schema_version, SCHEMA_VERSION);
        }
    }

    #[test]
    fn gateway_no_fake_metrics_when_disconnected() {
        let gw = GatewayState::new(FIRMWARE_VERSION);
        assert!(GatewayApi::metrics(&gw).is_err());
        let s = GatewayApi::status(&gw);
        assert_eq!(s.connection, ConnectionState::Disconnected);
        assert_eq!(s.total_encounters, 0);
    }

    #[test]
    fn c3_s3_schema_compatible() {
        let c3 = BoardProfile::esp32_c3_field().capabilities();
        let s3 = BoardProfile::esp32_s3_gateway().capabilities();
        assert!(c3.schema_compatible(&s3));
    }

    #[test]
    fn aggregate_status_shape() {
        let s = AggregateStatus::disconnected(FIRMWARE_VERSION);
        assert!(s.nodes.is_empty());
        let _ = NodeStatus {
            node_id_short: "x".into(),
            role: "gateway".into(),
            platform: PLATFORM.into(),
            online: false,
            firmware_version: FIRMWARE_VERSION.into(),
            ble_advertise_ok: false,
            ble_scan_ok: false,
            open_encounters: 0,
            journal_len: 0,
            journal_capacity: 256,
            journal_integrity_ok: true,
        };
    }
}
