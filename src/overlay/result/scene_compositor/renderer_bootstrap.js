var rendererFontStarted = performance.now();
document.fonts.load("400 16px 'Google Sans Flex'").catch(function(error) {
    if (!window.__SGT_FONT_OPTIONAL__) throw error;
    return [];
}).then(function(faces) {
    if (
        (!faces.length || !document.fonts.check("400 16px 'Google Sans Flex'")) &&
        !window.__SGT_FONT_OPTIONAL__
    ) {
        throw new Error('Google Sans Flex did not enter the loaded font set');
    }
    if (!window.__SGT_BUTTON_SCENE__ || typeof window.updateWindows !== 'function') {
        throw new Error('Unified result controls did not initialize');
    }
    window.__SGT_QUEUE_SOURCE_FIT__.warmup();
    document.documentElement.classList.add('sgt-font-ready');
    window.ipc.postMessage(JSON.stringify({
        type: 'font_ready',
        duration_ms: performance.now() - rendererFontStarted
    }));
    window.ipc.postMessage('renderer_ready');
    window.__SGT_RESTORE_ASSETS__?.();
}).catch(function(error) {
    window.ipc.postMessage(JSON.stringify({
        type: 'command_error',
        command: 'font_bootstrap',
        id: null,
        error: String(error && error.message ? error.message : error)
    }));
});
