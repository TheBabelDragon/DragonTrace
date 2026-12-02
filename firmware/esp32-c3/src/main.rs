//! DragonTrace ESP32-C3 field-node firmware.
//!
//! Profile: lightweight field node (see hardware-profile::NodeCapabilities::esp32_c3_field).
//! - Concurrent BLE advertise + scan when the stack supports it
//! - Bounded open encounters (16)
//! - Initiates sync; does not accept inbound gateway sync
//! - Shared event schema and token rotation with S3 / simulator

#![allow(dead_code)]

pub const PROFILE_NAME: &str = "esp32-c3-field";
pub const PLATFORM: &str = "esp32-c3";
pub const MAX_OPEN_ENCOUNTERS: u32 = 16;
pub const JOURNAL_BUFFER: u32 = 32;
pub const ACCEPTS_SYNC: bool = false;
pub const SCHEMA_VERSION: u32 = 1;

fn main() {
    loop {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn profile_constants() {
        assert_eq!(super::SCHEMA_VERSION, 1);
        assert!(!super::ACCEPTS_SYNC);
        assert!(super::MAX_OPEN_ENCOUNTERS <= 32);
    }
}
