# Development

## Prerequisites

- Rust stable 1.75+
- `cargo`

## Build and test

```bash
cargo metadata --format-version 1
cargo check --workspace --all-targets
cargo test --workspace --all-features
```

## Simulator

```bash
cargo run -p dragontrace-simulator -- --nodes 3 --duration 15 --seed 7
```

## Hardware profiles

```bash
cargo test -p hardware-profile
cd firmware/esp32-c3 && cargo test
cd firmware/esp32-s3 && cargo test
```

Cross-hardware event compatibility is covered by `hardware-profile` tests.
Physical radio testing is out of scope for host CI.
