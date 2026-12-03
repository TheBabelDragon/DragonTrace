# DragonTrace Firmware (host scaffolds)

> **Status (v0.1.0):** The `esp32-c3` and `esp32-s3` crates are **host scaffolds**.
> They exercise application-phase state machines, profile constants, and schema
> wiring under `cargo test` on the host. They do **not** claim real BLE, flash,
> NVS, or ESP-IDF functionality.

## What is implemented

| Area | Status |
|------|--------|
| Profile constants (C3 field / S3 gateway) | Host constants only |
| `AppPhase` state machine | Unit-tested on host |
| Schema version constant | Shared with event schema |
| Shared event pipeline (via workspace crates) | Logic tested on host/simulator |

## What is **not** implemented

| Area | Remaining work |
|------|----------------|
| NimBLE advertisement / scan | ESP-IDF + `esp-idf-svc` / `esp-idf-hal` integration |
| Hardware entropy (`esp_fill_random`) | Wire `OsRng` / getrandom to ESP-IDF TRNG |
| NVS node identity storage | Persist Ed25519 seed in NVS; load on boot |
| On-device journal | SPIFFS / LittleFS append-only store |
| Application lifecycle on-target | `app_main` under ESP-IDF, watchdog, OTA |

## Building host scaffolds

```bash
cd firmware/esp32-c3 && cargo test
cd firmware/esp32-s3 && cargo test
```

## Future: real ESP-IDF targets

Real target builds require `espup`, the ESP-IDF toolchain, and target triples
`riscv32imc-esp-espidf` (C3) / `xtensa-esp32s3-espidf` (S3). Those builds are a
**separate hardware milestone** and are not exercised by current CI host jobs.
