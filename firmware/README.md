# DragonTrace Firmware

| Board | Role | Target |
|-------|------|--------|
| ESP32-C3 | Field node | `riscv32imc-esp-espidf` |
| ESP32-S3 | Gateway | `xtensa-esp32s3-espidf` |

## Features

| Feature | Meaning |
|---------|---------|
| `host` (default) | CI adapters only. **Not hardware.** |
| `esp-idf` | NVS identity (EspTrng), SPIFFS journal, NimBLE GAP host, S3 Wi-Fi/HTTP |

## Host CI

```bash
cd firmware/esp32-c3 && cargo test
cd firmware/esp32-s3 && cargo test
```

## Target build

```bash
cargo install espup && espup install --targets esp32c3,esp32s3
. $HOME/export-esp.sh

export DRAGONTRACE_AP_PASSWORD='your-softap-password-min-8'

cd firmware/esp32-c3
cargo build -Zbuild-std=std,panic_abort --release \
  --no-default-features --features esp-idf --target riscv32imc-esp-espidf

cd ../esp32-s3
cargo build -Zbuild-std=std,panic_abort --release \
  --no-default-features --features esp-idf --target xtensa-esp32s3-espidf
```

## GitHub Pages dashboard

- **URL:** https://thebabeldragon.github.io/DragonTrace/
- Confirm under Settings → Pages after `.github/workflows/pages-dashboard.yml` runs.
- Pages is **static only** — a green deploy does not mean an ESP32 is online.
- Live mode: device-local HTTPS origin + pairing. Mixed content blocks Pages HTTPS → device HTTP.
- SoftAP SSID `DragonTrace-GW` requires `DRAGONTRACE_AP_PASSWORD` (≥ 8) at build time.

## Validation levels

1. **Host CI** — unit tests, simulator, dashboard greps
2. **ESP-IDF compile** — target triples with `esp-idf` feature
3. **Physical board** — flash, RF, Wi-Fi pairing (not claimed until executed)

## Privacy

Ephemeral encounter tokens; no permanent third-party MACs; aggregate phone metrics only; fail closed on identity/journal failure.
