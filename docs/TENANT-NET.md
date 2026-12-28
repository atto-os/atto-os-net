# Tenant Net Contract

`attos-net` gives each tenant a bounded frame network. The contract is
fail-closed everywhere: nothing wraps, nothing silently truncates.

## Frame

A `Frame<N>` owns a fixed `[u8; N]` payload plus a `len` byte count.
Construction from a slice rejects any input longer than `N` — oversize
frames never fit, they fail.

## FrameRing (per tenant)

- **Capacity**: `CAP = 8` slots. A full ring rejects with `SendError::Full`;
  the oldest frame is *never* overwritten (reject, not wrap).
- **MTU**: each ring is built with an MTU in `[1, MAX_MTU]`
  (`MAX_MTU = 1500`). `mtu == 0` or `mtu > MAX_MTU` fails ring
  construction. A frame longer than the tenant MTU is rejected at send
  with `SendError::OverMtu`; a frame of exactly `mtu` bytes is allowed.
- **FIFO**: drains return frames in send order. `recv` on an empty ring
  is `RecvError::Empty`, never a zeroed placeholder.
- **Isolation**: rings are per-tenant; sending on one tenant's ring
  never affects another's.

## Checksum

`fletcher16` is the mod-255 pair-sum variant: `c1 += b` and `c2 += c1`
each fold at 255 by subtraction. Empty input checksums to 0. Golden
vectors are pinned in tests; note the fold subtlety — `c2` keeps
accumulated weight even when `c1` wraps to zero.

## Status

Model checks only, not implementation proofs. Zero external
dependencies; `cargo test` runs fully offline.