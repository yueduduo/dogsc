//! Sparse per-segment overrides inherit the project mixer by default.
use super::*;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SegmentAudio {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub microphone_volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_system_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_microphone_muted: Option<bool>,
}
impl SegmentAudio {
    pub fn levels(self, p: &Project) -> (f64, f64) {
        let channel = |v: Option<f64>, mute: Option<bool>, master: f64, master_mute: bool| {
            if mute.unwrap_or(master_mute) {
                0.
            } else {
                v.unwrap_or(master)
            }
        };
        (
            channel(
                self.system_volume,
                self.is_system_muted,
                p.system_volume,
                p.system_muted,
            ),
            channel(
                self.microphone_volume,
                self.is_microphone_muted,
                p.mic_volume,
                p.mic_muted,
            ),
        )
    }
}
