# Hardware

## First-class targets

| Target | Platform | Role | Profile |
|--------|----------|------|---------|
| **ESP32-C3** | RISC-V | Field node | Lightweight: 16 open encounters, 32 journal buffer, initiates sync only |
| **ESP32-S3** | Xtensa | Gateway | Expanded: 64 open encounters, 256 journal buffer, accepts inbound sync |

Both share the same BLE advertisement format, encounter token scheme, and event schema (v1). Capability differences are expressed through `hardware-profile::NodeCapabilities` and negotiated at runtime.

## Capability discovery

```rust
use hardware_profile::{HardwareProfile, NodeCapabilities};

let c3 = NodeCapabilities::esp32_c3_field();
let s3 = NodeCapabilities::esp32_s3_gateway();
let session = c3.negotiate(&s3)?; // shared schema, sync direction
```

## BLE

- Advertisement interval and scan window are configurable per profile.
- Concurrent advertise + scan where the IDF stack supports it.
- RSSI is filtered by a floor; **not** interpreted as precise distance.
- Proximity bands (immediate / near / far / distant) carry documented uncertainty.

## Validation vs physical testing

| Layer | How validated |
|-------|----------------|
| Event pipeline, tokens, journal, sync | Deterministic multi-node **simulator** + unit tests |
| Firmware structure / profile constants | Host `cargo test` on scaffolds + CI |
| Real radio, concurrent BLE, flash wear | **Physical hardware testing** (documented separately; not claimed green by CI alone) |

CI does **not** claim on-device radio success. It validates that C3/S3 scaffolds compile their host tests and that the shared pipeline is hardware-agnostic.

## Build requirements

- ESP-IDF 5.x
- `espup` / esp-rs toolchain
- Targets: `riscv32imc-esp-espidf` (C3), `xtensa-esp32s3-espidf` (S3)

See `firmware/README.md` for exact build commands.
