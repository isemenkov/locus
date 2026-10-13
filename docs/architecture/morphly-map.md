# Morphly → Locus pattern map

| morphly (Go) | Locus (Rust) | Upgrade |
| --- | --- | --- |
| `internal/core` shared model, no sibling deps | `locus-core` | Cargo makes a reverse dependency impossible, not just discouraged |
| Stages never import each other; only `pipeline` wires them | Pure crates + `locus` composition root | DAG enforced by the crate graph |
| `pipeline` orchestrator runs stages per request | `locus-compositor` runs `Event → wm::handle → Effects → frame` | Pure core returns effects instead of performing I/O |
| `cmd/*` thin binaries | `locus`, `locusctl`, `locus-bar`, `xtask` bins | Same |
| One `Config` struct, testable `LoadFrom` | `ValidConfig` newtype from `validate()` | Unvalidated config unrepresentable |
| `DomainError{Op, Code}` | per-crate `thiserror` enums with stable `code()` | Exhaustive matching on error kinds |
| Injectable `core.Clock` | `Clock` trait | Same, plus deterministic animation tests |
| Rules as data, validated at load, every rule ships examples replayed as tests | `locus-rules` with `RuleExample`, examples verified by `RuleSet::compile` in `cargo test` | Patterns compiled once, linear-time regex |
| Engine vs language data (`rules` vs `rulesuk`) | Engine crates vs config data (`default_config`, user crate) | Same split |
| Inverted-index rule prefilter | App-id bucket index in `RuleSet` | Same idea, scaled down |
| Byte offsets + `ReverseMap` discipline | `Logical`/`Physical` typed geometry | Unit mix-ups are compile errors |
| Versioned response envelope | `Envelope<T>{v, id}` + schema snapshots | Breaking changes visible in review |
| Frontend boundary lint (`eslint-plugin-boundaries`) | Crate visibility + `unreachable_pub` lint | Compiler-enforced |
| ARCHITECTURE.md + step plans with deferral tables | Same docs workflow ([process](../process.md)) | Same |

Not carried over: morphly's offline resource-build pipeline (mmap'd FST
artifacts) has no counterpart, since Locus has no large static datasets.
