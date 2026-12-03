# DragonTrace Firmware (ESP-IDF v0.1)

| Crate | Role |
|-------|------|
| `dragontrace-fw` | Shared runtime, BLE/NVS/journal traits, gateway API logic |
| `esp32-c3` | Field node (16 open / 32 journal, initiates sync) |
| `esp32-s3` | Gateway (64 open / 256 journal, accepts sync, phone API) |

## Host vs target vs physical

| Layer | Command | Meaning |
|-------|---------|---------|
| Host CI | `cargo test --manifest-path firmware/...` | Logic + host stubs |
| Target compile | `cargo build --target … --features esp-idf` | Cross-compile with ESP-IDF |
| Physical | flash + serial + RF on boards | Only this validates BLE/NVS/Wi‑Fi |

Host tests are **not** hardware validation.

## Feature flags

```bash
cargo test --manifest-path firmware/dragontrace-fw/Cargo.toml
cargo test --manifest-path firmware/esp32-c3/Cargo.toml
cargo test --manifest-path firmware/esp32-s3/Cargo.toml

. $HOME/export-esp.sh
cd firmware/esp32-c3
cargo build --release --target riscv32imc-esp-espidf --no-default-features --features esp-idf
espflash flash --monitor target/riscv32imc-esp-espidf/release/dragontrace-esp32c3

cd firmware/esp32-s3
cargo build --release --target xtensa-esp32s3-espidf --no-default-features --features esp-idf
espflash flash --monitor target/xtensa-esp32s3-espidf/release/dragontrace-esp32s3
```

C3 defaults to duty-cycled advertise/scan. Concurrent mode is negotiated at runtime.

## S3 phone gateway

- Wi‑Fi STA (+ optional AP provisioning)
- API: `GET /api/v1/status`, `GET /api/v1/metrics`, `GET /api/v1/nodes`, pairing + WebSocket `/api/v1/stream`
- Aggregate metrics only; first-pairing code → short-lived session
- Local dashboard on device; same static UI on GitHub Pages

### Pages ↔ local device

HTTPS Pages cannot freely fetch an HTTP LAN gateway (mixed content). Use local mode on the same Wi‑Fi, or a trusted HTTPS reverse proxy / VPN. Never expose the ESP API to the public internet.

## Privacy

Fail closed on identity/journal integrity errors. No permanent third-party BLE MAC storage. Encounter tokens are ephemeral and independent of Ed25519 node identity.
