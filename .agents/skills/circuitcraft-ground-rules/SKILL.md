---
name: circuitcraft-ground-rules
description: Clean-room, licence and never-crash rules every CircuitCraft code change must follow.
---

# Ground rules

**Clean room**
- Never run or inspect Proteus or other commercial EDA tools; never copy their
  files, libraries, symbols, icons, help text or behaviour.
- Name things in our own vocabulary (`sim.run_tran`, not vendor names).

**Licences**
- Our code: `MIT OR Apache-2.0`. Do not read or copy GPL/LGPL/AGPL code.
- ngspice and permissive crates may be *executed* for reference numbers only.
- After touching dependencies: `cargo xtask licences` then commit the updated
  `THIRD-PARTY-LICENSES.txt`.

**Never crash**
- No `unwrap/expect/panic!/todo!/unreachable!`, no `a[i]` outside tests; use
  `get`, iterators, `split_at`, `checked_*`.
- Unsupported → `Err("not yet supported: …")`.
- Bound every input: sizes, counts, string lengths, finite numbers.
- Every crash fix adds a regression test with the hostile input.

**Colours**
- No Claude/Anthropic brand colours anywhere: no orange, terracotta, tan or
  warm cream/beige tones in themes, icons, plots, exports or the web page.
  Take colours from `crates/ui-egui/src/theme.rs`; `cargo xtask colours`
  must pass.

**Determinism**
- No global mutable state; no time- or hash-order-dependent results
  (use `BTreeMap`, explicit seeds).

Before finishing: `cargo xtask ci`.
