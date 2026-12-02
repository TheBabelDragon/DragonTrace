//! DragonTrace ESP32-S3 gateway firmware.
//!
//! Profile: gateway-capable
//! (`hardware-profile::NodeCapabilities::esp32_s3_gateway`).
//!
//! On-target (ESP-IDF + esp-rs):
//! 1. Initialize NVS, entropy, optional PSRAM buffers
//! 2. Load or generate Ed25519 node identity
//! 3. Start BLE adapter (BlePhy)
//! 4. encounter-core → trace-journal with expanded buffers
//! 5. Accept inbound sync from field nodes; initiate outbound sync
//!
//! Host builds: structure + unit-test scaffold for CI.

#![allow(dead_code)]

pub const PROFILE_NAME: &str = "esp32-s3-gateway";
pub const PLATFORM: &str = "esp32-s3";
pub const MAX_OPEN_ENCOUNTERS: u32 = 64;
pub const JOURNAL_BUFFER_CAPACITY: u32 = 256;
pub const ACCEPTS_SYNC: bool = true;
pub const INITIATES_SYNC: bool = true;
pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ADV_INTERVAL_MS: u32 = 200;
pub const DEFAULT_SCAN_INTERVAL_MS: u32 = 100;
pub const DEFAULT_SCAN_WINDOW_MS: u32 = 50;
pub const RSSI_FLOOR_DBM: i8 = -95;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPhase {
    Boot,
    IdentityReady,
    BleActive,
    SyncListener,
    Running,
    Fault,
}

pub struct BoundedEventBuffer {
    capacity: u32,
    len: u32,
}

impl BoundedEventBuffer {
    pub fn new(capacity: u32) -> Self {
        Self { capacity, len: 0 }
    }
    pub fn try_push(&mut self) -> bool {
        if self.len >= self.capacity {
            return false;
        }
        self.len += 1;
        true
    }
    pub fn len(&self) -> u32 {
        self.len
    }
    pub fn is_full(&self) -> bool {
        self.len >= self.capacity
    }
}

pub trait GatewayBleAdapter {
    fn start_advertise_scan(
        &mut self,
        adv_interval_ms: u32,
        scan_interval_ms: u32,
        scan_window_ms: u32,
    ) -> Result<(), &'static str>;
    fn set_payload(&mut self, token: &[u8; 16], expires_unix_ms: i64) -> Result<(), &'static str>;
    fn poll_rssi_observation(&mut self) -> Option<([u8; 16], i8)>;
    fn is_healthy(&self) -> bool;
}

pub struct StubBleAdapter {
    healthy: bool,
}

impl StubBleAdapter {
    pub fn new() -> Self {
        Self { healthy: true }
    }
}

impl Default for StubBleAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl GatewayBleAdapter for StubBleAdapter {
    fn start_advertise_scan(
        &mut self,
        _a: u32,
        _s: u32,
        _w: u32,
    ) -> Result<(), &'static str> {
        self.healthy = true;
        Ok(())
    }
    fn set_payload(&mut self, _token: &[u8; 16], _exp: i64) -> Result<(), &'static str> {
        Ok(())
    }
    fn poll_rssi_observation(&mut self) -> Option<([u8; 16], i8)> {
        None
    }
    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

pub fn app_init() -> AppPhase {
    let mut phase = AppPhase::Boot;
    let mut buffer = BoundedEventBuffer::new(JOURNAL_BUFFER_CAPACITY);
    let mut ble = StubBleAdapter::new();
    phase = AppPhase::IdentityReady;
    if ble
        .start_advertise_scan(
            DEFAULT_ADV_INTERVAL_MS,
            DEFAULT_SCAN_INTERVAL_MS,
            DEFAULT_SCAN_WINDOW_MS,
        )
        .is_ok()
    {
        phase = AppPhase::BleActive;
    } else {
        return AppPhase::Fault;
    }
    phase = AppPhase::SyncListener;
    let _ = buffer.try_push();
    phase = AppPhase::Running;
    phase
}

fn main() {
    let _phase = app_init();
    #[cfg(target_os = "none")]
    loop {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_constants_match_s3_gateway() {
        assert_eq!(SCHEMA_VERSION, 1);
        assert!(ACCEPTS_SYNC);
        assert!(INITIATES_SYNC);
        assert_eq!(MAX_OPEN_ENCOUNTERS, 64);
        assert_eq!(JOURNAL_BUFFER_CAPACITY, 256);
    }

    #[test]
    fn bounded_buffer_capacity() {
        let mut buf = BoundedEventBuffer::new(3);
        assert!(buf.try_push());
        assert!(buf.try_push());
        assert!(buf.try_push());
        assert!(!buf.try_push());
    }

    #[test]
    fn app_init_reaches_running() {
        assert_eq!(app_init(), AppPhase::Running);
    }
}
