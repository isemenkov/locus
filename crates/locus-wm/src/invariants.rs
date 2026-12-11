use std::collections::HashSet;

use crate::State;
use crate::model::{AppRef, AppState, Location, Owner, PadState};

/// The model's invariants; `Err` names the first one broken.
pub(crate) fn check(state: &State) -> Result<(), String> {
    check_pools(state)?;
    let mut placed = HashSet::new();
    check_tracks(state, &mut placed)?;
    check_dialogs(state, &mut placed)?;
    check_pads(state, &mut placed)?;
    check_presets(state)?;
    if placed.len() != state.windows.len() {
        return Err(format!(
            "{} window entries but {} placed windows",
            state.windows.len(),
            placed.len()
        ));
    }
    if state.pools.iter().any(|pool| pool.output.is_some())
        && let Some(id) = state
            .windows
            .iter()
            .find_map(|(&id, entry)| entry.configured.is_none().then_some(id))
    {
        return Err(format!("window {id} was never configured"));
    }
    if let Some(id) = state
        .pending
        .keys()
        .find(|id| state.windows.contains_key(id))
    {
        return Err(format!("window {id} is both pending and mapped"));
    }
    if state.pools.iter().any(|pool| pool.output.is_some())
        && let Some(id) = state
            .pending
            .iter()
            .find_map(|(&id, p)| p.landing.configured.is_none().then_some(id))
    {
        return Err(format!("pending window {id} was never configured"));
    }
    if let Some(id) = state
        .urgent
        .iter()
        .find(|id| !state.windows.contains_key(id))
    {
        return Err(format!("unknown window {id} is urgent"));
    }
    if let Some(focus) = state.keyboard_focus()
        && state.urgent.contains(&focus)
    {
        return Err(format!("keyboard focus {focus} is urgent"));
    }
    Ok(())
}

fn check_pools(state: &State) -> Result<(), String> {
    if state.pools.is_empty() {
        return Err("no pools".to_owned());
    }
    if state.focused >= state.pools.len() {
        return Err(format!("focused pool {} out of range", state.focused));
    }
    if state.pools.len() > 1 && state.pools.iter().any(|pool| pool.output.is_none()) {
        return Err("a parked pool next to another pool".to_owned());
    }
    let mut ids = HashSet::new();
    let count = usize::from(state.config.workspaces.get());
    for (p, pool) in state.pools.iter().enumerate() {
        if let Some(slot) = &pool.output
            && !ids.insert(slot.id)
        {
            return Err(format!("output {} has two pools", slot.id));
        }
        if pool.workspaces.len() != count {
            return Err(format!(
                "pool {p} has {} workspaces, config says {count}",
                pool.workspaces.len()
            ));
        }
        if pool.active >= count {
            return Err(format!(
                "pool {p} active workspace {} out of range",
                pool.active
            ));
        }
        if let Some(previous) = pool.previous
            && previous >= count
        {
            return Err(format!(
                "pool {p} previous workspace {previous} out of range"
            ));
        }
    }
    Ok(())
}

