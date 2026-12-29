//! Read-only keyboard activity from existing project pointer tracks.
//! The event alphabet is closed: no key codes, text or arbitrary labels.
use crate::project::{Project, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Typing,
    Command,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    SelectAll,
    Find,
    Save,
}
impl Activity {
    pub fn shortcut(self) -> Option<&'static str> {
        Some(match self {
            Self::Typing => return None,
            Self::Command => "⌘",
            Self::Copy => "⌘ C",
            Self::Cut => "⌘ X",
            Self::Paste => "⌘ V",
            Self::Undo => "⌘ Z",
            Self::Redo => "⇧ ⌘ Z",
            Self::SelectAll => "⌘ A",
            Self::Find => "⌘ F",
            Self::Save => "⌘ S",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub time: f64,
    pub activity: Activity,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Style {
    pub scale: f64,
    pub opacity: f64,
    pub background_opacity: f64,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            scale: 1.,
            opacity: 1.,
            background_opacity: 0.81,
        }
    }
}
impl Style {
    pub fn normalized(self) -> Self {
        Self {
            scale: self.scale.clamp(0.5, 1.6),
            opacity: self.opacity.clamp(0., 1.),
            background_opacity: self.background_opacity.clamp(0., 1.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub activity: Activity,
    pub visibility: f64,
    pub typing_phase: f64,
    pub style: Style,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub start: f64,
    pub end: f64,
    pub activity: Activity,
    pub hidden: bool,
    pub muted: bool,
}

impl Clip {
    pub fn frame(&self, t: f64, style: Style) -> Frame {
        let d = (self.end - self.start).max(f64::EPSILON);
        let enter = (t - self.start) / 0.39f64.min(d * 0.62);
        let leave = (self.end - t) / 0.205f64.min(d * 0.32);
        let visibility = ease(enter).min(1. - ease(1. - leave));
        Frame {
            activity: self.activity,
            visibility,
            typing_phase: if self.activity == Activity::Typing {
                (t - self.start).rem_euclid(1.)
            } else {
                0.
            },
            style: style.normalized(),
        }
    }
}

fn ease(u: f64) -> f64 {
    if u <= 0. || u >= 1. {
        return u.clamp(0., 1.);
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..22 {
        let t = (lo + hi) * 0.5;
        let inv = 1. - t;
        let x = 3. * inv * inv * t * 0.48 + 3. * inv * t * t * 0.21 + t * t * t;
        if x < u {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    t * t * (3. - 2. * t)
}

fn tick(time: f64) -> i64 {
    (time * 1_000_000.).round() as i64
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Edit {
    hidden: bool,
    muted: bool,
    removed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    timing_group: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Part {
    id: String,
    group: String,
    activity: Activity,
    start: f64,
    end: f64,
    edit: Edit,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edits {
    #[serde(default)]
    markers: BTreeMap<i64, Edit>,
    #[serde(default)]
    parts: Vec<Part>,
}
impl Edits {
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty() && self.parts.is_empty()
    }
    pub(crate) fn split(&mut self, source: f64) -> Self {
        let mut right = Self {
            markers: self.markers.split_off(&tick(source)),
            parts: vec![],
        };
        for piece in &mut self.parts {
            if piece.end > source {
                right.parts.push(Part {
                    start: piece.start.max(source),
                    ..piece.clone()
                });
                piece.end = source;
            }
        }
        self.parts.retain(|p| p.end > p.start);
        right
    }
    pub(crate) fn merge(&mut self, next: Self) {
        self.markers.extend(next.markers);
        for incoming in next.parts {
            if let Some(left) = self.parts.iter_mut().find(|p| {
                p.id == incoming.id
                    && p.edit == incoming.edit
                    && (p.end - incoming.start).abs() < 1e-7
            }) {
                left.end = incoming.end;
            } else {
                self.parts.push(incoming);
            }
        }
    }
}

use std::{cell::RefCell, ops::Range, sync::Arc};
#[derive(Clone)]
struct Clock {
    owner: usize,
    video: usize,
    inserted: bool,
    begin: f64,
    end: f64,
    source: f64,
    duration: f64,
    rate: f64,
    events: Arc<[Event]>,
    edits: Edits,
}
impl Clock {
    fn output(&self, time: f64) -> f64 {
        (self.begin + (time - self.source) / self.rate).clamp(self.begin, self.end)
    }
    fn local(&self, time: f64) -> f64 {
        self.source + (time - self.begin) * self.rate
    }
    fn continues(&self, next: &Self) -> bool {
        !next.inserted
            && self.video == next.video
            && (self.source + self.duration - next.source).abs() < 1e-7
    }
}
#[derive(Clone)]
struct Item {
    clip: Clip,
    run: Range<usize>,
    limits: (f64, f64),
    markers: Vec<(usize, i64)>,
    timed: Option<(String, String)>,
}

#[derive(Default)]
struct Index {
    clocks: Vec<Clock>,
    items: Vec<Item>,
    windows: Vec<Clip>,
    sounds: Vec<Event>,
}
thread_local! {
    // The same immutable event arrays are shared with undo snapshots.
    // Keep one editable occurrence map per preview / rendering thread.
    static LAST:RefCell<Index>=RefCell::new(Index::default());
}

impl Index {
    fn matches(&self, p: &Project) -> bool {
        self.clocks.len() == p.segments.len()
            && self.clocks.iter().zip(&p.segments).all(|(clock, s)| {
                s.source == clock.video
                    && s.start == clock.source
                    && s.duration == clock.duration
                    && s.speed == clock.rate
                    && clock.edits == s.keyboard
                    && p.sources.get(s.source).is_some_and(|src| {
                        src.inserted.is_some() == clock.inserted
                            && Arc::ptr_eq(&src.keyboard, &clock.events)
                    })
            })
    }
    fn build(p: &Project) -> Self {
        let mut index = Self::default();
        let mut output = 0.;
        for (owner, s) in p.segments.iter().enumerate() {
            let Some(src) = p.sources.get(s.source) else {
                return Self::default();
            };
            if !s.length().is_finite() || s.length() <= 0. {
                return Self::default();
            }
            let end = output + s.length();
            index.clocks.push(Clock {
                owner,
                video: s.source,
                inserted: src.inserted.is_some(),
                begin: output,
                end,
                source: s.start,
                duration: s.duration,
                rate: s.speed,
                events: src.keyboard.clone(),
                edits: s.keyboard.clone(),
            });
            output = end;
        }
        let mut at = 0;
        while at < index.clocks.len() {
            if index.clocks[at].inserted {
                at += 1;
                continue;
            }
            let mut end = at + 1;
            while end < index.clocks.len() && index.clocks[end - 1].continues(&index.clocks[end]) {
                end += 1;
            }
            index.run(at..end);
            at = end;
        }
        index
    }
    fn run(&mut self, run: Range<usize>) {
        let from = self.clocks[run.start].begin;
        let to = self.clocks[run.end - 1].end;
        let mut items: Vec<Item> = Vec::new();
        let mut previous: Option<Event> = None;
        let mut previous_shown = false;
        for clock in &self.clocks[run.clone()] {
            let first = clock.events.partition_point(|e| e.time < clock.source);
            let last = clock
                .events
                .partition_point(|e| e.time < clock.source + clock.duration);
            for event in &clock.events[first..last] {
                let time = clock.output(event.time);
                let activity = event.activity;
                let key = tick(event.time);
                let edit = clock.edits.markers.get(&key).cloned().unwrap_or_default();
                let audible = match &edit.timing_group {
                    Some(group) => clock.edits.parts.iter().any(|part| {
                        part.group == *group
                            && tick(part.start) <= key
                            && key < tick(part.end)
                            && !part.edit.muted
                            && !part.edit.removed
                    }),
                    None => !edit.removed && !edit.muted,
                };
                if audible {
                    self.sounds.push(Event { time, activity });
                }
                let typing = activity == Activity::Typing;
                let joins = previous
                    .is_some_and(|v| typing && v.activity == activity && time - v.time <= 1.8);
                if let Some(item) = items.last_mut().filter(|_| previous_shown) {
                    item.clip.end = if joins { time } else { item.clip.end.min(time) };
                }
                previous = Some(Event { time, activity });
                let merge = joins && previous_shown;
                previous_shown = !edit.removed && edit.timing_group.is_none();
                if !previous_shown {
                    continue;
                }
                let end = (time + if typing { 1.25 } else { 1.05 }).min(to);
                if let Some(item) = items
                    .last_mut()
                    .filter(|i| merge && i.clip.hidden == edit.hidden && i.clip.muted == edit.muted)
                {
                    item.clip.end = end;
                    item.markers.push((clock.owner, key));
                } else {
                    items.push(Item {
                        clip: Clip {
                            start: time,
                            end,
                            activity,
                            hidden: edit.hidden,
                            muted: edit.muted,
                        },
                        limits: (from, to),
                        run: run.clone(),
                        timed: None,
                        markers: vec![(clock.owner, key)],
                    });
                }
            }
        }
        for clock in &self.clocks[run.clone()] {
            for part in &clock.edits.parts {
                let start = clock.output(part.start);
                let end = clock.output(part.end);
                if end <= start || part.edit.removed {
                    continue;
                }
                items.push(Item {
                    clip: Clip {
                        start,
                        end,
                        activity: part.activity,
                        hidden: part.edit.hidden,
                        muted: part.edit.muted,
                    },
                    run: run.clone(),
                    limits: (from, to),
                    markers: Vec::new(),
                    timed: Some((part.id.clone(), part.group.clone())),
                });
            }
        }
        items.sort_by(|a, b| a.clip.start.total_cmp(&b.clip.start));
        let base = self.items.len();
        for item in items {
            if self.items.len() > base {
                let last = self.items.last_mut().unwrap();
                if last.timed.is_some() && last.timed == item.timed {
                    last.clip.end = item.clip.end;
                    continue;
                }
                last.clip.end = last.clip.end.min(item.clip.start);
            }
            self.items.push(item);
        }
        for i in base..self.items.len() {
            let low = if i == base {
                from
            } else {
                self.items[i - 1].clip.end
            };
            let high = self.items.get(i + 1).map_or(to, |v| v.clip.start);
            self.items[i].limits = (low, high);
            let item = &self.items[i];
            let clip = item.clip;
            if clip.hidden || clip.end <= clip.start {
                continue;
            }
            let same_group = i > base
                && item
                    .timed
                    .as_ref()
                    .zip(self.items[i - 1].timed.as_ref())
                    .is_some_and(|(a, b)| a.1 == b.1);
            if let Some(last) = self.windows.last_mut().filter(|last| {
                i > base
                    && last.activity == clip.activity
                    && (clip.activity == Activity::Typing || same_group)
                    && (last.end - clip.start).abs() < 1e-7
            }) {
                last.end = clip.end;
            } else {
                self.windows.push(Clip {
                    muted: false,
                    ..clip
                });
            }
        }
    }
}

impl Project {
    fn keyboard_index<T>(&self, f: impl FnOnce(&Index) -> T) -> T {
        LAST.with(|cache| {
            let mut index = cache.borrow_mut();
            if !index.matches(self) {
                *index = Index::build(self);
            }
            f(&index)
        })
    }
    pub fn keyboard_clips(&self) -> Vec<Clip> {
        self.keyboard_index(|i| i.items.iter().map(|v| v.clip).collect())
    }
    pub fn keyboard_windows(&self) -> Vec<Clip> {
        self.keyboard_index(|i| i.windows.clone())
    }
    pub fn keyboard_sounds(&self) -> Vec<Event> {
        self.keyboard_index(|i| i.sounds.clone())
    }
    pub fn keyboard_limits(&self, index: usize) -> Option<(f64, f64)> {
        self.keyboard_index(|i| i.items.get(index).map(|v| v.limits))
    }
    pub fn keyboard_hint(&self, time: f64) -> Option<Frame> {
        if !self.show_keyboard || self.keyboard_style.opacity <= 0. || !time.is_finite() {
            return None;
        }
        self.keyboard_index(|i| {
            let n = i.windows.partition_point(|v| v.start <= time);
            let clip = i.windows.get(n.checked_sub(1)?)?;
            (time < clip.end).then(|| clip.frame(time, self.keyboard_style))
        })
    }
    fn keyboard_item(&self, index: usize) -> Result<Item> {
        self.keyboard_index(|i| i.items.get(index).cloned())
            .ok_or_else(|| "找不到键盘提示".into())
    }
    pub fn edit_keyboard(
        &mut self,
        index: usize,
        hidden: bool,
        muted: bool,
        removed: bool,
    ) -> Result<()> {
        let item = self.keyboard_item(index)?;
        let edit = Edit {
            hidden,
            muted,
            removed,
            timing_group: None,
        };
        if let Some((id, _)) = item.timed {
            for s in &mut self.segments[item.run] {
                for part in s.keyboard.parts.iter_mut().filter(|p| p.id == id) {
                    part.edit = edit.clone();
                }
            }
        } else {
            for (owner, tick) in item.markers {
                let changes = &mut self.segments[owner].keyboard.markers;
                if edit == Edit::default() {
                    changes.remove(&tick);
                } else {
                    changes.insert(tick, edit.clone());
                }
            }
        }
        Ok(())
    }
    pub fn adjust_keyboard(
        &mut self,
        index: usize,
        start: f64,
        end: f64,
        split: Option<f64>,
    ) -> Result<usize> {
        let item = self.keyboard_item(index)?;
        let clip = item.clip;
        if !start.is_finite()
            || !end.is_finite()
            || start < item.limits.0
            || end > item.limits.1
            || end <= start
            || end - start + 1e-9 < 0.05f64.min(clip.end - clip.start)
            || match split {
                Some(t) => {
                    !t.is_finite()
                        || t - start < 0.05 - 1e-9
                        || end - t < 0.05 - 1e-9
                        || start != clip.start
                        || end != clip.end
                }
                None => start == clip.start && end == clip.end,
            }
        {
            return Err("键盘提示范围无效，切分后每段至少 0.05 秒".into());
        }
        let uuid = || uuid::Uuid::new_v4().to_string().to_uppercase();
        let (first, group) = item.timed.unwrap_or_else(|| (uuid(), uuid()));
        let second = split.map(|_| uuid());
        let clocks = self.keyboard_index(|i| i.clocks[item.run.clone()].to_vec());
        for (owner, key) in item.markers {
            self.segments[owner].keyboard.markers.insert(
                key,
                Edit {
                    timing_group: Some(group.clone()),
                    ..Default::default()
                },
            );
        }
        for clock in clocks {
            let parts = &mut self.segments[clock.owner].keyboard.parts;
            parts.retain(|part| part.id != first);
            let mut append = |id: &str, a: f64, b: f64| {
                let start = a.max(clock.begin);
                let end = b.min(clock.end);
                if start < end {
                    parts.push(Part {
                        id: id.into(),
                        group: group.clone(),
                        start: clock.local(start),
                        end: clock.local(end),
                        activity: clip.activity,
                        edit: Edit {
                            hidden: clip.hidden,
                            muted: clip.muted,
                            ..Default::default()
                        },
                    });
                }
            };
            append(&first, start, split.unwrap_or(end));
            if let Some((cut, id)) = split.zip(second.as_ref()) {
                append(id, cut, end);
            }
        }
        Ok(index + usize::from(split.is_some()))
    }
}

// Swift stores sparse exceptions by occurrence UUID and source microsecond.
// Linux edits travel with the Segment, even when its output index changes.
const FULL: &str = "00000000-0000-4000-8000-000000000001";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Document {
    segments: BTreeMap<String, BTreeMap<i64, Edit>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parts: BTreeMap<String, Vec<Part>>,
}

fn normalize_id(value: &mut String) -> Result<()> {
    *value = uuid::Uuid::parse_str(value)
        .map_err(|_| "键盘提示标识无效")?
        .to_string()
        .to_ascii_uppercase();
    Ok(())
}

impl Project {
    pub fn has_keyboard_activity(&self) -> bool {
        self.keyboard_index(|i| {
            !i.items.is_empty()
                || i.clocks.iter().any(|c| {
                    let at = c.events.partition_point(|e| e.time < c.source);
                    !c.inserted
                        && c.events
                            .get(at)
                            .is_some_and(|e| e.time < c.source + c.duration)
                })
        })
    }

    pub(crate) fn decode_keyboard(&mut self, timeline: &Value) -> Result<()> {
        self.show_keyboard = timeline["showsKeyboardHints"] == true;
        if !timeline["keyboardHintStyle"].is_null() {
            self.keyboard_style =
                serde_json::from_value::<Style>(timeline["keyboardHintStyle"].clone())
                    .map_err(|_| "键盘提示样式无效")?
                    .normalized();
        }
        if timeline["keyboardEdits"].is_null() {
            return Ok(());
        }
        let mut document: Document = serde_json::from_value(timeline["keyboardEdits"].clone())
            .map_err(|_| "键盘提示编辑记录无效")?;
        let segments = &timeline["sourceSequence"]["segments"];
        for (i, segment) in self.segments.iter_mut().enumerate() {
            if self.sources[segment.source].inserted.is_some() {
                continue;
            }
            let id = segments[i]["id"].as_str().unwrap_or(FULL);
            let key = id.to_ascii_uppercase();
            let mut markers = document
                .segments
                .remove(&key)
                .or_else(|| document.segments.remove(&id.to_ascii_lowercase()))
                .unwrap_or_default();
            let mut parts = document
                .parts
                .remove(&key)
                .or_else(|| document.parts.remove(&id.to_ascii_lowercase()))
                .unwrap_or_default();
            for edit in markers.values_mut() {
                if let Some(group) = edit.timing_group.as_mut() {
                    normalize_id(group)?;
                }
            }
            for part in &mut parts {
                normalize_id(&mut part.id)?;
                normalize_id(&mut part.group)?;
                if !(part.start >= 0. && part.end > part.start && part.end.is_finite())
                    || part.edit.timing_group.is_some()
                {
                    return Err("键盘提示时段无效".into());
                }
            }
            segment.keyboard = Edits { markers, parts };
        }
        Ok(())
    }
    pub(crate) fn encode_keyboard(&self, timeline: &mut Value) -> Result<()> {
        let mut doc = Document::default();
        for (i, segment) in self.segments.iter().enumerate() {
            let edits = &segment.keyboard;
            if edits.is_empty() {
                continue;
            }
            let id = timeline["sourceSequence"]["segments"][i]["id"]
                .as_str()
                .ok_or("主轨缺少键盘提示标识")?;
            if !edits.markers.is_empty() {
                doc.segments.insert(id.to_owned(), edits.markers.clone());
            }
            if !edits.parts.is_empty() {
                doc.parts.insert(id.to_owned(), edits.parts.clone());
            }
        }
        if !doc.segments.is_empty() || !doc.parts.is_empty() {
            timeline["keyboardEdits"] = serde_json::to_value(doc).map_err(|e| e.to_string())?;
        }
        if self.show_keyboard
            || self.keyboard_style != Style::default()
            || self.sources.iter().any(|s| !s.keyboard.is_empty())
        {
            timeline["showsKeyboardHints"] = Value::Bool(self.show_keyboard);
            timeline["keyboardHintStyle"] = serde_json::to_value(self.keyboard_style.normalized())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "../../Tests/RecorderCoreTests/KeyboardHintsTests.rs"]
mod tests;
