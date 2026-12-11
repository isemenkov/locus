# Change 065 Implementation Plan — Send the `GetSecret` reply as a struct

Change request: Gramdy cannot read its stored credentials from
`locus-secrets`. Listed in
[roadmap.md](../../roadmap.md#change-requests). Deferred from
[063](063-kde-decoration-echo.md#status).

## Findings this plan starts from

- Gramdy logs `secure storage unavailable: keychain error: Platform
  failure: DBus error: D-Bus argument type mismatch at position 0:
  expected Struct, found Path`.
- `org.freedesktop.secrets` on that session is owned by `locus-secrets`,
  and Gramdy's items are stored in it (`service` `com.gramdy.desktop`),
  so writing works and reading fails.
- `Item.GetSecret` (`crates/locus-secrets/src/service/item.rs`) returns a
  bare `WireSecret`. zbus serialises a struct return value as the message
  body itself, so the reply has four arguments, `oayays`, instead of one
  struct, `(oayays)`. The first argument is then the session path: the
  "found Path" of the error.
- Introspection still reports `(oayays)`, so it does not show the bug.
- The D-Bus tests decode the reply as a bare `WireSecret`, the same
  mistake in reverse, so they pass.
- `GetSecret` is the only method affected: `GetSecrets` returns a map,
  and no other method returns a single struct. Arguments
  (`SetSecret`, `CreateItem`) are decoded correctly.

## Scope recap

- `Item.GetSecret` replies with one `(oayays)` argument.
- Tests check the signature on the wire, not only a zbus round trip.

Out of scope: any other Secret Service behaviour, and the keyring file
format. Stored items are intact and need no migration.

## Sources of truth

- Secret Service API 0.2: `GetSecret (IN ObjectPath session, OUT Secret
  secret)`, where `Secret` is the struct `(oayays)`.
- `crates/locus-secrets/src/service/item.rs`,
  `crates/locus-secrets/tests/dbus.rs`.

## Decisions

| Decision | Proposal | Why |
|---|---|---|
| Reply type | Return `(WireSecret,)` | A one-element tuple makes the struct the single argument; no new types or dependencies |
| Comment at the return type | One line saying why the tuple is there | The tuple looks redundant and would be "simplified" away |
| Regression test | Assert the raw reply's body signature | A typed round trip hid the bug |
| Version bump | Patch, `0.7.2` → `0.7.3`, untagged | Bug fix; no config, IPC or event log change |

## Files created / modified

- `crates/locus-secrets/src/service/item.rs`.
- `crates/locus-secrets/tests/dbus.rs`.
- `docs/architecture/secrets.md`, `docs/architecture/testing.md`.
- `docs/roadmap.md`, `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock`.

## Phase A — Failing test

Check the signature of the `GetSecret` reply in `tests/dbus.rs` and see
it fail on the current code. Decode the reply as `(WireSecret,)` in the
two existing tests that read a secret.

## Phase B — Fix and docs

Return `(WireSecret,)`, then update the docs, changelog and version.

## Tests

- In the container: `cargo test -p locus-secrets`, then
  `cargo clippy -p locus-secrets --all-targets`.
- Full check left to CI.
- Hand check by the maintainer, after installing and restarting the
  session: `secret-tool store` then `secret-tool lookup` of a throwaway
  item prints its value (a libsecret client), and Gramdy starts signed in
  with no `secure storage unavailable` in its log.

## Definition of done

- The signature test fails before the fix and passes after it.
- `Cargo.toml` at `0.7.3`; `CHANGELOG.md` has `## [0.7.3] - <date>
  (untagged)` with a Fixed entry.
- `secrets.md`, `testing.md` and the roadmap row updated.

## Open risks to watch during implementation

- zbus may print a body signature with or without the outer parentheses.
  The test must tell `oayays` from `(oayays)`; seeing it fail first
  proves that it does.
- Gramdy may have written new items while it could not read the old ones.
  If it still starts signed out after the fix, signing in once should
  replace them.

## Deviations

| Plan | Done | Why |
|---|---|---|
| The test asserts the reply's body signature | It looks for the length-prefixed string `(oayays)` in the reply's raw header bytes | zbus parses `oayays` and `(oayays)` to the same `Signature`: an assertion on `body().signature()` passed on the unfixed code |
| Decoding as `(WireSecret,)` corrects the two existing tests | It does, but decides nothing: zbus decodes either form as either type | Only the raw check guards the fix |
| Two tests changed | The expected type of the refused `GetSecret` call changed as well | Same reply type |

## Status

Implemented 2026-12-11 (`0.7.3`, untagged), hand check pending. The
signature check failed before the fix (`oayays` on the wire) and passes
after it; the `locus-secrets` tests pass and clippy reports nothing for
the crate. The full check is left to CI.

Open: the maintainer's hand check with `secret-tool` and Gramdy.

Nothing deferred.
