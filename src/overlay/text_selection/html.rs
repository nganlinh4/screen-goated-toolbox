// --- TEXT SELECTION HTML ---
// HTML content and localization helpers for the badge WebView.

/// Get localized badge text based on language and continuous mode status
pub fn get_localized_badge_text(lang: &str, is_continuous: bool) -> String {
    if is_continuous {
        match lang {
            "vi" => "Bôi đen văn bản (Liên tục)",
            "ko" => "텍스트 선택 (연속)",
            _ => "Select text (Continuous)",
        }
    } else {
        match lang {
            "vi" => "Bôi đen văn bản...",
            "ko" => "텍스트 선택...",
            _ => "Select text...",
        }
    }
    .to_string()
}

/// Get localized image badge text (always continuous mode since image badge only shows in continuous mode)
pub fn get_localized_image_badge_text(lang: &str) -> String {
    let locale = crate::gui::locale::LocaleText::get(lang);
    format!(
        "{} ({})",
        locale.overlay.select_region_badge, locale.preset_editor.continuous_input_label
    )
}

/// Generate the HTML content for the badge WebView
pub fn get_html(initial_text: &str) -> String {
    let font_css = crate::overlay::html_components::font_manager::get_font_css();

    sgt_templates::packed_format!(
        r#"<!DOCTYPE html>
<html>
<head>
    <meta charset="UTF-8">
    <style>
        {font_css}
        :root {{
            --bg-color: rgba(255, 255, 255, 0.95);
            --text-color: #202124;
            /* Aurora Gradient - Idle (Blue-Violet-Cyan) */
            --g1: #0033cc;
            --g2: #00ddff;
            --g3: #8844ff;
            /* Aurora Gradient - Active (Red-Gold-Purple DRAMATIC) */
            --a1: #ff0055;
            --a2: #ffdd00;
            --a3: #aa00ff;
            --wave-color: #1a73e8;
        }}
        [data-theme="dark"] {{
            --bg-color: rgba(26, 26, 26, 0.95);
            --text-color: #ffffff;
            /* Aurora Gradient - Idle (Neon Synthwave) */
            --g1: #2bd9fe;
            --g2: #aa22ff;
            --g3: #00fe9b;
            /* Aurora Gradient - Active (Hyper Energy) */
            --a1: #ff00cc;
            --a2: #ccff00;
            --a3: #ff2200;
            --wave-color: #8ab4f8;
        }}

        * {{
            margin: 0;
            padding: 0;
            user-select: none;
            cursor: default;
        }}

        body {{
            background: transparent;
            overflow: hidden;
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            height: 100vh;
            width: 100vw;
            font-family: 'Google Sans Flex Rounded', 'Google Sans Flex', 'Segoe UI', system-ui, sans-serif;
            font-weight: 500;
        }}

        .badges-wrapper {{
            display: flex;
            flex-direction: column;
            align-items: center;
            gap: 6px;
            /* Smooth height transitions when badges show/hide */
            transition: transform 0.25s cubic-bezier(0.4, 0, 0.2, 1);
        }}

        /* Clip the glow to the container shape to prevent "inside out" giant square */
        .badge-container {{
            position: relative;
            padding: 2px; /* Border thickness */
            border-radius: 999px; /* Pill shape */
            background: var(--bg-color); /* Opaque track */
            overflow: hidden; /* CRITICAL FIX: Clips the spinning gradient */
            opacity: 0; /* Default invisible */
            transform: translateY(10px);
            /* Remove default animation, handled by classes */
            box-shadow: 0 4px 12px rgba(0,0,0,0.25);
            transition: box-shadow 0.12s;
        }}

        .badge-container.entering {{
            animation: slideIn 0.16s cubic-bezier(0.2, 0.9, 0.3, 1) forwards;
        }}

        .badge-container.exiting {{
            animation: slideOut 0.12s cubic-bezier(0.4, 0, 1, 1) forwards;
        }}

        .badge-glow {{
            position: absolute;
            /* A square wider than the pill's diagonal covers it at every angle. */
            top: 50%;
            left: 50%;
            width: 110%;
            aspect-ratio: 1;
            margin: -55% 0 0 -55%;
            background: conic-gradient(
                from 0deg,
                var(--c1),
                var(--c2),
                var(--c3),
                var(--c2),
                var(--c1)
            );
            animation: spin var(--glint-time) cubic-bezier(0.45, 0.05, 0.25, 1) both;
            opacity: 1;
            z-index: 0;
        }}

        .badge-inner {{
            position: relative;
            background: var(--bg-color); /* Covers the center */
            color: var(--text-color);
            padding: 3px 10px;
            border-radius: 999px; /* Match parent */
            font-size: 12px;
            white-space: nowrap;
            z-index: 1; /* Sit above glow */
            display: flex;
            align-items: center;
            gap: 8px;
            font-stretch: condensed;
            letter-spacing: -0.2px;
            box-shadow: 0 0 4px 1px var(--bg-color); /* Soft edge blending */
        }}

        /* Slide In animation - enters from below with bounce */
        @keyframes slideIn {{
            from {{
                opacity: 0;
                transform: translateY(15px) scale(0.95);
            }}
            to {{
                opacity: 1;
                transform: translateY(0) scale(1);
            }}
        }}

        /* Slide Out animation - exits upward smoothly */
        @keyframes slideOut {{
            from {{
                opacity: 1;
                transform: translateY(0) scale(1);
            }}
            to {{
                opacity: 0;
                transform: translateY(-8px) scale(0.95);
            }}
        }}

        @keyframes spin {{
            from {{ transform: rotate(0deg); }}
            to {{ transform: rotate(360deg); }}
        }}

        /* At rest the badge is a still aurora. A glint, one turn of the border and
           one colour wave through the label, plays when the badge appears, when a
           selection ends, and every few seconds so the badge still feels alive.
           Between glints nothing moves and the browser draws no frames, which
           a badge on screen for a whole working session has to afford. */
        :root {{
            --glint-time: 1.5s;
        }}

        /* Colour wave across the label. A second copy of the text in the highlight
           colour shows through a soft window that slides over the first copy,
           while the copy itself moves the opposite way and so stays in place.
           Only `transform` animates, so the browser moves finished pixels
           instead of rasterizing text every frame. */
        .wave {{
            position: relative;
            display: inline-block;
            white-space: pre;
            font-variation-settings: 'ROND' 100;
            --wave-base: var(--g1);
            --wave-rest: color-mix(in oklab, var(--g1) 55%, var(--g2));
            --wave-ink: linear-gradient(var(--g2), var(--g2));
        }}

        .wave-base {{
            background: linear-gradient(90deg, var(--wave-base), var(--wave-rest));
            -webkit-background-clip: text;
            background-clip: text;
            color: transparent;
        }}

        .wave-window, .wave-ink {{
            position: absolute;
            inset: 0;
            animation: waveWindow var(--glint-time) linear both;
        }}

        .wave-window {{
            overflow: hidden;
            -webkit-mask-image: linear-gradient(90deg, transparent, #000 40%, #000 60%, transparent);
            mask-image: linear-gradient(90deg, transparent, #000 40%, #000 60%, transparent);
        }}

        .wave-ink {{
            background: var(--wave-ink);
            -webkit-background-clip: text;
            background-clip: text;
            color: transparent;
            /* Grade thickens the strokes without changing any glyph's width. */
            font-variation-settings: 'GRAD' 100, 'ROND' 100;
            animation-name: waveInk;
        }}

        @keyframes waveWindow {{
            from {{ transform: translateX(-100%); }}
            to {{ transform: translateX(100%); }}
        }}

        @keyframes waveInk {{
            from {{ transform: translateX(100%); }}
            to {{ transform: translateX(-100%); }}
        }}

        @keyframes waveHop {{
            from {{ transform: translateY(0.5px); }}
            to {{ transform: translateY(-1.5px); }}
        }}

        @media (prefers-reduced-motion: reduce) {{
            .badge-glow, .wave, .wave-window, .wave-ink {{ animation: none !important; }}
        }}

        /* State: Selecting (Active). Nothing grows here: painting a layer at another
           size needs graphics programs of its own, and building them holds back the
           first selection by up to half a second. */
        body.selecting .badge-glow {{
            --c1: var(--a1);
            --c2: var(--a2);
            --c3: var(--a3);
            animation: spin 0.8s linear infinite;
        }}

        body.selecting .badge-container {{
            /* Soft orange outer glow */
            box-shadow: 0 0 15px rgba(255, 94, 0, 0.4), 0 4px 12px rgba(0,0,0,0.3);
        }}

        body.selecting #text .wave {{
            --wave-base: var(--a1);
            --wave-rest: var(--a1);
            --wave-ink: linear-gradient(90deg, var(--a2), var(--a3), var(--a2));
            animation: waveHop 0.3s ease-in-out infinite alternate;
        }}

        body.selecting #text .wave-window, body.selecting #text .wave-ink {{
            animation-duration: 0.6s;
            animation-iteration-count: infinite;
        }}

        body.selecting #text .wave-ink {{
            font-variation-settings: 'GRAD' 200, 'ROND' 100;
        }}

        /* State: Idle */
        body:not(.selecting) .badge-glow {{
            --c1: var(--g1);
            --c2: var(--g2);
            --c3: var(--g3);
        }}

        /* Image badge specific styles */
        #image-badge {{
            display: none; /* Hidden by default */
        }}

        #image-badge.visible {{
            display: block;
        }}

        #image-badge .badge-glow {{
            /* Cyan-Green gradient for image mode */
            --c1: #00cc88;
            --c2: #00bbff;
            --c3: #8800ff;
        }}

        #image-badge .badge-inner {{
            /* Slightly different color accent */
            background: var(--bg-color);
        }}

    </style>
