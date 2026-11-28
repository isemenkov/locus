use std::sync::Arc;
use std::time::{Duration, Instant};

use locus_core::{PresetName, WindowProps};
use locus_rules::RuleSet;

use crate::config::PresetDef;
use crate::model::{AppRef, AppState, Preset, PresetSlot};
use crate::reconcile::Outbox;
use crate::{Effect, State};

/// How long an app that gave up still claims its window.
pub(crate) const PRESET_LATE_CLAIM: Duration = Duration::from_secs(60);

pub(crate) fn build(defs: &[PresetDef]) -> Vec<Preset> {
    let mut presets: Vec<Preset> = Vec::new();
    for def in defs {
        let duplicate = presets.iter().any(|p| p.def.name == def.name);
        debug_assert!(!duplicate, "preset {} defined twice", def.name);
        if duplicate {
            continue;
        }
        let apps = def
            .apps
            .iter()
            .map(|app| {
                let matcher = RuleSet::compile(vec![app.rule.clone()]);
                debug_assert!(matcher.is_ok(), "preset {} has a broken rule", def.name);
                PresetSlot {
                    matcher: Arc::new(matcher.unwrap_or_default()),
                    effects: app.rule.then.clone(),
                    state: AppState::Idle,
                }
            })
            .collect();
        presets.push(Preset {
            def: def.clone(),
            apps,
        });
    }
    presets
}

impl State {
    /// Queues every app of the preset that is idle or late: not queued,
    /// waiting or holding a mapped window.
    pub(crate) fn run_preset(&mut self, name: &PresetName) {
        let Some(preset) = self.presets.iter().position(|p| &p.def.name == name) else {
            return;
        };
        for (app, slot) in self.presets[preset].apps.iter_mut().enumerate() {
            if matches!(slot.state, AppState::Idle | AppState::Late { .. }) {
                slot.state = AppState::Queued;
                self.queue.push_back(AppRef { preset, app });
            }
        }
    }

    /// The app launched and still waiting for its window.
    pub(crate) fn waiting_app(&self) -> Option<AppRef> {
        self.presets.iter().enumerate().find_map(|(preset, p)| {
            let app = p
                .apps
                .iter()
                .position(|slot| matches!(slot.state, AppState::Waiting { .. }))?;
            Some(AppRef { preset, app })
        })
    }

    /// The waiting app whose rule matches `props`, else the first late one
    /// in preset and app order.
    pub(crate) fn preset_claim(&self, props: &WindowProps) -> Option<AppRef> {
        let matches = |app: &AppRef| {
            let slot = &self.presets[app.preset].apps[app.app];
            !slot.matcher.resolve(props).matched.is_empty()
        };
        self.waiting_app().filter(matches).or_else(|| {
            self.presets
                .iter()
                .enumerate()
                .flat_map(|(preset, p)| {
                    p.apps
                        .iter()
                        .enumerate()
                        .filter(|(_, slot)| matches!(slot.state, AppState::Late { .. }))
                        .map(move |(app, _)| AppRef { preset, app })
                })
                .find(matches)
        })
    }

    /// Frees apps whose window unmapped and late apps past
    /// [`PRESET_LATE_CLAIM`]; makes a waiting app late after
    /// `preset_timeout`, or after twice that while a pending window would
    /// claim it; then launches the next queued app if none waits. Returns
    /// whether any app's claim changed.
    pub(crate) fn advance_presets(&mut self, now: Instant, outbox: &mut Outbox) -> bool {
        let mut changed = false;
        for slot in self.presets.iter_mut().flat_map(|p| &mut p.apps) {
            match slot.state {
                AppState::Claimed { window } if !self.windows.contains_key(&window) => {
                    slot.state = AppState::Idle;
                }
                AppState::Late { since }
                    if now.saturating_duration_since(since) >= PRESET_LATE_CLAIM =>
                {
                    slot.state = AppState::Idle;
                    changed = true;
                }
                _ => {}
            }
        }
        let timeout = self.config.preset_timeout;
        let held = |app| self.pending.values().any(|p| p.landing.app == Some(app));
        if let Some(app) = self.waiting_app()
            && let AppState::Waiting { since } = self.presets[app.preset].apps[app.app].state
            && now.saturating_duration_since(since)
                >= if held(app) {
                    timeout.saturating_mul(2)
                } else {
                    timeout
                }
        {
            self.presets[app.preset].apps[app.app].state = AppState::Late { since: now };
            let preset = &self.presets[app.preset].def;
            outbox.commands.push(Effect::PresetGaveUp {
                preset: preset.name.clone(),
                command: preset.apps[app.app].command.clone(),
            });
            changed = true;
        }
        if self.waiting_app().is_none() {
            while let Some(app) = self.queue.pop_front() {
                let slot = &mut self.presets[app.preset].apps[app.app];
                if slot.state != AppState::Queued {
                    continue;
                }
                slot.state = AppState::Waiting { since: now };
                let command = self.presets[app.preset].def.apps[app.app].command.clone();
                outbox.commands.push(Effect::Spawn(command));
                changed = true;
                break;
            }
        }
        changed
    }
}
