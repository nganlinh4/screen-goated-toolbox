use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExportConfig {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub source_width: u32,
    #[serde(default)]
    pub source_height: u32,
    #[serde(default)]
    pub source_video_path: String,
    pub framerate: u32,
    #[serde(default)]
    pub target_video_bitrate_kbps: u32,
    #[serde(default = "default_quality_gate_percent")]
    pub quality_gate_percent: f64,
    #[serde(default = "default_pre_render_policy")]
    pub pre_render_policy: String,
    #[serde(default)]
    pub device_audio_path: String,
    #[serde(default)]
    pub mic_audio_path: String,
    #[serde(default)]
    pub webcam_video_path: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default = "default_format")]
    pub format: String,
    pub trim_start: f64,
    pub duration: f64,
    pub segment: VideoSegment,
    pub background_config: BackgroundConfig,
    pub baked_path: Option<Vec<BakedCameraFrame>>,
    pub baked_cursor_path: Option<Vec<BakedCursorFrame>>,
    /// Raw mouse positions sent from frontend; Rust generates baked cursor path from these.
    #[serde(default)]
    pub mouse_positions: Vec<MousePosition>,
    /// User-supplied audio files placed on the project-wide Audio track.
    #[serde(default, alias = "musicSegments")]
    pub audio_segments: Vec<ImportedAudioSegmentConfig>,
    /// Track-global volume envelope for the Audio track.
    #[serde(default)]
    pub audio_track_volume_points: Vec<DeviceAudioPoint>,
    /// TTS-narration audio clips placed on the project-wide Narration track.
    #[serde(default)]
    pub narration_segments: Vec<ImportedAudioSegmentConfig>,
    /// Track-global volume envelope for the Narration track.
    #[serde(default)]
    pub narration_track_volume_points: Vec<DeviceAudioPoint>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CompositionExportClipJob {
    pub job_id: String,
    pub clip_id: String,
    pub clip_name: String,
    pub source_video_path: String,
    #[serde(default)]
    pub device_audio_path: String,
    #[serde(default)]
    pub mic_audio_path: String,
    #[serde(default)]
    pub webcam_video_path: String,
    #[serde(default)]
    pub source_width: u32,
    #[serde(default)]
    pub source_height: u32,
    pub trim_start: f64,
    pub duration: f64,
    pub segment: VideoSegment,
    pub background_config: BackgroundConfig,
    #[serde(default)]
    pub mouse_positions: Vec<MousePosition>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CompositionExportConfig {
    pub session_id: String,
    pub width: u32,
    pub height: u32,
    pub framerate: u32,
    #[serde(default)]
    pub target_video_bitrate_kbps: u32,
    #[serde(default = "default_quality_gate_percent")]
    pub quality_gate_percent: f64,
    #[serde(default = "default_pre_render_policy")]
    pub pre_render_policy: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default)]
    pub clips: Vec<CompositionExportClipJob>,
    /// Project-wide audio segments. Each clip in the composition gets a
    /// per-clip slice of these computed at export time.
    #[serde(default, alias = "musicSegments")]
    pub audio_segments: Vec<ImportedAudioSegmentConfig>,
    /// Project-wide track-global Audio track volume envelope.
    #[serde(default)]
    pub audio_track_volume_points: Vec<DeviceAudioPoint>,
    /// Project-wide TTS narration segments. Sliced per clip alongside audio.
    #[serde(default)]
    pub narration_segments: Vec<ImportedAudioSegmentConfig>,
    /// Project-wide track-global Narration track volume envelope.
    #[serde(default)]
    pub narration_track_volume_points: Vec<DeviceAudioPoint>,
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AudioDownloadTrackKind {
    Device,
    Mic,
    Imported,
    Narration,
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AudioDownloadFormat {
    Mp3,
    Wav,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AudioDownloadClipJob {
    pub clip_id: String,
    pub clip_name: String,
    #[serde(default)]
    pub source_video_path: String,
    #[serde(default)]
    pub device_audio_path: String,
    #[serde(default)]
    pub mic_audio_path: String,
    pub trim_start: f64,
    pub duration: f64,
    pub segment: VideoSegment,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AudioDownloadConfig {
    pub track_kind: AudioDownloadTrackKind,
    #[serde(default = "default_audio_download_format")]
    pub format: AudioDownloadFormat,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub track_label: String,
    #[serde(default)]
    pub clips: Vec<AudioDownloadClipJob>,
    #[serde(default, alias = "musicSegments")]
    pub audio_segments: Vec<ImportedAudioSegmentConfig>,
    #[serde(default)]
    pub audio_track_volume_points: Vec<DeviceAudioPoint>,
    #[serde(default)]
    pub narration_segments: Vec<ImportedAudioSegmentConfig>,
    #[serde(default)]
    pub narration_track_volume_points: Vec<DeviceAudioPoint>,
}

fn default_audio_download_format() -> AudioDownloadFormat {
    AudioDownloadFormat::Mp3
}

/// A bounded zoom region (Screen Studio-style). Mirrors the TS `ZoomBlock`.
/// Outside the block the camera reverts to the auto path / default.
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ZoomBlock {
    pub start_time: f64,
    pub end_time: f64,
    #[serde(default)]
    pub ease_in: f64,
    #[serde(default)]
    pub ease_out: f64,
    pub zoom_factor: f64,
    #[serde(default = "default_half")]
    pub position_x: f64,
    #[serde(default = "default_half")]
    pub position_y: f64,
    #[serde(default)]
    pub follow_cursor: bool,
    #[serde(default)]
    pub direct_transition_to_next: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ZoomInfluencePoint {
    pub time: f64,
    pub value: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPoint {
    pub time: f64,
    pub speed: f64,
}

/// Canonical playback-speed sampler shared by the video frame-time loop, the audio
/// retime map, and the overlay frame-time loop so all three advance source time
/// identically (WYSIWYG: the overlay quad must land on the same source time as its
/// video frame during speed ramps). Mirrors the frontend `getSpeedAtTime`: a strict
/// `<` boundary (`partition_point`) and cosine interpolation between control points.
/// Callers apply their own `.clamp(...)` to the result.
pub fn get_speed(time: f64, points: &[SpeedPoint]) -> f64 {
    if points.is_empty() {
        return 1.0;
    }
    let idx = points.partition_point(|p| p.time < time);
    if idx == 0 {
        return points[0].speed;
    }
    if idx >= points.len() {
        return points.last().unwrap().speed;
    }
    let p1 = &points[idx - 1];
    let p2 = &points[idx];
    let t = (time - p1.time) / (p2.time - p1.time).max(1e-9);
    let cos_t = (1.0 - (t * std::f64::consts::PI).cos()) / 2.0;
    p1.speed + (p2.speed - p1.speed) * cos_t
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAudioPoint {
    pub time: f64,
    pub volume: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportedAudioSegmentConfig {
    pub raw_audio_path: String,
    pub duration: f64,
    pub start_time: f64,
    #[serde(default)]
    pub in_point: f64,
    #[serde(default)]
    pub out_point: f64,
    #[serde(default)]
    pub volume_points: Vec<DeviceAudioPoint>,
    #[serde(default = "default_playback_rate")]
    pub playback_rate: f64,
}

fn default_playback_rate() -> f64 {
    1.0
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SmoothCameraPoint {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

/// Raw mouse position from the recorder.
/// Note: cursor_type and cursor_rotation use snake_case in the JS wire format.
#[derive(Deserialize, Debug, Clone)]
pub struct MousePosition {
    pub x: f64,
    pub y: f64,
    pub timestamp: f64,
    #[serde(rename = "isClicked", default)]
    pub is_clicked: bool,
    #[serde(rename = "cursor_type", default)]
    pub cursor_type: Option<String>,
    #[serde(rename = "cursor_rotation", default)]
    pub cursor_rotation: Option<f64>,
    #[serde(rename = "captureWidth", default)]
    pub capture_width: Option<f64>,
    #[serde(rename = "captureHeight", default)]
    pub capture_height: Option<f64>,
}

/// A cursor visibility segment — time range where the cursor is visible.
/// None means feature off (always visible). Some([]) means always hidden.
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CursorVisibilitySegment {
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BakedCameraFrame {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BakedCursorFrame {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub is_clicked: bool,
    #[serde(rename = "type")]
    pub cursor_type: String,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub rotation: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BakedWebcamFrame {
    pub time: f64,
    pub visible: bool,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub roundness_px: f64,
    pub shadow_px: f64,
    pub mirror: bool,
    /// Output pixels per preview pixel; scales the shader's fixed shadow
    /// offset floor the way the TS bake scales `shadow_px`.
    #[serde(default = "default_render_scale")]
    pub render_scale: f64,
}

#[derive(Debug, Clone)]
pub struct ParsedBakedCursorFrame {
    pub time: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub type_id: f32,
    pub opacity: f64,
    pub rotation: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct VideoSegment {
    pub crop: Option<CropRect>,
    #[serde(default, rename = "trimSegments")]
    pub trim_segments: Vec<TrimSegment>,
    #[serde(default, rename = "textSegments")]
    pub _text_segments: Vec<TextSegment>,
    #[serde(default)]
    pub zoom_blocks: Vec<ZoomBlock>,
    #[serde(default)]
    pub zoom_influence_points: Vec<ZoomInfluencePoint>,
    #[serde(default)]
    pub speed_points: Vec<SpeedPoint>,
    #[serde(default)]
    pub device_audio_points: Vec<DeviceAudioPoint>,
    #[serde(default)]
    pub device_audio_offset_sec: f64,
    #[serde(default)]
    pub mic_audio_points: Vec<DeviceAudioPoint>,
    #[serde(default)]
    pub mic_audio_offset_sec: f64,
    #[serde(default)]
    pub webcam_offset_sec: f64,
    #[serde(default)]
    pub smooth_motion_path: Vec<SmoothCameraPoint>,
    #[serde(default)]
    pub keystroke_events: Vec<KeystrokeEvent>,
    #[serde(default)]
    pub keystroke_delay_sec: f64,
    /// None = cursor-hiding feature off (always visible).
    /// Some([]) = feature on, no segments (always hidden).
    pub cursor_visibility_segments: Option<Vec<CursorVisibilitySegment>>,
    #[serde(default = "default_true")]
    pub use_custom_cursor: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct KeystrokeEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub start_time: f64,
    pub end_time: f64,
    #[serde(default)]
    pub is_hold: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TrimSegment {
    pub start_time: f64,
    pub end_time: f64,
}

// TextSegment: only needed for serde compat (flatten receives unknown fields).
#[derive(Deserialize, Debug, Clone)]
pub struct TextSegment {
    #[serde(flatten)]
    _rest: serde_json::Value,
}

#[derive(Deserialize, Debug, Clone)]
pub struct OverlayQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub u: f32,
    pub v: f32,
    pub uw: f32,
    pub vh: f32,
    pub alpha: f32,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OverlayFrame {
    #[serde(default)]
    pub frame_index: Option<u32>,
    pub quads: Vec<OverlayQuad>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundConfig {
    pub scale: f64,
    pub border_radius: f64,
    #[serde(default)]
    pub crop_bottom: f64,
    pub background_type: String,
    #[serde(default)]
    pub custom_background: Option<String>,
    pub shadow: f64,
    pub cursor_scale: f64,
    #[serde(default)]
    pub cursor_shadow: f64,
    #[serde(default)]
    pub motion_blur_cursor: f64,
    #[serde(default)]
    pub motion_blur_zoom: f64,
    #[serde(default)]
    pub motion_blur_pan: f64,
    #[serde(default = "default_true")]
    pub background_zoom_with_video: bool,
    /// Output pixels per preview pixel, sent with the frame lengths above
    /// (`scaleBackgroundFrameForRender`); scales the frame's fixed 1 px
    /// outline and half-pixel path inset.
    #[serde(default = "default_render_scale")]
    pub render_scale: f64,
    // Cursor physics / appearance fields used by the Rust path generator
    #[serde(default)]
    pub cursor_pack: Option<String>,
    #[serde(default)]
    pub cursor_default_variant: Option<String>,
    #[serde(default)]
    pub cursor_text_variant: Option<String>,
    #[serde(default)]
    pub cursor_pointer_variant: Option<String>,
    #[serde(default)]
    pub cursor_open_hand_variant: Option<String>,
    #[serde(default)]
    pub cursor_movement_delay: Option<f64>,
    #[serde(default)]
    pub cursor_smoothness: Option<f64>,
    #[serde(default)]
    pub cursor_wiggle_strength: Option<f64>,
    #[serde(default)]
    pub cursor_wiggle_damping: Option<f64>,
    #[serde(default)]
    pub cursor_wiggle_response: Option<f64>,
    #[serde(default)]
    pub cursor_tilt_angle: Option<f64>,
    /// Audio volume multiplier (0.0 = silent, 1.0 = original). Default 1.0.
    #[serde(default = "default_volume")]
    pub volume: f64,
}

fn default_volume() -> f64 {
    1.0
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExportRuntimeDiagnostics {
    pub backend: String,
    pub encoder: String,
    pub codec: String,
    pub turbo: bool,
    pub sfe: bool,
    pub pre_render_policy: String,
    pub quality_gate_percent: f64,
    pub actual_total_bitrate_kbps: f64,
    pub expected_total_bitrate_kbps: f64,
    pub bitrate_deviation_percent: f64,
}

fn default_opacity() -> f64 {
    1.0
}

fn default_render_scale() -> f64 {
    1.0
}

/// Output pixels per preview pixel (`resolveRenderScale` in renderScale.ts),
/// or 1 when a payload carries no usable one.
pub fn usable_render_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.05, 20.0)
    } else {
        1.0
    }
}

fn default_half() -> f64 {
    0.5
}

fn default_true() -> bool {
    true
}

fn default_quality_gate_percent() -> f64 {
    3.0
}

fn default_pre_render_policy() -> String {
    "idle_only".to_string()
}

fn default_format() -> String {
    "mp4".to_string()
}

/// Pre-rasterized animation frames for one cursor atlas slot.
/// Decoded from PNG in the IPC handler; each entry is CURSOR_TILE_SIZE²×4 raw RGBA.
#[derive(Debug, Clone)]
pub struct AnimatedCursorSlotData {
    pub slot_id: u32,
    pub loop_duration: f64,
    pub frames: Vec<Vec<u8>>,
}

pub fn compute_default_video_bitrate_kbps(width: u32, height: u32, fps: u32) -> u32 {
    let bits_per_pixel = 0.09_f64;
    let kbps = (width as f64 * height as f64 * fps.max(1) as f64 * bits_per_pixel) / 1000.0;
    kbps.round().clamp(600.0, 80000.0) as u32
}
