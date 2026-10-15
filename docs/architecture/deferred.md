# Deferred / open

| Item | Reason | Revisit when |
| --- | --- | --- |
| Runtime config file + hot reload (KDL) | Compiled config is the chosen model | Rebuild loop measurably slows daily tweaking |
| `wgpu` renderer | GLES is enough for 2D; wgpu adds memory/overhead | GLES limits a needed effect, or portability matters |
| Sticky windows | Liked in discussion, conflicts with strict per-workspace ownership | After scratchpads land; define as "pinned overlay" or drop |
| Overview / bird's-eye mode | "Maybe later" | After Grid layout is stable |
| Floating anything beyond dialogs | Product decision (no-floating) | Never by default; a rule-gated escape hatch only if a real app breaks |
| Drag-and-drop between tiles | HCI blind spot; needs pointer-grab design | With pointer/gesture work in Phase 4 |
| Session state persistence | Product decision (stateless) | Never by default |
| System GUI: volume, microphone and calendar panels, OSD, notifications | The bar has tray menus only; needs a 2D widget layer first | Per phase in [system-gui-review.md](../research/system-gui-review.md#direction), one change plan each |
