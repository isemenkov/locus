# Product scope (what the architecture must serve)

Decisions already made in the design discussion, restated as constraints:

| Area | Decision |
| --- | --- |
| Tiling | Strict. Regular toplevels never float. Only dialogs/transients float, as centered overlays. |
| Layouts | `Scroll` (default), `Stack`, `Grid`. Fullscreen is not a layout (merged into Stack); client-requested fullscreen (`set_fullscreen`) is a window state that covers the output, bar included, until it ends. Per-workspace; cycle + direct select; switching keeps order and focus. |
| Scroll track | Horizontal 1D. Windows always full height (no vertical resize). Default width = full output width, horizontally resizable. New windows append at the end. Manual reorder. Hard stops at both ends. Closing a middle window slides neighbours together. |
| Workspaces | Configurable count, exist when empty, numbered + optional label/icon. Each remembers layout, scroll position, window order, focus. |
| Multi-monitor | Independent workspace pool per output. Windows movable between outputs. Output focus is its own shortcut. |
| Scratchpads | Multiple, named, each with its own shortcut. Fullscreen overlay, always on top, slides down. Global or per-output. Shown in the bar as closed/open/urgent indicators. |
| Navigation | Focus next at the end of the track does nothing (no wrap). |
| Bar | First-class navigator. Native Rust core widgets (workspaces + minimap + scratchpad indicators, layout, title, tray, volume, battery, network, clock, MPRIS) + custom script/IPC widgets. Qtile-style decorations (powerline, pills). Font stacks with fallbacks, per-widget overrides. Tray context menus (`com.canonical.dbusmenu`) drawn by the bar in popups of its layer surface. |
| Config | dwl-style: Rust code compiled into the binary. |
| State | Stateless across restarts; full workspace memory within a session. |
| Visuals | Configurable gaps, borders, rounded corners, colours (manual or system theme). Short functional animations (100–200 ms). |
| Login | greetd logs users in; Locus draws its login screen and holds no privilege. A login screen that fails falls back to a text login. On by default with the Arch package, unless another display manager is enabled. |
| Lock screen | Locus's own, checked by PAM as the user, no privilege. It locks only once the password check works, and only an accepted password unlocks. Other `ext-session-lock-v1` lockers keep working. |
| IPC | Socket API + `locusctl` CLI; bar and scripts are clients. |

The HCI evaluation flags "stateless vs. deep memory" as a contradiction. The
architecture resolves it explicitly: memory lives in the in-process `State`
for the session's lifetime; nothing is persisted to disk; after restart,
autostart + window rules rebuild placement. No hidden state file.
