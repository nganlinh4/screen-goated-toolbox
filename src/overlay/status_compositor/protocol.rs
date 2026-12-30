use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct StatusSnapshot {
    pub is_dark: bool,
    pub recording: Option<RecordingScene>,
    pub progress: Option<ProgressScene>,
    pub notification_rect: PhysicalRect,
    pub selection: SelectionScene,
    pub notifications: Vec<NotificationScene>,
}

impl StatusSnapshot {
    pub(super) fn finish_notifications(&mut self, through_id: u64, through_progress_order: u64) {
        if self
            .progress
            .as_ref()
            .is_some_and(|progress| progress.order <= through_progress_order)
        {
            self.progress = None;
        }
        self.notifications
            .retain(|notification| notification.id > through_id);
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RecordingScene {
    pub session_id: String,
    pub rect: PhysicalRect,
    pub visible: bool,
    pub state: String,
    pub rms: f32,
    pub subtext: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ProgressScene {
    pub order: u64,
    pub title: String,
    pub snippet: String,
    pub progress: Option<f32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SelectionScene {
    pub rect: PhysicalRect,
    pub text_visible: bool,
    pub image_visible: bool,
    pub capture_visible: bool,
    pub selecting: bool,
    pub text: String,
    pub image_text: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct NotificationScene {
    pub id: u64,
    pub title: String,
    pub snippet: String,
    pub kind: String,
    pub duration_ms: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostCommand {
    Snapshot {
        scene: StatusSnapshot,
    },
    Theme {
        is_dark: bool,
    },
    RecordingPrepare {
        scene: RecordingScene,
    },
    RecordingShow {
        rect: PhysicalRect,
    },
    RecordingUpdate {
        state: String,
        rms: f32,
    },
    RecordingHide,
    NotificationAdd {
        rect: PhysicalRect,
        notification: NotificationScene,
    },
    ProgressUpsert {
        rect: PhysicalRect,
        progress: ProgressScene,
    },
    ProgressRemove,
    ProgressRemoveBeforeCapture {
        request_id: u64,
    },
    SelectionShow {
        rect: PhysicalRect,
        text: String,
    },
    SelectionHide,
    SelectionUpdate {
        selecting: bool,
        text: String,
    },
    SelectionPosition {
        rect: PhysicalRect,
    },
    ImageBadgeShow {
        rect: PhysicalRect,
        text: String,
    },
    ImageBadgeHide,
    SelectionCapture {
        visible: bool,
        request_id: u64,
    },
    Shutdown,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChildEvent {
    // Local renderer acknowledgements share the decoder with forwarded
    // events. They must never be written to the host pipe.
    #[serde(skip_serializing)]
    ScenePainted {
        request: u64,
    },
    #[serde(skip_serializing)]
    Rehearsed,
    #[serde(skip_serializing)]
    RecordingRegions {
        pause: PhysicalRect,
        cancel: PhysicalRect,
    },
    Ready,
    Heartbeat,
    RecordingReady {
        session_id: String,
    },
    RecordingPauseToggle {
        session_id: String,
    },
    RecordingCancel {
        session_id: String,
    },
    RecordingMoved {
        rect: PhysicalRect,
    },
    NotificationFinished {
        through_id: u64,
        #[serde(default)]
        through_progress_order: u64,
    },
    ProgressRemovalApplied {
        request_id: u64,
    },
    SelectionCaptureApplied {
        request_id: u64,
    },
    ResyncRequested,
    RendererFailure {
        kind: RendererFailureKind,
    },
    StartupFailure {
        failure: crate::overlay::compositor_renderer::StartupFailure,
    },
    BrowserVersionAvailable,
    RendererError {
        source: String,
        error: String,
    },
}

pub use crate::overlay::compositor_renderer::RendererFailureKind;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_acknowledgements_are_typed_and_never_forwarded() {
        let painted = r#"{"type":"scene_painted","request":18446744073709551615}"#;
        let buttons = r#"{"type":"recording_regions","pause":{"x":-1,"y":0,"width":15,"height":18},"cancel":{"x":18,"y":0,"width":12,"height":18}}"#;
        for (json, expected) in [
            (painted, ChildEvent::ScenePainted { request: u64::MAX }),
            (r#"{"type":"rehearsed"}"#, ChildEvent::Rehearsed),
            (
                buttons,
                ChildEvent::RecordingRegions {
                    pause: PhysicalRect {
                        x: -1,
                        y: 0,
                        width: 15,
                        height: 18,
                    },
                    cancel: PhysicalRect {
                        x: 18,
                        y: 0,
                        width: 12,
                        height: 18,
                    },
                },
            ),
        ] {
            let parsed = serde_json::from_str::<ChildEvent>(json).unwrap();
            assert_eq!(parsed, expected);
            assert!(serde_json::to_string(&parsed).is_err());
        }
        for malformed in [
            r#"{"type":"scene_painted","request":-1}"#,
            r#"{"type":"recording_regions","pause":null}"#,
            r#"{"type":"ready","type":"heartbeat"}"#,
        ] {
            assert!(serde_json::from_str::<ChildEvent>(malformed).is_err());
        }
    }

    #[test]
    fn stale_fade_completion_preserves_new_progress() {
        let mut scene = StatusSnapshot {
            progress: Some(ProgressScene {
                order: 12,
                title: String::new(),
                snippet: String::new(),
                progress: Some(0.0),
            }),
            ..Default::default()
        };
        scene.finish_notifications(0, 11);
        assert!(scene.progress.is_some());
        scene.finish_notifications(0, 12);
        assert!(scene.progress.is_none());
    }

    #[test]
    fn protocol_round_trips_unicode_and_negative_coordinates() {
        let command = HostCommand::SelectionShow {
            rect: PhysicalRect {
                x: -1200,
                y: 80,
                width: 240,
                height: 140,
            },
            text: "Bôi đen văn bản…".to_string(),
        };
        let encoded = serde_json::to_string(&command).unwrap();
        assert_eq!(
            serde_json::from_str::<HostCommand>(&encoded).unwrap(),
            command
        );
    }

    #[test]
    fn capture_safe_progress_removal_has_an_exact_acknowledgement_contract() {
        let command = HostCommand::ProgressRemoveBeforeCapture { request_id: 17 };
        assert_eq!(
            serde_json::to_value(command).unwrap(),
            serde_json::json!({
                "progress_remove_before_capture": { "request_id": 17 }
            })
        );
        let event: ChildEvent = serde_json::from_value(serde_json::json!({
            "type": "progress_removal_applied",
            "request_id": 17
        }))
        .unwrap();
        assert_eq!(event, ChildEvent::ProgressRemovalApplied { request_id: 17 });
    }

    #[test]
    fn unknown_progress_is_distinct_from_zero_and_complete() {
        for progress in [None, Some(0.0), Some(100.0)] {
            let scene = ProgressScene {
                order: 1,
                title: "Preparing".into(),
                snippet: "Loading".into(),
                progress,
            };
            let value = serde_json::to_value(&scene).unwrap();
            assert_eq!(value["progress"], serde_json::json!(progress));
            assert_eq!(
                serde_json::from_value::<ProgressScene>(value).unwrap(),
                scene
            );
        }
    }
}