</head>
<body>
    <div class="badges-wrapper">
        <!-- Image Continuous Badge (above text badge) -->
        <div id="image-badge" class="badge-container">
            <div class="badge-glow"></div>
            <div class="badge-inner">
                <span id="image-text">Chọn vùng MH</span>
            </div>
        </div>

        <!-- Text Selection Badge -->
        <div id="text-badge" class="badge-container">
            <div class="badge-glow"></div>
            <div class="badge-inner">
                <span id="text">{text}</span>
            </div>
        </div>
    </div>

    <script>
        // Text badge entry/exit
        function playEntry() {{
            const el = document.getElementById('text-badge');
            if(el) {{
                // Cancel any pending hide timer
                if (window.textBadgeTimer) {{
                    clearTimeout(window.textBadgeTimer);
                    window.textBadgeTimer = null;
                }}
                // Cancel any pending exit animation timer
                if (window.textBadgeExitTimer) {{
                    clearTimeout(window.textBadgeExitTimer);
                    window.textBadgeExitTimer = null;
                }}
                el.style.display = 'block';
                el.classList.remove('exiting');
                // Small delay to allow display:block to take effect before animation
                requestAnimationFrame(() => {{
                    el.classList.add('entering');
                }});
            }}
        }}

        function playExit() {{
            const el = document.getElementById('text-badge');
            if(el) {{
                el.classList.remove('entering');
                el.classList.add('exiting');
                // Cancel any pending timer first
                if (window.textBadgeExitTimer) {{
                    clearTimeout(window.textBadgeExitTimer);
                }}
                // Use a short delay to allow exit animation to play
                window.textBadgeExitTimer = setTimeout(() => {{
                    el.style.display = 'none';
                    el.classList.remove('exiting');
                    window.textBadgeExitTimer = null;
                }}, 120);
            }}
        }}

        // Image badge show/hide
        function showImageBadge() {{
            const el = document.getElementById('image-badge');
            if(el) {{
                if (window.imageBadgeTimer) {{
                    clearTimeout(window.imageBadgeTimer);
                    window.imageBadgeTimer = null;
                }}
                el.style.display = 'block';
                el.classList.add('visible');
                el.classList.remove('exiting');
                // Small delay to allow display:block to take effect before animation
                requestAnimationFrame(() => {{
                    el.classList.add('entering');
                }});
            }}
        }}

        function hideImageBadge() {{
            const el = document.getElementById('image-badge');
            if(el) {{
                el.classList.remove('entering');
                el.classList.add('exiting');
                // Remove visible class after animation
                if (window.imageBadgeTimer) clearTimeout(window.imageBadgeTimer);
                window.imageBadgeTimer = setTimeout(() => {{
                    el.classList.remove('visible', 'exiting');
                    el.style.display = 'none';
                    window.imageBadgeTimer = null;
                }}, 120);
            }}
        }}

        // Show `text` as a colour wave. Unchanged text keeps its running wave.
        function setWaveText(element, text) {{
            if (!element || element.dataset.waveText === text) return;
            element.dataset.waveText = text;
            const layer = (className, ...children) => {{
                const span = document.createElement('span');
                span.className = className;
                span.append(...children);
                return span;
            }};
            const highlight = layer('wave-window', layer('wave-ink', text));
            highlight.setAttribute('aria-hidden', 'true');
            element.replaceChildren(layer('wave', layer('wave-base', text), highlight));
        }}

        function updateImageText(newText) {{
            setWaveText(document.getElementById('image-text'), newText);
        }}

        function updateState(isSelecting, newText) {{
            const ended = document.body.classList.contains('selecting') && !isSelecting;
            document.body.classList.toggle('selecting', isSelecting);
            setWaveText(document.getElementById('text'), newText);
            if (ended) glint();
        }}

        // Badges that are not displayed have no animations to replay.
        function glint() {{
            document.querySelectorAll('.badge-glow, .wave-window, .wave-ink').forEach(layer => {{
                layer.getAnimations().forEach(animation => {{
                    animation.currentTime = 0;
                    animation.play();
                }});
            }});
        }}
        setInterval(() => {{
            if (!document.hidden && !document.body.classList.contains('selecting')) glint();
        }}, 8000);

        function updateTheme(isDark) {{
            if (isDark) {{
                document.documentElement.setAttribute('data-theme', 'dark');
            }} else {{
                document.documentElement.removeAttribute('data-theme');
            }}
        }}
    </script>
