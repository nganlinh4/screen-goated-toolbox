package dev.screengoated.toolbox.mobile.service.preset

internal fun presetButtonCanvasBaseHtmlTemplate(): String {
    return """
        <!DOCTYPE html>
        <html>
        <head>
            <meta charset="UTF-8">
            <meta name="viewport" content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no">
            <style>{{FONT_CSS}}</style>
            <style id="theme-css">{{THEME_CSS}}</style>
            <style>{{BASE_CSS}}</style>
            <style>
                .markdown-toggle[hidden] { display: none !important; }
                .opacity-btn-expandable.touch-expanded:not(.vertical-slider) {
                    width: 110px !important;
                    background: var(--btn-hover-bg) !important;
                    transform: none !important;
                }
                .opacity-btn-expandable.touch-expanded.vertical-slider {
                    height: 110px !important;
                    background: var(--btn-hover-bg) !important;
                    transform: none !important;
                }
                .opacity-btn-expandable.touch-expanded .opacity-slider-wrapper {
                    opacity: 1;
                    pointer-events: auto;
                }
            </style>
        </head>
        <body>
            <div id="button-container"></div>
            <script>
                window.ipc = {
                    postMessage(message) {
                        if (window.sgtAndroid && window.sgtAndroid.postMessage) {
                            window.sgtAndroid.postMessage(String(message));
                        }
                    }
                };
                {{CANVAS_JS}}
                {{MOBILE_CANVAS_JS}}
            </script>
        </body>
        </html>
    """.trimIndent()
}
