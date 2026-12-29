pub fn get(is_dark: bool) -> String {
    // Shared overlay accent colors (kept byte-identical to the previous inline literals).
    let glow_translation = crate::overlay::utils::GLOW_TRANSLATION; // "#ff9633"
    let glow_transcription = crate::overlay::utils::GLOW_TRANSCRIPTION; // "#00c8ff"
    let border_focus_dark = format!("{glow_transcription}80");
    let border_focus_light = format!("{glow_transcription}50");
    let shadow_sm_dark = format!("{glow_translation}30");
    let shadow_sm_light = format!("{glow_translation}20");

    let (
        bg_color,
        text_color,
        border_color,
        border_focus_color,
        label_color,
        slider_bg,
        switch_bg,
        switch_on_bg,
        slider_thumb,
        hover_bg,
        divider_color,
        shadow_lg,
        shadow_sm,
    ) = if is_dark {
        (
            "rgba(30, 30, 30, 0.98)",   // bg_color
            "#ccc",                     // text_color (general)
            "rgba(255, 150, 51, 0.5)",  // border_color (default orange)
            border_focus_dark.as_str(), // border_focus_color (blue)
            "#aaa",                     // label_color
            "#444",                     // slider_bg
            "#444",                     // switch_bg
            "#4caf50",                  // switch_on_bg
            glow_translation,           // slider_thumb
            "rgba(0, 200, 255, 0.15)",  // hover_bg
            "#555",                     // divider_color
            "rgba(0,0,0,0.5)",          // shadow_lg
            shadow_sm_dark.as_str(),    // shadow_sm (orange glow)
        )
    } else {
        (
            "rgba(255, 255, 255, 0.98)",
            "#202124",
            "rgba(255, 150, 51, 0.3)", // Lighter orange border
            border_focus_light.as_str(),
            "#5f6368",
            "#e0e0e0",
            "#dadce0",
            "#34a853", // Google green
            "#fa7b17", // Slightly darker orange for visibility
            "rgba(0, 200, 255, 0.08)",
            "#dadce0",
            "rgba(0,0,0,0.15)",
            shadow_sm_light.as_str(),
        )
    };

    let title_color_tts = glow_translation; // Orange
    let title_color_app = glow_transcription; // Blue

    sgt_templates::packed_format!(
        r###"
        /* TTS Settings Modal */
        #tts-modal {{
            display: none;
            position: fixed !important;
            top: 50% !important;
            left: 50% !important;
            transform: translate(-50%, -50%) !important;
            background: {bg_color};
            border: 1px solid {border_color};
            border-radius: 12px;
            padding: 16px 20px;
            z-index: 2147483647 !important; /* Max Element Z-Index */
            min-width: min(200px, calc(100vw - 16px));
            max-width: calc(100vw - 16px);
            max-height: calc(100vh - 16px);
            overflow-y: auto;
            scrollbar-width: none;
            box-sizing: border-box;
            cursor: grab;
            box-shadow: 0 8px 32px {shadow_lg}, 0 0 20px {shadow_sm};
            color: {text_color};
        }}
        #tts-modal::-webkit-scrollbar {{
            display: none;
        }}
        #tts-modal.show {{
            display: block !important;
            animation: modal-appear 0.2s ease-out;
        }}
        @keyframes modal-appear {{
            from {{ opacity: 0; transform: translate(-50%, -50%) scale(0.9); }}
            to {{ opacity: 1; transform: translate(-50%, -50%) scale(1); }}
        }}
        #tts-modal-overlay {{
            display: none;
            position: fixed !important;
            top: 0;
            left: 0;
            right: 0;
            bottom: 0;
            background: rgba(0,0,0,0.3);
            z-index: 2147483646 !important;
        }}
        #tts-modal-overlay.show {{
            display: block !important;
        }}
        .tts-modal-title {{
            font-size: 13px;
            font-weight: bold;
            color: {title_color_tts};
            margin-bottom: 12px;
            display: flex;
            align-items: center;
            gap: 6px;
        }}
        .tts-modal-row {{
            display: flex;
            align-items: center;
            justify-content: space-between;
            margin-bottom: 12px;
            gap: 12px;
        }}
        .tts-modal-row:last-child {{
            margin-bottom: 0;
        }}
        body[data-s2s="1"] #tts-toggle {{
            display: none;
        }}
        body[data-live-translate="1"] .tts-speed-row {{
            display: none;
        }}
        .tts-modal-label {{
            font-size: 12px;
            color: {label_color};
            white-space: nowrap;
        }}
        /* Toggle Switch */
        .toggle-switch {{
            position: relative;
            flex-shrink: 0;
            width: 40px;
            height: 22px;
            background: {switch_bg};
            border-radius: 11px;
            cursor: pointer;
            transition: background 0.2s;
        }}
        .toggle-switch.on {{
            background: {switch_on_bg};
        }}
        .toggle-switch.locked {{
            cursor: not-allowed;
            box-shadow: 0 0 0 1px {switch_on_bg}55;
        }}
        .toggle-switch::after {{
            content: '';
            position: absolute;
            top: 2px;
            left: 2px;
            width: 18px;
            height: 18px;
            background: #fff;
            border-radius: 50%;
            transition: transform 0.2s;
            box-shadow: 0 1px 3px rgba(0,0,0,0.2);
        }}
        .toggle-switch.on::after {{
            transform: translateX(18px);
        }}
        /* Speed Slider */
        .speed-slider-container {{
            display: flex;
            align-items: center;
            gap: 8px;
        }}
        .speed-slider {{
            -webkit-appearance: none;
            width: 100px;
            height: 6px;
            background: {slider_bg};
            border-radius: 3px;
            outline: none;
        }}
        .speed-slider::-webkit-slider-thumb {{
            -webkit-appearance: none;
            width: 14px;
            height: 14px;
            background: {slider_thumb};
            border-radius: 50%;
            cursor: pointer;
            transition: transform 0.1s;
            box-shadow: 0 1px 3px rgba(0,0,0,0.2);
        }}
        .speed-slider::-webkit-slider-thumb:hover {{
            transform: scale(1.2);
        }}
        .speed-value {{
            font-size: 11px;
            color: {slider_thumb};
            font-weight: bold;
            min-width: 32px;
            text-align: right;
        }}
        .auto-toggle {{
            padding: 4px 10px;
            font-size: 10px;
            font-weight: bold;
            border: 1px solid {divider_color};
            border-radius: 12px;
            background: transparent;
            color: {label_color};
            cursor: pointer;
            transition: all 0.2s;
            text-transform: uppercase;
            letter-spacing: 0.5px;
        }}
        .auto-toggle:hover {{
            border-color: {title_color_tts};
            color: {title_color_tts};
        }}
        .auto-toggle.on {{
            background: linear-gradient(135deg, {title_color_tts} 0%, #ff6b00 100%);
            border-color: {title_color_tts};
            color: #fff;
            white-space: nowrap;
        }}

        /* App Selection Modal */
        #app-modal {{
            display: none;
            position: fixed !important;
            top: 50% !important;
            left: 50% !important;
            transform: translate(-50%, -50%) !important;
            background: {bg_color};
            border: 1px solid {border_focus_color};
            border-radius: 12px;
            padding: 16px 20px;
            z-index: 2000 !important;
            min-width: min(280px, calc(100vw - 16px));
            max-width: min(400px, calc(100vw - 16px));
            max-height: min(70vh, calc(100vh - 16px));
            box-sizing: border-box;
            cursor: grab;
            box-shadow: 0 8px 32px {shadow_lg}, 0 0 20px {shadow_sm};
            overflow: hidden;
            color: {text_color};
        }}
        #app-modal.show {{
            display: block !important;
            animation: modal-appear 0.2s ease-out;
        }}
        #app-modal-overlay {{
            display: none;
            position: fixed !important;
            top: 0;
            left: 0;
            right: 0;
            bottom: 0;
            background: rgba(0,0,0,0.3);
            z-index: 1999 !important;
        }}
        #app-modal-overlay.show {{
            display: block !important;
        }}
        .app-modal-title {{
            font-size: 13px;
            font-weight: bold;
            color: {title_color_app};
            margin-bottom: 8px;
            display: flex;
            align-items: center;
            gap: 6px;
        }}
        .app-modal-hint {{
            font-size: 10px;
            color: {label_color};
            margin-bottom: 12px;
        }}
        .app-list {{
            max-height: 300px;
            overflow-y: auto;
            scrollbar-width: thin;
            scrollbar-color: {divider_color} {bg_color};
        }}
        .app-list::-webkit-scrollbar {{
            width: 6px;
        }}
        .app-list::-webkit-scrollbar-track {{
            background: {bg_color};
            border-radius: 3px;
        }}
        .app-list::-webkit-scrollbar-thumb {{
            background: {divider_color};
            border-radius: 3px;
        }}
        .app-item {{
            display: flex;
            align-items: center;
            gap: 8px;
            padding: 8px 10px;
            border-radius: 6px;
            cursor: pointer;
            transition: all 0.15s;
            margin-bottom: 4px;
        }}
        .app-item:hover {{
            background: {hover_bg};
        }}
        .app-item .app-icon {{
            font-size: 18px;
            color: {title_color_app};
        }}
        .app-item .app-title {{
            font-size: 12px;
            color: {text_color};
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
            flex: 1;
        }}
        .app-item .app-pid {{
            font-size: 9px;
            color: {label_color};
        }}
        .app-loading {{
            font-size: 12px;
            color: {label_color};
            text-align: center;
            padding: 20px;
        }}
        .app-name-badge {{
            font-size: 10px;
            color: {title_color_app};
            background: {hover_bg};
            padding: 2px 6px;
            border-radius: 10px;
            max-width: 80px;
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
        }}
        /* Download Modal */
        #download-modal {{
            display: none;
            position: fixed !important;
            top: 50% !important;
            left: 50% !important;
            transform: translate(-50%, -50%) !important;
            background: {bg_color};
            border: 1px solid {border_focus_color};
            border-radius: 12px;
            padding: 12px 16px;
            z-index: 2147483647 !important;
            min-width: min(320px, calc(100vw - 16px));
            max-width: min(90vw, calc(100vw - 16px));
            max-height: calc(100vh - 16px);
            overflow-y: auto;
            scrollbar-width: none;
            box-sizing: border-box;
            cursor: grab;
            box-shadow: 0 8px 32px {shadow_lg}, 0 0 20px {shadow_sm};
            text-align: center;
            color: {text_color};
        }}
        #download-modal::-webkit-scrollbar {{
            display: none;
        }}
        #download-modal.show {{
            display: block !important;
            animation: modal-appear 0.2s ease-out;
        }}
        #download-modal-overlay {{
            display: none;
            position: fixed !important;
            top: 0;
            left: 0;
            right: 0;
            bottom: 0;
            background: rgba(0,0,0,0.5);
            z-index: 2147483646 !important;
        }}
        #download-modal-overlay.show {{
            display: block !important;
        }}
        .download-modal-title {{
            font-size: 13px;
            font-weight: bold;
            color: {title_color_app};
            margin-bottom: 8px;
            display: flex;
            align-items: center;
            justify-content: center;
            gap: 6px;
            line-height: 1.2;
        }}
        .download-modal-title .inline-svg-icon {{
            font-size: 18px;
            width: 18px;
            height: 18px;
            flex-shrink: 0;
        }}
        .download-modal-msg {{
            font-size: 11px;
            color: {text_color};
            margin-bottom: 12px;
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
            max-width: 100%;
        }}
        .download-progress-bar {{
            width: 100%;
            height: 6px;
            background: {slider_bg};
            border-radius: 3px;
            overflow: hidden;
            margin-bottom: 8px;
        }}
        .download-progress-fill {{
            height: 100%;
            background: linear-gradient(90deg, #00c8ff, #0080ff);
            width: 0%;
            transition: width 0.2s;
        }}
        .download-cancel-btn {{
            display: flex;
            align-items: center;
            justify-content: center;
            gap: 4px;
            margin-top: 12px;
            padding: 8px 16px;
            background: transparent;
            border: 1px solid #ff4444;
            border-radius: 6px;
            color: #ff6666;
            font-size: 11px;
            font-weight: 500;
            cursor: pointer;
            transition: all 0.2s;
            width: 100%;
        }}
        .download-cancel-btn:hover {{
            background: rgba(255, 68, 68, 0.15);
            border-color: #ff6666;
            color: #ff8888;
        }}
        .download-cancel-btn .inline-svg-icon {{
            font-size: 14px;
        }}

        /* Custom Vocabulary Modal */
        #custom-vocabulary-modal {{
            display: none;
            position: fixed !important;
            top: 50% !important;
            left: 50% !important;
            transform: translate(-50%, -50%) !important;
            width: min(440px, calc(100vw - 24px));
            max-height: calc(100vh - 24px);
            padding: 11px 12px;
            box-sizing: border-box;
            overflow-y: auto;
            background: {bg_color};
            border: 1px solid {border_focus_color};
            border-radius: 12px;
            box-shadow: 0 8px 32px {shadow_lg}, 0 0 20px {shadow_sm};
            color: {text_color};
            z-index: 2147483647 !important;
        }}
        #custom-vocabulary-modal.show {{
            display: block !important;
            animation: modal-appear 0.2s ease-out;
        }}
        #custom-vocabulary-modal-overlay {{
            display: none;
            position: fixed !important;
            inset: 0;
            background: rgba(0,0,0,0.4);
            z-index: 2147483646 !important;
        }}
        #custom-vocabulary-modal-overlay.show {{ display: block !important; }}
        .custom-vocabulary-modal-title {{
            display: flex;
            align-items: center;
            gap: 7px;
            margin-bottom: 8px;
            color: {title_color_app};
            font-size: 13px;
            font-weight: 700;
        }}
        .custom-vocabulary-entry {{
            display: flex;
            align-items: center;
            gap: 5px;
            width: 100%;
            height: 34px;
            padding: 4px 6px;
            border: 1px solid {divider_color};
            border-radius: 17px;
            background: {slider_bg};
            overflow: hidden;
        }}
        .custom-vocabulary-entry:focus-within {{
            border-color: {title_color_app};
            box-shadow: 0 0 0 2px {hover_bg};
        }}
        #custom-vocabulary-pills {{
            display: flex;
            align-items: center;
            gap: 4px;
            min-width: 0;
            overflow-x: auto;
            scrollbar-width: none;
        }}
        #custom-vocabulary-pills:empty {{ display: none; }}
        #custom-vocabulary-pills::-webkit-scrollbar {{ display: none; }}
        .custom-vocabulary-pill {{
            display: inline-flex;
            align-items: center;
            gap: 3px;
            max-width: 160px;
            height: 24px;
            padding: 0 7px 0 9px;
            flex: 0 0 auto;
            border: 1px solid {border_focus_color};
            border-radius: 12px;
            background: {hover_bg};
            color: {text_color};
            font: 600 10px 'Google Sans Flex', sans-serif;
        }}
        .custom-vocabulary-pill > span:first-child {{
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
        }}
        .custom-vocabulary-pill-remove {{
            width: 12px;
            height: 12px;
            padding: 0;
            flex: 0 0 auto;
            border: 0;
            background: transparent;
            color: inherit;
            opacity: 0.65;
            cursor: pointer;
        }}
        #custom-vocabulary-input {{
            min-width: 72px;
            height: 24px;
            padding: 0 3px;
            flex: 1 0 90px;
            border: 0;
            outline: none;
            background: transparent;
            color: {text_color};
            font: 11px/1 'Google Sans Flex', sans-serif;
        }}
        #custom-vocabulary-add {{
            display: inline-flex;
            align-items: center;
            justify-content: center;
            width: 24px;
            height: 24px;
            padding: 0;
            flex: 0 0 24px;
            border: 1px solid {divider_color};
            border-radius: 12px;
            background: {title_color_app};
            color: #071319;
            cursor: pointer;
        }}
        #custom-vocabulary-add .inline-svg-icon {{
            width: 15px;
            height: 15px;
        }}
    "###,
        bg_color = bg_color,
        text_color = text_color,
        border_color = border_color,
        border_focus_color = border_focus_color,
        shadow_lg = shadow_lg,
        shadow_sm = shadow_sm,
        title_color_tts = title_color_tts,
        title_color_app = title_color_app,
        label_color = label_color,
        switch_bg = switch_bg,
        switch_on_bg = switch_on_bg,
        slider_bg = slider_bg,
        slider_thumb = slider_thumb,
        divider_color = divider_color,
        hover_bg = hover_bg
    )
}
