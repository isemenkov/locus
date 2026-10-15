# Architecting the Locus System GUI: A Phased Approach from CPU-Rendered Widgets to Retained-Mode Toolkits

## Assumptions Register

This section documents explicit assumptions made during the course of this research where information was not available in the provided knowledge base. These assumptions are necessary to structure the analysis and must be validated through further investigation before implementation.

| Assumption | Justification | Verification Method |
| :--- | :--- | :--- |
| The `locus-bar`'s use of `tiny-skia` and `cosmic-text` for rendering is stable and its APIs are sufficient for building a retained-mode widget system. | This is the foundational technology for the "extend" option. Its stability is a prerequisite for that path. | Code review of the `locus-bar` crate, particularly the rendering pipeline. |
| The introduction of `xkbcommon` as a dependency within the `locus-bar` process is acceptable for handling keyboard input and layouts. | Keyboard navigation is a core interaction pattern for system GUIs, and `xkbcommon` is the standard library for this task in Linux environments. | Review of project-wide dependency policies and discussion with the core development team. |
| A new binary named `locus-shell` or similar will be acceptable as part of the recommended multi-process architecture. | A separate client process is required for rich panels and notifications to ensure crash isolation. | Discussion with the core development team regarding process model preferences and binary management. |
| The `zwlr_layer_shell_v1` protocol is fully supported by the underlying wlroots-based compositor framework. | All shell components (panels, notifications) require `layer-shell`. Assuming its availability is critical for the surface model design. | Code review of the compositor's protocol support and documentation. |
| The compositor has the capability to supervise external processes, restarting them with backoff timers upon failure. | Robust crash isolation is a hard requirement. The feasibility of this depends on the compositor's process management capabilities. | Code review of the compositor's main process management loop and session handling code. |
| The desired notification history size is small enough to be held entirely in memory without significant performance impact. | The decision to implement notification history is contingent on its resource requirements being manageable. | Consultation with the development team on memory budget for the notification daemon. |
| Touch target sizes should adhere to common design guidelines, such as a minimum of 48x48 dp. | This impacts the minimum size and spacing of UI primitives. While not explicitly stated, it is a standard practice for usability. | Design consultation and adherence to established ergonomic principles [[76](https://lobste.rs/s/83yugk/2026_survey_rust_gui_libraries)]. |
| The initial version of the system GUI (before 1.0) requires only basic screen reader support via AT-SPI, with more advanced features deferred. | Accessibility is important but may not be a hard MVP requirement. Phasing this makes the initial scope more manageable. | Team consensus on accessibility priorities and feature roadmap. |
| PipeWire's object manager and introspection protocols provide sufficient information to build the audio control panels. | The functionality of the volume and microphone panels is dependent on the ability to query and manipulate PipeWire objects. | Investigation of PipeWire's introspection protocol and relevant client libraries. |
| The calendar panel's event source backend can be implemented using simple local file formats (e.g., ICS) without requiring complex network-dependent services. | To avoid heavy dependencies, the MVP for the calendar should rely on locally stored events. | Team decision on the scope of the calendar application. |

## Constraints Interpretation

This section clarifies the interpretation of the non-negotiable constraints specified in the research goal. Adherence to these interpretations is fundamental to all subsequent recommendations.

**Language and Ecosystem Constraints:**
*   **Rust-only and Stable Rust 1.99:** All first-party code must be written in Rust. The workspace is on Rust 1.99, edition 2024. This implies a preference for modern language features but also a need for stability. Crates depending on nightly features or unstable APIs are unacceptable.
*   **No `tokio`:** This is a hard constraint. No component of the system GUI architecture may directly depend on the `tokio` runtime. This does not preclude the use of other runtimes like `async-std` or `smol`, nor does it forbid integrating futures into the `calloop` event loop, but it mandates avoiding `tokio` itself [[67](https://rustify.rs/articles/rust-async-runtimes-tokio-vs-async-std-2026), [69](https://www.youtube.com/watch?v=gc7EjEurR5Y)].
*   **Event Loop Preference (`calloop`):** The primary event loop is `calloop`. Any proposed solution must integrate with `calloop` as the central dispatcher. The `calloop` event loop is designed for callback-based, single-threaded applications and is not intended for high-performance I/O, fitting the compositor's reactive nature perfectly [[10](https://notgull.net/calloop/), [28](https://github.com/Smithay/calloop)]. Integration with other runtimes is possible but adds complexity; `calloop-wayland-source` is the canonical adapter for Wayland clients [[1](https://lib.rs/crates/calloop-wayland-source), [72](https://crates.io/crates/calloop-wayland-source/reverse_dependencies?page=1)].
*   **Permissive Licenses Only:** Dependencies are restricted to permissively licensed software (MIT, Apache-2.0, BSD, ISC, Zlib). GPL/LGPL dependencies are categorically unacceptable. This is because Rust's default static linking model triggers the strong copyleft requirements of the LGPL, making it functionally equivalent to the GPL in most practical scenarios [[60](https://github.com/rpm-software-management/librpm.rs/issues/21)]. The MPL-2.0 license is acceptable as it applies copyleft at the file level, which is less restrictive than the LGPL [[60](https://github.com/rpm-software-management/librpm.rs/issues/21)].
*   **No `unsafe` Code:** The entire workspace enforces a ban on `unsafe` code. This necessitates relying on pure-Rust libraries for all low-level operations.
*   **Clippy Pedantic:** The workspace uses `clippy` with pedantic settings enabled as errors. This ensures high-quality, idiomatic Rust code.

**Rendering Constraints:**
*   **CPU Rendering Priority:** The existing `locus-bar` is CPU-rendered using `tiny-skia` and `cosmic-text`. A new GPU-based toolkit would introduce a significant dependency stack. Therefore, a CPU-rendered solution is strongly preferred unless the benefits of GPU acceleration (e.g., hardware-accelerated text rendering, compositing) clearly outweigh the costs of increased binary size, dependencies, and maintenance overhead.
*   **HiDPI and Fractional Scaling:** The architecture must natively support HiDPI displays and fractional scaling factors (e.g., 1.25, 1.5). This is a standard expectation for modern desktop environments.
*   **Text Shaping Quality:** Good text shaping is a requirement. The chosen rendering technology must support advanced typographic features.

**Process Model Constraints:**
*   **Crash Isolation:** A GUI client crash must not destabilize the session. The compositor must be able to supervise and restart crashed GUI clients, potentially with an exponential backoff delay to prevent rapid-fire restart loops.
*   **State Persistence:** No state should be persisted to disk unless explicitly justified. This favors in-memory state management for transient elements like popups and notifications.
*   **Multi-output Behavior:** The behavior of GUI elements on systems with multiple monitors must be well-defined. Popups should logically belong to the output whose bar they were triggered from.

**Product Behavior Constraints:**
*   **Strict Tiling:** The compositor is a strict tiler, meaning no floating application windows. However, the system GUI consists of shell components (panels, notifications) which are managed by the compositor and are not subject to tiling rules.
*   **Idle Cost:** An idle session should not incur unnecessary redraws. Animations should be short and functional (100-200ms). This favors architectures with efficient damage tracking and low idle wakeups.
*   **Atomic Updates:** State changes should be batched into atomic updates to maintain visual integrity and avoid tearing, a core principle of Wayland [[4](https://isaacfreund.com/blog/river-window-management/)].

**Configuration Constraints:**
*   **Compiled Rust Config:** User configuration is a compiled Rust crate. This implies a type-safe, declarative configuration API defined in structs.
*   **`serde` and `#[serde(default)]`:** Configuration types must derive `Serialize` and `Deserialize` and use `#[serde(default)]` to provide sensible defaults.
*   **Clear Validation Errors:** If a user-provided config is invalid, the error message must be clear and localized, e.g., pointing to a specific field and value like `right[3] (cpu)`.

**IPC Constraints:**
*   **Unix Socket Protocol:** IPC is over a newline-delimited JSON protocol on a Unix socket. Additive changes (new fields, new request types) are allowed, but renaming or removing existing fields is considered a protocol break.

## Architectural Options Comparison

This section presents a detailed comparison of the primary architectural approaches for the Locus System GUI. The evaluation focuses on how each option aligns with the stringent constraints and goals of the Locus project.

| Option | Summary | License | Async/runtime | Layer-shell Support | xdg_popup-from-layer | Rendering Model | CPU Suitability | GPU Requirement | Resource Cost | Startup Cost | Idle Behavior | HiDPI/Fractional Scale | Text Shaping | Theming | Accessibility | Testability without GPU | Integration Effort | Maintenance Risk | Fit with Locus | Verdict |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **A. Extend locus-bar Engine** | Build a small retained-mode widget layer inside the existing `locus-bar` process using the current `tiny-skia`/`cosmic-text` rendering stack. | Workspace License | calloop (callback-based) | Via custom implementation | Via custom implementation | Retained-mode (custom) | Excellent | None | Very Low | Very Low | Excellent (damage tracking) | Yes | Based on cosmic-text | Custom implementation | Snapshot PNG comparisons | Very Low | Very Low | High | **Recommended for MVP** |
| **B. Adopt External Toolkit** | Use an existing Rust GUI toolkit, primarily evaluating **Iced**, **Slint**, and **Floem**. | Varies (Iced: MIT/Apache-2.0 [[7](https://blog.logrocket.com/state-rust-gui-libraries/)]; Slint: MPL-2.0/GPL [[8](https://slint.dev/)]; Floem: MIT [[24](https://lib.rs/crates/floem_tiny_skia_renderer)]) | Toolkit-dependent (often `winit`) | Requires wrapper library (e.g., `layer-shika` [[21](https://codeberg.org/waydeer/layer-shika)]) | Requires wrapper library | Immediate/Retained-mode | Good (with `tiny-skia` backend) | Optional (most have GPU backends) | Medium-High | Medium-High | Varies by toolkit | Yes | Depends on toolkit | Built-in or via AccessKit | Snapshot PNGs | High | Medium | Medium (if toolkit is mature) | **Recommended for future extensibility** |
| **C. New First-Party Client(s)** | Create dedicated client processes like `locus-panel` and `locus-notify`. | Workspace License | calloop (in `locus-bar`) / Toolkit Runtime (in clients) | Via custom implementation or toolkit bindings | Via custom implementation or toolkit bindings | As per rendering choice | As per rendering choice | As per rendering choice | Higher due to process overhead | Higher due to process startup | As per rendering choice | As per rendering choice | As per rendering choice | As per rendering choice | As per rendering choice | N/A | N/A | High | **Required for robustness** |
| **D. Hybrid Model** | Combine approaches: `locus-bar` handles simple widgets/popups, while rich panels and notifications live in separate clients. | Mixed | Mixed | As per individual components | As per individual components | Mixed | Mixed | Mixed | Medium | Medium | As per rendering choice | As per rendering choice | As per rendering choice | As per rendering choice | As per rendering choice | High | Medium | High | **Recommended overall strategy** |

### In-Depth Analysis of Options

**Option A: Extend the Existing `locus-bar` Engine**

This approach represents the most conservative and lowest-risk path. It involves building a small, retained-mode widget layer directly within the `locus-bar` binary, leveraging the existing CPU rendering pipeline powered by `tiny-skia` and `cosmic-text`.

The primary advantage is the complete avoidance of new dependencies, perfectly aligning with the "minimal dependencies" constraint [[43](https://github.com/linebender/tiny-skia)]. Since it runs in the same process as the bar, it inherits the same low memory footprint and CPU usage characteristics. Damage tracking, a crucial optimization for reducing redraws, can be integrated seamlessly with the existing rendering loop [[25](https://docs.rs/telar-renderer-software)]. Furthermore, the event loop is already managed by `calloop`, making the addition of new event sources for hover, press, and drag states a natural fit for its callback-based paradigm [[10](https://notgull.net/calloop/), [51](https://smithay.github.io/smithay/)]. The fact that rendering is CPU-based makes it inherently testable without a GPU, ideally through automated PNG snapshot comparisons against a fixture font [[42](https://codeberg.org/notgull/piet-tiny-skia)]. All logic remains within the main compositor workspace, simplifying development and debugging.

However, this approach has significant limitations. It is best suited for simple, well-defined popups and panels. Building a rich, interactive panel with features like scrollable lists, complex layouts, or smooth animations would require substantial custom engineering effort. The performance profile of a manually built retained-mode system could differ from optimized third-party toolkits. While it offers good idle behavior through effective damage tracking, an immediate-mode style implementation could suffer from high CPU usage during active interactions if not carefully optimized [[19](https://news.ycombinator.com/item?id=44395421)]. As the number of widgets and their interactivity grows, managing state manually can become brittle and difficult to maintain, potentially leading to a maintenance nightmare.

**Option B: Adopt an External Rust GUI Toolkit**

Adopting an external toolkit promises significant gains in developer productivity and feature richness but comes with major trade-offs regarding dependencies, licensing, and architectural complexity.

*   **Slint:** Slint is a mature, retained-mode framework with excellent performance characteristics, a low memory footprint (<300KiB), and strong accessibility support [[9](https://weeklyrust.substack.com/p/the-state-of-rust-gui-the-good-and), [15](https://slint.dev/declarative-rust-gui)]. It compiles its UI definitions into native code, offering a unique combination of safety and speed [[8](https://slint.dev/)]. Crucially, it supports both GPU and CPU rendering backends [[8](https://slint.dev/)]. However, its licensing is a major hurdle. It offers a GPL license for open-source projects, which is unacceptable under Locus's policy [[32](https://lobste.rs/s/ae3r4j/2025_survey_rust_gui_libraries)]. Its Mozilla Public License 2.0 (MPL-2.0) variant is acceptable but carries file-level copyleft implications that developers must understand [[60](https://github.com/rpm-software-management/librpm.rs/issues/21)]. Slint embeds its own event loop, which provides clean separation but requires careful integration with the compositor's `calloop` [[14](https://slint.dev/blog/slint-and-the-nodejs-event-loop)]. Layer-shell integration is possible via the `layer-shika` library, indicating a feasible path forward [[21](https://codeberg.org/waydeer/layer-shika)].

*   **Iced:** Iced is a highly-regarded, Elm-inspired reactive framework with a strong focus on developer ergonomics [[13](https://medium.com/@trivajay259/build-once-run-everywhere-why-im-betting-on-iced-for-rust-guis-2de997c86d22), [61](https://www.youtube.com/watch?v=n7fyOuHNx0M)]. It is licensed under MIT/Apache-2.0, making it permissively licensed [[7](https://blog.logrocket.com/state-rust-gui-libraries/)]. Its greatest strength for Locus is the existence of an `iced_tiny_skia` renderer backend, which provides a direct path to CPU-only rendering that integrates perfectly with the existing bar technology [[11](https://github.com/iced-rs/iced)]. As an immediate-mode framework, it avoids retaining complex internal widget state, which could simplify integration with Locus's event loop [[5](https://www.boringcactus.com/2025/04/13/2025-survey-of-rust-gui-libraries.html)]. However, some sources describe it as experimental and undergoing rapid development, posing a potential maintenance risk [[7](https://blog.logrocket.com/state-rust-gui-libraries/)]. Like other toolkits, it relies on `winit` for windowing, which introduces another external dependency and event loop interaction point [[30](https://tritium.legal/blog/desktop)].

*   **Floem:** Floem is a newer declarative UI library that also has a MIT license and a documented CPU rendering path using `tiny-skia` [[24](https://lib.rs/crates/floem_tiny_skia_renderer)]. It uses `winit` for windowing, again introducing the same dependency concerns as Iced [[24](https://lib.rs/crates/floem_tiny_skia_renderer)]. It appears to be actively developed, but its maturity is lower than Iced or Slint [[24](https://lib.rs/crates/floem_tiny_skia_renderer), [57](https://news.ycombinator.com/item?id=47682719)].

Other toolkits were rejected:
*   **egui:** Primarily GPU-based and lacks a built-in CPU rendering path, making it unsuitable [[17](https://github.com/emilk/egui)]. Its immediate-mode nature can lead to higher CPU usage during interaction [[18](https://www.reddit.com/r/rust/comments/16dcngv/how_to_reduce_cpu_usage_in_egui/)].
*   **GPUI Component:** Mandatorily GPU-based and has a large dependency tree, violating key Locus constraints [[31](https://finance.biggo.com/news/202510280117_GPUI_Component_Rust_UI_Framework)].
*   **gtk4-layer-shell:** Violates the permissive license policy, as the LGPL is functionally incompatible with Rust's static linking model [[60](https://github.com/rpm-software-management/librpm.rs/issues/21)].

**Option C: New First-Party Client(s)**

Creating dedicated client processes is essential for achieving the project's robustness and crash isolation requirements. A single monolithic process, even one as powerful as a full toolkit, creates a single point of failure. If the bar crashes, the entire session becomes unusable. A multi-process model, where the bar, panel client, and notification daemon are separate supervised processes, is the modern standard for Wayland compositors [[33](https://doc.qt.io/qt-6/wayland-and-qt.html)]. This design pattern is successfully employed by compositors like River, which separates the compositor core from the window manager, enhancing stability and debuggability [[4](https://isaacfreund.com/blog/river-window-management/)]. Even if the initial implementation extends the `locus-bar`, the long-term vision should involve splitting responsibilities into distinct clients. This approach directly addresses the "crash isolation" constraint.

**Option D: Hybrid Model**

The most pragmatic and robust recommendation is a hybrid model. This combines the strengths of the other options. The existing `locus-bar` process should be extended to handle simple, lightweight UI elements like tooltips, simple click-triggered popups, and the On-Screen Display (OSD). This leverages the existing CPU rendering pipeline and `calloop` integration without introducing new dependencies. For more complex, rich panels (volume, calendar, media controls), a new first-party client process (`locus-panel`) should be created. Similarly, notifications should be handled by a dedicated, D-Bus activated daemon (`locus-notify`). This architecture achieves the best of all worlds: it minimizes initial complexity and dependencies, maximizes resource efficiency for simple elements, and ensures ultimate robustness and isolation for all system GUI components.

## Recommended Core Architecture

Based on the comprehensive analysis of the architectural options, the recommended core architecture for the Locus System GUI is a **hybrid model** that prioritizes simplicity and robustness. This approach strategically combines extending the existing `locus-bar` engine for lightweight UI with new, specialized first-party client processes for complex and persistent components. This design directly satisfies the project's primary constraints of minimal dependencies, robust crash isolation, and adherence to the Wayland compositor model.

The core tenets of this recommended architecture are:
1.  **Minimalism First:** Leverage the existing `locus-bar` for simple, CPU-rendered UI elements to avoid introducing new dependencies and maintain a low resource footprint.
2.  **Robustness by Separation:** Implement a clear process boundary between the `locus-bar` and other GUI components. Rich panels and the notification daemon must run in separate, supervised processes to prevent a single component failure from crashing the session.
3.  **Efficient Rendering:** Maintain the CPU-only rendering strategy for all components wherever possible, reusing the proven `tiny-skia` and `cosmic-text` stack. GPU rendering should only be considered if a future toolkit adoption demonstrates unequivocally superior performance for specific use cases.
4.  **Strict Wayland Compliance:** All shell components (panels, notifications, popups) must exclusively use the `zwlr_layer_shell_v1` protocol for positioning and layering, ensuring portability and correct integration with the compositor [[3](https://discourse.ubuntu.com/t/wayland-protocols-for-special-purpose-surfaces/15330), [70](https://lists.x.org/archives/wayland-devel/2019-November/041043.html)].

This hybrid architecture effectively mitigates the risks associated with each individual option. It avoids the potential maintenance burden and complexity of prematurely adopting a full-fledged external toolkit (Option B). It sidesteps the fragility of a purely monolithic approach (a larger Option A), which fails the crash isolation requirement. And it moves beyond the ambiguity of simply proposing a new client process (Option C) by defining exactly which components belong where.

The recommended architecture establishes a clear division of labor:
*   **`locus-bar` (Extended):** Responsible for the top-level bar, simple click-triggered popups (e.g., quick status info), and the transient On-Screen Display (OSD). This component remains the anchor for user-initiated actions originating from the bar.
*   **`locus-panel` (New Client):** A dedicated Wayland client responsible for rendering all rich, interactive panels, including the volume/audio panel, microphone/input panel, calendar popup, and any optional panels (media, network, etc.). This process communicates with the compositor via IPC to request surface creation and receives input events directly.
*   **`locus-notify` (New D-Bus Activated Daemon):** A notification daemon that implements the `org.freedesktop.Notifications` D-Bus interface. It operates as a D-Bus activated service, remaining dormant until a notification is sent, thus achieving a zero-resident-idle-footprint [[75](https://github.com/CPT-Dawn/Lucent)]. Upon activation, it renders notifications using `layer-shell` surfaces.

This structure ensures that the most frequently running component (`locus-bar`) is kept lean and efficient, while more complex and potentially less stable components are isolated in their own processes. The IPC protocol between the bar and other clients will be additive, allowing for future expansion without breaking compatibility [[78](https://medium.com/towardsdev/unix-domain-sockets-linux-ipc-guide-522256310712)].

## Process and Surface Model Design

This section details the recommended process architecture and the corresponding Wayland surface models for all system GUI elements. The design prioritizes robustness, user experience, and alignment with Wayland standards.

### Recommended Process Architecture

A multi-process architecture is non-negotiable for ensuring the stability of the Locus session. The failure of a single GUI component, such as a notification daemon or a misbehaving panel, must not cause the entire graphical environment to crash.

The recommended process layout is as follows:

```
+---------------------------+
|         Compositor        |<--------------------------------------+
|       (Locus Core v0.3.0) |                                       |
+---------------------------+                                       |
        |             |                       |                           |
        |             |                       |                           |
        |             v                       v                           v
        |       +-----------------+     +------------------+      +------------------+
        |       |  locus-bar      |     |  locus-notify    |      |  locus-panel     |
        |       | (Supervised)    |     | (D-Bus Activated)|      | (Rich Panels)    |
        |       +-----------------+     +------------------+      +------------------+
        |             |                       |                               |
        |             | (IPC)                 | (D-Bus)                       | (IPC)
        |             v                       v                               v
        |     +-----------------+     +------------------+      +------------------+
        |     |  locus-panel    |     | Notification     |      | IPC Handler      |
        |     | (Rich Panels)   |     | Daemon Logic     |      | (Bar/Compositor) |
        |     +-----------------+     +------------------+      +------------------+
+-----------------------------------------------------------------------------+
|                            Wayland Display                                  |
+-----------------------------------------------------------------------------+
```

*   **Compositor:** The core Locus compositor manages all Wayland clients, input devices, and outputs. It is responsible for supervising the `locus-bar` and other GUI clients, restarting them if they fail.
*   **`locus-bar`:** This process is supervised by the compositor and restarted automatically upon failure. It is the primary entry point for user interaction with the system GUI. When it restarts, it must gracefully hide any transient popups it had open.
*   **`locus-notify`:** This daemon should be configured as a D-Bus activated service (e.g., `~/.config/dbus-1/services/org.freedesktop.Notifications.service`). It owns the `org.freedesktop.Notifications` D-Bus name and remains dormant, consuming no resources, until a client sends a notification via D-Bus [[75](https://github.com/CPT-Dawn/Lucent)]. This ensures a "zero resident idle footprint." If it crashes, the D-Bus daemon will restart it on the next incoming notification request.
*   **`locus-panel`:** This client process is also supervised by the compositor. It is launched on demand when a rich panel needs to be displayed. It maintains its own state for the panel it renders.

**Behavior on Restart:**
*   If `locus-bar` restarts, it must send a `popup_done` event to any `xdg_popup` or `layer_surface` it created before terminating. The compositor will then destroy these surfaces. The bar should not attempt to restore the state of closed panels.
*   If `locus-notify` restarts, it should not attempt to recover the state of dismissed notifications, as this state is typically ephemeral. It resumes normal operation.
*   If `locus-panel` restarts, it faces a chicken-and-egg problem. The compositor cannot easily pass the state of a panel back to a newly spawned client. Therefore, panels should be transient and not hold persistent state that would need recovery. If a panel must survive a restart, the compositor would need to expose a mechanism to serialize its state, which adds significant complexity. The simpler approach is to close the panel on restart.

### Recommended Surface Model

All system GUI elements must utilize the `zwlr_layer_shell_v1` protocol. This protocol is specifically designed for creating "shell components" like bars, panels, and notifications, providing the necessary control over screen positioning, stacking order, and anchoring that the general-purpose XDG Shell protocol intentionally omits [[3](https://discourse.ubuntu.com/t/wayland-protocols-for-special-purpose-surfaces/15330)]. Using `layer-shell` is essential for creating a consistent and portable user experience.

The table below specifies the surface model for each GUI element type.

| Element Type | Surface Type | Layer | Anchoring & Margins | Exclusive Zone | Grab | Dismissal Behavior | Multi-Output Behavior | Session Lock Behavior | Fullscreen Scratchpad | Bar Restart Behavior |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Volume/Mic/Calendar/etc. Panels** | `zwlr_layer_surface_v1` | `top` or `overlay` | Anchor to bottom edge of the output's bar surface. Set margins to create spacing. | Yes | Exclusive (Pointer & Keyboard) | Click outside, Escape key, compositor `popup_done` event. | Each panel belongs to the output it was opened from. | Hides itself. | Hides itself. | Hides itself. |
| **Notification Popups** | `zwlr_layer_surface_v1` | `bottom` or `overlay` | Anchor to top edge of the output. Stack vertically. | No | None | Timeout, click, Escape, compositor `popup_done` event. | Stacks appear on the currently focused output. | Hides itself. | Hides itself. | Hides itself. |
| **On-Screen Display (OSD)** | `zwlr_layer_surface_v1` | `overlay` | Anchor to center of the output. | No | None | Timed timeout (e.g., 2-3 seconds). | Appears on the currently focused output. | Hides itself. | Remains visible. | Hides itself. |
| **Simple Popups (tooltips)** | `xdg_popup` | N/A (uses XDG Shell) | Position relative to parent surface (e.g., a bar widget). | No | None | Click outside, Escape key, compositor `popup_done` event. | Follows the parent surface. | Hides itself. | Hides itself. | Hides itself. |

**Animation Behavior:** All openings and closings should have short, functional animations (100-200ms duration) using a standard easing curve (e.g., ease-out). The compositor should drive these animations, signaling completion via the `popup_done` event. Animations should not increase idle redraw costs; they should only run during the transition period.

**General Rules:**
*   **Ownership:** All surfaces must be destroyed by the compositor upon receiving a `popup_done` event or when the client process dies.
*   **Grabbing:** Exclusive grabs for panels are necessary to ensure all input is directed to the panel until it is dismissed. This prevents accidental clicks on underlying application windows.
*   **Exclusive Zones:** Setting an exclusive zone prevents other panels from overlapping, maintaining a clean, stacked appearance.

This surface model provides a solid foundation for a consistent and predictable user experience across all system GUI elements.

## Shared Widget System Specification

A consistent and reusable set of shared primitives is essential for building the various system GUI elements efficiently and maintaining a cohesive visual language. This specification defines the core widgets needed for popups, panels, and notifications, adhering to the CPU-rendering and `calloop` constraints.

### Widget System Paradigm

The widget system should be a **retained-mode** system. Unlike an immediate-mode framework where the UI is rebuilt every frame, a retained-mode system maintains an internal tree of widget objects and their state [[5](https://www.boringcactus.com/2025/04/13/2025-survey-of-rust-gui-libraries.html)]. This is more efficient for interactive UIs, as it only repaints the parts of the screen that have changed (damage regions) and has lower idle CPU costs. This model is better suited for the complex, stateful interfaces required for panels compared to an immediate-mode approach [[30](https://tritium.legal/blog/desktop)].

Layout will be handled by a flexible system supporting vertical stacks, horizontal rows, grids, and scrollable containers. The `taffy` layout engine, used by frameworks like Floem, is a suitable candidate for providing a powerful yet familiar Flexbox/Grid-like system [[24](https://lib.rs/crates/floem_tiny_skia_renderer)]. Damage and redraw will be minimized by calculating the smallest possible region that needs repainting after any state change and communicating this to the compositor via `wl_surface.damage` calls [[41](http://way-cooler.org/book/print.html)].

### Shared Primitive Definitions

For each primitive, the following attributes are defined:

*   **Visual States:** Normal, Hover, Pressed, Focused, Disabled, Active, Muted, Urgent.
*   **Pointer Behavior:** Hover effect, press effect, release action.
*   **Keyboard Behavior:** Focus management, key bindings for activation.
*   **Wheel Behavior:** Scroll delta interpretation.
*   **Accessibility Semantics:** Role, state, and name exposed to assistive technologies.
*   **Minimum Size:** Minimum dimensions to ensure usability and touch targets.

#### Button
*   **States:** Normal, Hover, Pressed, Focused, Disabled.
*   **Pointer:** `hover` shows a subtle background tint. `pressed` shows a darker tint and shrinks the button slightly. `click` triggers the action.
*   **Keyboard:** `Tab` navigates to it. `Enter` or `Space` activates it. Visual focus indicator is a border or outline.
*   **Wheel:** None.
*   **Accessibility:** Role: `button`. State: `disabled` if disabled.
*   **Min Size:** 64x28 pixels (touch-target friendly).

#### Icon Button
*   **States:** Normal, Hover, Pressed, Focused, Disabled.
*   **Pointer:** Same as Button, but affects the icon.
*   **Keyboard:** Same as Button.
*   **Accessibility:** Role: `button`. State: `disabled` if disabled. Name should be provided for accessibility.
*   **Min Size:** 32x32 pixels.

#### Toggle (Checkbox-like)
*   **States:** Off, On, Hover (on), Pressed (on), Focused (on), Disabled (off/on).
*   **Pointer:** `click` toggles the state between off and on.
*   **Keyboard:** `Space` toggles the state. `click` toggles the state.
*   **Accessibility:** Role: `check_box`. State: `checked` or `unchecked`.
*   **Min Size:** 20x20 pixels.

#### Radio-like Option
*   **States:** Unselected, Selected, Hover (selected), Pressed (selected), Disabled (unselected/selected).
*   **Pointer:** `click` selects the option, deselecting others in the same group.
*   **Keyboard:** Arrow keys navigate the group. `Enter` or `Space` selects the focused option.
*   **Accessibility:** Role: `radio`. Grouped together via `accessible_parent`.
*   **Min Size:** 20x20 pixels.

#### Horizontal Slider
*   **States:** Normal, Hover, Dragging.
*   **Pointer:** Click on the track to jump to a value. Click and drag the handle to adjust the value.
*   **Keyboard:** Arrow keys adjust the value in small steps. Page-Up/Page-Down for large steps. `Home`/`End` for min/max values.
*   **Wheel:** Wheel up/down adjusts the value.
*   **Accessibility:** Role: `slider`. Exposes `value_now` and `value_min`/`value_max`.
*   **Min Size:** 100x20 pixels.

#### Vertical Slider
*   **States:** Normal, Hover, Dragging.
*   **Pointer:** Same as Horizontal Slider, but orientation is vertical.
*   **Keyboard:** Same as Horizontal Slider.
*   **Wheel:** Same as Horizontal Slider.
*   **Accessibility:** Role: `slider`. Exposes `value_now` and `value_min`/`value_max`.
*   **Min Size:** 20x100 pixels.

#### List Item
*   **States:** Normal, Hover, Selected, Disabled.
*   **Pointer:** `click` selects the item. `double-click` activates it.
*   **Keyboard:** Arrow keys navigate the list. `Enter` activates the selected item.
*   **Accessibility:** Role: `list_item`. State: `selected` if selected.
*   **Min Size:** 24px height.

#### Scrollable Area
*   **States:** Contains a child list or grid.
*   **Pointer:** Drag the scrollbar handle or use mouse wheel on the area to scroll.
*   **Keyboard:** `Page Up/Down` scrolls by a page. `Arrow Keys` scroll line-by-line. `Home/End` scroll to start/end.
*   **Accessibility:** Role: `scroll_area`. Exposes scrolling properties.
*   **Min Size:** Variable, but should be large enough to show at least one item comfortably.

#### Separator
*   **States:** None.
*   **Pointer:** None.
*   **Accessibility:** Role: `separator`.
*   **Min Size:** 1px high or wide.

#### Label / Text
*   **States:** None.
*   **Pointer:** None.
*   **Accessibility:** Role: `static_text`. Exposes the text content.
*   **Min Size:** None.

#### Progress Bar
*   **States:** Determinate (0-100%), Indeterminate.
*   **Pointer:** None.
*   **Accessibility:** Role: `progress_bar`. Exposes `value_now`.
*   **Min Size:** 100x12 pixels.

#### Section Header / Empty State / Error State
*   These are visual containers or labels styled to convey a specific context (e.g., a header with a different background, an empty state with an icon and text, an error state with an icon and red text). They are composed from other primitives.

### Key Implementation Considerations

*   **Key Event Interpretation:** The `locus-bar` will receive raw evdev codes. To interpret these into meaningful key presses (especially for non-US keyboards), it will be necessary to introduce `xkbcommon` as a dependency. This is a standard and widely accepted library for this purpose [[38](https://codeberg.org/dnkl/fuzzel)]. The widget system will then consume the key symbols generated by `xkbcommon`.
*   **Focus Representation:** Visually, focus will be represented by a subtle border or outline around the focused widget, consistent with the Locus theme.
*   **Drag Operations:** For sliders, the widget will capture the pointer while the handle is pressed (`grab`), tracking motion until the button is released.
*   **Decorations:** These widgets will not use any window decorations themselves. Instead, the outer container (the panel or popup) will apply a theme-defined decoration style (e.g., `Box`, `Pill`) to its background, providing a consistent look across all system GUI elements.

This shared widget system provides a robust foundation for developing all required GUI elements, ensuring consistency, maintainability, and a high-quality user experience.

## Per-Element Functional Specifications

This section provides detailed functional and UI specifications for each required system GUI element, defining their purpose, data sources, interactions, and configuration options.

### 5.1 Volume/Audio Panel

*   **Purpose:** To allow the user to control master volume, mute state, and switch between audio output devices.
*   **Entry Point:** Left-click on the volume bar widget.
*   **Data Source:** PipeWire via introspection protocol. Queries the default sink, its volume/mute state, and a list of available sinks/ports [[16](https://slint.dev/blog/slint-1.2-released)].
*   **MVP Features:**
    *   Master volume slider (horizontal).
    *   Mute toggle button.
    *   Output device selection dropdown menu.
    *   Optional: Per-application streams list (MVP might just show master).
*   **Advanced Phase:**
    *   Balance controls (left/right).
    *   Per-stream volume sliders.
    *   Input monitoring level indicator.
*   **Out of Scope:** Equalizer, complex routing graphs.
*   **Wireframe (ASCII):**
    ```
    +----------------------------+
    | Volume Panel               |
    +------------+---------------+
    |            | [Sink Menu]   |
    | [Slider]   | Out: Speaker  |
    |            +---------------+
    |            | [Port Menu]   |
    |            | HP: Headphones|
    +------------+---------------+
    | [Mute Btn] [Balance Sliders] |
    +----------------------------+
    ```
*   **Commands/Actions:**
    *   `set_volume <fraction>`: Sets the master volume.
    *   `toggle_mute`: Toggles the mute state.
    *   `set_sink <name>`: Switches the default output sink.
    *   `set_port <port_id> <enable>`: Enables/disables a specific port on a sink.

### 5.2 Microphone/Input Panel

*   **Purpose:** To control microphone volume, mute state, and select the active input device.
*   **Entry Point:** Left-click on the microphone bar widget.
*   **Data Source:** PipeWire via introspection protocol. Queries the default source, its volume/mute state, and a list of available sources/ports [[16](https://slint.dev/blog/slint-1.2-released)].
*   **Features:**
    *   Default source volume slider.
    *   Source mute toggle button.
    *   Device selection dropdown menu.
    *   Optional: Input level meter (VU meter).
    *   Optional: Privacy indicator LED.
*   **Wireframe (ASCII):**
    ```
    +----------------------------+
    | Microphone Panel           |
    +------------+---------------+
    |            | [Source Menu] |
    | [Slider]   | Mic: Built-in |
    |            +---------------+
    |            | Level: [|||||| ] |
    |            | 🔒 Muted      |
    +----------------------------+
    ```
*   **Commands/Actions:**
    *   `set_input_volume <fraction>`: Sets the input volume.
    *   `toggle_input_mute`: Toggles the input mute state.
    *   `set_source <name>`: Switches the default input source.

### 5.3 Calendar Popup

*   **Purpose:** To display a monthly calendar view, allowing date selection and navigation.
*   **Entry Point:** Left-click on the clock/date bar widget.
*   **Data Source:** System time. Event data source is out of scope for MVP.
*   **MVP Features:**
    *   Grid displaying days of the month.
    *   Highlighted "today".
    *   Navigation buttons for previous/next month.
    *   Clicking a day closes the popup and sends the selected date via IPC.
*   **Deferred Features:**
    *   Week numbers.
    *   Time zone display.
    *   Event list integration.
    *   Multiple calendars (ICS, CalDAV).
*   **Wireframe (ASCII):**
    ```
    +----------------------------+
    |    October 2026            |
    + Su Mo Tu We Th Fr Sa       |
    |             1  2  3  4  5  |
    |  6  7  8  9 10 11 12       |
    | 13 14 15 16 17 18 19       |
    | 20 21 22 23 24 25 26       |
    | 27 28 29 30 31             |
    +----------------------------+
    ```
*   **Commands/Actions:**
    *   `navigate_month <offset>我省`: Navigate to a different month.
    *   `select_date <year>-<month>-<day>`: Send the selected date when a day is clicked.

### 5.4 Notifications

*   **Purpose:** To display transient messages from applications, including actions and urgency levels.
*   **Entry Point:** Triggered by D-Bus `Notify` method call.
*   **D-Bus Server:** `locus-notify` daemon, owning `org.freedesktop.Notifications`.
*   **Spec Version:** Implement freedesktop.org Desktop Notifications Specification v1.2.
*   **MVP Features:**
    *   Render notification body and icon.
    *   Display urgency (low, normal, critical) via styling.
    *   Render buttons for actions.
    *   Apply timeouts and auto-dismiss.
    *   Respect DND mode (hide notifications).
    *   Show a count badge in the notifications bar widget.
*   **Deferred Features:**
    *   Notification history panel.
    *   Inline replies.
    *   Images.
*   **IPC Requirements:**
    *   From bar to compositor: `notification_count <n>`: Update the badge count.
    *   From `locus-notify` to compositor: `notification_dismissed <id>`: Remove from history.
    *   From `locus-notify` to compositor: `notification_action_invoked <id> <action_name>`: Report action invocation.

### 5.5 OSD (On-Screen Display)

*   **Purpose:** To provide transient, non-blocking feedback for system state changes.
*   **Trigger:** Compositor or keybinding handler.
*   **IPC Request:** Add a new `show_osd` request to the IPC protocol. Example: `{ "id": "show_osd", "body": { "message": "Brightness: 50%", "icon_name": "display-brightness-symbolic" } }`.
*   **Render Location:** `zwlr_layer_surface_v1` on the `overlay` layer, centered on the output.
*   **Timeout:** Short timeout (2-3 seconds), restartable on subsequent OSD requests.
*   **Visual Style:** Minimalist, semi-transparent background, styled according to the Locus theme.

### 5.6 Optional Panels

*   **MPRIS Panel:** MVP - Simple playback/pause/next/previous controls. Deferred - Seek bar, artwork display. Data from MPRIS2 D-Bus interface.
*   **Network Panel:** MVP - Show connected SSID and signal strength. Deferred - Connection manager UI. Data from `wlr-taskbar` or NetworkManager D-Bus.
*   **Bluetooth Panel:** MVP - Show paired devices and connection status. Deferred - Device discovery and pairing UI. Data from Bluetooh D-Bus API.
*   **Power Menu:** MVP - Shutdown, Reboot, Lock options. Deferred - Suspend/Hibernate. IPC command from bar widget.

## Interaction, Configuration, and IPC Design

This section synthesizes the design of the global interaction model, the typed Rust configuration API, and the additive IPC protocol required to connect the various components of the Locus System GUI.

### Global Interaction Design Rules

Consistent interaction patterns are crucial for a usable system. The following rules apply globally across all system GUI elements.

*   **Opening:**
    *   **Primary:** Left-click on a bar widget.
    *   **Secondary:** Right-click for a context menu.
    *   **Optional:** Keybinding (e.g., `Mod+F12` for calendar).
    *   **Programmatic:** IPC request from another component.
*   **Dismissal:**
    *   **Pointer:** Clicking outside the panel's area.
    *   **Keyboard:** Pressing the `Escape` key.
    *   **Compositor:** The compositor can dismiss a panel by sending a `popup_done` event, for example, when a fullscreen application is activated.
    *   **Session Lock:** All panels and popups must hide themselves when the session is locked.
*   **Keyboard Navigation:**
    *   A modal, exclusive grab is used for panels, giving them full keyboard focus [[37](https://man.archlinux.org/man/fuzzel.1.en)].
    *   **Tab/Shift+Tab:** Cycle through focusable elements (buttons, sliders, list items).
    *   **Arrow Keys:** Used for navigation in lists and to adjust slider values.
    *   **Enter/Space:** Activate the currently focused element (e.g., a button or list item).
    *   **Raw evdev vs. xkb:** The `locus-bar` will continue to receive raw evdev codes but will feed them into an `xkbcommon` state machine. The resulting `xkb_keysym_t` will be used by the widget system to determine key presses, enabling proper localization [[38](https://codeberg.org/dnkl/fuzzel)].
*   **Pointer Interactions:**
    *   **Hover:** Entering a widget triggers a hover state (e.g., a color tint).
    *   **Pressed:** A left-click down event triggers a pressed state (e.g., a darker tint).
    *   **Click:** A `pressed` event followed by a release over the same widget invokes the widget's action.
    *   **Wheel:** Scrolls the focused element (e.g., a list or slider).
*   **Animations:**
    *   **Duration:** 150ms.
    *   **Easing:** Standard cubic-bezier(0.23, 1, 0.32, 1) (ease-out).
    *   **What Animates:** The `geometry` and `opacity` of the surface.
    *   **Idle Cost:** Animations are driven by the compositor and only consume resources during the transition. They do not increase idle redraw costs.

### Configuration API Proposal

The configuration API will be a set of Rust structs defined in the Locus configuration crate. It will follow the existing `WidgetConfig` and `WidgetStyle` patterns, ensuring consistency.

```rust
// Example shape, adapted from the brief
pub struct VolumeOptions {
    pub format: String,
    pub format_muted: String,
    pub icons: Vec<String>,
    pub step: u32,
    pub max: u32,
    pub hide_muted: bool,
    pub commands: ClickCommands,
    pub style: WidgetStyle,
    pub panel: Option<VolumePanelOptions>,
}

pub struct VolumePanelOptions {
    pub show_balance: bool,
    pub show_input_monitor: bool,
}

// Calendar options
pub struct CalendarOptions {
    pub show_week_numbers: bool,
    pub first_day_of_week: FirstWeekDay, // Enum: Monday, Sunday
    pub style: WidgetStyle,
}

// Notification options
pub struct NotificationOptions {
    pub timeout_seconds: u32,
    pub position: NotificationPosition, // Enum: TopLeft, TopRight, BottomLeft, BottomRight
    pub history_size: usize,
    pub style: NotificationStyle,
}

// OSD options
pub struct OsdOptions {
    pub style: OsdStyle,
}
```

**Configuration Structure:**
The configuration should be organized into a nested structure reflecting the system's logical components. Placing panel-specific options inside the parent widget's options (e.g., `VolumeOptions.panel`) is preferable as it keeps related settings colocated. A top-level `system_gui` section can contain global styles and behaviors.

**Validation Errors:**
Validation will be performed when the configuration is loaded. Errors will be reported with clear paths. For example, if `right[3].panel.hide_muted` is invalid, the error message would be `config/system_gui/volume_panel.toml:3:5: expected boolean, found string`.

### IPC Proposal

The IPC protocol will be extended to support communication between the compositor, the `locus-bar`, and the new clients.

**Additive Requests/Events:**
*   **From Bar -> Compositor:**
    *   `open_volume_panel`: Opens the volume panel anchored to the bar.
    *   `open_calendar`: Opens the calendar panel anchored to the bar.
    *   `notification_count`: Sent periodically to update the notification badge count.
*   **From Compositor -> Bar:**
    *   `panel_closed`: Sent when a panel opened by the compositor is closed.
    *   `do_not_disturb_changed`: Sent when the DND state changes.
*   **From Compositor -> IPC Clients:**
    *   `show_osd`: Request to display an OSD message. Body contains the message and optional icon.

**JSON Examples:**
```json
// Request from bar to compositor
{ "id": "open_volume_panel", "version": 1 }

// Event from compositor to bar
{ "id": "notification_count", "version": 1, "payload": { "count": 5 } }

// Request from compositor to IPC client
{ "id": "show_osd", "version": 1, "payload": { "message": "Volume 50%", "icon_name": "audio-volume-medium" } }
```

This IPC design provides a minimal but sufficient surface for the components to interact, respecting the additive-only rule and maintaining backward compatibility.

## Accessibility, Theming, and Prior Art

This section addresses the strategies for theming, implementing accessibility, and learning from existing projects to inform the design of the Locus System GUI.

### Theming Strategy

The theming strategy must respect the "no runtime config file" constraint while providing flexibility. A two-tiered approach is recommended:

1.  **Static Theme (MVP):** The default theme will be defined statically within the `locus-bar` binary. This theme will include colors for backgrounds, foregrounds, accents, borders, and shadows, as well as sizing variables (padding, spacing) and animation durations. This ensures a consistent and performant experience with no external dependencies. A default palette inspired by popular themes like Tokyo Night is a good starting point [[54](https://github.com/pop-os/libcosmic)].
2.  **Dynamic Theme (Future Phase):** For enhanced customization, Locus can eventually support reading system color schemes from the XDG Desktop Portal. This would require adding dependencies on `xdg-portal` and `zbus`. The portal can provide the system's current color scheme (light/dark mode preference, accent color). The Locus GUI would then dynamically adjust its palette. This introduces a runtime dependency and a D-Bus connection, so it should be a deferred feature. The fallback behavior must be robust: if the portal is unavailable or returns no data, the static theme must be used.

This phased approach allows for a simple, reliable MVP while planning for future extensibility.

### Accessibility Plan

Accessibility is a key aspect of a modern desktop environment. A phased implementation is the most realistic approach.

*   **Phase 1 (MVP - Before 1.0): Focus on Keyboard Navigation and Basic Screen Reader Support.**
    *   **Goal:** Ensure all interactive elements are operable via keyboard and can be identified by a screen reader.
    *   **Implementation:** Integrate **AccessKit**. This library provides a cross-platform abstraction for exposing UI elements to assistive technologies [[17](https://github.com/emilk/egui)]. For each widget, its role (button, slider, checkbox), state (checked, disabled), and name/value will be populated in the AccessKit tree. The compositor or GUI client will need to expose this tree over D-Bus using the AT-SPI2 protocol [[66](https://github.com/AvaloniaUI/Avalonia/issues/14275)]. On Windows and macOS, AccessKit can interface with native APIs, but for Linux, it will rely on AT-SPI2 [[32](https://lobste.rs/s/ae3r4j/2025_survey_rust_gui_libraries)]. Other toolkits like Slint and GPUI Component also have strong support for AccessKit [[6](https://blog.wybxc.cc/blog/rust-gui-survey-2026/), [9](https://weeklyrust.substack.com/p/the-state-of-rust-gui-the-good-and)], highlighting its importance.
    *   **Limitations:** MVP will not include advanced features like live regions or detailed text object descriptions.

*   **Phase 2 (Post-1.0): Expand Accessibility Features.**
    *   **Goal:** Implement more advanced accessibility features.
    *   **Implementation:** Add support for more detailed descriptions, keyboard shortcuts for all actions, and potentially richer text object models for screen readers to explore the UI structure.

### Prior Art Lessons

Analyzing existing projects provides valuable insights into successful patterns and common pitfalls.

| Project | What it Does Well | What it Does Badly | What Locus Should Copy | What Locus Should Avoid |
| :--- | :--- | :--- | :--- | :--- |
| **Waybar** | Highly modular, configurable via JSONC, supports custom scripts/modules [[52](https://github.com/Alexays/Waybar/blob/master/resources/config.jsonc), [53](https://man.archlinux.org/man/waybar.5.en)]. | Can become complex and fragile with many custom modules. | Modular architecture, declarative JSONC config, custom module execution. | Over-reliance on external shell scripts for complex logic. |
| **eww** | Powerful declarative language, hot-reload, extensive theming with CSS. | Steep learning curve for its custom language. | Declarative UI definition, hot-reloading for faster iteration. | Complex, custom languages instead of using Rust. |
| **SwayNC** | Clean, modern notification design, supports history and actions. | Less robust than mako/dunst, can be resource-heavy. | Modern, clean notification aesthetic. | Not Applicable |
| **mako** | Efficient, fast, supports conditional styling via criteria. | Configuration syntax is INI-like, less structured than JSON [[36](https://man.archlinux.org/man/mako.5.en)]. | Efficient implementation, D-Bus activated mode concept [[75](https://github.com/CPT-Dawn/Lucent)]. | INI-style configuration. |
| **COSMIC Panel/Applets** | Excellent example of a retained-mode, widget-based approach in Rust [[55](https://pop-os.github.io/libcosmic-book/introduction.html)]. | Part of a larger, opinionated desktop environment (Pop!_OS). | Using a retained-mode widget stack for consistency. | Adopting the entire COSMIC ecosystem; stick to a custom or smaller toolkit. |
| **niri-based setups** | Shows modern, minimalist Wayland workflows. | Often pieced together from many independent tools. | Inspiration for minimalist design aesthetics. | Lack of a unified, robust architecture. |

**Key Lessons Learned:**
*   **Separation of Concerns:** The most robust systems separate the notification daemon, panel UI, and IPC logic into distinct, well-defined components, as seen in `mako` and the river compositor model [[2](https://blogs.kde.org/2020/10/11/linux-desktop-shell-ipc-wayland-vs-d-bus-and-lack-agreement-when-use-them/), [4](https://isaacfreund.com/blog/river-window-management/)].
*   **Configuration is King:** The success of tools like `eww` and `Waybar` hinges on their powerful and flexible configuration systems. Locus should invest in a similarly robust config API [[53](https://man.archlinux.org/man/waybar.5.en)].
*   **Process Isolation is Non-Negotiable:** The `lucent` daemon's D-Bus activated design is a perfect example of a zero-idle-cost notification system, a model Locus should adopt [[75](https://github.com/CPT-Dawn/Lucent)].
*   **Avoid Over-engineering:** Projects that try to do too much or invent their own complex languages often struggle with usability and maintenance. Locus should favor simplicity and leverage the Rust ecosystem where possible [[57](https://news.ycombinator.com/item?id=47682719)].

## Testing and Phased Implementation Strategy

A rigorous testing strategy and a well-defined phased implementation plan are critical for delivering a high-quality, robust System GUI for Locus. This section outlines both, ensuring that each phase is small, testable, and delivers tangible value.

### Testing Strategy

All proposed components must be testable without a GPU, prioritizing CPU-based rendering.

*   **Widget Layout and Painting Tests:**
    *   **Method:** Use a headless rendering context with `tiny-skia` and `piet-tiny-skia`. For each widget or composite UI, render it to a `Pixmap` and compare the resulting PNG image against a known-good baseline snapshot.
    *   **Scope:** Test all shared primitives (button, slider, list item) and complete mockups of the panel UIs. Tests should be run at scale factors of 1.0 and 2.0 to verify HiDPI support.
    *   **Automation:** This is highly automatable and should be part of the CI pipeline. Libraries like `image` can be used to perform pixel-perfect or fuzzy comparisons.

*   **Provider Tests:**
    *   **Method:** Mock external services that the GUI interacts with. For example, a mock PipeWire server can be created to simulate audio devices and their properties. A fake D-Bus server can be used to test the notification and IPC logic.
    *   **Scope:** Test the logic that translates data from these providers into widget state. For instance, test that when the mock PipeWire server reports a volume change, the volume slider updates correctly.
    *   **Automation:** These tests will be unit tests that spin up the mock servers and exercise the client logic.

*   **End-to-End (E2E) Tests:**
    *   **Method:** Run the actual `locus-bar` binary against a headless Wayland compositor (like `weston-headless` or a custom one) and script interactions.
    *   **Scope:** Verify the full flow from a user action (e.g., clicking a bar widget) to the correct GUI element appearing, responding to input, and closing properly. Test IPC communication and process supervision (e.g., kill the bar and verify it restarts).
    *   **Automation:** This can be scripted using tools like `expect` or a custom Rust client that speaks the Wayland protocol and IPC.

*   **Manual Test Checklist:**
    *   **PipeWire:** Manually verify that volume changes in the panel affect the correct PipeWire node. Test switching between sinks/sources.
    *   **Notifications:** Send notifications using `notify-send` and verify they appear correctly, respond to actions, and respect DND mode.
    *   **Restart/Crash Recovery:** Deliberately crash the `locus-bar` process and verify that panels close and the bar respawns correctly without leaving stale surfaces.
    *   **Idle Cost:** Profile the compositor's CPU usage with the GUI elements closed and open to ensure there are no unnecessary wakeups or redraws.

### Phased Implementation Plan

The implementation will proceed in small, incremental phases, each designed to be a single, self-contained change request.

**Phase 1: Shared Panel Primitive Foundation**
*   **Goal:** Create a reusable, retained-mode widget library and a basic panel surface.
*   **Scope:** Implement the core widget primitives (Button, Label, Slider, List, ScrollArea) as a new `locus_widgets` crate. Implement the basic `zwlr_layer_surface_v1` logic in `locus-bar` to create a blank panel surface.
*   **Non-Goals:** No specific GUI elements like volume panels. No IPC for opening panels.
*   **User-Visible Value:** None.
*   **Technical Changes:** New `locus_widgets` crate, modified `locus-bar` to manage layer surfaces.
*   **Risks:** Complexity of the widget system design. Potential for performance issues in the rendering loop.
*   **Test Plan:** Automated PNG snapshot tests for each widget. Basic E2E test to confirm a blank panel surface can be created and destroyed.

**Phase 2: Simple Volume Popup MVP**
*   **Goal:** Implement a basic volume popup using the new widget library.
*   **Scope:** Build a popup with a volume slider, mute toggle, and output device menu. Connect it to the IPC to get the initial volume/mute state. Handle volume/mute changes via IPC.
*   **Non-Goals:** No balance controls, no input monitoring, no per-app streams.
*   **User-Visible Value:** Users can control master volume from the bar.
*   **Technical Changes:** Implementation of the volume panel UI in `locus-bar`. IPC handlers for volume/mute.
*   **Risks:** Correctly parsing PipeWire introspection data. Ensuring smooth slider interaction.
*   **Test Plan:** Widget tests for the panel's UI. Provider test with a mock PipeWire. Manual tests for volume control.

**Phase 3: Microphone and Calendar MVP**
*   **Goal:** Add a microphone panel and a calendar popup, both opening from the bar.
*   **Scope:** Implement the UI for both panels using the shared widget library. Connect the microphone panel to PipeWire for volume/mute. Connect the calendar to the system clock.
*   **Non-Goals:** Calendar navigation and selection are limited. Microphone panel has no level meter.
*   **User-Visible Value:** Users can access microphone controls and a calendar.
*   **Technical Changes:** Additional UI implementations in `locus-bar`.
*   **Risks:** Managing multiple panel states within the bar.
*   **Test Plan:** Unit tests for calendar logic. Manual tests for both panels.

**Phase 4: Notification Daemon MVP**
*   **Goal:** Implement a D-Bus activated notification daemon (`locus-notify`).
*   **Scope:** Implement the `org.freedesktop.Notifications` D-Bus interface. Render a basic notification popup using `layer-shell` surfaces.
*   **Non-Goals:** History, actions, inline replies, images.
*   **User-Visible Value:** Native notifications from Wayland apps are displayed.
*   **Technical Changes:** New `locus-notify` binary, D-Bus service file, notification rendering logic.
*   **Risks:** Correctly implementing the D-Bus spec. Integrating with the D-Bus activation system.
*   **Test Plan:** Provider test with a mock D-Bus sender. Manual tests with `notify-send`.

**Phase 5: OSD and IPC Completion**
*   **Goal:** Implement the OSD and complete the IPC surface.
*   **Scope:** Add the `show_osd` IPC request. Implement the OSD logic in the compositor or a dedicated client. Finalize the IPC protocol with all necessary requests and events.
*   **Non-Goals:** Advanced OSD features.
*   **User-Visible Value:** Transient feedback for volume, brightness, etc.
*   **Technical Changes:** IPC protocol extension, OSD implementation.
*   **Risks:** Timing and lifecycle management of transient surfaces.
*   **Test Plan:** E2E tests for OSD triggering and timing.

**Phase 6: Panel Refactoring and Optional Panels**
*   **Goal:** Improve architecture and add optional panels.
*   **Scope:** Refactor the panel UIs out of `locus-bar` into a new `locus-panel` client process. Implement the IPC protocol to move panel rendering to this new client. Add one or two optional panels (e.g., MPRIS, Bluetooth).
*   **Non-Goals:** All optional panels are not required.
*   **User-Visible Value:** Improved stability and modularity. Access to additional system controls.
*   **Technical Changes:** Major architectural refactoring. New client process, IPC for panel management.
*   **Risks:** Complexity of the IPC and process handoff. Maintaining state consistency.
*   **Test Plan:** Comprehensive E2E tests verifying the new multi-process architecture and restart behavior.

## Risks and Open Questions

While the recommended hybrid architecture provides a robust and balanced path forward, several risks and open questions remain that require attention throughout the development lifecycle.

**Key Risks:**

1.  **Maintenance Risk of External Toolkits:** If the decision is made to adopt an external toolkit in a future phase, there is an inherent risk that the project could stagnate, its dependencies could break, or its API could change in a non-backward-compatible way. Choosing a mature, well-maintained toolkit like Slint (with its permissive MPL-2.0 license) or Iced (with its active community) mitigates this, but it is never eliminated [[9](https://weeklyrust.substack.com/p/the-state-of-rust-gui-the-good-and)].
2.  **Complexity of Multi-Process IPC:** Moving panel rendering to a separate `locus-panel` client introduces significant complexity in the IPC layer. Designing a robust protocol for creating, updating, and destroying panels, and handling their lifecycle across process restarts, is a non-trivial engineering challenge. The problem of state persistence across a client restart is particularly thorny [[4](https://isaacfreund.com/blog/river-window-management/)].
3.  **Performance of Custom CPU Rendering:** While extending the `locus-bar` is the safest initial path, the performance of a custom-built retained-mode widget system for complex, animated UIs is uncertain. It may prove difficult to match the optimization of mature, battle-tested libraries. Profiling will be essential to validate that idle costs and redraw performance meet expectations.
4.  **Dependency on `xkbcommon`:** Introducing `xkbcommon` for keyboard handling, while standard practice, adds another C library dependency to the Rust codebase. This goes against the "pure Rust" ideal and requires careful build system management [[38](https://codeberg.org/dnkl/fuzzel)].
5.  **Incomplete Wayland Protocol Support:** The success of the architecture depends on the underlying compositor having complete and correct support for `zwlr_layer_shell_v1` and other necessary protocols. Any bugs or missing features in the compositor's implementation will manifest as bugs in the GUI.

**Open Questions and Areas for Further Investigation:**

1.  **Accessibility Depth:** What is the acceptable level of accessibility support for the initial release? Is basic screen reader support via AT-SPI sufficient, or is a more ambitious plan needed? This decision impacts the amount of work required upfront [[63](https://www.reddit.com/r/rust/comments/10gbhx3/linux_assistive_technologies_in_rust_atspi_and/)].
2.  **Touch Target Sizes:** What are the definitive minimum size requirements for interactive elements to ensure usability on touchscreens? This will constrain the design of primitives like buttons and sliders [[76](https://lobste.rs/s/83yugk/2026_survey_rust_gui_libraries)].
3.  **PipeWire API Stability:** Is the PipeWire introspection protocol stable enough to build a long-term audio control panel on? Will future versions of WirePlumber or PipeWire change the object paths or properties in a breaking way?
4.  **System Portal Adoption:** How prevalent and reliable is the XDG Desktop Portal for fetching system themes on target distributions? Will it be a viable source of dynamic theming, or should Locus stick to a static, compiled theme?
5.  **Calendar Backend:** For the calendar panel, what is the desired backend for event sources? Should it aim for a generic solution that can integrate with ICS files, or defer to a specific backend like khal or Evolution Data Server? A generic solution is more flexible but harder to implement.

Addressing these risks proactively and answering these open questions through prototyping and consultation will be crucial for the successful realization of the Locus System GUI.