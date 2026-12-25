# OrbitEscrow — milestone escrow for cross-border freelance work, on Stellar

Client funds a milestone escrow up front in a Stellar asset (XLM SAC or a
USDC SAC); each milestone releases to the freelancer on client approval
(minus a capped platform fee), or refunds to the client in full once its
deadline ledger has passed. Deadlines are ledger sequences, never
wall-clock time. There is no admin key: after `initialize`, no function can
redirect milestone funds to anyone but the freelancer (release), the client
(refund), or the fee recipient (capped fee).

Status: real Soroban contract + local sandbox tests + reproducible wasm,
deployed and exercised on Stellar testnet (proof below).

## Contract surface (`orbit-escrow/src/lib.rs`)

- `initialize(client, freelancer, token, fee_recipient, fee_bps, amounts, deadlines)`
  — once only; client authorization required before any storage write;
  parties must differ; `fee_bps <= 1000` (10% hard cap, rejected above,
  never clamped); 1–12 milestones; each amount >= 10,000 stroops; every
  deadline is a ledger sequence strictly greater than the current ledger
  sequence (zero, past, and equal-to-current deadlines refuse coded).
- `fund(actor)` — client only, auth required; `Funded=true` is written
  before the token transfer (a failed transfer rolls the whole
  invocation back, leaving the escrow unfunded for retry); transfers the
  exact total into the contract; double-fund rejected.
- `submit(actor, idx)` — freelancer only; marks a pending milestone delivered.
- `release(actor, idx) -> (payout, fee)` — client only, submitted
  milestones only; state settles before transfers, so a milestone can
  never pay twice; `fee = floor(amount * fee_bps / 10_000)`,
  `payout + fee == amount` exactly.
- `refund_expired(idx) -> amount` — permissionless after the deadline
  ledger; unreleased milestone refunds in full, no fee on refunds.
- Views: `client`, `freelancer`, `is_funded`, `total`, `locked`,
  `milestone`, `milestone_count`. Events: created/funded/submitted/
  released/refunded.

Amounts are integer stroops / smallest asset units. No floats anywhere.

## Build and test (local sandbox, no network, no keys)

Toolchain prerequisites (exact pins used for the fix1 rerun on
azure-d4, 2026-12-25): cargo 1.101.0 (6b5fa4792 2026-12-16), rustc
1.101.0 (4fe83d837 2026-12-22, host x86_64-unknown-linux-gnu, LLVM
23.1.8), installed targets wasm32-unknown-unknown, wasm32v1-none,
x86_64-unknown-linux-gnu; `Cargo.toml` requires soroban-sdk "22.0.0"
and `Cargo.lock` pins soroban-sdk 22.0.11 (soroban-env-host/common/
guest/macros 22.1.3, stellar-xdr 22.1.0). `Cargo.lock` sha256
59cee564b5abb1ca88bfb0e034faea6ee94f8b05083f024e85272889eba75e76;
`Cargo.toml` sha256
ce185064c827e160395eb462e030f9fd9aed5236a28b9e060e46b4180457e166.
A rerun needs that toolchain (or compatible) with the wasm32v1-none
target installed and registry access (or a vendored cache) for the
locked crates; `--locked` refuses any lock drift.

```sh
cd orbit-escrow
cargo test --locked
cargo build --locked --release --target wasm32v1-none
sha256sum target/wasm32v1-none/release/orbit_escrow.wasm
```

Verified 2026-12-25 on azure-d4 (fix1, rerun unchanged in fix2): 18/18 tests pass (release,
refund, fee cap, double release, unauthorized, state-machine guards,
plus initialize-requires-client-auth, deadline-strictly-future, and
fund-failed-transfer-rollback regressions). Test output
(`cargo test --locked`, full log) sha256
2ee1733207dd25bd8fb37843fed5068544f3fd417bb876fb7a074f9becdf60df.
Wasm: 20,562 bytes, sha256
`86a09a809b7fd10bbb5b577bc64e9112b2d30ddea5c3407c4cf0855dd2f88dce`,
identical after a full `cargo clean` rebuild under the command above.
The shipped `orbit-escrow/orbit_escrow.wasm` is that artifact.

## Auditor rerun without a preinstalled toolchain (fix2)

Three scripts under `scripts/` close the reaudit gap where the audit
host had no cargo:

```sh
scripts/bootstrap-toolchain.sh   # pinned rustup 1.29.4 (sha256-checked)
                                 # + toolchain 1.101.0 + wasm32v1-none,
                                 # job-local under ./.toolchain only,
                                 # idempotent, no system mutation
scripts/verify.sh                # cargo test --locked (18/18) + clean
                                 # wasm rebuild vs the 20,562-byte /
                                 # 86a09a80... pin; nonzero on mismatch
python3 scripts/verify-integrity.py
                                 # no-toolchain fallback: SHA256SUMS,
                                 # MANIFEST, wasm and Cargo.lock pins.
                                 # INTEGRITY-ONLY, not a test rerun.
```

Reaudit-host alternative: azure-d4 already carries the pinned
toolchain at `~/.cargo/bin` (cargo 1.101.0, rustc 1.101.0, rustup
1.29.4, targets wasm32-unknown-unknown / wasm32v1-none /
x86_64-unknown-linux-gnu); `export PATH="$HOME/.cargo/bin:$PATH"`
then `scripts/verify.sh` reruns there without bootstrapping.
`verify.sh` remaps `CARGO_HOME` to the canonical `/home/ash/.cargo`
for the wasm rebuild, because panic-location strings embed the
registry path and a job-local toolchain would otherwise rebuild a
larger wasm than the shipped pin (verified: unremapped job-local
rebuild 20,698 bytes; remapped, exact 20,562-byte pin).

## Testnet deployment proof (2026-12-25)

- Contract: `CBIY47FDZNUQOIMK4NHJKMGQTB55UK5CMBM6I3EIWGTJQDEKJB3RDJMD`
- Wasm upload tx: `759ab2214388dff6ee0b8600d8b12f6ed89b078b52724e32c6a40113b25cef29`
- Contract create tx: `f008eeb6a1b1533ccb13cfab3537400f3beeb80c9bc6e9325f633cb9daee710c`
- Demo (XLM SAC, two milestones, 2.5% fee): initialize
  `ca3241d3e879787f05a37f35ac5d3eddeee59fe690f8816e592d080f8d77c7e5`,
  fund `25238ef2f38e29bcfed2abc05ed9e0b2f1d97868d2f71a1b855bdc3c8b542878`,
  submit `92b85898cf596e39ea5a96195504e2123c8d05b1b7f3e5b9c0b69d6108b4eff1`,
  release `18405dc2445e4c8245f166815c9126940585ac913200ba2dd1436796ceb8d628`
  — all SUCCESS on testnet.
- Explorer: https://stellar.expert/explorer/testnet/contract/CBIY47FDZNUQOIMK4NHJKMGQTB55UK5CMBM6I3EIWGTJQDEKJB3RDJMD

## AI-use disclosure

This project was prepared with AI assistance. An AI agent (Muse) helped
research the hackathon, draft the concept and entry documents, and write
the Soroban contract and its tests. All design decisions, account
registration, deployment, and the final submission are made and reviewed
by the human entrant.

## License

MIT — see LICENSE.
