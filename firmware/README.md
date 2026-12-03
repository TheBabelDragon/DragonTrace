# DragonTrace Firmware (ESP-IDF v0.1)

Shared runtime: `dragontrace-fw`  
Targets: `esp32-c3` (field), `esp32-s3` (gateway)

## Host vs target

| Layer | Host (`cargo test`) | Target (`--features esp-idf`) |
|-------|---------------------|--------------------------------|
| BLE | `HostBleAdapter` stub | NimBLE via ESP-IDF (adapter hooks) |
| RNG | OS CSPRNG | `esp_fill_random` TRNG |
| Identity | Memory / host NVS shim | NVS `dragontrace/node_seed` |
| Journal | Memory or file JSONL | SPIFFS/LittleFS + TraceJournal |
| CI | Required green | Optional; needs `espup` |

**Do not treat host tests as physical BLE/flash validation.**

## Profiles

| | ESP32-C3 field | ESP32-S3 gateway |
|--|----------------|------------------|
| Open encounters | 16 | 64 |
| Journal buffer | 32 | 256 |
| Accepts sync | no | yes |
| Initiates sync | yes | yes |
| Schema | shared v2 | shared v2 |

## Toolchain (real targets)

```bash
cargo install espup ldproxy espflash
espup install
. $HOME/export-esp.sh
```

### ESP32-C3

```bash
cd firmware/esp32-c3
cargo build --release --target riscv32imc-esp-espidf --features esp-idf
espflash flash --monitor target/riscv32imc-esp-espidf/release/dragontrace-esp32c3
```

### ESP32-S3

```bash
cd firmware/esp32-s3
cargo build --release --target xtensa-esp32s3-espidf --features esp-idf
espflash flash --monitor target/xtensa-esp32s3-espidf/release/dragontrace-esp32s3
```

## Host scaffold tests

```bash
cargo test --manifest-path firmware/dragontrace-fw/Cargo.toml
cargo test --manifest-path firmware/esp32-c3/Cargo.toml
cargo test --manifest-path firmware/esp32-s3/Cargo.toml
```

## Physical bring-up (not complete until hardware is used)

1. C3 boots and initializes identity.
2. S3 boots and initializes gateway services.
3. C3 advertises; S3 observes.
4. S3 advertises; C3 observes.
5. Three-node C3 ↔ S3 ↔ C3 encounter flow.
6. Sync, journal persistence, reboot recovery, token expiration.

## Privacy

- No permanent third-party BLE MAC storage.
- Encounter tokens ephemeral; independent of Ed25519 node identity.
- Fail closed on identity or journal integrity failure.
- Do not log private keys or raw tokens.
