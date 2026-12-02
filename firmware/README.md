# DragonTrace Firmware

First-class targets: **ESP32-C3** (field node) and **ESP32-S3** (gateway).

## Profiles

| Target | Role | max_open | journal buf | accepts sync | initiates sync |
|--------|------|----------|-------------|--------------|----------------|
| ESP32-C3 | Field | 16 | 32 | no | yes |
| ESP32-S3 | Gateway | 64 | 256 | yes | yes |

Capabilities live in `crates/hardware-profile`. BLE advertisement format, tokens, and event schema are shared.

## Application entry

Both firmwares expose:

- `app_init()` — boot → identity → BLE → running (and sync listener on S3)
- `FieldBleAdapter` / `GatewayBleAdapter` — BLE interfaces for IDF/NimBLE backends
- `StubBleAdapter` — host/CI stub
- `BoundedEventBuffer` — capacity-limited staging before flash flush

On-target, replace the stub with an IDF BLE backend implementing the same traits and call the shared encounter-core → journal → sync crates.

## Toolchain

```bash
cargo install espup
espup install
. $HOME/export-esp.sh

cd firmware/esp32-c3 && cargo build --release
cd firmware/esp32-s3 && cargo build --release
```

Target triples commonly: `riscv32imc-esp-espidf` (C3), `xtensa-esp32s3-espidf` (S3).

## Flashing

```bash
espflash flash --monitor /dev/ttyUSB0 target/.../dragontrace-esp32c3
```

Provisioning: flash → confirm Running phase → NVS node identity → authorize pubkey on gateways.

## CI vs physical hardware

Host CI validates profile constants, buffers, app_init, and shared schema tests.
**Physical radio, NimBLE concurrent adv+scan, flash journal, and RF calibration require on-device testing and are not claimed by CI.**
