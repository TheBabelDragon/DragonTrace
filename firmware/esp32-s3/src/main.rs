//! DragonTrace ESP32-S3 gateway firmware.
//!
//! Role: gateway — max 64 open encounters, journal buffer 256, accepts inbound
//! synchronization, local aggregation / dashboard integration.
//!
//! Host builds (`cargo test`) exercise the shared firmware runtime without
//! ESP-IDF. On-target builds require espup + ESP-IDF 5.x and feature `esp-idf`.

use chrono::Utc;
use dragontrace_fw::{
    BoardProfile, FirmwareApp, HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend,
};
use node_identity::AuthorizationRegistry;

pub const PROFILE_NAME: &str = "esp32-s3-gateway";
pub const PLATFORM: &str = "esp32-s3";

fn build_app() -> FirmwareApp<HostBleAdapter, MemoryIdentityStore, MemoryJournalBackend> {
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

fn main() {
    let mut app = build_app();
    let _ = app.tick(Utc::now());

    #[cfg(feature = "esp-idf")]
    {
        // Gateway loop: tick + accept sync from authorized field nodes.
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
    fn c3_s3_schema_compatible() {
        let c3 = BoardProfile::esp32_c3_field().capabilities();
        let s3 = BoardProfile::esp32_s3_gateway().capabilities();
        assert!(c3.schema_compatible(&s3));
    }
}
