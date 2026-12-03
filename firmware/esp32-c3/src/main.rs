//! DragonTrace ESP32-C3 field-node firmware.
//!
//! Role: lightweight field node — max 16 open encounters, journal buffer 32,
//! initiates sync, does not accept inbound gateway services.
//!
//! Host builds (`cargo test`) exercise the shared firmware runtime without
//! ESP-IDF. On-target builds require espup + ESP-IDF 5.x and feature `esp-idf`.
//!
//! Privacy: no permanent third-party BLE MAC persistence; rotating tokens only.

use chrono::Utc;
use dragontrace_fw::{
    BoardProfile, FirmwareApp, HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend,
};
use node_identity::AuthorizationRegistry;

pub const PROFILE_NAME: &str = "esp32-c3-field";
pub const PLATFORM: &str = "esp32-c3";

fn build_app() -> FirmwareApp<HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend> {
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

fn main() {
    let mut app = build_app();
    let _ = app.tick(Utc::now());

    #[cfg(feature = "esp-idf")]
    {
        // Real target loop: continuous tick + yield to FreeRTOS.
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
        let app = build_app();
        assert_eq!(app.phase, AppPhase::Running);
        assert_eq!(app.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn tick_without_panic() {
        let mut app = build_app();
        let _n = app.tick(Utc::now()).unwrap();
    }
}
