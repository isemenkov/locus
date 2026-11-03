use locus_core::{Action, Logical, OutputId, OutputName, Rect, Scale, Size, WindowId, WindowProps};
use serde::{Deserialize, Serialize};

/// Everything that can change window-management state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "args", rename_all = "snake_case")]
pub enum Event {
    Action(Action),
    /// A window that has not drawn yet: it is configured at the size and
    /// visibility it will get but not placed until [`Event::WindowMapped`].
    WindowPending {
        id: WindowId,
        props: WindowProps,
    },
    WindowMapped {
        id: WindowId,
        props: WindowProps,
    },
    WindowUnmapped(WindowId),
    /// Updates the stored properties. Rules are not re-run: the window stays
    /// where it is.
    WindowPropsChanged {
        id: WindowId,
        props: WindowProps,
    },
    /// The size the client committed. Places dialogs and centres a
    /// fullscreen window drawing smaller than its output; other tiles and
    /// scratchpads ignore it.
    WindowSizeChanged {
        id: WindowId,
        size: Size<Logical>,
    },
    /// The client asked to enter (`on`) or leave fullscreen. A tile that
    /// is its workspace's track focus covers its whole output until it
    /// leaves fullscreen, unmaps or loses the track focus; other windows
    /// ignore it. A window that has not drawn yet keeps the request until
    /// it maps.
    WindowFullscreen {
        id: WindowId,
        on: bool,
    },
    /// `area` is the usable region (bar zones excluded), `bounds` the
    /// whole output; `None` (logs written before it existed) means `area`.
    OutputAdded {
        id: OutputId,
        name: OutputName,
        area: Rect<Logical>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bounds: Option<Rect<Logical>>,
        scale: Scale,
    },
    OutputRemoved(OutputId),
    OutputChanged {
        id: OutputId,
        area: Rect<Logical>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bounds: Option<Rect<Logical>>,
        scale: Scale,
    },
    Urgent(WindowId),
    Tick,
}

impl Event {
    /// The variant name in snake case, for logs and tracing spans.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Action(_) => "action",
            Self::WindowPending { .. } => "window_pending",
            Self::WindowMapped { .. } => "window_mapped",
            Self::WindowUnmapped(_) => "window_unmapped",
            Self::WindowPropsChanged { .. } => "window_props_changed",
            Self::WindowSizeChanged { .. } => "window_size_changed",
            Self::WindowFullscreen { .. } => "window_fullscreen",
            Self::OutputAdded { .. } => "output_added",
            Self::OutputRemoved(_) => "output_removed",
            Self::OutputChanged { .. } => "output_changed",
            Self::Urgent(_) => "urgent",
            Self::Tick => "tick",
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use std::num::{NonZeroU32, NonZeroU64};

    use locus_core::{Point, WidthDelta};

    use super::*;

    #[test]
    fn kinds_name_every_variant() {
        let window = WindowId::from_raw(NonZeroU64::MIN);
        let output = OutputId::from_raw(NonZeroU32::MIN);
        let area = Rect::new(Point::origin(), Size::new(100.0, 100.0));
        let props = WindowProps::toplevel("foot");
        let cases = [
            (Event::Action(Action::FocusNext), "action"),
            (
                Event::WindowPending {
                    id: window,
                    props: props.clone(),
                },
                "window_pending",
            ),
            (
                Event::WindowMapped {
                    id: window,
                    props: props.clone(),
                },
                "window_mapped",
            ),
            (Event::WindowUnmapped(window), "window_unmapped"),
            (
                Event::WindowPropsChanged { id: window, props },
                "window_props_changed",
            ),
            (
                Event::WindowSizeChanged {
                    id: window,
                    size: Size::new(1.0, 1.0),
                },
                "window_size_changed",
            ),
            (
                Event::WindowFullscreen {
                    id: window,
                    on: true,
                },
                "window_fullscreen",
            ),
            (
                Event::OutputAdded {
                    id: output,
                    name: OutputName::new("DP-1").unwrap(),
                    area,
                    bounds: None,
                    scale: Scale::new(1.0),
                },
                "output_added",
            ),
            (Event::OutputRemoved(output), "output_removed"),
            (
                Event::OutputChanged {
                    id: output,
                    area,
                    bounds: None,
                    scale: Scale::new(1.0),
                },
                "output_changed",
            ),
            (Event::Urgent(window), "urgent"),
            (Event::Tick, "tick"),
        ];
        for (event, kind) in cases {
            assert_eq!(event.kind(), kind);
        }
    }

    #[test]
    fn events_round_trip_through_json() {
        let window = WindowId::from_raw(NonZeroU64::MIN);
        let output = OutputId::from_raw(NonZeroU32::MIN);
        let area = Rect::new(Point::new(0.0, 32.0), Size::new(1920.0, 1048.0));
        let events = [
            Event::Action(Action::ResizeColumn(WidthDelta::Pixels(-40))),
            Event::WindowPending {
                id: window,
                props: WindowProps::toplevel("foot"),
            },
            Event::WindowMapped {
                id: window,
                props: WindowProps::toplevel("foot").with_title("shell"),
            },
            Event::WindowUnmapped(window),
            Event::WindowSizeChanged {
                id: window,
                size: Size::new(400.0, 300.0),
            },
            Event::WindowFullscreen {
                id: window,
                on: false,
            },
            Event::OutputAdded {
                id: output,
                name: OutputName::new("DP-1").unwrap(),
                area,
                bounds: Some(Rect::new(Point::origin(), Size::new(1920.0, 1080.0))),
                scale: Scale::new(1.5),
            },
            Event::OutputChanged {
                id: output,
                area,
                bounds: None,
                scale: Scale::new(2.0),
            },
            Event::OutputRemoved(output),
            Event::Urgent(window),
            Event::Tick,
        ];
        for event in events {
            let json = serde_json::to_string(&event).unwrap();
            assert_eq!(
                serde_json::from_str::<Event>(&json).unwrap(),
                event,
                "{json}"
            );
        }
    }

    #[test]
    fn outputs_without_bounds_parse() {
        let json = r#"{"type":"output_added","args":{"id":1,"name":"DP-1","area":{"origin":[0.0,0.0],"size":[10.0,10.0]},"scale":[1.0,null]}}"#;
        let Event::OutputAdded { bounds, .. } = serde_json::from_str(json).unwrap() else {
            panic!("not an output_added");
        };
        assert_eq!(bounds, None);
    }
}
