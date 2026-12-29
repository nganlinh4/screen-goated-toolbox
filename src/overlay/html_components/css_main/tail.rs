pub(super) struct TailColors<'a> {
    pub(super) icon_inactive: &'a str,
    pub(super) primary: &'a str,
    pub(super) secondary: &'a str,
    pub(super) text: &'a str,
    pub(super) resize_hint: &'a str,
    pub(super) ctrl_bg: &'a str,
    pub(super) ctrl_border: &'a str,
    pub(super) ctrl_hover_bg: &'a str,
    pub(super) ctrl_hover_text: &'a str,
}

pub(super) fn get(colors: TailColors<'_>) -> String {
    let TailColors {
        icon_inactive: icon_inactive_color,
        primary,
        secondary,
        text: text_color,
        resize_hint: resize_hint_color,
        ctrl_bg,
        ctrl_border,
        ctrl_hover_bg,
        ctrl_hover_text,
    } = colors;
    sgt_templates::packed_format!(
        r###"        /* Resize handle - visible grip in corner */
        #resize-hint {{
            position: absolute;
            bottom: 0;
            right: 0;
            width: 16px;
            height: 16px;
            cursor: se-resize;
            /* Above the modal dim overlays so resize stays usable while a modal is open */
            z-index: 2147483647;
            opacity: 0.25;
            display: flex;
            align-items: flex-end;
            justify-content: flex-end;
            padding: 2px;
            font-size: 10px;
            color: {resize_hint_color};
            user-select: none;
            transition: all 0.25s cubic-bezier(0.2, 0.0, 0, 1.0);
        }}
        #resize-hint:hover {{
            opacity: 1;
            color: {primary};
        }}
        .audio-icon {{
            font-size: 22px;
            padding: 0;
            cursor: pointer;
            color: {icon_inactive_color};
            transition: all 0.25s cubic-bezier(0.2, 0.0, 0, 1.0);
            background: transparent;
            border: none;
        }}
        .audio-icon:hover {{
            color: {secondary}80;
            transform: scale(1.08);
        }}
        .audio-icon.active {{
            color: {secondary};
        }}
        /* Paused per-app selection prompt */
        body[data-awaiting-app="1"] #content {{
            display: none;
        }}
        #app-select-prompt {{
            display: none;
            position: absolute;
            inset: 0;
            align-items: center;
            justify-content: center;
        }}
        body[data-awaiting-app="1"] #app-select-prompt:not([hidden]) {{
            display: flex;
        }}
        #app-select-prompt-btn {{
            display: inline-flex;
            align-items: center;
            gap: 7px;
            padding: 7px 14px;
            border-radius: 999px;
            border: 1px solid {ctrl_border};
            background: {ctrl_bg};
            color: {text_color};
            font-family: inherit;
            font-size: 13px;
            font-weight: 500;
            cursor: pointer;
            transition: background 0.18s ease, border-color 0.18s ease, color 0.18s ease, transform 0.18s ease;
        }}
        #app-select-prompt-btn:hover {{
            background: {ctrl_hover_bg};
            border-color: {secondary};
            color: {ctrl_hover_text};
            transform: translateY(-1px);
        }}
        #app-select-prompt-btn:active {{
            transform: translateY(0);
        }}
        #app-select-prompt-btn .inline-svg-icon {{
            font-size: 16px;
            color: {secondary};
        }}
        /* Speak button styling */
        .speak-btn {{
            position: relative;
        }}
        .speak-btn.active {{
            color: #4caf50 !important;
            border-color: #4caf50;
            background: rgba(76, 175, 80, 0.14);
            box-shadow: 0 2px 8px rgba(76, 175, 80, 0.35);
        }}
        .speak-btn.active .inline-svg-icon {{
            animation: speak-pulse 1.5s cubic-bezier(0.2, 0.0, 0, 1.0) infinite;
        }}
        .speak-btn.locked {{
            cursor: default;
        }}
        @keyframes speak-pulse {{
            0%, 100% {{ opacity: 1; }}
            50% {{ opacity: 0.5; }}
        }}
"###,
        icon_inactive_color = icon_inactive_color,
        primary = primary,
        secondary = secondary,
        text_color = text_color,
        resize_hint_color = resize_hint_color,
        ctrl_bg = ctrl_bg,
        ctrl_border = ctrl_border,
        ctrl_hover_bg = ctrl_hover_bg,
        ctrl_hover_text = ctrl_hover_text,
    )
}
