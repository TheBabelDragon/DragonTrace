//! Bounded on-device journal backend.
//! Host: memory-backed. Target: flash path via TraceJournal (SPIFFS/LittleFS mount).

use dragontrace_types::EncounterEvent;
use thiserror::Error;
use trace_journal::{AppendOutcome, JournalError, TraceJournal};

#[derive(Debug, Error)]
pub enum JournalBackendError {
    #[error("journal: {0}")]
    Journal(String),
    #[error("storage full")]
    Full,
    #[error("integrity failure")]
    Integrity,
}

pub trait JournalBackend {
    fn verify_or_recover(&mut self) -> Result<(), JournalBackendError>;
    fn append_event(&mut self, event: EncounterEvent) -> Result<AppendOutcome, JournalBackendError>;
    fn len(&self) -> usize;
    fn capacity(&self) -> usize;
}

pub struct MemoryJournalBackend {
    events: Vec<EncounterEvent>,
    capacity: usize,
}

impl MemoryJournalBackend {
    pub fn new(capacity: usize) -> Self {
        Self {
            events: Vec::with_capacity(capacity.min(1024)),
            capacity,
        }
    }
}

impl JournalBackend for MemoryJournalBackend {
    fn verify_or_recover(&mut self) -> Result<(), JournalBackendError> {
        Ok(())
    }

    fn append_event(&mut self, event: EncounterEvent) -> Result<AppendOutcome, JournalBackendError> {
        if self.events.iter().any(|e| e.event_id == event.event_id) {
            return Ok(AppendOutcome::Duplicate);
        }
        if self.events.len() >= self.capacity {
            return Err(JournalBackendError::Full);
        }
        self.events.push(event);
        Ok(AppendOutcome::Written)
    }

    fn len(&self) -> usize {
        self.events.len()
    }

    fn capacity(&self) -> usize {
        self.capacity
    }
}

/// Persistent journal on a filesystem path (SPIFFS/LittleFS on target, tmp on host tests).
pub struct FileJournalBackend {
    inner: TraceJournal,
    capacity: usize,
}

impl FileJournalBackend {
    pub fn open(
        path: impl AsRef<std::path::Path>,
        capacity: usize,
    ) -> Result<Self, JournalBackendError> {
        let inner =
            TraceJournal::open(path).map_err(|e| JournalBackendError::Journal(e.to_string()))?;
        Ok(Self { inner, capacity })
    }

    pub fn create(
        path: impl AsRef<std::path::Path>,
        capacity: usize,
    ) -> Result<Self, JournalBackendError> {
        let inner =
            TraceJournal::create(path).map_err(|e| JournalBackendError::Journal(e.to_string()))?;
        Ok(Self { inner, capacity })
    }

    pub fn open_or_create(
        path: impl AsRef<std::path::Path>,
        capacity: usize,
    ) -> Result<Self, JournalBackendError> {
        let path = path.as_ref();
        let mut backend = if path.exists() {
            Self::open(path, capacity)?
        } else {
            Self::create(path, capacity)?
        };
        backend.verify_or_recover()?;
        Ok(backend)
    }
}

impl JournalBackend for FileJournalBackend {
    fn verify_or_recover(&mut self) -> Result<(), JournalBackendError> {
        self.inner
            .verify_integrity()
            .map_err(|_| JournalBackendError::Integrity)
    }

    fn append_event(&mut self, event: EncounterEvent) -> Result<AppendOutcome, JournalBackendError> {
        if self.inner.len() >= self.capacity {
            return Err(JournalBackendError::Full);
        }
        self.inner.append(event).map_err(|e| match e {
            JournalError::EventConflict => JournalBackendError::Journal("event conflict".into()),
            other => JournalBackendError::Journal(other.to_string()),
        })
    }

    fn len(&self) -> usize {
        self.inner.len()
    }

    fn capacity(&self) -> usize {
        self.capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use dragontrace_types::{
        EncounterId, EncounterToken, EventId, NodeId, ProximityBand, RssiSample, SCHEMA_VERSION,
    };

    fn sample(now: chrono::DateTime<Utc>) -> EncounterEvent {
        EncounterEvent {
            schema_version: SCHEMA_VERSION,
            event_id: EventId::new(),
            encounter_id: EncounterId::new(),
            node_id: NodeId::from_bytes([1u8; 32]),
            encounter_token: EncounterToken::new([2u8; 16], now + Duration::seconds(300)),
            observed_at: now,
            ingested_at: now,
            rssi_samples: vec![RssiSample {
                rssi_dbm: -55,
                observed_at: now,
            }],
            encounter_duration_ms: None,
            proximity_band: ProximityBand::Near,
            expiration_time: now + Duration::hours(24),
            provenance: "test".into(),
            sequence: 0,
        }
    }

    #[test]
    fn memory_bound_and_dedup() {
        let mut j = MemoryJournalBackend::new(2);
        let now = Utc::now();
        let e1 = sample(now);
        assert!(matches!(
            j.append_event(e1.clone()).unwrap(),
            AppendOutcome::Written
        ));
        assert!(matches!(
            j.append_event(e1).unwrap(),
            AppendOutcome::Duplicate
        ));
        assert_eq!(j.len(), 1);
        j.append_event(sample(now)).unwrap();
        assert_eq!(j.len(), 2);
        assert!(matches!(
            j.append_event(sample(now)),
            Err(JournalBackendError::Full)
        ));
        assert_eq!(j.len(), 2);
    }

    #[test]
    fn file_journal_integrity_and_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        {
            let mut j = FileJournalBackend::create(&path, 16).unwrap();
            j.verify_or_recover().unwrap();
            j.append_event(sample(Utc::now())).unwrap();
            j.verify_or_recover().unwrap();
            assert_eq!(j.len(), 1);
        }
        let j2 = FileJournalBackend::open_or_create(&path, 16).unwrap();
        assert_eq!(j2.len(), 1);
    }

    #[test]
    fn file_journal_full() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("full.jsonl");
        let mut j = FileJournalBackend::create(&path, 1).unwrap();
        j.append_event(sample(Utc::now())).unwrap();
        assert!(matches!(
            j.append_event(sample(Utc::now())),
            Err(JournalBackendError::Full)
        ));
    }
}
