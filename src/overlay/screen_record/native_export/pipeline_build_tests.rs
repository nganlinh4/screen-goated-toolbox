use super::super::pipeline::camera_source;
use super::{ExportConfig, UniformBuildParams, background_presets, config};

/// A 1000x1000 source cropped to 800x600 and exported at 1600x900.
fn uniform_params(config: &ExportConfig, border_radius: f32, shadow: f32) -> UniformBuildParams {
    UniformBuildParams {
        // The production selector: the worker derives this camera itself.
        camera: camera_source(Vec::new(), config, 1000, 1000, 1600, 900),
        parsed_baked_cursor: vec![],
        capture_dimensions: Default::default(),
        src_w: 1000,
        src_h: 1000,
        crop_w: 800,
        crop_h: 600,
        camera_crop_w: 800,
        camera_crop_h: 600,
        crop_x_offset: 100.0,
        crop_y_offset: 200.0,
        out_w: 1600,
        out_h: 900,
        out_aspect: 1600.0 / 900.0,
        scale_factor: 0.9,
        cursor_scale_cfg: 1.0,
        cursor_shadow: 0.0,
        use_custom_background: false,
        actual_bg_w: 0.0,
        actual_bg_h: 0.0,
        shadow_opacity: if shadow > 0.0 { 0.5 } else { 0.0 },
        shadow_blur: shadow,
        shadow_offset: shadow * 0.5,
        border_radius,
        frame_render_scale: config::usable_render_scale(config.background_config.render_scale)
            as f32,
        background_preset: background_presets::BuiltInBackgroundPreset::default(),
        bg_style: 0.0,
    }
}

#[test]
fn frame_radius_and_shadow_scale_with_the_camera_zoom() {
    // The preview draws the rounded frame and its shadow at canvas size and
    // scales that image by the zoom, so every frame length zooms with it. Its
    // fixed 1 px outline and half-pixel path inset are preview pixels, so
    // they also scale with the render scale.
    let config: ExportConfig = serde_json::from_value(serde_json::json!({
        "width": 1600, "height": 900, "framerate": 30,
        "trimStart": 0, "duration": 10,
        "segment": {
            "crop": null,
            "trimSegments": [{ "startTime": 0, "endTime": 10 }],
            "zoomBlocks": [{
                "startTime": 3, "endTime": 9, "easeIn": 1, "easeOut": 1,
                "zoomFactor": 2, "positionX": 0.5, "positionY": 0.5,
                "followCursor": false, "directTransitionToNext": false, "enabled": true
            }],
            "zoomInfluencePoints": [], "smoothMotionPath": [],
            "cursorVisibilitySegments": null
        },
        "backgroundConfig": {
            "scale": 90, "borderRadius": 32, "backgroundType": "solid",
            "shadow": 40, "cursorScale": 1, "renderScale": 1.5
        }
    }))
    .unwrap();
    let params = uniform_params(&config, 32.0, 40.0);
    let unzoomed = params.build_uniforms(&config, 0.0, 0.0, 0.0, 0.0);
    assert_eq!(unzoomed.border_radius, 32.0);
    assert_eq!(unzoomed.shadow_blur, 40.0);
    assert_eq!(unzoomed.shadow_offset, 20.0);
    assert_eq!(unzoomed.frame_scale, 1.5);
    for t in [3.5, 6.0, 8.5] {
        let uniforms = params.build_uniforms(&config, t, t, t, t);
        let zoom = uniforms.video_size[0] / unzoomed.video_size[0];
        assert!(zoom > 1.0, "t={t} is inside the zoom block");
        for (name, unzoomed_px, zoomed_px) in [
            ("radius", unzoomed.border_radius, uniforms.border_radius),
            ("blur", unzoomed.shadow_blur, uniforms.shadow_blur),
            ("offset", unzoomed.shadow_offset, uniforms.shadow_offset),
            ("frame scale", unzoomed.frame_scale, uniforms.frame_scale),
        ] {
            assert!(
                (zoomed_px - unzoomed_px * zoom).abs() < 1e-3,
                "t={t} {name}: {zoomed_px} vs {unzoomed_px} x {zoom}"
            );
        }
    }
}

#[test]
fn scaled_follow_to_fixed_transition_matches_preview_bounds_between_frames() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../parity-fixtures/render-camera-cursor/golden.json"
    ))
    .unwrap();
    let case = fixture["camera"]["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "scaled_follow_to_fixed_transition")
        .unwrap();
    let config: ExportConfig = serde_json::from_value(serde_json::json!({
        "width": 1600, "height": 900, "framerate": 4,
        "trimStart": 0, "duration": 10, "segment": case["segment"],
        "backgroundConfig": {
            "scale": 90, "borderRadius": 0, "backgroundType": "solid",
            "shadow": 0, "cursorScale": 1
        }
    }))
    .unwrap();
    let params = uniform_params(&config, 0.0, 0.0);
    let tolerance = fixture["tolerance"].as_f64().unwrap();
    for sample in case["samples"].as_array().unwrap() {
        let t = sample["t"].as_f64().unwrap();
        let uniforms = params.build_uniforms(&config, t, t, t, t);
        let bounds = [
            uniforms.video_offset[0],
            uniforms.video_offset[1],
            uniforms.video_scale[0],
            uniforms.video_scale[1],
        ];
        for (axis, actual) in bounds.iter().enumerate() {
            let expected = sample["bounds"][axis].as_f64().unwrap();
            assert!(
                (f64::from(*actual) - expected).abs() < tolerance,
                "t={t} bounds[{axis}]: actual={actual} expected={expected}"
            );
        }
    }
}
