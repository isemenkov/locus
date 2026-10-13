use std::collections::HashSet;

use crate::State;
use crate::model::{Location, Owner, PadState};

/// The model's invariants; `Err` names the first one broken.
pub(crate) fn check(state: &State) -> Result<(), String> {
    check_pools(state)?;
    let mut placed = HashSet::new();
    check_tracks(state, &mut placed)?;
    check_dialogs(state, &mut placed)?;
    check_pads(state, &mut placed)?;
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
