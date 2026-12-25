# Algorithmic Backgrounds for a Wayland Lock Screen / Greeter

**Scope:** visual algorithm selection, Wayland protocol integration, rendering backend choice, power engineering, Rust ecosystem, and a compute-oriented maze deep dive. Audience: the author of a custom Rust tiling Wayland compositor with a from-scratch greeter/lock screen.

---

## Question

Which algorithmic, programming-inspired visual systems (in the spirit of classic X11 `xscreensaver` hacks, especially maze generation/solving) are best suited to be the dynamic background of a Wayland lock screen and greeter, and how should they be architected in Rust with modern GPU APIs so that they are beautiful, swappable at lock time, and essentially free in power and complexity?

---

## Executive Summary

1. **The maze family is the right anchor concept, and the X11 `maze` hack already tells you why.** The original hack cycles generate → pause → solve → pause, using three generators (randomized Kruskal via set-union, straight-wall, and a recursive backtracker) and a solver that visibly marks dead ends, "seen" dead ends, and enclosed regions. That generate/solve/rest cadence is a natural battery saver: it produces self-limiting episodes of animation separated by static rest periods.
2. **Use `ext-session-lock-v1` for the lock screen, and layer-shell (`background` layer, `exclusive_zone = -1`) only for the greeter's wallpaper surface.** Session lock is the only protocol that guarantees no secret content can flash; layer-shell is not security-relevant but is the standard hook for a greeter running under `greetd`.
3. **wgpu is the sweet spot.** Compute shaders for state evolution (cellular automata, reaction-diffusion, maze union-find), a trivial fragment pass for display, one device kept alive across engine swaps. Raw Vulkan buys nothing at lock-screen workloads; Cairo is a fine *fallback* for line-art mazes but cannot do the GPU-class simulations.
4. **Design every engine around "decays to stillness."** Frame callbacks re-armed only while animating; an idle ladder (full FPS → 10 FPS after ~5 min → static commit after convergence or ~15 min) reduces a lock screen from a continuous GPU load to occasional single-frame commits. All state lives on the GPU; the CPU never touches per-cell data after seeding.
5. **The `ScreensaverEngine` trait makes random selection at lock time trivial**, because the engine lives inside your lock/greeter client process, not the compositor. The compositor never restarts; you simply re-seed a new engine on the long-lived `wgpu::Device` when `ext_session_lock_v1::locked` arrives.

---

## Methodology

- **Search angles:** Wayland session-lock and layer-shell protocol specs; greeter ecosystem (`greetd`, `swaylock`, `swaylock-effects`, `waylock`); wgpu compute-shader precedents (Game of Life in wgpu/WebGPU); maze generation algorithms and the original `xscreensaver` maze implementation; reaction-diffusion (Gray-Scott) GPU implementations; Rust crate ecosystems (petgraph, noise-rs, wgpu); frame pacing via frame callbacks and `wp_presentation`.
- **Source types prioritized:** official protocol specifications (wayland.app), the Wayland Book, official crate docs (docs.rs), the actual `xscreensaver` man page, and practitioner write-ups with runnable code.
- **Limitations:** no formal GPU power measurements exist for "lock screen" workloads specifically; power-strategy numbers below are engineering guidance derived from wallpaper-engine measurements and Wayland frame-callback semantics, not a benchmark of your hardware. Fragment-vs-compute guidance is qualitative; you should profile on your target GPU. The emersion rendering-loop article was not readable at report time; frame-callback semantics were verified against the Wayland Book instead.

---

## Findings

## 1. Algorithmic & Programming Visual Concepts

The unifying design rule for a lock screen: **low average luminance, low contrast against the password field, no rapid global changes, no strobing.** Every concept below was chosen because it satisfies "mesmerizing but ignorable."

### 1.1 Maze growth + A* solve (the marquee concept)

**CS concept:** spanning trees of grid graphs. A perfect maze is a uniform or biased spanning tree; generators differ in *which* spanning tree distribution they sample. The recursive backtracker is a randomized DFS producing long, windy corridors; randomized Kruskal is union-find over edge shuffles; randomized Prim is a frontier expansion; Wilson's algorithm is loop-erased random walk and samples the *uniform* spanning tree (every maze equally likely).

