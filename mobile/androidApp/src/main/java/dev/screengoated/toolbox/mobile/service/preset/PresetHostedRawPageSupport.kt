package dev.screengoated.toolbox.mobile.service.preset

internal fun presetHostedRawPageCss(isDark: Boolean): String {
    return presetHostedRawPageCss(isDark, isInputAdapterMedia = false)
}

internal fun presetHostedRawPageCss(
    isDark: Boolean,
    isInputAdapterMedia: Boolean,
): String {
    val mediaOverride = if (isInputAdapterMedia) {
        """
        html[data-sgt-input-adapter-media-hosted='1'],
        body[data-sgt-input-adapter-media-hosted='1'] {
            background: transparent !important;
            border: none !important;
            border-radius: 0 !important;
            box-shadow: none !important;
            backdrop-filter: none !important;
            -webkit-backdrop-filter: none !important;
        }
        body[data-sgt-input-adapter-media-hosted='1'] {
            min-height: 100% !important;
        }
        """.trimIndent()
    } else {
        ""
    }
    return """
        ${presetResultInteractionChromeCss(isDark)}
        html[data-sgt-result-hosted='1'], body[data-sgt-result-hosted='1'] {
            scrollbar-width: none;
            -webkit-tap-highlight-color: transparent;
        }
        html[data-sgt-result-hosted='1']::-webkit-scrollbar,
        body[data-sgt-result-hosted='1']::-webkit-scrollbar { display: none; }
        $mediaOverride
    """.trimIndent()
}

internal fun presetHostedRawPageBootstrapScript(
    windowId: String,
    isDark: Boolean,
    isInputAdapterMedia: Boolean = false,
    interactionJs: String = "",
): String {
    val quotedCss = jsStringLiteral(presetHostedRawPageCss(isDark, isInputAdapterMedia))
    val quotedWindowId = jsStringLiteral(windowId)
    return """
        (function() {
            window.ipc = window.ipc || {
                postMessage(message) {
                    if (window.sgtAndroid && window.sgtAndroid.postMessage) {
                        window.sgtAndroid.postMessage(String(message));
                    }
                }
            };
            const styleId = 'sgt-result-hosted-page-style';
            let style = document.getElementById(styleId);
            if (!style) {
                style = document.createElement('style');
                style.id = styleId;
                (document.head || document.documentElement).appendChild(style);
            }
            style.textContent = $quotedCss;
            document.documentElement.setAttribute('data-sgt-result-hosted', '1');
            if (document.body) {
                document.body.setAttribute('data-sgt-result-hosted', '1');
            }
            if ($isInputAdapterMedia) {
                document.documentElement.setAttribute('data-sgt-input-adapter-media-hosted', '1');
                if (document.body) {
                    document.body.setAttribute('data-sgt-input-adapter-media-hosted', '1');
                }
            }
            if (!window.__SGT_RESULT_INTERACTION_INSTALLED__) {
                window.__SGT_RESULT_INTERACTION_INSTALLED__ = true;
                $interactionJs
            }
            if (typeof window.configureResultWindow === 'function') {
                window.configureResultWindow($quotedWindowId);
            }
        })();
    """.trimIndent()
}

internal fun jsStringLiteral(value: String): String {
    return buildString(value.length + 16) {
        append('"')
        value.forEach { ch ->
            when (ch) {
                '\\' -> append("\\\\")
                '"' -> append("\\\"")
                '\n' -> append("\\n")
                '\r' -> append("\\r")
                '\t' -> append("\\t")
                '\b' -> append("\\b")
                '\u000C' -> append("\\f")
                else -> append(ch)
            }
        }
        append('"')
    }
}
