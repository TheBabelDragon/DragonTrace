# Privacy

DragonTrace is designed so that the system *cannot* accumulate personal movement profiles even if an operator wants to.

## Hard invariants

1. **No personal identifiers** — names, phone numbers, contact lists, accounts, or social graphs are never accepted by the schema or the pipeline.
2. **No permanent third-party MACs** — the canonical event schema has no field for a remote device address. Firmware must not persist them. Arbitrary third-party BLE identifiers are never persisted; only explicitly supported DragonTrace advertisement payloads enter the pipeline.
3. **Ephemeral tokens only** — every encounter is keyed by a 16-byte random token with an explicit expiry. Rotation is mandatory on TTL. Receiver-time validation enforces a hard maximum token lifetime (`MAX_TOKEN_TTL_SECS = 3600`).
4. **Expired tokens are unusable** — `identity-rotator` and `encounter-core` reject expired, excessively long-lived, and absurdly future-dated tokens for any new correlation. Covered by automated tests.
5. **No individual graphs** — the dashboard and metrics APIs expose only aggregates (counts, band distributions, duration histograms, throughput). They do not reconstruct per-token trajectories.
6. **Local-first + retention** — journals live on the node; records carry `expiration_time` and the journal can purge them via atomic temp-file replacement.
7. **Opt-in infrastructure** — only explicitly authorized node public keys may participate in sync. Encounter tokens are not credentials. Infrastructure node identity is cryptographically separate from encounter identity.

## Linkability during the token validity window

Ephemeral encounter tokens are **linkable for the duration of their TTL** to any observer that records the same token bytes. DragonTrace does **not** claim anonymity or long-term unlinkability beyond what the implementation establishes:

| Exposure | Source | Bound |
|----------|--------|-------|
| Short-term linkability | Token bytes | Token TTL (default ≤ 1h, hard max 1h) |
| Observer identity | `node_id` on events | Stable infrastructure key |
| Timing | `observed_at` timestamps | Journal retention window |
| Proximity | RSSI samples / proximity band | Coarse bands only; not distance |
| Retention | Journal `expiration_time` | Configurable; expired records purged |

## What is stored

- Node public keys (authorized infrastructure only)
- Ephemeral encounter tokens and their RSSI samples
- Timestamps (observed_at vs ingested_at)
- Aggregated operational metrics

## What is never stored

- Permanent third-party device identifiers
- Personal names or contact data
- Resolved "who is this token" mappings
- Continuous individual movement histories
