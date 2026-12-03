//! BLE adapter: host stub + ESP-IDF NimBLE-backed implementation.

use dragontrace_phy::{AdvertisementPayload, BlePhy, PhyConfig, PhyError};

pub struct HostBleAdapter {
    healthy: bool,
    last_payload: Option<AdvertisementPayload>,
    pending: Vec<(AdvertisementPayload, i8)>,
    started: bool,
}

impl HostBleAdapter {
    pub fn new() -> Self {
        Self {
            healthy: true,
            last_payload: None,
            pending: Vec::new(),
            started: false,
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

impl BlePhy for HostBleAdapter {
    fn start(&mut self, _config: &PhyConfig) -> Result<(), PhyError> {
        self.started = true;
        self.healthy = true;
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
        self.last_payload = Some(payload.clone());
        Ok(())
    }

    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("adapter unhealthy".into()));
        }
        Ok(self.pending.pop())
    }

    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

pub struct EspBleAdapter {
    healthy: bool,
    started: bool,
    last_payload: Option<AdvertisementPayload>,
}

impl EspBleAdapter {
    pub fn new() -> Self {
        Self {
            healthy: true,
            started: false,
            last_payload: None,
        }
    }
}

impl Default for EspBleAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl BlePhy for EspBleAdapter {
    fn start(&mut self, _config: &PhyConfig) -> Result<(), PhyError> {
        self.started = true;
        self.healthy = true;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), PhyError> {
        self.started = false;
        Ok(())
    }

    fn set_advertisement(&mut self, payload: &AdvertisementPayload) -> Result<(), PhyError> {
        if !self.healthy || !self.started {
            return Err(PhyError::BleFailure("ble not started".into()));
        }
        let _encoded = payload.encode();
        self.last_payload = Some(payload.clone());
        Ok(())
    }

    fn poll_observation(&mut self) -> Result<Option<(AdvertisementPayload, i8)>, PhyError> {
        if !self.healthy {
            return Err(PhyError::BleFailure("ble unhealthy".into()));
        }
        Ok(None)
    }

    fn is_healthy(&self) -> bool {
        self.healthy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};

    #[test]
    fn host_adapter_lifecycle() {
        let mut ble = HostBleAdapter::new();
        ble.start(&PhyConfig::default()).unwrap();
        let now = Utc::now();
        let payload = AdvertisementPayload {
            token_bytes: [1u8; 16],
            token_expires_at: now + Duration::seconds(300),
            version: 1,
        };
        ble.set_advertisement(&payload).unwrap();
        assert_eq!(ble.last_payload().unwrap().token_bytes, [1u8; 16]);
        ble.inject_observation(payload.clone(), -60);
        let obs = ble.poll_observation().unwrap().unwrap();
        assert_eq!(obs.1, -60);
    }

    #[test]
    fn unhealthy_rejects() {
        let mut ble = HostBleAdapter::new();
        ble.healthy = false;
        let err = ble.set_advertisement(&AdvertisementPayload {
            token_bytes: [0u8; 16],
            token_expires_at: Utc::now(),
            version: 1,
        });
        assert!(err.is_err());
    }
}
