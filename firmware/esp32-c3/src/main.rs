//! DragonTrace ESP32-C3 field-node firmware.
//! Host default: HostBleAdapter. Target esp-idf: NimBLE + NVS + SPIFFS journal.
//! Host tests are not physical hardware validation.

use chrono::Utc;
use node_identity::AuthorizationRegistry;

#[cfg(feature = "esp-idf")]
use dragontrace_fw::{
    ensure_journal_fs, BoardProfile, EspBleAdapter, FileJournalBackend, FirmwareApp, NvsIdentityStore,
};

#[cfg(not(feature = "esp-idf"))]
use dragontrace_fw::{
    BoardProfile, FirmwareApp, HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend,
};

pub const PROFILE_NAME: &str = "esp32-c3-field";
pub const PLATFORM: &str = "esp32-c3";
pub const FIRMWARE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(feature = "esp-idf")]
const JOURNAL_PATH: &str = "/spiffs/dragontrace-journal.jsonl";

#[cfg(not(feature = "esp-idf"))]
fn build_host_app() -> FirmwareApp<HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend> {
    let profile = BoardProfile::esp32_c3_field();
    FirmwareApp::boot(
        profile,
        HostBleAdapter::new(),
        MemoryIdentityStore::new(),
        MemoryJournalBackend::new(32),
        AuthorizationRegistry::new(),
    )
    .expect("field node boot failed — fail closed")
}

#[cfg(feature = "esp-idf")]
fn build_target_app() -> FirmwareApp<EspBleAdapter, NvsIdentityStore, FileJournalBackend> {
    let profile = BoardProfile::esp32_c3_field();
    ensure_journal_fs(JOURNAL_PATH).expect("SPIFFS mount failed — fail closed");
    let mut ble = EspBleAdapter::new();
    ble.configure_duty(profile.concurrent_ble, false);
    let journal = FileJournalBackend::open_or_create(JOURNAL_PATH, profile.journal_buffer_capacity)
        .expect("journal open/recover failed — fail closed");
    FirmwareApp::boot(
        profile,
        ble,
        NvsIdentityStore::new(),
        journal,
        AuthorizationRegistry::new(),
    )
    .expect("field node boot failed — fail closed")
}

fn main() {
    #[cfg(not(feature = "esp-idf"))]
    {
        let mut app = build_host_app();
        let _ = app.tick(Utc::now());
    }

    #[cfg(feature = "esp-idf")]
    {
        let mut app = build_target_app();
        loop {
            let _ = app.tick(Utc::now());
            let _ = app.phy.duty_tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dragontrace_fw::AppPhase;
    use dragontrace_types::SCHEMA_VERSION;

    #[test]
    fn c3_profile_constants() {
        let p = BoardProfile::esp32_c3_field();
        assert_eq!(p.max_open_encounters, 16);
        assert_eq!(p.journal_buffer_capacity, 32);
        assert!(!p.accepts_sync);
        assert!(p.initiates_sync);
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
    fn tick_without_panic() {
        #[cfg(not(feature = "esp-idf"))]
        {
            let mut app = build_host_app();
            let _ = app.tick(Utc::now()).unwrap();
        }
    }
}
