//! BLE adapters.
//! HostBleAdapter: CI only. EspBleAdapter: NimBLE under feature "esp-idf".

use dragontrace_phy::{AdvertisementPayload, BlePhy, PhyConfig, PhyError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleDutyMode {
    Concurrent,
    DutyCycled,
}

pub trait BleCapability {
    fn supports_concurrent(&self) -> bool;
    fn duty_mode(&self) -> BleDutyMode;
}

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
            match AdvertisementPayload::decode(&payload.encode()) {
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

#[cfg(not(feature = "esp-idf"))]
pub struct EspBleAdapter {
    duty_mode: BleDutyMode,
}

#[cfg(not(feature = "esp-idf"))]
impl EspBleAdapter {
    pub fn new() -> Self {
        Self {
            duty_mode: BleDutyMode::DutyCycled,
        }
    }
    pub fn configure_duty(&mut self, prefer_concurrent: bool, platform_allows: bool) {
        self.duty_mode = if prefer_concurrent && platform_allows {
            BleDutyMode::Concurrent
        } else {
            BleDutyMode::DutyCycled
        };
    }
    pub fn duty_tick(&mut self) -> Result<(), PhyError> {
        Ok(())
    }
}

#[cfg(not(feature = "esp-idf"))]
impl Default for EspBleAdapter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(feature = "esp-idf"))]
impl BleCapability for EspBleAdapter {
    fn supports_concurrent(&self) -> bool {
        self.duty_mode == BleDutyMode::Concurrent
    }
    fn duty_mode(&self) -> BleDutyMode {
        self.duty_mode
    }
}

#[cfg(not(feature = "esp-idf"))]
impl BlePhy for EspBleAdapter {
    fn start(&mut self, _: &PhyConfig) -> Result<(), PhyError> {
        Err(PhyError::BleFailure(
            "EspBleAdapter requires feature \"esp-idf\" and NimBLE".into(),
        ))
    }
    fn stop(&mut self) -> Result<(), PhyError> {
        Ok(())
    }
    fn set_advertisement(&mut self, _: &AdvertisementPayload) -> Result<(), PhyError> {
        Err(PhyError::BleFailure(
            "EspBleAdapter requires feature \"esp-idf\"".into(),
        ))
    }
    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        Ok(None)
    }
    fn is_healthy(&self) -> bool {
        false
    }
}

