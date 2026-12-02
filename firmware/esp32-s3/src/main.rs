//! DragonTrace ESP32-S3 gateway firmware.
//!
//! Profile: gateway-capable (see hardware-profile::NodeCapabilities::esp32_s3_gateway).
//! - Expanded open-encounter and journal buffers
//! - Accepts inbound sync from field nodes
//! - Same BLE/token/event pipeline as C3 and simulator

#![allow(dead_code)]

pub const PROFILE_NAME: &str = "esp32-s3-gateway";
pub const PLATFORM: &str = "esp32-s3";
pub const MAX_OPEN_ENCOUNTERS: u32 = 64;
pub const JOURNAL_BUFFER: u32 = 256;
pub const ACCEPTS_SYNC: bool = true;
pub const SCHEMA_VERSION: u32 = 1;

fn main() {
    loop {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn profile_constants() {
        assert_eq!(super::SCHEMA_VERSION, 1);
        assert!(super::ACCEPTS_SYNC);
        assert!(super::MAX_OPEN_ENCOUNTERS >= 64);
    }
}
