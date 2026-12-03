# DragonTrace Firmware

Shared runtime (`dragontrace-fw`) plus board packages:

| Board | Role | Target triple |
|-------|------|---------------|
| ESP32-C3 | Field node | `riscv32imc-esp-espidf` |
| ESP32-S3 | Gateway | `xtensa-esp32s3-espidf` |

## Feature matrix

| Feature | Meaning |
|---------|---------|
| `host` (default) | Deterministic adapters for CI. **Not hardware.** |
| `esp-idf` | Real ESP-IDF adapters: NimBLE, NVS, SPIFFS journal, Wi-Fi/HTTP on S3. |

Never enable `host` and `esp-idf` together for a production image.

## Host tests (CI)

```bash
cd firmware/esp32-c3 && cargo test
cd firmware/esp32-s3 && cargo test
```

These prove state machines, profiles, gateway control-plane logic, and privacy
boundaries. They do **not** prove RF, NVS durability, or Wi-Fi.

## ESP-IDF target build

Requires [espup](https://github.com/esp-rs/espup) and ESP-IDF 5.x:

```bash
cargo install espup
espup install --targets esp32c3,esp32s3
. $HOME/export-esp.sh

cd firmware/esp32-c3
cargo build -Zbuild-std=std,panic_abort --release --no-default-features --features esp-idf --target riscv32imc-esp-espidf

cd ../esp32-s3
cargo build -Zbuild-std=std,panic_abort --release --no-default-features --features esp-idf --target xtensa-esp32s3-espidf
```

### Flash / monitor (physical boards only)

```bash
espflash flash --monitor target/riscv32imc-esp-espidf/release/dragontrace-esp32c3
espflash flash --monitor target/xtensa-esp32s3-espidf/release/dragontrace-esp32s3
```

## Adapters

| Component | Host | Target (`esp-idf`) |
|-----------|------|--------------------|
| BLE | `HostBleAdapter` | `EspBleAdapter` (NimBLE + duty cycle) |
| Identity | `MemoryIdentityStore` | `NvsIdentityStore` (NVS + HW RNG) |
| Journal | `MemoryJournalBackend` | `FileJournalBackend` (`/spiffs/...`) |
| Gateway | In-process API tests | Wi-Fi + HTTP `/api/v1/*` on S3 |

## Privacy

- No permanent third-party BLE MAC storage
- Ephemeral encounter tokens, independent of node identity
- Aggregate metrics only on the phone API
- Fail closed on identity or journal integrity failure

## Validation levels

1. **Host CI** — unit/integration tests, simulator, dashboard static checks
2. **ESP-IDF compile** — target triples build with `esp-idf` feature
3. **Physical** — flash, RF, Wi-Fi, pairing on real C3/S3 boards (not claimed until done)
