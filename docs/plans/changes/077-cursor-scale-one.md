# Change 077 Implementation Plan — Cursor at scale 1

Change request: the cursor is too big on a scaled display; use scale 1
for it. Listed in [roadmap.md](../../roadmap.md#change-requests). Builds
on [compositor.md](../../architecture/compositor.md).

## Scope recap

The theme cursor is loaded at `XCURSOR_SIZE` x the display's scale. At
scale 1.4 that is 34 pixels, and Adwaita's nearest image is 36, half as
big again as the 24 at scale 1.

In scope: the cursor is `XCURSOR_SIZE` physical pixels (default 24) on
every display, whatever its scale: theme cursors, the built-in arrow and
cursors drawn by apps, also in captures and on the login and lock screens.
Drag icons keep the display's scale.

## Sources of truth

- `crates/locus-compositor/src/cursor.rs` (`Cursors::get`, `pixel_size`),
  `src/frame.rs` (`cursor_image`), `src/backend/elements.rs`
  (`cursor_elements`).
- `/usr/share/icons/Adwaita/cursors/default`: 24, 30, 36, 48, 72, 96.
- Smithay's `RescaleRenderElement`, to be read in the dev container.

## Decisions

| Decision | Proposal | Why |
| --- | --- | --- |
| Theme cursors | Loaded at `XCURSOR_SIZE` pixels, drawn one image pixel per display pixel | What was asked; also sharp, with no resampling |
| Cursors drawn by apps | Drawn at 1 / the display's scale around the hotspot | Else the cursor grows when it enters such an app |
| Setting | None; `XCURSOR_SIZE` still makes it bigger | One rule, no config change |
| Version | minor, `0.9.2` → `0.10.0` (untagged), **Breaking:** | The default cursor size on scaled displays changes. After change 076 |

## Files created / modified

- `crates/locus-compositor/src/cursor.rs`, `src/frame.rs`,
  `src/backend/elements.rs`
- `docs/architecture/compositor.md`, `docs/roadmap.md`, `CHANGELOG.md`,
  `Cargo.toml`, `Cargo.lock` (version)

## Phase A — Theme cursors

`Cursors::get` no longer takes a scale; image size and hotspot are used as
physical pixels.

## Phase B — Cursors drawn by apps

Their surface tree is scaled by 1 / the display's scale; the hotspot too.

## Tests

- Unit tests in `cursor.rs`: the 24 pixel image and the plain arrow at any
  scale. They replace the ones that expect bigger images.
- A test of the drawn size and hotspot at scales 1, 1.4 and 2, for a theme
  cursor and an app's.
- Tests and clippy of `locus-compositor` in the dev container.
- By hand, by the maintainer, at scale 1.4: same size over the desktop, a
  terminal and a browser; clicks land at the tip.

## Definition of done

- Phases A and B landed; the tests above pass, the full check is left to
  CI.
- `Cargo.toml` at `0.10.0`; `CHANGELOG.md` has its `(untagged)` section.
  `compositor.md` updated; roadmap row and Status filled.

## Open risks to watch during implementation

- **Hardware cursor plane.** A rescaled app cursor may no longer qualify
  for it and be composited instead.
- **Dense displays.** At scale 2 the cursor looks half as big as before;
  `XCURSOR_SIZE` is the way to enlarge it.
- **Apps with their own cursors** draw them for the display's scale, so
  shrinking them resamples the image.

## Deviations

| Planned | Implemented | Why |
| --- | --- | --- |
| Drawn size and hotspot tested for a theme cursor and an app's | The size at seven scales on a stand-in element through the shared scaling; an app's hotspot on the headless backend | The real elements need a GPU renderer; the hand check covers them |

## Status

Implemented on 2026-12-25 (`0.10.0`, tag due: breaking). The listed
automatic tests pass; the full check is left to CI. The hand check by the
maintainer is pending.

| Deferred | Why | Where it would go |
| --- | --- | --- |
| A cursor size or scale setting | `XCURSOR_SIZE` covers it | Own change, on request |
