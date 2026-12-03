//! DragonTrace ESP32-C3 field-node firmware.
//! Host builds: structure + unit-test scaffold for CI without ESP toolchain.
//! On-target ESP-IDF builds require espup; those are separate from host tests.

#![allow(dead_code)]

pub const PROFILE_NAME: &str = "esp32-c3-field";
pub const PLATFORM: &str = "esp32-c3";
pub const MAX_OPEN_ENCOUNTERS: u32 = 16;
pub const JOURNAL_BUFFER_CAPACITY: u32 = 32;
pub const ACCEPTS_SYNC: bool = false;
pub const INITIATES_SYNC: bool = true;
pub const SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ADV_INTERVAL_MS: u32 = 300;
pub const DEFAULT_SCAN_INTERVAL_MS: u32 = 150;
pub const DEFAULT_SCAN_WINDOW_MS: u32 = 50;
pub const RSSI_FLOOR_DBM: i8 = -95;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPhase {
    Boot,
    IdentityReady,
    BleActive,
    Running,
    Fault,
}

impl AppPhase {
    pub fn transition(self, ok: bool) -> AppPhase {
        if !ok {
            return AppPhase::Fault;
        }
        match self {
            AppPhase::Boot => AppPhase::IdentityReady,
            AppPhase::IdentityReady => AppPhase::BleActive,
            AppPhase::BleActive => AppPhase::Running,
            AppPhase::Running => AppPhase::Running,
            AppPhase::Fault => AppPhase::Fault,
        }
    }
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
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

pub trait FieldBleAdapter {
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

impl FieldBleAdapter for StubBleAdapter {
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

    phase = phase.transition(true);
    debug_assert_eq!(phase, AppPhase::IdentityReady);

    let ble_ok = ble
        .start_advertise_scan(
            DEFAULT_ADV_INTERVAL_MS,
            DEFAULT_SCAN_INTERVAL_MS,
            DEFAULT_SCAN_WINDOW_MS,
        )
        .is_ok();
    phase = phase.transition(ble_ok);
    if phase == AppPhase::Fault {
        return phase;
    }
    debug_assert_eq!(phase, AppPhase::BleActive);

    let _ = buffer.try_push();
    phase = phase.transition(true);
    debug_assert_eq!(phase, AppPhase::Running);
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
    fn profile_constants_match_c3_field() {
        assert_eq!(SCHEMA_VERSION, 1);
        assert!(!ACCEPTS_SYNC);
        assert!(INITIATES_SYNC);
        assert_eq!(MAX_OPEN_ENCOUNTERS, 16);
        assert_eq!(JOURNAL_BUFFER_CAPACITY, 32);
    }

    #[test]
    fn bounded_buffer_rejects_overflow() {
        let mut buf = BoundedEventBuffer::new(2);
        assert!(buf.try_push());
        assert!(buf.try_push());
        assert!(!buf.try_push());
        assert!(buf.is_full());
    }

    #[test]
    fn app_init_reaches_running() {
        assert_eq!(app_init(), AppPhase::Running);
    }

    #[test]
    fn phase_transitions_are_sequential() {
        let mut p = AppPhase::Boot;
        p = p.transition(true);
        assert_eq!(p, AppPhase::IdentityReady);
        p = p.transition(true);
        assert_eq!(p, AppPhase::BleActive);
        p = p.transition(true);
        assert_eq!(p, AppPhase::Running);
        assert_eq!(p.transition(false), AppPhase::Fault);
    }
}
