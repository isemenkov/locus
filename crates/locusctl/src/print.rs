use std::io::{self, Write};

use locus_core::{LayoutKind, StateSnapshot, WorkspaceSnapshot};
use locus_ipc::{
    Event, KeyboardLayout, Message, OutputFrameStats, Spread, ToplevelStatus, WindowInfo,
    WindowKind, XwaylandStatus,
};
use serde::Serialize;

/// One compact JSON value per line.
pub(crate) fn json_line(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *out, value)?;
    writeln!(out)?;
    out.flush()
}

#[derive(Serialize)]
struct DebugState<'a> {
    #[serde(flatten)]
    state: &'a StateSnapshot,
    xwayland: Option<&'a XwaylandStatus>,
    keyboard: Option<&'a KeyboardLayout>,
    toplevels: &'a [ToplevelStatus],
}

/// The snapshot with the session's X display, keyboard layout and every
/// toplevel beside it, indented.
pub(crate) fn debug_state(
    out: &mut impl Write,
    state: &StateSnapshot,
    xwayland: Option<&XwaylandStatus>,
    keyboard: Option<&KeyboardLayout>,
    toplevels: &[ToplevelStatus],
) -> io::Result<()> {
    let debug = DebugState {
        state,
        xwayland,
        keyboard,
        toplevels,
    };
    serde_json::to_writer_pretty(&mut *out, &debug)?;
    writeln!(out)
}

pub(crate) fn log_filter(out: &mut impl Write, filter: &str) -> io::Result<()> {
    writeln!(out, "{filter}")
}

pub(crate) fn message(out: &mut impl Write, message: &Message) -> io::Result<()> {
    json_line(out, message)
}

pub(crate) fn event(out: &mut impl Write, event: &Event) -> io::Result<()> {
    json_line(out, event)
}

/// `name text`, one per line, by name.
pub(crate) fn bar_texts(
    out: &mut impl Write,
    texts: &std::collections::BTreeMap<String, String>,
) -> io::Result<()> {
    for (name, text) in texts {
        writeln!(out, "{name} {text}")?;
    }
    Ok(())
}

/// Per output: a `NAME: N frames` line, then the frame time and its parts
/// in microseconds (a part the compositor did not send is left out),
/// damaged share of the output in percent and layers drawn, each as
/// p50/p95/p99/max.
pub(crate) fn frame_stats(out: &mut impl Write, outputs: &[OutputFrameStats]) -> io::Result<()> {
    for stats in outputs {
        writeln!(out, "{}: {} frames", stats.output, stats.frames)?;
        spread(out, "cpu_us", &stats.cpu_us, 1.0)?;
        for (name, part) in [
            ("build_us", &stats.build_us),
            ("render_us", &stats.render_us),
            ("busy_us", &stats.busy_us),
        ] {
            if let Some(part) = part {
                spread(out, name, part, 1.0)?;
            }
        }
        match &stats.damage {
            Some(damage) => spread(out, "damage_%", damage, 100.0)?,
            None => writeln!(out, "  {:<9} not reported by this backend", "damage_%")?,
        }
        spread(out, "elements", &stats.elements, 1.0)?;
    }
    Ok(())
}

fn spread(out: &mut impl Write, name: &str, spread: &Spread, scale: f64) -> io::Result<()> {
    writeln!(
        out,
        "  {name:<9} p50 {:<8.1} p95 {:<8.1} p99 {:<8.1} max {:.1}",
        spread.p50 * scale,
        spread.p95 * scale,
        spread.p99 * scale,
        spread.max * scale,
    )
}

pub(crate) fn version(out: &mut impl Write, protocol: u32, compositor: &str) -> io::Result<()> {
    writeln!(out, "locus {compositor} (protocol {protocol})")
}

/// `output/number layout N windows [active] [urgent]`, one per line.
pub(crate) fn workspaces(out: &mut impl Write, workspaces: &[WorkspaceSnapshot]) -> io::Result<()> {
    for ws in workspaces {
        let output = ws.output.map_or_else(|| "-".to_owned(), |o| o.to_string());
        let n = ws.columns.len();
        write!(
            out,
            "{output}/{} {} {n} window{}",
            ws.number,
            layout(ws.layout),
            if n == 1 { "" } else { "s" }
        )?;
        if ws.active {
            write!(out, " active")?;
        }
        if ws.urgent {
            write!(out, " urgent")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

/// `id kind output=… workspace=… app_id=… title="…" [focused]`, one per line.
pub(crate) fn windows(out: &mut impl Write, windows: &[WindowInfo]) -> io::Result<()> {
    for w in windows {
        let kind = match w.kind {
            WindowKind::Tile => "tile",
            WindowKind::Dialog => "dialog",
            WindowKind::Scratchpad => "scratchpad",
        };
        write!(out, "{} {kind}", w.id)?;
        if let Some(output) = w.output {
            write!(out, " output={output}")?;
        }
        if let Some(workspace) = w.workspace {
            write!(out, " workspace={workspace}")?;
        }
        if let Some(app_id) = &w.app_id {
            write!(out, " app_id={app_id}")?;
        }
        if let Some(title) = &w.title {
            write!(out, " title={title:?}")?;
        }
        if w.focused {
            write!(out, " focused")?;
        }
        writeln!(out)?;
    }
    Ok(())
}

fn layout(kind: LayoutKind) -> &'static str {
    match kind {
        LayoutKind::Scroll => "scroll",
        LayoutKind::Stack => "stack",
        LayoutKind::Grid => "grid",
    }
}
