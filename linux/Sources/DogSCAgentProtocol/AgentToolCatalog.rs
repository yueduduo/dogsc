//! Canonical MCP schemas and the whitelist used to decode all client edits.
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) fn tools() -> Vec<Value> {
    let number = json!({"type":"number"});
    let string = json!({"type":"string"});
    let spec = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({"name":name,"description":description,"inputSchema":{
            "type":"object","properties":properties,"required":required,"additionalProperties":false}})
    };
    vec![
        spec("project_summary","Read project name, output duration and markers.",json!({}), &[]),
        spec("timeline_get","Read main track, zooms, markers, subtitle count and current revision.",json!({}), &[]),
        spec("pointer_events","Read up to 600 clicks in output seconds, with normalized x/y.",
            json!({"from":number,"to":number,"kinds":{"type":"array","items":{"enum":["click"]}}}), &[]),
        spec("subtitles_get","Read subtitle text and timing.",json!({}), &[]),
        spec("subtitles_set","Replace all subtitles. Secondary text becomes a second line.",
            json!({"revision":string,"cues":{"type":"array","items":{"type":"object",
                "properties":{"start":number,"end":number,"text":string,"secondary":string},
                "required":["start","end","text"],"additionalProperties":false}}}), &["cues"]),
        spec("marker_add","Add a point marker or provide a later end in output seconds for a range.",
            json!({"start":number,"end":number,"name":string,"revision":string}), &["start"]),
        spec("zoom_auto","Rebuild automatic zooms from local clicks. Manual zooms are retained.",
            json!({"revision":string}), &[]),
        spec("zoom_add","Zoom on a normalized point in the recording. End includes the fade out. Zooms cannot overlap.",
            json!({"start":number,"end":number,"x":number,"y":number,"scale":number,"revision":string}),
            &["start","end","x","y"]),
        spec("highlight_add","Blur a box (default) or dim the area around it. Coordinates are normalized to the recording, top-left origin.",
            json!({"start":number,"end":number,"x":number,"y":number,"width":number,"height":number,
                "style":{"type":"string","enum":["blur","spotlight"]},"revision":string}),
            &["start","end","x","y","width","height"]),
        spec("timeline_cut","Remove non-overlapping output ranges as a single edit. Other tracks follow the cuts.",
            json!({"revision":string,"ranges":{"type":"array","minItems":1,"maxItems":256,"items":{"type":"object",
                "properties":{"start":number,"end":number},"required":["start","end"],"additionalProperties":false}}}),
            &["ranges"]),
        spec("timeline_undo","Undo the last edit in this MCP session.",json!({"revision":string}), &[]),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Range {
    pub(super) start: f64,
    pub(super) end: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Caption {
    pub(super) start: f64,
    pub(super) end: f64,
    pub(super) text: String,
    pub(super) secondary: Option<String>,
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum Tool {
    ProjectSummary {},
    TimelineGet {},
    PointerEvents {
        from: Option<f64>,
        to: Option<f64>,
        kinds: Option<Vec<String>>,
    },
    SubtitlesGet {},
    SubtitlesSet {
        cues: Vec<Caption>,
    },
    MarkerAdd {
        start: f64,
        end: Option<f64>,
        name: Option<String>,
    },
    ZoomAuto {},
    ZoomAdd {
        start: f64,
        end: f64,
        x: f64,
        y: f64,
        scale: Option<f64>,
    },
    HighlightAdd {
        start: f64,
        end: f64,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        style: Option<String>,
    },
    TimelineCut {
        ranges: Vec<Range>,
    },
    TimelineUndo {},
}
