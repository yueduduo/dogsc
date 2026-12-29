//! A marker belongs to one recording or main-track insert. Its head is
//! projected into each visible use of the same source time. Its length is
//! always measured in output seconds, even across speed and source changes.
use super::*;

pub(super) fn first() -> usize {
    1
}

impl Marker {
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            format!("标记 {}", self.number)
        } else {
            self.name.clone()
        }
    }
    pub fn end(&self, limit: f64) -> f64 {
        (self.time + self.duration.unwrap_or_default())
            .min(limit)
            .max(self.time)
    }
}

impl Project {
    pub fn new_marker(&self, time: f64, duration: Option<f64>, name: String) -> Marker {
        Marker {
            id: Uuid::new_v4(),
            number: self
                .markers
                .iter()
                .map(|m| m.number)
                .max()
                .unwrap_or_default()
                .saturating_add(1),
            name: name.trim().to_owned(),
            time,
            duration,
        }
    }

    /// Select a half-open source interval so a split doesn't duplicate
    /// a bookmark at the cut. Only the last frame may own an end marker.
    pub fn marker_positions(&self, source: usize, at: f64) -> Vec<f64> {
        let mut offset = 0.;
        let mut positions = vec![];
        let origin = self.sources[source]
            .inserted
            .as_ref()
            .map(InsertedMedia::origin);
        for (i, s) in self.segments.iter().enumerate() {
            let same = s.source == source
                || origin.is_some_and(|id| {
                    self.sources[s.source]
                        .inserted
                        .as_ref()
                        .is_some_and(|m| m.origin() == id)
                });
            let delta = at - s.start;
            if same
                && delta >= -1e-9
                && (delta < s.duration - 1e-9
                    || (i + 1 == self.segments.len() && delta <= s.duration + 1e-9))
            {
                positions.push(offset + delta.clamp(0., s.duration) / s.speed);
            }
            offset += s.length();
        }
        positions
    }

    fn project_marker(&mut self, marker: &Marker) {
        let (idx, at) = self.locate(marker.time);
        let positions = self.marker_positions(self.segments[idx].source, at);
        for time in positions {
            if (time - marker.time).abs() >= 1e-9 {
                self.markers.push(Marker {
                    time,
                    ..marker.clone()
                });
            }
        }
        self.markers.push(marker.clone());
    }

    pub fn put_marker(&mut self, mut marker: Marker) -> usize {
        marker.time = marker.time.clamp(0., self.duration());
        self.markers.retain(|m| m.id != marker.id);
        self.project_marker(&marker);
        self.markers
            .sort_by(|a, b| a.time.total_cmp(&b.time).then(a.number.cmp(&b.number)));
        self.markers
            .iter()
            .position(|m| m.id == marker.id && m.time == marker.time)
            .expect("visible marker")
    }

    pub fn remove_marker(&mut self, index: usize) {
        if let Some(id) = self.markers.get(index).map(|m| m.id) {
            self.markers.retain(|m| m.id != id);
        }
    }
    pub fn rename_marker(&mut self, index: usize, name: String) {
        if let Some(id) = self.markers.get(index).map(|m| m.id) {
            for m in self.markers.iter_mut().filter(|m| m.id == id) {
                m.name = name.trim().to_owned();
            }
        }
    }

    /// Pasting footage introduces new occurrences of the same annotation.
    pub fn refresh_markers(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for marker in std::mem::take(&mut self.markers) {
            if seen.insert(marker.id) {
                self.project_marker(&marker);
            }
        }
        self.markers
            .sort_by(|a, b| a.time.total_cmp(&b.time).then(a.number.cmp(&b.number)));
    }
}
