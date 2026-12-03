# Architecture

## Overview

DragonTrace is a layered, privacy-preserving encounter system. Hardware-specific BLE and storage sit behind portable interfaces so the same event pipeline is shared by ESP32-C3, ESP32-S3, and the multi-node simulator.

```
┌─────────────────────────────────────────────────────────┐
│  dashboard / trace-cli                                  │
├─────────────────────────────────────────────────────────┤
│  trace-sync          (Ed25519 auth, replay protection)  │
├─────────────────────────────────────────────────────────┤
│  trace-journal       (append-only, integrity, replay)   │
├─────────────────────────────────────────────────────────┤
│  encounter-core      (normalize, dedupe, duration)      │
├─────────────────────────────────────────────────────────┤
│  identity-rotator  ·  node-identity  ·  hardware-profile│
├─────────────────────────────────────────────────────────┤
│  dragontrace-phy     (BlePhy trait)                     │
├──────────────┬──────────────────┬───────────────────────┤
│  ESP32-C3    │  ESP32-S3        │  simulator            │
│  field node  │  gateway         │  multi-node host      │
└──────────────┴──────────────────┴───────────────────────┘
```

## Identity separation

- **Encounter tokens** — 16-byte CSPRNG values with explicit TTL
- **Node identity** — Ed25519 public key of an authorized infrastructure node
- **Event identity** — UUID v4 per encounter event

## Hardware profiles

C3 field nodes initiate sync with small buffers. S3 gateways accept inbound sync with expanded buffers. Negotiation yields shared schema version and sync flags.

## Event pipeline

PHY → RawObservation → encounter-core (reject expired tokens) → journal hash chain → signed SyncMessage between authorized peers.