fn check_tracks(state: &State, placed: &mut HashSet<locus_core::WindowId>) -> Result<(), String> {
    for (p, pool) in state.pools.iter().enumerate() {
        for (i, workspace) in pool.workspaces.iter().enumerate() {
            for column in &workspace.columns {
                let id = column.window;
                if !placed.insert(id) {
                    return Err(format!("window {id} is placed twice"));
                }
                let expected = Location::Track {
                    pool: p,
                    workspace: i,
                };
                match state.windows.get(&id) {
                    None => return Err(format!("window {id} has a column but no entry")),
                    Some(entry) if entry.location != expected => {
                        return Err(format!(
                            "window {id} is in {expected:?} but its entry says {:?}",
                            entry.location
                        ));
                    }
                    Some(_) => {}
                }
            }
            match workspace.focus {
                None if !workspace.columns.is_empty() => {
                    return Err(format!("pool {p} workspace {i} has columns but no focus"));
                }
                Some(focus) if workspace.position(focus).is_none() => {
                    return Err(format!(
                        "pool {p} workspace {i} focuses window {focus}, which is not on it"
                    ));
                }
                _ => {}
            }
            if let Some((opened, origin)) = workspace.origin
                && (opened == origin
                    || workspace.focus != Some(opened)
                    || workspace.position(origin).is_none())
            {
                return Err(format!(
                    "pool {p} workspace {i} remembers origin {origin} for {opened}, \
                     which is not a column returning focus to another"
                ));
            }
            if let Some(fullscreen) = workspace.fullscreen
                && workspace.focus != Some(fullscreen)
            {
                return Err(format!(
                    "pool {p} workspace {i} has fullscreen window {fullscreen}, \
                     which is not its track focus"
                ));
            }
            if let Some(area) = pool.area() {
                let settled = workspace.arrange(&state.config.style, area).scroll;
                if settled != workspace.scroll {
                    return Err(format!(
                        "pool {p} workspace {i} stores scroll {:?}, arrange settles at {settled:?}",
                        workspace.scroll
                    ));
                }
            }
        }
    }
    Ok(())
}

fn check_dialogs(state: &State, placed: &mut HashSet<locus_core::WindowId>) -> Result<(), String> {
    for &id in &state.dialogs {
        if !placed.insert(id) {
            return Err(format!("window {id} is placed twice"));
        }
        let Some(Location::Overlay { owner, parent, .. }) =
            state.windows.get(&id).map(|e| e.location)
        else {
            return Err(format!("dialog {id} has no overlay entry"));
        };
        match owner {
            Owner::Window(w) if !state.windows.contains_key(&w) => {
                return Err(format!("dialog {id} is owned by unknown window {w}"));
            }
            Owner::Workspace { pool, workspace }
                if pool >= state.pools.len() || workspace >= state.pools[pool].workspaces.len() =>
            {
                return Err(format!(
                    "dialog {id} owned by workspace {workspace} of pool {pool}, out of range"
                ));
            }
            Owner::Scratchpad(pad) if pad >= state.pads.len() => {
                return Err(format!(
                    "dialog {id} owned by scratchpad {pad}, out of range"
                ));
            }
            _ => {}
        }
        if state.home_of(id).is_none() {
            return Err(format!("dialog {id} is in an owner cycle"));
        }
        if let Some(parent) = parent
            && !state.windows.contains_key(&parent)
        {
            return Err(format!("dialog {id} has unknown parent {parent}"));
        }
    }
    Ok(())
}

fn check_pads(state: &State, placed: &mut HashSet<locus_core::WindowId>) -> Result<(), String> {
    let mut shown = HashSet::new();
    for (i, pad) in state.pads.iter().enumerate() {
        if let PadState::Shown { pool, .. } = pad.state {
            if state.pools.get(pool).is_none_or(|p| p.output.is_none()) {
                return Err(format!(
                    "scratchpad {i} shown on pool {pool} without output"
                ));
            }
            if !shown.insert(pool) {
                return Err(format!("two scratchpads shown on pool {pool}"));
            }
        }
        let Some(window) = pad.state.window() else {
            continue;
        };
        if !placed.insert(window) {
            return Err(format!("window {window} is placed twice"));
        }
        let location = state.windows.get(&window).map(|e| e.location);
        if location != Some(Location::Scratchpad { pad: i }) {
            return Err(format!(
                "scratchpad {i} holds window {window}, whose entry says {location:?}"
            ));
        }
    }
    Ok(())
}

