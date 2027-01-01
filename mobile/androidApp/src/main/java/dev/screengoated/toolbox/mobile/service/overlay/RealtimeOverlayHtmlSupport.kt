package dev.screengoated.toolbox.mobile.service.overlay

/** A WebView lays a blue rectangle over whatever a finger presses. Our pages answer a press themselves. */
internal const val NO_TAP_TINT_CSS = "html { -webkit-tap-highlight-color: transparent; }"

/** What every overlay page starts with. */
internal fun overlayBaseCss(): String {
    return """
        $NO_TAP_TINT_CSS
        @font-face {
            font-family: 'Google Sans Flex';
            font-style: normal;
            font-weight: 1 1000;
            font-stretch: 25% 151%;
            font-display: block;
            src: url('../GoogleSansFlex.woff') format('woff');
        }
    """.trimIndent()
}

internal fun overlayBridgePrelude(): String {
    return """
        window.ipc = {
            postMessage(message) {
                if (window.sgtAndroid && window.sgtAndroid.postMessage) {
                    window.sgtAndroid.postMessage(typeof message === 'object' ? JSON.stringify(message) : String(message));
                }
            }
        };
    """.trimIndent()
}