**Visual:** corridors carve themselves across a dark field; then a solver head walks the maze, leaving a bright "live" trail and a dim stippled "dead" trail; when it reaches the exit, everything fades and a new maze seeds elsewhere. The original `xscreensaver` maze does exactly this with three selectable generators and a solver that even marks regions it can *see* are dead ends (straight-line visibility) and areas it has fully enclosed, in distinct colors.

**Why it works as a lock screen:** episodes are naturally finite (a maze completes, then the screen rests for seconds), the motion is slow and spatially local, and luminance stays low if walls are dim-on-dark. The generate/solve/rest cadence maps 1:1 onto the power-throttling ladder in Section 3.

### 1.2 Conway's Game of Life and Life-like variants

**CS concept:** a 2D cellular automaton, Turing-complete, O(N) per step, trivially parallel. Use sparse random seeds of known still lifes/oscillators (gliders, pulsars) or Brian's Brain for a more organic feel.

**Why it works:** zero CPU involvement on GPU, and you can force "interesting but bounded" behavior by seeding only stable or periodic patterns, letting gliders slowly cross the field. Drawback: unconstrained Life tends to die out or saturate; you need a curator (respawn gliders, or fade toward rest) to keep it alive without noise. It is the cheapest possible concept and a good default engine.

### 1.3 Gray-Scott reaction-diffusion

**CS concept:** a *continuous* cellular automaton, two coupled PDEs (auto-catalytic reaction + diffusion) integrated on a grid with ping-ponged floating-point textures. Two parameters (feed `F`, kill `K`) select wildly different pattern families: coral, mitosis, worms, labyrinths, spots. A full shader implementation fits in under ~100 lines of GLSL/WGSL.

**Why it works:** labyrinth and coral regimes are almost literally a slowly self-organizing maze, which suits your theme; patterns evolve on the order of seconds, never flicker, and the simulation can be stepped every 2nd–4th displayed frame with no visual cost. Cost: needs float textures and a fixed-step integrator; do it at reduced resolution (e.g., 1/2 screen) and upscale with bilinear filtering. A static rest state is reached naturally when the pattern saturates; you can then re-inoculate a seed once every few minutes.

### 1.4 Flow fields / curl-noise particle advection

**CS concept:** a divergence-free vector field derived from simplex noise gradients (curl noise); thousands of particles integrated with Euler/RK2 steps. Rendered as instanced points or line segments with additive blending and slow fade-out trails.

**Why it works:** the closest thing to "the system is alive" with zero discrete structure; at 3–5k particles on a 60 Hz budget the compute cost is negligible, and particles can be fully stateless on the GPU (position recomputed from seed + time) which makes pause/resume free. Keep particle speed low and trails dim; on idle, freeze the field's time parameter and commit one static frame.

### 1.5 Langton's Ant and turmites

**CS concept:** a 2-state, 2D Turing machine on a grid; after an initial chaotic phase (~10k steps) it builds a recurring "highway." Multiple ants ("turmites" with more states/colors) create interacting structures.

**Why it works:** extremely cheap (one atomic cell update per tick), visually satisfying because the emergent highway is a genuine surprise every run, and self-limiting: when all ants exit the field or the grid converges, the engine declares dormancy and the screen goes static. Perfect "second engine" because its compute shader is ~40 lines and its state is one R8 texture.

### 1.6 Sorting networks (bitonic sort) as geometry

**CS concept:** a bitonic sorter is a fixed, data-independent network of O(N log² N) compare-exchange stages; its wiring diagram is visually rhythmic (butterfly/Closer hierarchy). Animate elements flowing through the network, or render the network itself as a slowly panning circuit motif.

**Why it works:** the data-independent structure means every frame is a pure function of time, so pausing/stepping is trivial and the GPU load is one instanced draw. It reads as "computer science" instantly. Risk: it is the most abstract of the set; keep it dim and slow or use it as the greeter background where the user's attention is on the login field anyway.

### 1.7 Strange attractors (Lorenz / Thomas) as instanced trails