fn check_presets(state: &State) -> Result<(), String> {
    let mut waiting = 0;
    for (preset, p) in state.presets.iter().enumerate() {
        if p.apps.len() != p.def.apps.len() {
            return Err(format!("preset {} has a stale app list", p.def.name));
        }
        for (app, slot) in p.apps.iter().enumerate() {
            let queued = state
                .queue
                .iter()
                .filter(|&&r| r == AppRef { preset, app })
                .count();
            let expected = usize::from(slot.state == AppState::Queued);
            if queued != expected {
                return Err(format!(
                    "preset {} app {app} is {:?} but queued {queued} times",
                    p.def.name, slot.state
                ));
            }
            match slot.state {
                AppState::Waiting { .. } => waiting += 1,
                AppState::Claimed { window } if !state.windows.contains_key(&window) => {
                    return Err(format!(
                        "preset {} app {app} claims unmapped window {window}",
                        p.def.name
                    ));
                }
                AppState::Idle
                | AppState::Queued
                | AppState::Claimed { .. }
                | AppState::Late { .. } => {}
            }
        }
    }
    if waiting > 1 {
        return Err(format!("{waiting} preset apps wait at once"));
    }
    if waiting == 0 && !state.queue.is_empty() {
        return Err("preset apps queued but none waits".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use std::num::{NonZeroU32, NonZeroU64};

    use locus_core::{
        Clock, Command, ManualClock, OutputId, OutputName, Point, PresetName, Rect, Scale, Size,
        WindowId, WindowProps,
    };
    use locus_rules::{Matcher, Pattern, Rule, RuleEffects, RuleExample, RuleName, RuleSet};

    use super::*;
    use crate::model::Pool;
    use crate::{Event, PresetApp, PresetDef, WmConfig};

    fn window(n: u64) -> WindowId {
        WindowId::from_raw(NonZeroU64::new(n).unwrap())
    }

    /// One output with two tiles on workspace 1 and a dialog of the first.
    fn desktop() -> State {
        let clock = ManualClock::new();
        let mut state = State::new(&WmConfig::default(), RuleSet::compile(vec![]).unwrap());
        state.handle(
            Event::OutputAdded {
                id: OutputId::from_raw(NonZeroU32::MIN),
                name: OutputName::new("DP-1").unwrap(),
                area: Rect::new(Point::origin(), Size::new(1000.0, 500.0)),
                bounds: None,
                scale: Scale::new(1.0),
            },
            &clock,
        );
        for (id, props) in [
            (1, WindowProps::toplevel("a")),
            (2, WindowProps::toplevel("b")),
            (3, WindowProps::toplevel("d").with_parent(window(1))),
        ] {
            state.handle(
                Event::WindowMapped {
                    id: window(id),
                    props,
                },
                &clock,
            );
        }
        check(&state).unwrap();
        assert_eq!(state.dialogs, [window(3)]);
        state
    }

    fn broken(edit: impl FnOnce(&mut State)) -> String {
        let mut state = desktop();
        edit(&mut state);
        check(&state).unwrap_err()
    }

    fn set_owner(state: &mut State, owner: Owner) {
        let entry = state.windows.get_mut(&window(3)).unwrap();
        let Location::Overlay { owner: o, .. } = &mut entry.location else {
            panic!("not a dialog");
        };
        *o = owner;
    }

    #[test]
    fn missing_workspaces_are_found() {
        let err = broken(|s| {
            s.pools[0].workspaces.pop();
        });
        assert!(err.contains("workspaces, config says"), "{err}");
    }

    #[test]
    fn a_previous_workspace_out_of_range_is_found() {
        let mut state = desktop();
        let count = state.pools[0].workspaces.len();
        state.pools[0].previous = Some(count - 1);
        check(&state).unwrap();
        state.pools[0].previous = Some(count);
        let err = check(&state).unwrap_err();
        assert!(err.contains("previous workspace"), "{err}");
    }

    #[test]
    fn a_parked_pool_beside_another_is_found() {
        let err = broken(|s| {
            let parked = Pool::new(&s.config, None);
            s.pools.push(parked);
        });
        assert!(err.contains("parked pool"), "{err}");
    }

    #[test]
    fn a_tile_whose_entry_points_elsewhere_is_found() {
        let err = broken(|s| {
            s.windows.get_mut(&window(1)).unwrap().location = Location::Track {
                pool: 0,
                workspace: 1,
            };
        });
        assert!(err.contains("its entry says"), "{err}");
    }

    #[test]
    fn columns_without_focus_are_found() {
        let err = broken(|s| s.pools[0].workspaces[0].focus = None);
        assert!(err.contains("has columns but no focus"), "{err}");
    }

    #[test]
    fn focus_off_the_workspace_is_found() {
        let err = broken(|s| s.pools[0].workspaces[0].focus = Some(window(99)));
        assert!(err.contains("which is not on it"), "{err}");
    }

    #[test]
    fn a_stale_origin_is_found() {
        for origin in [
            (window(1), window(2)),
            (window(2), window(2)),
            (window(2), window(99)),
        ] {
            let err = broken(|s| s.pools[0].workspaces[0].origin = Some(origin));
            assert!(err.contains("remembers origin"), "{err}");
        }
    }

    #[test]
    fn fullscreen_off_the_track_focus_is_found() {
        for fullscreen in [window(1), window(99)] {
            let err = broken(|s| s.pools[0].workspaces[0].fullscreen = Some(fullscreen));
            assert!(err.contains("not its track focus"), "{err}");
        }
    }

    #[test]
    fn a_dialog_of_an_unknown_window_is_found() {
        let err = broken(|s| set_owner(s, Owner::Window(window(99))));
        assert!(err.contains("owned by unknown window"), "{err}");
    }

    #[test]
    fn a_dialog_of_a_workspace_out_of_range_is_found() {
        let err = broken(|s| {
            set_owner(
                s,
                Owner::Workspace {
                    pool: 0,
                    workspace: 99,
                },
            );
        });
        assert!(err.contains("out of range"), "{err}");
        let err = broken(|s| {
            set_owner(
                s,
                Owner::Workspace {
                    pool: 9,
                    workspace: 0,
                },
            );
        });
        assert!(err.contains("out of range"), "{err}");
    }

    #[test]
    fn a_dialog_of_a_scratchpad_out_of_range_is_found() {
        let err = broken(|s| set_owner(s, Owner::Scratchpad(5)));
        assert!(err.contains("scratchpad 5, out of range"), "{err}");
    }

    fn with_presets(apps: [AppState; 3]) -> Result<(), String> {
        let mut state = desktop();
        let app = |n: usize| PresetApp {
            command: Command::new(["true"]).unwrap(),
            rule: Rule::new(
                RuleName::new(format!("preset:p/{n}")).unwrap(),
                Matcher::app_id(Pattern::exact("a")),
                RuleEffects::default().with_slot(1),
            )
            .example(RuleExample::matches(WindowProps::toplevel("a"))),
        };
        state.presets = crate::preset::build(&[PresetDef {
            name: PresetName::new("p").unwrap(),
            at_start: false,
            apps: vec![app(1), app(2), app(3)],
        }]);
        for (i, app) in apps.into_iter().enumerate() {
            state.presets[0].apps[i].state = app;
        }
        check(&state)
    }

    #[test]
    fn preset_app_states_are_checked() {
        let since = ManualClock::new().now();
        let waiting = AppState::Waiting { since };
        let claimed = |n| AppState::Claimed { window: window(n) };
        with_presets([waiting, claimed(1), AppState::Idle]).unwrap();
        let err = with_presets([waiting, waiting, AppState::Idle]).unwrap_err();
        assert!(err.contains("2 preset apps wait at once"), "{err}");
        let err = with_presets([waiting, waiting, waiting]).unwrap_err();
        assert!(err.contains("3 preset apps wait at once"), "{err}");
        let err = with_presets([claimed(99), AppState::Idle, AppState::Idle]).unwrap_err();
        assert!(err.contains("claims unmapped window"), "{err}");
    }

    #[test]
    #[should_panic(expected = "wm invariant violated: pool 0 workspace 0 has columns but no focus")]
    fn check_invariants_panics_on_a_broken_state() {
        let mut state = desktop();
        state.pools[0].workspaces[0].focus = None;
        state.check_invariants();
    }
}
