//! Append-only event journal with integrity, sequence numbers, expiration, and deterministic replay.

use chrono::{DateTime, Utc};
use dragontrace_types::{EncounterEvent, TypeError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalRecord {
    pub event: EncounterEvent,
    pub integrity_hash: [u8; 32],
    pub prev_hash: [u8; 32],
}

impl JournalRecord {
    pub fn compute_hash(event: &EncounterEvent, prev_hash: &[u8; 32]) -> Result<[u8; 32], JournalError> {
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
    last_hash: [u8; 32],
    next_seq: u64,
}

impl TraceJournal {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, JournalError> {
        let path = path.as_ref().to_path_buf();
        let mut journal = Self {
            path,
            records: Vec::new(),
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
            std::fs::create_dir_all(parent)?;
        }
        File::create(&path)?;
        Ok(Self {
            path,
            records: Vec::new(),
            last_hash: [0u8; 32],
            next_seq: 1,
        })
    }

    fn load(&mut self) -> Result<(), JournalError> {
        let file = File::open(&self.path)?;
        let reader = BufReader::new(file);
        let mut expected_seq = 1u64;
        let mut prev = [0u8; 32];
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let rec: JournalRecord = serde_json::from_str(&line)
                .map_err(|e| JournalError::Serialization(e.to_string()))?;
            if rec.event.sequence != expected_seq {
                return Err(JournalError::SequenceGap {
                    expected: expected_seq,
                    got: rec.event.sequence,
                });
            }
            let expected_hash = JournalRecord::compute_hash(&rec.event, &prev)?;
            if rec.integrity_hash != expected_hash || rec.prev_hash != prev {
                return Err(JournalError::Integrity(rec.event.sequence));
            }
            prev = rec.integrity_hash;
            expected_seq += 1;
            self.records.push(rec);
        }
        self.last_hash = prev;
        self.next_seq = expected_seq;
        Ok(())
    }

    pub fn append(&mut self, mut event: EncounterEvent) -> Result<JournalRecord, JournalError> {
        event.sequence = self.next_seq;
        event.verify_schema()?;
        let integrity = JournalRecord::compute_hash(&event, &self.last_hash)?;
        let record = JournalRecord {
            event,
            integrity_hash: integrity,
            prev_hash: self.last_hash,
        };
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        let line = serde_json::to_string(&record)
            .map_err(|e| JournalError::Serialization(e.to_string()))?;
        writeln!(file, "{}", line)?;
        file.sync_all()?;
        self.last_hash = integrity;
        self.next_seq += 1;
        self.records.push(record.clone());
        Ok(record)
    }

    pub fn replay(&self) -> impl Iterator<Item = &EncounterEvent> {
        self.records.iter().map(|r| &r.event)
    }

    pub fn verify_integrity(&self) -> Result<(), JournalError> {
        let mut prev = [0u8; 32];
        for rec in &self.records {
            let expected = JournalRecord::compute_hash(&rec.event, &prev)?;
            if rec.integrity_hash != expected || rec.prev_hash != prev {
                return Err(JournalError::Integrity(rec.event.sequence));
            }
            prev = rec.integrity_hash;
        }
        Ok(())
    }

    pub fn expire(&mut self, now: DateTime<Utc>) -> Result<u64, JournalError> {
        let before = self.records.len();
        self.records.retain(|r| r.event.expiration_time > now);
        let purged = (before - self.records.len()) as u64;
        if purged > 0 {
            self.rewrite()?;
        }
        Ok(purged)
    }

    fn rewrite(&mut self) -> Result<(), JournalError> {
        let events: Vec<EncounterEvent> = self.records.iter().map(|r| r.event.clone()).collect();
        self.records.clear();
        self.last_hash = [0u8; 32];
        self.next_seq = 1;
        File::create(&self.path)?;
        for event in events {
            let _ = self.append(event)?;
        }
        Ok(())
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
    pub fn export_jsonl(&self, path: impl AsRef<Path>) -> Result<(), JournalError> {
        let mut file = File::create(path)?;
        for rec in &self.records {
            let line = serde_json::to_string(rec)
                .map_err(|e| JournalError::Serialization(e.to_string()))?;
            writeln!(file, "{}", line)?;
        }
        Ok(())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use dragontrace_types::{
        EncounterToken, EventId, NodeId, ProximityBand, RssiSample, SCHEMA_VERSION,
    };
    use tempfile::tempdir;

    fn sample_event(seq: u64, now: DateTime<Utc>) -> EncounterEvent {
        EncounterEvent {
            schema_version: SCHEMA_VERSION,
            event_id: EventId::new(),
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
        j.append(sample_event(0, now)).unwrap();
        j.append(sample_event(0, now + Duration::seconds(1))).unwrap();
        let replayed: Vec<_> = j.replay().cloned().collect();
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0].sequence, 1);
        assert_eq!(replayed[1].sequence, 2);
        let j2 = TraceJournal::open(&path).unwrap();
        let replayed2: Vec<_> = j2.replay().cloned().collect();
        assert_eq!(replayed.len(), replayed2.len());
        for (a, b) in replayed.iter().zip(replayed2.iter()) {
            assert_eq!(a.sequence, b.sequence);
            assert_eq!(a.event_id, b.event_id);
        }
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
    fn expiration_purges() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("j.jsonl");
        let mut j = TraceJournal::create(&path).unwrap();
        let now = Utc::now();
        let mut e = sample_event(0, now);
        e.expiration_time = now - Duration::seconds(1);
        j.append(e).unwrap();
        assert_eq!(j.len(), 1);
        let purged = j.expire(now).unwrap();
        assert_eq!(purged, 1);
        assert_eq!(j.len(), 0);
    }
}
