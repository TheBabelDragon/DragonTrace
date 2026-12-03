//! Firmware RNG abstraction.
//! Host: OS entropy. ESP-IDF: hardware TRNG via esp_fill_random.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RngError {
    #[error("entropy source failure: {0}")]
    Entropy(String),
}

pub trait FirmwareRng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError>;
}

/// Host OS entropy (cryptographically secure).
pub struct HostRng;

impl FirmwareRng for HostRng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError> {
        use rand::rngs::OsRng;
        use rand::RngCore;
        OsRng
            .try_fill_bytes(dest)
            .map_err(|e| RngError::Entropy(e.to_string()))
    }
}

#[cfg(feature = "esp-idf")]
pub struct EspTrng;

#[cfg(feature = "esp-idf")]
impl FirmwareRng for EspTrng {
    fn fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError> {
        extern "C" {
            fn esp_fill_random(buf: *mut u8, len: usize);
        }
        unsafe {
            esp_fill_random(dest.as_mut_ptr(), dest.len());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_rng_fills() {
        let mut rng = HostRng;
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        rng.fill_bytes(&mut a).unwrap();
        rng.fill_bytes(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }
}
