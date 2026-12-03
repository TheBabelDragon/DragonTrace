# Dashboard transport (v0.1 milestone)

## Live mode

Authenticated **HTTP polling** of:

- `GET /api/v1/status` (public)
- `GET /api/v1/metrics` (Bearer required)
- `GET /api/v1/nodes` (Bearer required)
- `POST /api/v1/pair/begin` and `/pair/complete`

Poll interval: 3 seconds.

## WebSocket

`/api/v1/stream` is **not implemented** on the ESP32-S3 gateway in this milestone.
`dashboard/app.js` does not open a WebSocket.

## Pages vs device

- GitHub Pages serves the static UI only: https://thebabeldragon.github.io/DragonTrace/
- A green Pages deploy does **not** mean any ESP32 is online.
- HTTPS Pages cannot call HTTP device origins (mixed content).
- Live use requires a device-local HTTPS origin (or same-origin SoftAP served UI).
