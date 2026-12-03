# Threat Model

## Assets

- Integrity of the encounter journal
- Confidentiality of node private keys
- Unlinkability of successive encounter tokens for the same physical radio
- Availability of authorized infrastructure nodes

## Adversaries

| Adversary | Capability | Mitigations |
|---|---|---|
| Passive radio observer | Records advertisements | Rotating tokens; no permanent ID in payload |
| Malicious peer node | Forged sync messages | Ed25519 signatures + authorization registry + nonce replay window |
| Compromised single node | Local journal access | Ephemeral tokens only; retention limits exposure |
| Journal tampering | Modify or reorder events | Hash chain; `verify_integrity` fails on break |
| Replay of old sync | Re-inject messages | Nonce set + message freshness bound |

## Non-goals (v0.1)

- Global passive adversary correlating RSSI + location side channels
- Formal anonymity-set proofs
- Resistance to a fully compromised operator with external identification oracles

## Residual risks

- RSSI leaks coarse proximity (documented in proximity bands)
- Clock skew affects timeouts (simulator injects skew)
- Physical device compromise is out of scope for host CI