#[cfg(feature = "esp-idf")]
mod nimble {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Mutex, OnceLock};

    static OBS: OnceLock<Mutex<VecDeque<(AdvertisementPayload, i8)>>> = OnceLock::new();
    static FLOOR: OnceLock<Mutex<i8>> = OnceLock::new();

    fn obs() -> &'static Mutex<VecDeque<(AdvertisementPayload, i8)>> {
        OBS.get_or_init(|| Mutex::new(VecDeque::with_capacity(32)))
    }
    fn floor() -> &'static Mutex<i8> {
        FLOOR.get_or_init(|| Mutex::new(-95))
    }

    pub fn on_scan_result(mfg_data: &[u8], rssi: i8) {
        let min = *floor().lock().unwrap_or_else(|e| e.into_inner());
        if rssi < min {
            return;
        }
        if let Ok(payload) = AdvertisementPayload::decode(mfg_data) {
            if let Ok(mut q) = obs().lock() {
                if q.len() >= 32 {
                    let _ = q.pop_front();
                }
                q.push_back((payload, rssi));
            }
        }
    }

    pub struct EspBleAdapter {
        healthy: bool,
        started: bool,
        last_payload: Option<AdvertisementPayload>,
        duty_mode: BleDutyMode,
        duty_adv_active: bool,
        stack_reports_concurrent: bool,
    }

    impl EspBleAdapter {
        pub fn new() -> Self {
            Self {
                healthy: true,
                started: false,
                last_payload: None,
                duty_mode: BleDutyMode::DutyCycled,
                duty_adv_active: true,
                stack_reports_concurrent: false,
            }
        }

        pub fn configure_duty(&mut self, prefer_concurrent: bool, platform_allows: bool) {
            self.stack_reports_concurrent = platform_allows;
            self.duty_mode = if prefer_concurrent && platform_allows {
                BleDutyMode::Concurrent
            } else {
                BleDutyMode::DutyCycled
            };
        }

        pub fn duty_tick(&mut self) -> Result<(), PhyError> {
            if !self.started || self.duty_mode != BleDutyMode::DutyCycled {
                return Ok(());
            }
            self.duty_adv_active = !self.duty_adv_active;
            unsafe {
                if self.duty_adv_active {
                    let _ = ble_gap_adv_start_shim();
                    let _ = ble_gap_disc_cancel_shim();
                } else {
                    let _ = ble_gap_adv_stop_shim();
                    let _ = ble_gap_disc_shim();
                }
            }
            Ok(())
        }
    }

    impl Default for EspBleAdapter {
        fn default() -> Self {
            Self::new()
        }
    }

    impl BleCapability for EspBleAdapter {
        fn supports_concurrent(&self) -> bool {
            self.duty_mode == BleDutyMode::Concurrent && self.stack_reports_concurrent
        }
        fn duty_mode(&self) -> BleDutyMode {
            self.duty_mode
        }
    }

    impl BlePhy for EspBleAdapter {
        fn start(&mut self, config: &PhyConfig) -> Result<(), PhyError> {
            if let Ok(mut f) = floor().lock() {
                *f = config.rssi_floor_dbm;
            }
            let rc = unsafe { dragontrace_ble_stack_init() };
            if rc != 0 {
                self.healthy = false;
                return Err(PhyError::BleFailure(format!("nimble init rc={rc}")));
            }
            let rc = unsafe { dragontrace_ble_register_scan_cb() };
            if rc != 0 {
                self.healthy = false;
                return Err(PhyError::BleFailure(format!("scan cb rc={rc}")));
            }
            self.started = true;
            self.healthy = true;
            if self.duty_mode == BleDutyMode::Concurrent && self.stack_reports_concurrent {
                let rc = unsafe { ble_gap_adv_start_shim() };
                if rc != 0 {
                    return Err(PhyError::BleFailure(format!("adv start rc={rc}")));
                }
                let rc = unsafe { ble_gap_disc_shim() };
                if rc != 0 {
                    return Err(PhyError::BleFailure(format!("scan start rc={rc}")));
                }
            } else {
                self.duty_mode = BleDutyMode::DutyCycled;
                let rc = unsafe { ble_gap_adv_start_shim() };
                if rc != 0 {
                    return Err(PhyError::BleFailure(format!("adv start rc={rc}")));
                }
            }
            let _ = obs();
            Ok(())
        }

        fn stop(&mut self) -> Result<(), PhyError> {
            let _ = unsafe { ble_gap_adv_stop_shim() };
            let _ = unsafe { ble_gap_disc_cancel_shim() };
            self.started = false;
            if let Ok(mut q) = obs().lock() {
                q.clear();
            }
            Ok(())
        }

        fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError> {
            if !self.healthy || !self.started {
                return Err(PhyError::BleFailure("ble not started".into()));
            }
            let encoded = payload.encode();
            let _ = AdvertisementPayload::decode(&encoded)?;
            let rc = unsafe { dragontrace_ble_set_adv_data(encoded.as_ptr(), encoded.len() as u16) };
            if rc != 0 {
                return Err(PhyError::BleFailure(format!("set adv data rc={rc}")));
            }
            self.last_payload = Some(payload.clone());
            Ok(())
        }

        fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
            if !self.healthy {
                return Err(PhyError::BleFailure("ble unhealthy".into()));
            }
            let mut q = obs()
                .lock()
                .map_err(|_| PhyError::BleFailure("obs queue poisoned".into()))?;
            Ok(q.pop_front())
        }

        fn is_healthy(&self) -> bool {
            self.healthy && self.started
        }
    }

    unsafe extern "C" {
        fn dragontrace_ble_stack_init() -> i32;
        fn dragontrace_ble_register_scan_cb() -> i32;
        fn dragontrace_ble_set_adv_data(data: *const u8, len: u16) -> i32;
        fn ble_gap_adv_start_shim() -> i32;
        fn ble_gap_adv_stop_shim() -> i32;
        fn ble_gap_disc_shim() -> i32;
        fn ble_gap_disc_cancel_shim() -> i32;
    }
}

#[cfg(feature = "esp-idf")]
pub use nimble::{on_scan_result, EspBleAdapter};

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
        ble.inject_observation(payload, -60);
        assert_eq!(ble.poll_observation().unwrap().unwrap().1, -60);
    }

    #[test]
    fn duty_mode_negotiation() {
        let mut ble = EspBleAdapter::new();
        ble.configure_duty(true, false);
        assert_eq!(ble.duty_mode(), BleDutyMode::DutyCycled);
        ble.configure_duty(true, true);
        assert_eq!(ble.duty_mode(), BleDutyMode::Concurrent);
    }

    #[test]
    fn host_esp_adapter_requires_feature() {
        #[cfg(not(feature = "esp-idf"))]
        {
            let mut ble = EspBleAdapter::new();
            assert!(ble.start(&PhyConfig::default()).is_err());
            assert!(!ble.is_healthy());
        }
    }
}
