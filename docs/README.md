# Locus documentation

| Where | What |
| --- | --- |
| [../README.md](../README.md) | What Locus is, install, quick start |
| [../config-template/README.md](../config-template/README.md) | Configuring Locus |
| [../CHANGELOG.md](../CHANGELOG.md) | Changes per release |
| [architecture/](architecture/README.md) | How Locus is built, one file per topic, kept current |
| [roadmap.md](roadmap.md) | Steps 0–16 and change requests, with status |
| [process.md](process.md) | Plans, versioning, where docs go |
| [plans/steps/](plans/steps/) | Plans for steps 0–16 (records) |
| [plans/changes/](plans/changes/) | Plans for change requests (records) |
| [research/](research/) | Design discussion and research the architecture came from |

## Research

| File | Content |
| --- | --- |
| [design-chat.txt](research/design-chat.txt) | Product discussion: the feature decisions in [architecture/scope.md](architecture/scope.md) |
| [concept-analysis-chat.txt](research/concept-analysis-chat.txt) | Analysis of the Locus concept |
| [compositor-research-chat.txt](research/compositor-research-chat.txt) | Research into Rust Wayland compositor building blocks |
| [hci-evaluation.md](research/hci-evaluation.md) | HCI evaluation: the paradigm's promise and risks |
| [architecture-blueprint.md](research/architecture-blueprint.md) | Crate research and the dependency stack |
| [gui-elements-brief.md](research/gui-elements-brief.md) | Self-contained brief for external research on bar popups, volume, calendar and notification GUI |
| [system-gui-research.md](research/system-gui-research.md) | External answer to the GUI brief: widget layer, process and surface model, phases |
| [system-gui-review.md](research/system-gui-review.md) | Review of that answer against Locus: what holds, what is wrong, resulting direction |
| [rendering-backend.md](research/rendering-backend.md) | Why the system GUI paints on the CPU, and why no Vulkan in clients or compositor |
