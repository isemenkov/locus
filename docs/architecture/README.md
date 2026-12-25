# Locus — Architecture

How Locus is built, kept in sync as code lands: each change updates the
files it touches (see [process](../process.md)). Product background:
[design chat](../research/design-chat.txt) (feature decisions),
[HCI evaluation](../research/hci-evaluation.md) (risks),
[crate research](../research/architecture-blueprint.md) (dependency stack).

Structural model borrowed from `~/code/morphly` (Go): one shared
domain-model package, stage packages that never import each other, one
composition root that alone wires them, data-driven rules that carry their
own test examples, and loud validation at load time. Here it is upgraded to
idiomatic Rust: crate boundaries make the dependency DAG a compile error
rather than a convention, the window-management core is pure and
side-effect-free (functional core / imperative shell), and Smithay is
quarantined in one adapter crate.

## Contents

Read in this order; each file stands alone.

| File | Covers |
| --- | --- |
| [scope.md](scope.md) | Product decisions the architecture must serve |
| [workspace.md](workspace.md) | Repository layout, crates, dependency DAG, workspace-wide settings |
| [core.md](core.md) | `locus-core`: IDs, geometry, window props, actions, clock |
| [layout.md](layout.md) | `locus-layout`: Scroll, Stack, Grid, overlay and scratchpad placement |
| [rules.md](rules.md) | `locus-rules`: matchers, compiled rule set, examples |
| [wm.md](wm.md) | `locus-wm`: state machine, events, effects, workspaces, scratchpads, outputs |
| [animation.md](animation.md) | `locus-anim`: easing, retargeting, animation sets |
| [config.md](config.md) | `locus-config` and the user config crate |
| [compositor.md](compositor.md) | `locus-compositor`: event loop, backends, protocols, input, effect executor |
| [render.md](render.md) | `locus-render`: draw plan, GLES elements, damage |
| [ipc.md](ipc.md) | `locus-ipc` and `locusctl` |
| [bar.md](bar.md) | `locus-bar`: engine, widgets, providers, transport |
| [wallpaper.md](wallpaper.md) | `locus-wallpaper`: per-workspace images |
| [polkit.md](polkit.md) | `locus-polkit`: polkit authentication agent; `locus-prompt`, the shared password card |
| [secrets.md](secrets.md) | `locus-secrets`: Secret Service, encrypted keyrings, unlock prompt |
| [greeter.md](greeter.md) | `locus-greeter`: login screen under greetd, greeter mode of the compositor |
| [lock.md](lock.md) | `locus-lock`: lock screen, the PAM check process |
| [diagnostics.md](diagnostics.md) | Errors, logging, diagnostics |
| [testing.md](testing.md) | Testing strategy per crate |
| [morphly-map.md](morphly-map.md) | Morphly → Locus pattern map |
| [deferred.md](deferred.md) | Deferred and open items |

## Old section numbers

Until change 002 this was one file, `docs/ARCHITECTURE.md`, and plans and
commits cite its sections as `§N` or "section N":

| Old | File | Old | File |
| --- | --- | --- | --- |
| §1 | [scope.md](scope.md) | §10 | [render.md](render.md) |
| §2 | [workspace.md](workspace.md) | §11 | [ipc.md](ipc.md) |
| §3 | [core.md](core.md) | §12 | [bar.md](bar.md) |
| §4 | [layout.md](layout.md) | §12a | [wallpaper.md](wallpaper.md) |
| §5 | [rules.md](rules.md) | §13 | [diagnostics.md](diagnostics.md) |
| §6 | [wm.md](wm.md) | §14 | [testing.md](testing.md) |
| §7 | [animation.md](animation.md) | §15 | [morphly-map.md](morphly-map.md) |
| §8 | [config.md](config.md) | §16 | [deferred.md](deferred.md) |
| §9 | [compositor.md](compositor.md) | §17 | [roadmap](../roadmap.md) (build order), [process](../process.md) |
