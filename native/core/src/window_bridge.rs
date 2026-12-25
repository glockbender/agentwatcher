//! The rules about where the app's windows stand, for a shell that asks through the bridge
//! (`geometry`, `widget_frame`, `waiting_beacon`): the widget's edge strips, what is lit and the
//! frame a drag on an edge gives, where the widget and a hover card open, how many rows hide past
//! the list's edges, and where the waiting beacon stands, on which screens, and what it says.
//!
//! Every rule answers from the rectangles it is given and asks nothing back. Rectangles travel as
//! the shell holds them — `x`, `y`, `width`, `height`, a negative size included — and come back
//! the same way. Which screens the beacon stands on is asked in two halves: the core says none,
//! every one or the full-screen ones, and only for the last does the shell ask the system which
//! those are, as Swift did.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::geometry::{Point, Rect, Size};
use crate::waiting_beacon::{self, OtherWindow};
use crate::widget_frame::{self, Edge, EdgeZone};
use crate::widget_settings::WaitingBeaconScope;

/// A point as the shell sends it.
#[derive(Deserialize, Clone, Copy)]
pub(crate) struct PointForm {
    x: f64,
    y: f64,
}

/// A size as the shell sends it.
#[derive(Deserialize, Clone, Copy)]
pub(crate) struct SizeForm {
    width: f64,
    height: f64,
}

