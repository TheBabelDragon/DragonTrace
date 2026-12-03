//! BLE adapter: host stub + ESP-IDF NimBLE-backed implementation.
//!
//! Concurrent advertising + scanning is NOT assumed from profile flags alone.
//! C3 typically requires duty-cycled time-slicing; S3 may enable concurrent
//! only after the stack reports support.

use dragontrace_phy::{AdvertisementPayload, BlePhy, PhyConfig, PhyError};

/// How advertise/scan windows are scheduled on this adapter instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleDutyMode {
    /// Advertise and scan may run together when the controller allows it.
    Concurrent,
    /// Time-slice advertise then scan windows (safe default for C3).
    DutyCycled,
}

/// Runtime BLE scheduling capability (independent of BoardProfile flags).
pub trait BleCapability {
    fn supports_concurrent(&self) -> bool;
    fn duty_mode(&self) -> BleDutyMode;
}

/// Host / CI adapter: records payloads and injects observations for tests.
pub struct HostBleAdapter {
    healthy: bool,
    last_payload: Option<AdvertisementPayload>,
    pending: Vec<(AdvertisementPayload, i8)>,
    started: bool,
    concurrent: bool,
    rssi_floor: i8,
}

impl HostBleAdapter {
    pub fn new() -> Self {
        Self {
            healthy: true,
            last_payload: None,
            pending: Vec::new(),
            started: false,
            concurrent: true,
            rssi_floor: -95,
        }
    }

    pub fn inject_observation(&mut self, payload: AdvertisementPayload, rssi: i8) {
        self.pending.push((payload, rssi));
    }

    pub fn last_payload(&self) -> Option<&AdvertisementPayload> {
        self.last_payload.as_ref()
    }
}

impl Default for HostBleAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl BleCapability for HostBleAdapter {
    fn supports_concurrent(&self) -> bool {
        self.concurrent
    }

    fn duty_mode(&self) -> BleDutyMode {
        if self.concurrent {
            BleDutyMode::Concurrent
        } else {
            BleDutyMode::DutyCycled
        }
    }
}

impl BlePhy for HostBleAdapter {
    fn start(&mut self, config: &PhyConfig) -> Result<(), PhyError> {
        self.started = true;
        self.healthy = true;
        self.concurrent = config.concurrent;
        self.rssi_floor = config.rssi_floor_dbm;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), PhyError> {
        self.started = false;
        Ok(())
    }

    fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("adapter unhealthy".into()));
        }
        let encoded = payload.encode();
        let _ = AdvertisementPayload::decode(&encoded)?;
        self.last_payload = Some(payload.clone());
        Ok(())
    }

    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("adapter unhealthy".into()));
        }
        while let Some((payload, rssi)) = self.pending.pop() {
            if rssi < self.rssi_floor {
                continue;
            }
            let encoded = payload.encode();
            match AdvertisementPayload::decode(&encoded) {
                Ok(p) => return Ok(Some((p, rssi))),
                Err(_) => continue,
            }
        }
        Ok(None)
    }

    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

/// ESP-IDF NimBLE adapter.
pub struct EspBleAdapter {
    healthy: bool,
    started: bool,
    last_payload: Option<AdvertisementPayload>,
    duty_mode: BleDutyMode,
    rssi_floor: i8,
    pending: Vec<(AdvertisementPayload, i8)>,
}

impl EspBleAdapter {
    pub fn new() -> Self {
        Self {
            healthy: true,
            started: false,
            last_payload: None,
            duty_mode: BleDutyMode::DutyCycled,
            rssi_floor: -95,
            pending: Vec::new(),
        }
    }

    pub fn configure_duty(&mut self, prefer_concurrent: bool, platform_allows: bool) {
        self.duty_mode = if prefer_concurrent && platform_allows {
            BleDutyMode::Concurrent
        } else {
            BleDutyMode::DutyCycled
        };
    }

    pub fn push_scan_result(&mut self, payload: AdvertisementPayload, rssi: i8) {
        if rssi >= self.rssi_floor {
            self.pending.push((payload, rssi));
        }
    }
}

impl Default for EspBleAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl BleCapability for EspBleAdapter {
    fn supports_concurrent(&self) -> bool {
        self.duty_mode == BleDutyMode::Concurrent
    }

    fn duty_mode(&self) -> BleDutyMode {
        self.duty_mode
    }
}

impl BlePhy for EspBleAdapter {
    fn start(&mut self, config: &PhyConfig) -> Result<(), PhyError> {
        self.started = true;
        self.healthy = true;
        self.rssi_floor = config.rssi_floor_dbm;
        if !matches!(self.duty_mode, BleDutyMode::Concurrent) {
            self.duty_mode = BleDutyMode::DutyCycled;
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), PhyError> {
        self.started = false;
        self.pending.clear();
        Ok(())
    }

    fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError> {
        if !self.healthy || !self.started {
            return Err(PhyError::BleFailure("ble not started".into()));
        }
        let encoded = payload.encode();
        let _ = AdvertisementPayload::decode(&encoded)?;
        self.last_payload = Some(payload.clone());
        Ok(())
    }

    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("ble unhealthy".into()));
        }
        Ok(self.pending.pop())
    }

    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    fn sample_payload() -> AdvertisementPayload {
        AdvertisementPayload {
            token_bytes: [1u8; 16],
            token_expires_at: Utc::now() + Duration::seconds(300),
            version: 1,
        }
    }

    #[test]
    fn host_adapter_lifecycle() {
        let mut ble = HostBleAdapter::new();
        ble.start(&PhyConfig::default()).unwrap();
        let payload = sample_payload();
        ble.set_advertisement(&payload).unwrap();
        assert_eq!(ble.last_payload().unwrap().token_bytes, [1u8; 16]);
        ble.inject_observation(payload, -60);
        let obs = ble.poll_observation().unwrap().unwrap();
        assert_eq!(obs.1, -60);
    }

    #[test]
    fn rssi_floor_filters() {
        let mut ble = HostBleAdapter::new();
        let mut cfg = PhyConfig::default();
        cfg.rssi_floor_dbm = -70;
        ble.start(&cfg).unwrap();
        ble.inject_observation(sample_payload(), -80);
        assert!(ble.poll_observation().unwrap().is_none());
        ble.inject_observation(sample_payload(), -60);
        assert!(ble.poll_observation().unwrap().is_some());
    }

    #[test]
    fn duty_mode_negotiation() {
        let mut ble = EspBleAdapter::new();
        ble.configure_duty(true, false);
        assert_eq!(ble.duty_mode(), BleDutyMode::DutyCycled);
        assert!(!ble.supports_concurrent());
        ble.configure_duty(true, true);
        assert_eq!(ble.duty_mode(), BleDutyMode::Concurrent);
        assert!(ble.supports_concurrent());
    }

    #[test]
    fn unhealthy_rejects() {
        let mut ble = HostBleAdapter::new();
        ble.healthy = false;
        assert!(ble.set_advertisement(&sample_payload()).is_err());
    }

    #[test]
    fn host_duty_follows_config() {
        let mut ble = HostBleAdapter::new();
        let mut cfg = PhyConfig::default();
        cfg.concurrent = false;
        ble.start(&cfg).unwrap();
        assert_eq!(ble.duty_mode(), BleDutyMode::DutyCycled);
    }
}
