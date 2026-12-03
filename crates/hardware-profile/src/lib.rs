//! Hardware profiles and node capability discovery for DragonTrace.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("capability not supported: {0}")]
    Unsupported(String),
    #[error("negotiation failed: {0}")]
    Negotiation(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Esp32C3,
    Esp32S3,
    Simulator,
    Host,
}

impl Platform {
    pub fn as_str(&self) -> &'static str {
        match self {
            Platform::Esp32C3 => "esp32-c3",
            Platform::Esp32S3 => "esp32-s3",
            Platform::Simulator => "simulator",
            Platform::Host => "host",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeRole {
    FieldNode,
    Gateway,
    Simulator,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCapabilities {
    pub platform: Platform,
    pub role: NodeRole,
    pub concurrent_ble: bool,
    pub max_open_encounters: u32,
    pub journal_buffer_capacity: u32,
    pub accepts_sync: bool,
    pub initiates_sync: bool,
    pub encounter_ram_budget: u32,
    pub journal_storage_bytes: u32,
    pub hardware_rng: bool,
    pub schema_versions: Vec<u32>,
}

impl NodeCapabilities {
    pub fn esp32_c3_field() -> Self {
        Self {
            platform: Platform::Esp32C3,
            role: NodeRole::FieldNode,
            concurrent_ble: true,
            max_open_encounters: 16,
            journal_buffer_capacity: 32,
            accepts_sync: false,
            initiates_sync: true,
            encounter_ram_budget: 8 * 1024,
            journal_storage_bytes: 64 * 1024,
            hardware_rng: true,
            schema_versions: vec![1],
        }
    }

    pub fn esp32_s3_gateway() -> Self {
        Self {
            platform: Platform::Esp32S3,
            role: NodeRole::Gateway,
            concurrent_ble: true,
            max_open_encounters: 64,
            journal_buffer_capacity: 256,
            accepts_sync: true,
            initiates_sync: true,
            encounter_ram_budget: 64 * 1024,
            journal_storage_bytes: 512 * 1024,
            hardware_rng: true,
            schema_versions: vec![1],
        }
    }

    pub fn simulator() -> Self {
        Self {
            platform: Platform::Simulator,
            role: NodeRole::Simulator,
            concurrent_ble: true,
            max_open_encounters: 128,
            journal_buffer_capacity: 1024,
            accepts_sync: true,
            initiates_sync: true,
            encounter_ram_budget: 1024 * 1024,
            journal_storage_bytes: 8 * 1024 * 1024,
            hardware_rng: false,
            schema_versions: vec![1],
        }
    }

    pub fn host_tool() -> Self {
        Self {
            platform: Platform::Host,
            role: NodeRole::Tool,
            concurrent_ble: false,
            max_open_encounters: 0,
            journal_buffer_capacity: 0,
            accepts_sync: false,
            initiates_sync: false,
            encounter_ram_budget: 0,
            journal_storage_bytes: 0,
            hardware_rng: false,
            schema_versions: vec![1],
        }
    }

    pub fn schema_compatible(&self, other: &NodeCapabilities) -> bool {
        self.schema_versions
            .iter()
            .any(|v| other.schema_versions.contains(v))
    }

    pub fn negotiate(&self, peer: &NodeCapabilities) -> Result<NegotiatedSession, ProfileError> {
        if !self.schema_compatible(peer) {
            return Err(ProfileError::Negotiation("no shared schema version".into()));
        }
        let can_sync = (self.accepts_sync && peer.initiates_sync)
            || (peer.accepts_sync && self.initiates_sync);
        let shared_schema = self
            .schema_versions
            .iter()
            .find(|v| peer.schema_versions.contains(v))
            .copied()
            .unwrap();
        Ok(NegotiatedSession {
            schema_version: shared_schema,
            sync_enabled: can_sync,
            max_events_per_message: 64.min(
                self.journal_buffer_capacity
                    .min(peer.journal_buffer_capacity)
                    .max(8),
            ),
            local_platform: self.platform,
            peer_platform: peer.platform,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NegotiatedSession {
    pub schema_version: u32,
    pub sync_enabled: bool,
    pub max_events_per_message: u32,
    pub local_platform: Platform,
    pub peer_platform: Platform,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub name: String,
    pub platform: Platform,
    pub default_capabilities: NodeCapabilities,
    pub default_adv_interval_ms: u32,
    pub default_scan_interval_ms: u32,
    pub default_scan_window_ms: u32,
    pub notes: String,
}

impl HardwareProfile {
    pub fn esp32_c3() -> Self {
        Self {
            name: "esp32-c3-field".into(),
            platform: Platform::Esp32C3,
            default_capabilities: NodeCapabilities::esp32_c3_field(),
            default_adv_interval_ms: 300,
            default_scan_interval_ms: 150,
            default_scan_window_ms: 50,
            notes: "Lightweight field node.".into(),
        }
    }

    pub fn esp32_s3() -> Self {
        Self {
            name: "esp32-s3-gateway".into(),
            platform: Platform::Esp32S3,
            default_capabilities: NodeCapabilities::esp32_s3_gateway(),
            default_adv_interval_ms: 200,
            default_scan_interval_ms: 100,
            default_scan_window_ms: 50,
            notes: "Gateway-capable.".into(),
        }
    }

    pub fn simulator() -> Self {
        Self {
            name: "simulator".into(),
            platform: Platform::Simulator,
            default_capabilities: NodeCapabilities::simulator(),
            default_adv_interval_ms: 100,
            default_scan_interval_ms: 50,
            default_scan_window_ms: 50,
            notes: "Deterministic multi-node simulation.".into(),
        }
    }

    pub fn for_platform(platform: Platform) -> Self {
        match platform {
            Platform::Esp32C3 => Self::esp32_c3(),
            Platform::Esp32S3 => Self::esp32_s3(),
            Platform::Simulator => Self::simulator(),
            Platform::Host => Self {
                name: "host".into(),
                platform: Platform::Host,
                default_capabilities: NodeCapabilities::host_tool(),
                default_adv_interval_ms: 0,
                default_scan_interval_ms: 0,
                default_scan_window_ms: 0,
                notes: "Host tooling".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c3_and_s3_profiles_differ() {
        let c3 = NodeCapabilities::esp32_c3_field();
        let s3 = NodeCapabilities::esp32_s3_gateway();
        assert!(s3.max_open_encounters > c3.max_open_encounters);
        assert!(s3.accepts_sync);
        assert!(!c3.accepts_sync);
    }

    #[test]
    fn schema_compatibility() {
        let c3 = NodeCapabilities::esp32_c3_field();
        let s3 = NodeCapabilities::esp32_s3_gateway();
        assert!(c3.schema_compatible(&s3));
    }

    #[test]
    fn negotiate_c3_to_s3() {
        let c3 = NodeCapabilities::esp32_c3_field();
        let s3 = NodeCapabilities::esp32_s3_gateway();
        let session = c3.negotiate(&s3).unwrap();
        assert!(session.sync_enabled);
        assert_eq!(session.schema_version, 1);
    }

    #[test]
    fn cross_hardware_event_compatible() {
        let profiles = [
            HardwareProfile::esp32_c3(),
            HardwareProfile::esp32_s3(),
            HardwareProfile::simulator(),
        ];
        for a in &profiles {
            for b in &profiles {
                assert!(a
                    .default_capabilities
                    .schema_compatible(&b.default_capabilities));
            }
        }
    }

    #[test]
    fn c3_s3_c3_topology() {
        let c3a = NodeCapabilities::esp32_c3_field();
        let s3 = NodeCapabilities::esp32_s3_gateway();
        let c3b = NodeCapabilities::esp32_c3_field();
        let s1 = c3a.negotiate(&s3).unwrap();
        let s2 = s3.negotiate(&c3b).unwrap();
        assert!(s1.sync_enabled);
        assert!(s2.sync_enabled);
    }

    #[test]
    fn field_to_field_no_accept() {
        let a = NodeCapabilities::esp32_c3_field();
        let b = NodeCapabilities::esp32_c3_field();
        let s = a.negotiate(&b).unwrap();
        assert!(!s.sync_enabled);
    }
}
