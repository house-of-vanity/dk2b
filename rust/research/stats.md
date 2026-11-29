# Selective calculation port verification

The existing dashboard's `computeNetWorth` was extracted from
`dota2-tracker-dashboard/gsi-server/server.js` into `rust/reference/stats/index.js`.
Its captured `itemCostCache` became an explicit argument; the calculation is otherwise unchanged.
The JS reference remains a development-only oracle, not a runtime dependency.

Rust Anything generated `rust/stats-rs` as a temporary N-API verification crate.
The native app can include `rust/stats-rs/src/port.rs` directly; that file depends
only on `serde_json`, contains no unsafe code, and does not load Node.

## Verified 2026-11-28

- `record --inputs rust/reference/stats/inputs.jsonl`: 95 cases, 11 error cases;
  executed 17/17 original lines (100%). Fixtures include carried/backpack/stash/neutral
  entries, duplicate items, charges, unknown prices, absent player/items, malformed names.
- `diff`: 95/95 match, without tolerances or known differences.
- `gate --json`: passed all 15 checks, including fmt, clippy, tests, build, API and behavior.
- Two port unit tests, four assertions.
- `bench`: JS 1528 ns/call, N-API Rust 1991 ns/call, 1.3x slower including binding overhead.
  This is a behavior migration, not a speed optimization. The application calls the
  pure Rust function directly, without the benchmark's JS/native crossing.

The Rust Anything generated `src/lib.rs` serializer used the redundant expression
`w.f64(f64::from(*out))` for its `f64` return. Rust 1.100 clippy rejects that expression.
The verification wrapper has the semantics-preserving correction `w.f64(*out)`;
regenerating wrappers with `refresh` may require applying that correction again.
The port and recording were not changed to weaken validation.

## Sources

- Original local JS server, function `computeNetWorth`, as extracted in the reference.
- [ECMAScript own-property key ordering](https://tc39.es/ecma262/#sec-ordinaryownpropertykeys):
  numeric keys precede other string keys; the Rust port preserves this accumulation order.
- [serde_json Value](https://docs.rs/serde_json/latest/serde_json/enum.Value.html):
  structured packets and cost dictionaries; generated verification Cargo enables `preserve_order`.

The port retains the source's estimate: gold plus catalog item prices. It does not
claim an authoritative game net worth, and an empty catalog gives gold only.
