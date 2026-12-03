//! Append-only event journal with integrity, sequence numbers, expiration,
//! deterministic replay, and idempotent ingestion by `event_id`.
//!
//! Model: journal records are **immutable lifecycle snapshots**. Once an
//! `event_id` is accepted, a subsequent delivery with the same id is a
//! no-op if content matches, or a conflict error if content differs.

use chrono::{DateTime, Utc};
use dragontrace_types::{EncounterEvent, EventId, TypeError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization: {0}")]
    Serialization(String),
    #[error("integrity check failed at sequence {0}")]
    Integrity(u64),
    #[error("type error: {0}")]
    Type(#[from] TypeError),
    #[error("sequence gap: expected {expected}, got {got}")]
    SequenceGap { expected: u64, got: u64 },
    #[error("event_id conflict: same id with different content")]
    EventConflict,
    #[error("duplicate event_id in persisted journal: {0}")]
    DuplicateEventId(String),
    #[error("atomic replace failed: {0}")]
    AtomicReplace(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendOutcome {
    Written,
    Duplicate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalRecord {
    pub event: EncounterEvent,
    pub integrity_hash: [u8; 32],
    pub prev_hash: [u8; 32],
}

impl JournalRecord {
    pub fn compute_hash(
        event: &EncounterEvent,
        prev_hash: &[u8; 32],
    ) -> Result<[u8; 32], JournalError> {
        let event_hash = event.integrity_hash()?;
        let mut hasher = Sha256::new();
        hasher.update(prev_hash);
        hasher.update(event_hash);
        let result = hasher.finalize();
        let mut out = [0u8; 32];
        out.copy_from_slice(&result);
        Ok(out)
    }
}

pub struct TraceJournal {
    path: PathBuf,
    records: Vec<JournalRecord>,
    by_id: HashMap<EventId, usize>,
    last_hash: [u8; 32],
    next_seq: u64,
}

impl TraceJournal {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, JournalError> {
        let path = path.as_ref().to_path_buf();
        let mut journal = Self {
            path,
            records: Vec::new(),
            by_id: HashMap::new(),
            last_hash: [0u8; 32],
            next_seq: 1,
        };
        if journal.path.exists() {
            journal.load()?;
        }
        Ok(journal)
    }

    pub fn create(path: impl AsRef<Path>) -> Result<Self, JournalError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        File::create(&path)?;
        Ok(Self {
            path,
            records: Vec::new(),
            by_id: HashMap::new(),
            last_hash: [0u8; 32],
            next_seq: 1,
        })
    }

    fn load(&mut self) -> Result<(), JournalError> {
        let file = File::open(&self.path)?;
        let reader = BufReader::new(file);
        let mut expected_prev = [0u8; 32];
        let mut loaded = 0usize;
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let expected_seq = (loaded as u64) + 1;
            let rec: JournalRecord = serde_json::from_str(&line)
                .map_err(|e| JournalError::Serialization(e.to_string()))?;
            let computed = JournalRecord::compute_hash(&rec.event, &expected_prev)?;
            if computed != rec.integrity_hash || rec.prev_hash != expected_prev {
                return Err(JournalError::Integrity(rec.event.sequence));
            }
            if rec.event.sequence != expected_seq {
                return Err(JournalError::SequenceGap {
                    expected: expected_seq,
                    got: rec.event.sequence,
                });
            }
            expected_prev = rec.integrity_hash;
            let eid = rec.event.event_id.clone();
            if self.by_id.contains_key(&eid) {
                return Err(JournalError::DuplicateEventId(eid.to_string()));
            }
            self.by_id.insert(eid, self.records.len());
            self.records.push(rec);
            loaded += 1;
        }
        self.last_hash = expected_prev;
        self.next_seq = (loaded as u64) + 1;
        Ok(())
    }

    pub fn append(&mut self, mut event: EncounterEvent) -> Result<AppendOutcome, JournalError> {
        if let Some(&idx) = self.by_id.get(&event.event_id) {
            let existing = &self.records[idx].event;
            if events_content_equal(existing, &event) {
                return Ok(AppendOutcome::Duplicate);
            }
            return Err(JournalError::EventConflict);
        }

        event.sequence = self.next_seq;
        let integrity_hash = JournalRecord::compute_hash(&event, &self.last_hash)?;
        let rec = JournalRecord {
            event: event.clone(),
            integrity_hash,
            prev_hash: self.last_hash,
        };

        let line =
            serde_json::to_string(&rec).map_err(|e| JournalError::Serialization(e.to_string()))?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(file, "{}", line)?;
        file.sync_all()?;

        self.by_id
            .insert(event.event_id.clone(), self.records.len());
        self.records.push(rec);
        self.last_hash = integrity_hash;
        self.next_seq += 1;
        Ok(AppendOutcome::Written)
    }

    pub fn verify_integrity(&self) -> Result<(), JournalError> {
        let mut prev = [0u8; 32];
        for (idx, rec) in self.records.iter().enumerate() {
            let expected_seq = (idx as u64) + 1;
            let computed = JournalRecord::compute_hash(&rec.event, &prev)?;
            if computed != rec.integrity_hash || rec.prev_hash != prev {
                return Err(JournalError::Integrity(rec.event.sequence));
            }
            if rec.event.sequence != expected_seq {
                return Err(JournalError::SequenceGap {
                    expected: expected_seq,
                    got: rec.event.sequence,
                });
            }
            prev = rec.integrity_hash;
        }
        Ok(())
    }

    pub fn replay(&self) -> impl Iterator<Item = &EncounterEvent> {
        self.records.iter().map(|r| &r.event)
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn next_sequence(&self) -> u64 {
        self.next_seq
    }

    pub fn export_jsonl(&self, out: impl AsRef<Path>) -> Result<(), JournalError> {
        let mut file = File::create(out)?;
        for rec in &self.records {
            let line = serde_json::to_string(&rec.event)
                .map_err(|e| JournalError::Serialization(e.to_string()))?;
            writeln!(file, "{}", line)?;
        }
        Ok(())
    }

    pub fn expire(&mut self, now: DateTime<Utc>) -> Result<usize, JournalError> {
        let before = self.records.len();
        let survivors: Vec<EncounterEvent> = self
            .records
            .iter()
            .filter(|r| r.event.expiration_time > now)
            .map(|r| r.event.clone())
            .collect();
        let purged = before - survivors.len();
        if purged == 0 {
            return Ok(0);
        }

        let tmp_path = self.path.with_extension("jsonl.tmp");
        {
            let mut file = File::create(&tmp_path)?;
            let mut prev = [0u8; 32];
            for (idx, mut event) in survivors.into_iter().enumerate() {
                event.sequence = (idx as u64) + 1;
                let hash = JournalRecord::compute_hash(&event, &prev)?;
                let rec = JournalRecord {
                    event,
                    integrity_hash: hash,
                    prev_hash: prev,
                };
                let line = serde_json::to_string(&rec)
                    .map_err(|e| JournalError::Serialization(e.to_string()))?;
                writeln!(file, "{}", line)?;
                prev = hash;
            }
            file.sync_all()?;
        }

        fs::rename(&tmp_path, &self.path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            JournalError::AtomicReplace(e.to_string())
        })?;

        self.records.clear();
        self.by_id.clear();
        self.last_hash = [0u8; 32];
        self.next_seq = 1;
        self.load()?;
        Ok(purged)
    }

    pub fn contains_event_id(&self, id: &EventId) -> bool {
        self.by_id.contains_key(id)
    }
}

/// Compare all immutable payload fields. Journal-assigned `sequence` is excluded
/// so retries that differ only in sequence assignment still count as duplicates.
fn events_content_equal(a: &EncounterEvent, b: &EncounterEvent) -> bool {
    a.event_id == b.event_id
        && a.encounter_id == b.encounter_id
        && a.node_id == b.node_id
        && a.encounter_token == b.encounter_token
        && a.observed_at == b.observed_at
        && a.ingested_at == b.ingested_at
        && a.rssi_samples == b.rssi_samples
        && a.encounter_duration_ms == b.encounter_duration_ms
        && a.proximity_band == b.proximity_band
        && a.expiration_time == b.expiration_time
        && a.provenance == b.provenance
        && a.schema_version == b.schema_version
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use dragontrace_types::{
        EncounterId, EncounterToken, NodeId, ProximityBand, RssiSample, SCHEMA_VERSION,
    };
    use tempfile::tempdir;

    fn sample_event(seq: u64, now: DateTime<Utc>) -> EncounterEvent {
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
            encounter_duration_ms: Some(1000),
            proximity_band: ProximityBand::Near,
            expiration_time: now + Duration::hours(24),
            provenance: "test".into(),
            sequence: seq,
        }
    }

    #[test]
    fn append_and_replay_deterministic() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("journal.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let e1 = sample_event(0, now);
        let e2 = sample_event(0, now + Duration::seconds(1));
        assert_eq!(j.append(e1).unwrap(), AppendOutcome::Written);
        assert_eq!(j.append(e2).unwrap(), AppendOutcome::Written);
        let replayed: Vec<_> = j.replay().cloned().collect();
        assert_eq!(replayed.len(), 2);
        let j2 = TraceJournal::open(&path).unwrap();
        assert_eq!(j2.len(), 2);
        assert!(j2.verify_integrity().is_ok());
    }

    #[test]
    fn idempotent_duplicate_delivery() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let e = sample_event(0, now);
        assert_eq!(j.append(e.clone()).unwrap(), AppendOutcome::Written);
        assert_eq!(j.append(e.clone()).unwrap(), AppendOutcome::Duplicate);
        assert_eq!(j.append(e).unwrap(), AppendOutcome::Duplicate);
        assert_eq!(j.len(), 1);
    }

    #[test]
    fn conflict_on_same_id_different_content() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let mut e = sample_event(0, now);
        j.append(e.clone()).unwrap();
        e.proximity_band = ProximityBand::Far;
        assert!(matches!(j.append(e), Err(JournalError::EventConflict)));
        assert_eq!(j.len(), 1);
    }

    #[test]
    fn conflict_on_changed_provenance() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let mut e = sample_event(0, now);
        j.append(e.clone()).unwrap();
        e.provenance = "tampered".into();
        assert!(matches!(j.append(e), Err(JournalError::EventConflict)));
    }

    #[test]
    fn conflict_on_changed_ingested_at() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let mut e = sample_event(0, now);
        j.append(e.clone()).unwrap();
        e.ingested_at = now + Duration::seconds(5);
        assert!(matches!(j.append(e), Err(JournalError::EventConflict)));
    }

    #[test]
    fn integrity_chain() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        j.append(sample_event(0, now)).unwrap();
        j.append(sample_event(0, now)).unwrap();
        assert!(j.verify_integrity().is_ok());
    }

    #[test]
    fn updated_snapshot_appends_as_new_event() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let e1 = sample_event(0, now);
        let encounter_id = e1.encounter_id.clone();
        j.append(e1.clone()).unwrap();
        let mut e2 = sample_event(0, now);
        e2.encounter_id = encounter_id;
        e2.rssi_samples.push(RssiSample {
            rssi_dbm: -40,
            observed_at: now,
        });
        assert_ne!(e1.event_id, e2.event_id);
        assert_eq!(j.append(e2).unwrap(), AppendOutcome::Written);
        assert_eq!(j.len(), 2);
    }

    #[test]
    fn load_rejects_duplicate_event_ids() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("dup.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let e = sample_event(0, now);
        j.append(e.clone()).unwrap();

        // Craft a second on-disk record that reuses the same event_id but is
        // otherwise integrity-valid (sequence=2, correct prev_hash/hash).
        // Load must accept the chain, then reject on duplicate event_id.
        let mut e2 = sample_event(0, now + Duration::seconds(1));
        e2.event_id = e.event_id.clone();
        e2.sequence = 2; // set before hashing so integrity validation passes
        let prev_hash = j.records[0].integrity_hash;
        let integrity_hash = JournalRecord::compute_hash(&e2, &prev_hash).unwrap();
        let rec = JournalRecord {
            event: e2,
            integrity_hash,
            prev_hash,
        };
        let line = serde_json::to_string(&rec).unwrap();
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, "{}", line).unwrap();
        drop(f);

        let result = TraceJournal::open(&path);
        assert!(
            matches!(result, Err(JournalError::DuplicateEventId(_))),
            "expected DuplicateEventId, got {:?}",
            result.err()
        );
    }

    #[test]
    fn expiration_atomic_purge() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let mut e = sample_event(0, now);
        e.expiration_time = now - Duration::seconds(1);
        j.append(e).unwrap();
        j.append(sample_event(0, now)).unwrap();
        assert_eq!(j.len(), 2);
        let purged = j.expire(now).unwrap();
        assert_eq!(purged, 1);
        assert_eq!(j.len(), 1);
        assert!(j.verify_integrity().is_ok());
        let j2 = TraceJournal::open(&path).unwrap();
        assert_eq!(j2.len(), 1);
        assert!(j2.verify_integrity().is_ok());
    }
}