/// A rectangle as the shell sends it: its origin and its size, unstandardized.
#[derive(Deserialize, Clone, Copy)]
pub(crate) struct RectForm {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Another application's window: its process and its bounds, counted down from the top left of
/// the primary screen.
#[derive(Deserialize)]
pub(crate) struct WindowForm {
    owner: i64,
    bounds: RectForm,
}

/// One question, named by its rule.
#[derive(Deserialize)]
#[serde(tag = "rule")]
pub(crate) enum Rule {
    /// The strips along the widget's edges, `thickness` deep.
    #[serde(rename = "edgeZones")]
    EdgeZones { bounds: RectForm, thickness: f64 },
    /// The strip under a point, or `null` for the middle.
    #[serde(rename = "zone")]
    Zone { point: PointForm, bounds: RectForm },
    /// The windows onto the outline that are lit for an edge.
    #[serde(rename = "highlightRects")]
    HighlightRects {
        edge: String,
        bounds: RectForm,
        depth: f64,
        #[serde(rename = "cornerRun")]
        corner_run: f64,
    },
    /// Where the widget lands for a drag on an edge.
    #[serde(rename = "resizedFrame")]
    ResizedFrame {
        initial: RectForm,
        edge: String,
        delta: PointForm,
        minimum: SizeForm,
    },
    /// Where the widget opens.
    #[serde(rename = "origin")]
    Origin {
        #[serde(rename = "savedOrigin")]
        saved_origin: Option<PointForm>,
        size: SizeForm,
        #[serde(rename = "visibleFrames")]
        visible_frames: Vec<RectForm>,
        #[serde(rename = "primaryVisibleFrame")]
        primary_visible_frame: RectForm,
        margin: f64,
    },
    /// Where the widget goes on "reset place".
    #[serde(rename = "centeredOrigin")]
    CenteredOrigin {
        size: SizeForm,
        #[serde(rename = "visibleFrame")]
        visible_frame: RectForm,
    },
    /// Where a row's hover card opens.
    #[serde(rename = "cardOrigin")]
    CardOrigin {
        row: RectForm,
        size: SizeForm,
        #[serde(rename = "visibleFrame")]
        visible_frame: Option<RectForm>,
    },
    /// How many rows are past each edge of the list.
    #[serde(rename = "hiddenRows")]
    HiddenRows {
        #[serde(rename = "rowFrames")]
        row_frames: Vec<RectForm>,
        visible: RectForm,
    },
    /// Which screens the beacon stands on: `"none"`, `"all"` or `"fullScreen"`, the last being
    /// the screens the shell finds covered.
    #[serde(rename = "beaconScreens")]
    BeaconScreens {
        #[serde(rename = "waitingCount")]
        waiting_count: usize,
        enabled: bool,
        scope: String,
    },
    /// Where the beacon stands on a screen.
    #[serde(rename = "beaconFrame")]
    BeaconFrame {
        screen: RectForm,
        #[serde(rename = "menuHeight")]
        menu_height: f64,
        right: bool,
        inset: f64,
    },
    /// Whether one application's windows cover the screen.
    #[serde(rename = "isCovered")]
    IsCovered {
        frame: RectForm,
        #[serde(rename = "topInset")]
        top_inset: f64,
        #[serde(rename = "primaryHeight")]
        primary_height: f64,
        windows: Vec<WindowForm>,
    },
    /// What the beacon shows and says for a count.
    #[serde(rename = "beaconCount")]
    BeaconCount { count: usize },
    /// The sizes the rules hold, for a shell that holds them too: the edge strips' depth, the lit
    /// band's depth for a corner radius, a corner's run, the gap under a row, the share of a row
    /// that hides it and the beacon's side.
    #[serde(rename = "constants")]
    Constants {
        #[serde(rename = "cornerRadius")]
        corner_radius: f64,
    },
}

/// The answer to `rule`, or `None` when it names an edge or a scope no rule knows.
pub(crate) fn answer(rule: Rule) -> Option<Value> {
    Some(match rule {
        Rule::EdgeZones { bounds, thickness } => Value::Array(
            widget_frame::edge_zones(rect(bounds), thickness)
                .iter()
                .map(zone_form)
                .collect(),
        ),
        Rule::Zone { point, bounds } => widget_frame::zone(self::point(point), rect(bounds))
            .as_ref()
            .map_or(Value::Null, zone_form),
        Rule::HighlightRects {
            edge: named,
            bounds,
            depth,
            corner_run,
        } => Value::Array(
            widget_frame::highlight_rects(edge(&named)?, rect(bounds), depth, corner_run)
                .iter()
                .map(rect_form)
                .collect(),
        ),
        Rule::ResizedFrame {
            initial,
            edge: named,
            delta,
            minimum,
        } => rect_form(&widget_frame::resized_frame(
            rect(initial),
            edge(&named)?,
            point(delta),
            size(minimum),
        )),
        Rule::Origin {
            saved_origin,
            size: widget,
            visible_frames,
            primary_visible_frame,
            margin,
        } => point_form(widget_frame::origin(
            saved_origin.map(point),
            size(widget),
            &visible_frames.into_iter().map(rect).collect::<Vec<_>>(),
            rect(primary_visible_frame),
            margin,
        )),
        Rule::CenteredOrigin {
            size: widget,
            visible_frame,
        } => point_form(widget_frame::centered_origin(
            size(widget),
            rect(visible_frame),
        )),
        Rule::CardOrigin {
            row,
            size: card,
            visible_frame,
        } => point_form(widget_frame::card_origin(
            rect(row),
            size(card),
            visible_frame.map(rect),
        )),
        Rule::HiddenRows {
            row_frames,
            visible,
        } => {
            let rows: Vec<Rect> = row_frames.into_iter().map(rect).collect();
            let hidden = widget_frame::hidden_rows(&rows, rect(visible));
            json!({ "above": hidden.above, "below": hidden.below })
        }
        Rule::BeaconScreens {
            waiting_count,
            enabled,
            scope,
        } => beacon_screens(waiting_count, enabled, &scope)?,
        Rule::BeaconFrame {
            screen,
            menu_height,
            right,
            inset,
        } => rect_form(&waiting_beacon::frame(
            rect(screen),
            menu_height,
            right,
            inset,
        )),
        Rule::IsCovered {
            frame,
            top_inset,
            primary_height,
            windows,
        } => is_covered(frame, top_inset, primary_height, windows),
        Rule::BeaconCount { count } => json!({
            "title": waiting_beacon::count_title(count),
            "accessibilityLabel": waiting_beacon::accessibility_label(count),
        }),
        Rule::Constants { corner_radius } => constants(corner_radius),
    })
}

/// Which screens the beacon stands on. One stand-in screen goes to the rule: it either drops it,
/// keeps it, or asks which are full screen — and only that last answer sends the shell to the
/// system.
fn beacon_screens(waiting_count: usize, enabled: bool, scope: &str) -> Option<Value> {
    let scope = WaitingBeaconScope::named(scope)?;
    let mut asked = false;
    let kept = waiting_beacon::target_screens(waiting_count, enabled, scope, &[()], |_| {
        asked = true;
        Vec::new()
    });
    Some(json!(if asked {
        "fullScreen"
    } else if kept.is_empty() {
        "none"
    } else {
        "all"
    }))
}

/// The sizes the rules hold, which the shell holds too.
fn constants(corner_radius: f64) -> Value {
    json!({
        "edgeThickness": widget_frame::EDGE_THICKNESS,
        "highlightThickness": widget_frame::HIGHLIGHT_THICKNESS,
        "bandDepth": widget_frame::band_depth(corner_radius),
        "cornerRun": widget_frame::CORNER_RUN,
        "cardRowGap": widget_frame::CARD_ROW_GAP,
        "hiddenRowFraction": widget_frame::HIDDEN_ROW_FRACTION,
        "screenMargin": widget_frame::SCREEN_MARGIN,
        "mostRowsFollowed": widget_frame::MOST_ROWS_FOLLOWED,
        "beaconSide": waiting_beacon::SIDE,
    })
}

fn is_covered(
    frame: RectForm,
    top_inset: f64,
    primary_height: f64,
    windows: Vec<WindowForm>,
) -> Value {
    let windows: Vec<OtherWindow<i64>> = windows
        .into_iter()
        .map(|window| OtherWindow {
            owner: window.owner,
            bounds: rect(window.bounds),
        })
        .collect();
    json!(waiting_beacon::is_covered(
        rect(frame),
        top_inset,
        primary_height,
        &windows
    ))
}

const fn point(form: PointForm) -> Point {
    Point::new(form.x, form.y)
}

const fn size(form: SizeForm) -> Size {
    Size::new(form.width, form.height)
}

const fn rect(form: RectForm) -> Rect {
    Rect::new(form.x, form.y, form.width, form.height)
}

fn point_form(point: Point) -> Value {
    json!({ "x": point.x, "y": point.y })
}

fn rect_form(rect: &Rect) -> Value {
    json!({
        "x": rect.origin.x,
        "y": rect.origin.y,
        "width": rect.size.width,
        "height": rect.size.height,
    })
}

fn zone_form(zone: &EdgeZone) -> Value {
    json!({ "rect": rect_form(&zone.rect), "edge": edge_name(zone.edge) })
}

/// An edge as Swift's `WidgetEdgeHighlight.Edge` spells it.
fn edge(name: &str) -> Option<Edge> {
    Some(match name {
        "left" => Edge::Left,
        "right" => Edge::Right,
        "bottom" => Edge::Bottom,
        "top" => Edge::Top,
        "bottomLeft" => Edge::BottomLeft,
        "bottomRight" => Edge::BottomRight,
        "topLeft" => Edge::TopLeft,
        "topRight" => Edge::TopRight,
        _ => return None,
    })
}

const fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Bottom => "bottom",
        Edge::Top => "top",
        Edge::BottomLeft => "bottomLeft",
        Edge::BottomRight => "bottomRight",
        Edge::TopLeft => "topLeft",
        Edge::TopRight => "topRight",
    }
}