**CS concept:** a deterministic chaotic ODE integrated on the GPU, thousands of particles started at nearby initial points rendering the divergence (the "butterfly effect") as slowly separating trails. Thomas' cyclically symmetric attractor is the most "designed-looking."

**Why it works:** naturally low-luminance line art, endlessly non-repeating, and compute cost is trivial (one thread per particle). The particle set can live entirely in a storage buffer with vertex pulling, so CPU→GPU traffic is one seed upload.

**Ranking for your use case:** 1.1 (maze) as the hero engine, 1.3 (reaction-diffusion) as the closest "living maze" alternative, 1.2/1.5 as cheap default/second engines, 1.4/1.7 as ambient options, 1.6 as an accent/greeter option.

---

## 2. Wayland & Rendering Architecture

### 2.1 Protocol integration: three options compared

**A. `ext-session-lock-v1` (correct choice for the lock screen).**
This protocol exists precisely to let a privileged client "display arbitrary graphics while the session is locked." Key semantics from the spec, all of which shape your architecture:

- The client binds `ext_session_lock_manager_v1`, sends `lock`, and the compositor answers with `locked` or `finished`. On `locked`, the compositor must stop rendering normal clients and blank outputs; the `locked` event is only sent *after* a locked frame (from your surface or a compositor blank) is presented on **all** outputs, so no secret content can leak.
- You create one `ext_session_lock_surface_v1` per output via `get_lock_surface` (duplicate surfaces on one output are a `duplicate_output` protocol error). You must not attach a buffer before the first `configure`; the flow is `configure` → `ack_configure` → attach → commit. Committing before acking, or committing a null buffer, are protocol errors.
- **Screensaver rendering is explicitly endorsed:** the spec says the client "may use lock surfaces to display a screensaver, render a dialog to enter a password... or however else it sees fit." Your dynamic background is not a hack; it is the intended use.
- Unlock is `unlock_and_destroy()`, and a client that exits right after must follow with `wl_display.sync` to guarantee the server processed the unlock before the client dies. If your lock client crashes, the compositor must *not* unlock; the session can remain locked by design. This is why the engine should be defensive: never panic on the render thread, fall back to a solid dark commit if the GPU device is lost.
- Create lock surfaces immediately for all outputs and any later-arriving outputs; the compositor may wait briefly for your first frame before sending `locked`, so a fast first frame avoids an intermediate blank.

**B. Full-screen `xdg_shell` / plain surface.** Rejected for a lock screen: it has no security semantics, the compositor may still expose other content, and unlock coordination is undefined. Only acceptable for an unlocked "screensaver preview."

**C. `wlr-layer-shell` (correct choice for the greeter, or as a lock-screen fallback).** Layer-shell assigns surfaces to `background/bottom/top/overlay` layers with anchor, size, margin, exclusive zone, and keyboard-interactivity semantics. Two patterns:

