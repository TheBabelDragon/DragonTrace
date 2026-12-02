# Event Schema v1

Canonical type: `dragontrace_types::EncounterEvent`

| Field | Type | Notes |
|---|---|---|
| schema_version | u32 | Currently `1` |
| event_id | UUID v4 | Stable for the life of the encounter |
| node_id | 32-byte Ed25519 public key | Observing infrastructure node |
| encounter_token | 16 random bytes + expiry | Ephemeral; never a permanent device ID |
| observed_at | DateTime\<Utc\> | Sensing-node wall clock |
| ingested_at | DateTime\<Utc\> | Journal ingestion time |
| rssi_samples | list of {rssi_dbm, observed_at} | Bounded (≤ 32) |
| encounter_duration_ms | Option\<u64\> | Set when encounter closes |
| proximity_band | enum | immediate / near / far / distant / unknown |
| expiration_time | DateTime\<Utc\> | When the record may be purged |
| provenance | string | e.g. `local`, `sync:node…`, `replay` |
| sequence | u64 | Journal sequence number |

JSON Schema: `schemas/encounter_event.v1.json`

**No field exists for a permanent third-party MAC or any personal identifier.**