</body>
</html>"#,
        font_css = font_css,
        text = initial_text
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bodies of every `@keyframes` rule in `html`.
    fn keyframes(html: &str) -> Vec<&str> {
        html.split("@keyframes ")
            .skip(1)
            .map(|rule| {
                let mut depth = 0;
                let end = rule
                    .char_indices()
                    .find_map(|(index, character)| {
                        match character {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => return None,
                        }
                        (depth == 0).then_some(index + 1)
                    })
                    .expect("keyframes rule must close");
                &rule[..end]
            })
            .collect()
    }

    #[test]
    fn a_badge_left_on_screen_animates_without_repainting() {
        let contract: serde_json::Value = serde_json::from_str(include_str!(
            "../../../parity-fixtures/android-webview-overlays/rendering-contract.json"
        ))
        .unwrap();
        assert_eq!(
            contract["invariants"]["selectionBadgeAnimatedProperties"],
            "transform_opacity_only"
        );
        let html = get_html("Select text...");
        let rules = keyframes(&html);
        assert!(rules.iter().any(|rule| rule.starts_with("waveWindow")));
        for rule in rules {
            for declaration in rule
                .split(['{', '}', ';'])
                .filter(|part| part.contains(':'))
            {
                let property = declaration.split(':').next().unwrap().trim();
                assert!(
                    matches!(property, "transform" | "opacity"),
                    "`{property}` repaints every frame in @keyframes {rule}"
                );
            }
        }
        assert!(!html.contains("filter: blur"));
    }

    #[test]
    fn selecting_never_repaints_the_badge_at_another_size() {
        let html = get_html("Select text...");
        let hop = html.split("@keyframes waveHop").nth(1).expect("hop");
        let hop = hop.split("prefers-reduced-motion").next().expect("hop end");
        assert!(!hop.contains("scale"));
        for rule in html.split("body.selecting").skip(1) {
            let rule = rule.split('}').next().expect("rule end");
            assert!(!rule.contains("scale"), "{rule}");
        }
    }

    #[test]
    fn a_resting_badge_draws_nothing() {
        let html = get_html("Select text...");
        for (index, _) in html.match_indices("infinite") {
            let rule = html[..index].rsplit('}').next().unwrap();
            assert!(
                rule.contains("body.selecting"),
                "endless motion outside a selection: {rule}"
            );
        }
        assert!(html.contains("if (ended) glint();"));
    }

    #[test]
    fn android_keeps_the_entry_points_it_calls() {
        let html = get_html("Select text...");
        for contract in [
            "function updateTheme(",
            "function hideImageBadge(",
            "function playEntry(",
            r#"id="text-badge""#,
            r#"class="badges-wrapper""#,
            r#"<span id="text">Select text...</span>"#,
        ] {
            assert!(html.contains(contract), "missing {contract}");
        }
    }
}