- Greeter wallpaper: a `background`-layer surface anchored to all four edges with `exclusive_zone = -1` (the spec literally names "a wallpaper or lock screen" as the `-1` use case: stretch under/over panels). The interactive login widgets then live on a separate surface (layer `top`/`overlay` with `keyboard_interactivity = exclusive`), which is also the pattern real greeters use.
- On compositors without `ext-session-lock-v1`, layer-shell can approximate a lock screen, but it is **not** secure: any other client could also map an overlay. Use it only for the greeter phase (typically running as the compositor's greeter under `greetd`, which owns the seat before login), and switch to session-lock for the actual lock.

Recommended split: **greeter = layer-shell background + top UI (authenticated via greetd's IPC); lock = `ext-session-lock-v1` with one animated surface per output.** In your own compositor you control both sides, so implement session-lock in the compositor and run the greeter/lock as one client binary that can render either mode.

### 2.2 Rendering backend

**wgpu (recommended).**
- **Compute shaders (WGSL) for state, one fragment pass for display.** Cellular automata, Gray-Scott, turmites, attractor integration, and maze union-find all map to compute passes over storage textures/buffers; the display pass is a full-screen triangle sampling the state texture (or drawing instanced particles/lines with vertex pulling from a storage buffer). The WebGPU/wgpu Game of Life pattern is established: two state buffers, compute dispatch per step, render pass samples the latest.
- Compute vs fragment: for stateful simulations you need read-modify-write access to the whole grid, which means compute (fragment shaders cannot write arbitrary storage). A pure time-function visual (sorting network, static noise) can be a fragment shader only. Use compute when state must persist; fragment when the frame is `f(t)`.
- Portability: wgpu gives you Vulkan on Linux with GL/Metal fallbacks; if your compositor is Vulkan-based, sharing nothing is fine (separate `wgpu::Device` in the lock client), which keeps the lock client crash-isolated from the compositor.
- Alternative: raw Vulkan buys marginal latency control you do not need at lock-screen budgets, and costs weeks of unsafe plumbing. Cairo (CPU) is a legitimate *fallback* renderer for the line-art maze engine at ≤10 FPS, and it pairs well with `softbuffer`/shm buffers when a GPU is absent (VMs, old laptops), but it cannot run reaction-diffusion at interactive resolutions.

### 2.3 Frame pacing and state while locked

- **Pace with `wl_surface.frame` callbacks, never a timer.** Request a frame callback, and only render + attach + damage + commit when its `done` event arrives; then request the next one. The compositor thus controls your frame rate (it will stop sending callbacks if your surface is hidden) and you never render faster than the display refresh. Use the callback's millisecond timestamp for animation time. The Wayland Book's canonical loop is: destroy old callback → request new callback → render → attach → damage → commit.
- **Damage only what changed.** For grid-based engines you can damage the union of changed cells (or just full-surface damage; at 10 FPS it hardly matters). Full damage is correct but disables compositor-side partial recomposition; partial damage of the password area's neighborhood is a nice optimization later.
- **Stop the loop, don't throttle to zero:** when an engine declares dormancy (Section 3) or idle time exceeds the ladder's final stage, simply *do not request the next frame callback* and commit the final static buffer. The client then costs nothing (no dispatch work, no GPU submission) until the next `configure`, an input event, or a scheduled re-seed. If you want scheduled re-seeds, arm a new frame callback on a timer source in your event loop rather than busy-looping.
- **Optionally subscribe to `ext_idle_notify_v1`** (`get_idle_notification` with a timeout in ms, or `get_input_idle_notification` which ignores idle inhibitors): the compositor sends `idled`/`resumed` events. Inside your own compositor you could also just expose internal idle state, but using the public protocol keeps the lock client reusable on sway/Hyprland (both support it).
- **`wp_presentation` feedback** (if your compositor implements it) gives nanosecond presented timestamps, useful for measuring jitter in your engine's pacing during development, not needed in production.
- **Multi-output:** one lock surface per output; render each with its own engine instance (or one engine with per-output viewports). Keep a single `wgpu::Device`/queue shared by all output surfaces.

---

## 3. Performance & Power Efficiency

### 3.1 Complexity and footprint of the proposed engines

| Engine | Step complexity | State on GPU | Notes |
|---|---|---|---|
| Life / Brian's Brain | O(N) per step, N = cells | 1 byte/cell, ping-pong | ~16 MB for two 4K R8 buffers |
| Gray-Scott | O(N), 2 floats/cell | R16Float or R32Float ×2 fields ×2 buffers | ~66 MB at 4K fp32; halve sim resolution → ~8 MB and lossless-looking |
| Maze (backtracker) | O(N) total, amortized O(1)/step | 1 byte/cell (+ stack ≤ N) | CPU-friendly; GPU-friendly as frontier buffer |
| Maze (Kruskal on GPU) | O(N α(N)) with atomic union-find | 1 int/cell | Atomics on storage buffer |
| A* solve | O(E log V) worst | visited/cost map | Run 1–3 heap pops per frame for slow-motion solving |
| Langton's ant | O(1) per tick per ant | R8 texture | Self-terminating |
| Flow field (5k particles) | O(P) per step | 2 floats/particle | Stateless variant: 0 persistent bytes |
| Attractors (5k lines) | O(P) per step | 3 floats/particle | Storage buffer + vertex pulling |
| Bitonic sort (n elements) | O(n log² n) fixed stages | values + wire state | Pure function of time; cheapest to pause |

At 4K, *full-screen float simulation is the only meaningful memory consumer*; everything else is in the low single-digit MBs. The real cost driver is not memory but **wake-ups**: every frame costs a GPU submission, a page flip, and idle-exit power on both CPU and GPU.

### 3.2 The throttling ladder

1. **Active (unlock in progress or first 60 s):** 30–60 FPS via frame callbacks. Full-quality simulation step every displayed frame.
2. **Ambient (locked, first ~5 min):** 20–30 FPS, or step the simulation every 2nd–3rd presented frame and re-use the state between presentations. Reaction-diffusion and mazes look identical at 15 FPS.
3. **Idle (after ~5 min, from `ext_idle_notify_v1` or internal idle):** 10 FPS hard cap. Skip compute dispatches (step every Nth frame), reduce particle counts, dim the palette.
4. **Dormant:** engine declares `is_dormant()` (maze solved + rest period elapsed; Life population stagnant; ant highways left the field; Gray-Scott saturated) **or** after a hard cap (e.g., 15 min). Commit the final frame, stop requesting frame callbacks. Optionally capture the last state to a CPU buffer so a re-seed after resume can cross-fade from it.
5. **Screen off:** defer to your compositor's DPMS; your client should render nothing when outputs are disabled (no frame callbacks will arrive anyway on most compositors, which is exactly the intended behavior).

The xscreensaver maze's own timing is a good template: pre-delay 2 s, per-solve-step 5 ms (≈200 steps/s), post-delay 4 s, then regenerate. Scaled to a lock screen: 1–2 s of "thinking" pause between episodes reads as intentional, and the rest periods are free power-wise.

### 3.3 CPU↔GPU transfer discipline

- **Seed once, then never read back.** Upload the initial grid via one `queue.write_buffer` / staging-buffer copy at engine start. Simulation state lives in storage buffers/textures permanently; the CPU never sees per-cell data. Readbacks (e.g., for dormancy detection) should be of *reduced* data: e.g., a single `atomicAdd` counter of live cells per dispatch, read once per second into a 4-byte buffer.
- **Render from state directly:** use vertex pulling (storage buffer read in the vertex shader) for particles/lines so no vertex buffers are ever rewritten. For grid engines, the display pass samples the state texture; there is zero per-frame CPU→GPU traffic besides uniforms (a few hundred bytes).
- **Uniform updates:** one small uniform write per frame (time, seed, throttle level). Ring-buffer your uniforms if you keep multiple frames in flight.
- **Avoid `map_read` every frame** at all costs; it forces GPU→CPU sync and defeats the purpose.

---

## 4. Implementation Strategy (Rust)

### 4.1 Crate recommendations

| Purpose | Crate | Notes |
|---|---|---|
| Rendering/compute | `wgpu` | WGSL compute + render; docs.rs is current; use `naga` indirectly through wgpu |
| Wayland client | `wayland-client` + `wayland-protocols` (Smithay) | Typed bindings including `ext/session_lock/v1` |
| Greeter auth | `greetd_ipc` (or direct UNIX socket client) | If the greeter runs under greetd |
| Math | `glam` | SIMD vec/mat; enough for all 2D work here |
| Noise | `noise` (noise-rs) | Perlin/simplex/OpenSimplex, seeded; for curl-noise flow fields |
| RNG | `rand` + `rand_chacha` | ChaCha seeds reproducible per lock session (nice for debugging) |
| Graphs | `petgraph` (+ `petgraph-gen` for test graphs) | For A*/Dijkstra on the maze graph on CPU |
| GPU/CPU POD | `bytemuck` | Zero-cost buffer casts for uniforms/storage |
| Async/blocking | `pollster` | Block on wgpu's async device requests in a sync Wayland loop |
| Parallel CPU sim (fallback path) | `rayon` | Backtracker/Kruskal on CPU threads when no GPU |
| CPU framebuffer fallback | `softbuffer` | Draw into a shm buffer when wgpu unavailable |
| Event loop | your compositor's own loop, or `calloop` | Integrate Wayland FD + timers + frame callbacks |

### 4.2 Conceptual "Screensaver Engine" architecture

The crucial architectural fact: **the engine lives inside the lock/greeter client process.** The compositor never restarts and never knows engines exist; swapping happens inside the client whenever the lock session (re)starts, or on a runtime signal/config change.

```rust
pub trait ScreensaverEngine: Send {
    /// One-time GPU resource creation. ctx owns the long-lived Device/Queue.
    fn init(&mut self, ctx: &mut EngineCtx) -> Result<(), EngineError>;

    /// Output geometry changed (new monitor, mode switch, configure event).
    fn resize(&mut self, ctx: &mut EngineCtx, size: PhysicalSize, scale: i32);

    /// Advance simulation. `budget` is the wall-time slice for this frame
    /// (lets a CPU engine do "3 backtracker steps per frame" style pacing).
    /// Returns true if the frame needs re-presenting.
    fn step(&mut self, ctx: &mut EngineCtx, dt: Duration, budget: Duration) -> bool;

    /// Encode this frame's passes into the caller's encoder / render to target.
    fn render(&mut self, ctx: &mut EngineCtx, pass: &mut FrameCtx) -> Result<(), EngineError>;

    /// Power hook: engine says "I am visually finished / converged."
    fn is_dormant(&self) -> bool;

    /// Preferred execution model, so the harness can pick compute vs
    /// fragment-only vs CPU/shm fallback at engine selection time.
    fn backend(&self) -> BackendKind;      // Compute | FragmentOnly | Cpu

    /// Human name for logging and config files ("maze", "gray-scott", ...).
    fn name(&self) -> &'static str;
}
```

Supporting pieces:

- **`EngineCtx`**: `wgpu::Device`, `Queue`, a scratch buffer allocator, the current output size/scale, the throttle level, and a uniform ring. Engines never own the device, so **swapping engines never re-creates the GPU device** (device creation is the slow, fragile part).
- **Registry & selection:** `Vec<EngineFactory>` where a factory is `fn(&EngineCtx) -> Box<dyn ScreensaverEngine>`. At `locked` (or greeter start), pick by config ("maze"), weighted random ("auto"), or time-of-day hash. Because selection happens per lock session, "randomly selected at lock time without restarting the compositor" is automatic.
- **Failure isolation:** wrap `init`/`step` in `catch_unwind` (or a spawned task with a panic hook); on failure, fall back to a `SolidColorEngine` and log. Remember the session-lock contract: if your client dies, the session stays locked, so the fallback path is a security-relevant feature, not a nicety.
- **Cross-fade on swap:** keep the previous engine's last state texture alive for ~500 ms and blend in the display pass, so engine rotation is invisible.

---

## 5. The "Maze" Deep Dive: Three Ways to Make It Grow

All three produce a *perfect* maze (spanning tree) with continuous visual growth, then hand off to the same solver stage. Each maps differently onto compute vs CPU.

### Approach A — CPU recursive backtracker, paced like xscreensaver (the most "watchable")

Randomized DFS: maintain a stack, carve one corridor cell per animation step (or 2–3 per step at 60 Hz), so a 200×120 maze grows over ~10–15 seconds with the characteristic "snake" that occasionally collapses and re-emerges. Then solve with A*/DFS at ~200 steps/s, coloring the live path, stippled dead paths, and straight-line "skip" regions exactly like the classic hack.

- **Pros:** trivial to write (a `Vec<u8>` grid + `petgraph`-free DFS), deterministic pacing, cheap (O(N) total), the *most visually legible* growth: viewers can follow the head. Long corridors give the strongest "structure emerging" feeling of any generator.
- **Cons:** purely sequential; no GPU involvement. Not a problem at these sizes (24k cells), but it makes the CPU wake every frame.
- **Best when:** you want the authentic xscreensaver feel. Run it on the CPU engine path (`BackendKind::Cpu`), drawing via a small instanced quad pass or `softbuffer`.

### Approach B — GPU Kruskal with atomic union-find (the most dramatic flood)

Grid cells in a storage buffer of `u32` labels; wall list shuffled on GPU (or by CPU once). Each compute invocation picks a wall, checks the two endpoint labels, and performs an atomic compare-exchange union (a pointer-jumping union-find in WGSL). Every step removes hundreds of walls across the whole field simultaneously, so the maze appears as a **simultaneous multi-front melt** rather than a single snake.

- **Pros:** mesmerizing "frozen-glass shattering" growth; fully parallel; O(N α(N)); state is 4 bytes/cell. The multi-front character is visually distinct from every CPU generator and reads beautifully on large screens.
- **Cons:** atomic-heavy union-find in WGSL is fiddly (pointer doubling loops); the growth has less narrative (no single "head"). Wall-shuffle needs care to avoid bias.
- **Best when:** you want maximum GPU-native spectacle and already have compute infrastructure from the CA engines.

### Approach C — GPU Wilson's algorithm via parallel loop-erased walks (the most organic)

Wilson's algorithm: run a loop-erased random walk from any unvisited cell until it hits the visited set; the result is a uniform spanning tree (every possible maze equally likely). Naively sequential, but two parallelizable variants:

- **C1 (practical):** chunked parallel Wilson: K independent walkers run concurrently (each on its own thread/wg workgroup), each committing its loop-erased path with atomic flag cells. Not strictly uniform, but statistically close, and K=32 walkers on a 4K grid still finish in a few hundred GPU ticks.
- **C2 (alternative):** Aldous-Broder, which is embarrassingly parallel (random walkers from random starts, merge on contact) but has worse tail latency (cover time ~O(N log N)–O(N²)); visually it grows like many slow amoebas merging, which is also lovely.

- **Pros:** the *organic* winner: walks meander, erase their own loops (which itself is a beautiful animation: a highlighted path periodically "un-zips" its loops), and the uniform-tree guarantee means corridor-length statistics differ visibly from DFS mazes (shorter, branchier). Unzipping animation + A* solve afterwards is the most sophisticated-looking episode of the three.
- **Cons:** the most implementation effort; strict Wilson's is sequential, so you either accept C1's approximation or C2's tail.
- **Best when:** the maze is your hero engine and you want it to look "grown, not carved."

**Verdict:** implement **A first** (a weekend, and it defines your solver + rest cadence), then **B** as the GPU showcase. **C** is the connoisseur's choice; the loop-erasure unzipping is the single most beautiful maze animation available and pairs perfectly with a slow A* solve. For the "growing" effect specifically, A's single-snake growth is the most legible, B's flood is the most dramatic, and C's walks are the most organic; rotating among all three per lock session (they share the same grid/solver plumbing) is cheap once A exists.

---

## Source Notes

| Source | Credibility | Last updated |
|---|---|---|
| [Session lock protocol (ext-session-lock-v1), Wayland Explorer](https://wayland.app/protocols/ext-session-lock-v1) | 5/5 | - |
| [wlr layer shell protocol (unstable v1), Wayland Explorer](https://wayland.app/protocols/wlr-layer-shell-unstable-v1) | 5/5 | - |
| [Idle notify protocol (ext-idle-notify-v1), Wayland Explorer](https://wayland.app/protocols/ext-idle-notify-v1) | 5/5 | - |
| [Frame callbacks, The Wayland Book](https://wayland-book.com/surfaces-in-depth/frame-callbacks.html) | 4/5 | - |
| [ExtSessionLockV1, wayland-rs (Smithay) API docs](https://smithay.github.io/wayland-rs/wayland_protocols/ext/session_lock/v1/client/ext_session_lock_v1/struct.ExtSessionLockV1.html) | 4/5 | - |
| [maze(6x) man page, xscreensaver-data-extra (Debian)](https://manpages.debian.org/testing/xscreensaver-data-extra/maze.6x.en.html) | 4/5 | 2024-06 |
| [Maze generation algorithm, Wikipedia](https://en.wikipedia.org/wiki/Maze_generation_algorithm) | 4/5 | - |
| [Loop-erased random walk, Wikipedia](https://en.wikipedia.org/wiki/Loop-erased_random_walk) | 4/5 | - |
| [Maze Generation Algorithms: An Exploration, Professor-L](https://professor-l.github.io/mazes/) | 3/5 | - |
| [Wilson's Algorithm (implementations gist), Mike Bostock](https://gist.github.com/mbostock/11357811) | 4/5 | - |
| [Mitosis in the Gray-Scott model: shader-based chemical simulations, P. Couy](https://pierre-couy.dev/simulations/2024/09/gray-scott-shader.html) | 4/5 | 2024-09 |
| [Wgpu-Cellular-Automata (GPU Game of Life in wgpu), jawline](https://github.com/jawline/Wgpu-Cellular-Automata) | 3/5 | 2022-12 |
| [wgpu crate documentation, docs.rs](https://docs.rs/wgpu/latest/wgpu/) | 5/5 | - |
| [petgraph documentation, docs.rs](https://docs.rs/petgraph/latest/petgraph/) | 4/5 | - |
| [noise-rs: procedural noise library for Rust, GitHub](https://github.com/Razaekel/noise-rs) | 4/5 | - |
| [greetd manual, sourcehut](https://man.sr.ht/~kennylevinsen/greetd/) | 4/5 | - |
| [swaylock-effects (shader backgrounds for a session-lock client), GitHub](https://github.com/mortie/swaylock-effects) | 3/5 | - |
| [Bitonic sorter, Wikipedia](https://en.wikipedia.org/wiki/Bitonic_sorter) | 4/5 | - |
| [visual_astar_python (A* maze animation), GitHub](https://github.com/Dicklesworthstone/visual_astar_python) | 3/5 | - |
| [Performance of compute vs fragment shaders for deferred rendering, Computer Graphics SE](https://computergraphics.stackexchange.com/questions/9956/performance-of-compute-shaders-vs-fragment-shaders-for-deferred-rendering) | 3/5 | - |

**Conflicts and caveats.** Protocol pages are living specifications (ext-session-lock-v1 is still marked "testing phase" upstream, though it is the de-facto standard implemented by sway, Hyprland, KWin, niri, and others). Maze "generator X = algorithm Y" attributions vary between sources (the xscreensaver man page calls its three generators Kruskal/Prim/backtracker in one sentence and "sets/straight walls/random walk" in another); the section-1.1 framing follows the man page's own summary. Power claims are engineering inference from Wayland frame-callback semantics plus wallpaper-engine measurements, not benchmarks of your hardware.

---

## Open Questions

- **Does your compositor plan to implement `wp_presentation`?** Useful for verifying engine pacing, but optional.
- **Greeter under greetd or fully custom?** If the greeter is a compositor-internal module, you may bypass greetd IPC and call PAM directly; the rendering architecture is unchanged either way.
- **Multi-GPU / hybrid laptops:** should the lock client pin itself to the integrated GPU for power? wgpu exposes adapters; a policy decision is needed.
- **HDR outputs:** all concepts here assume SDR 8-bit; if your compositor supports HDR, engine palettes need a color-space-aware display pass.
- **Uniform-tree Wilson approximation (C1)**: how close to uniform must it be? For visuals it is irrelevant, but if you ever visualize the maze statistically, strict sequential Wilson is the reference.

---

## Recommendations / Next Steps

1. **Implement the session-lock plumbing first** (`configure`/`ack_configure`/commit dance, one surface per output, `unlock_and_destroy` + `wl_display.sync`), with a solid-color engine. This is the security-critical 20% that everything else hangs off.
2. **Build Approach A (CPU backtracker + A* solve) as engine #1**, copying the xscreensaver cadence (2 s pre-delay, ~200 solve-steps/s, 4 s post-delay). It defines the trait, the rest/solve/generate state machine, and the throttling ladder.
3. **Add the frame-callback render loop with the idle ladder** (30 → 20 → 10 FPS → dormant) and wire dormancy to `is_dormant()`; measure wake-ups with `powertop` before optimizing anything else.
4. **Then port to GPU**: Life/Gray-Scott compute engines share the ping-pong scaffolding, and Kruskal-union-find (Approach B) reuses it too.
5. **Keep a Cairo/`softbuffer` fallback engine** for GPU-less environments, selected via `BackendKind` at engine choice time.
6. **Log engine name + seed per lock session** (reproducible via `rand_chacha` seeds) so a beautiful randomly-selected configuration can be pinned later in config.