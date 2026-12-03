# DragonTrace v0.1.0

**Privacy-preserving ESP32 Bluetooth Low Energy proximity and encounter intelligence system.**

Rotating cryptographically random encounter tokens · append-only journals · authenticated node synchronization · local-first · no permanent third-party identifiers.

## What it is

DragonTrace lets authorized infrastructure nodes observe ephemeral BLE encounters without collecting names, phone numbers, contact lists, or permanent device identifiers. Every encounter is represented by a short-lived random token. Infrastructure node identity (Ed25519) is strictly separate from encounter identity.

## Components

| Crate / area | Role |
|---|---|
| `dragontrace-types` | Canonical event schema, proximity bands, integrity hashing |
| `identity-rotator` | Cryptographic ephemeral token generation & rotation |
| `node-identity` | Stable Ed25519 identities for authorized nodes only |
| `encounter-core` | Normalization, deduplication, duration tracking |
| `trace-journal` | Append-only journal, integrity chain, deterministic replay |
| `dragontrace-phy` | Portable BLE advertise/scan abstraction |
| `trace-sync` | Authenticated, idempotent node-to-node sync |
| `trace-cli` | Diagnostics, export, replay, metrics |
| `simulator` | Multi-node hardware-independent simulator |
| `dashboard/` | Aggregate operational dashboard |
| `firmware/` | ESP32-C3 / ESP32-S3 scaffolds |

## Quick start (simulator)

```bash
cargo run -p dragontrace-simulator -- --nodes 3 --duration 20 --seed 42
```

## Privacy invariants

- No names, phone numbers, contact lists, or personal accounts.
- No permanent third-party MAC address storage.
- Rotating cryptographically random encounter tokens with bounded TTL.
- Expired tokens **cannot** be used for new correlation.
- No personal movement profiles or individual encounter graphs.
- Local-first storage with configurable automatic expiration.

See docs/PRIVACY.md and docs/THREAT_MODEL.md.

## License

MIT
