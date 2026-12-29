package dev.screengoated.toolbox.mobile.service.overlay

internal fun overlayFontCss(): String {
    return """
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
