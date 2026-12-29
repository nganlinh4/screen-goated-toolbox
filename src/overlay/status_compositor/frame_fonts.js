// Hidden frames do not request their face until first reveal. Warm each one,
// but let the status window use its system face while the verified pack installs.
function prepareStatusFonts(frames, url) {
  const deferred = [];
  function warm() {
    return Promise.all(Object.values(frames).map(frame =>
      frame.contentDocument.fonts.load("400 16px 'Google Sans Flex'").catch(() => {
        if (url) deferred.push(frame);
      })
    ));
  }
  function restore() {
    // A rejected CSS face stays failed. Give just those frames a fresh face
    // on the first native heartbeat after installation, without reloading them.
    if (!deferred.length) return;
    const source = new URL(url);
    source.searchParams.set('ready', '1');
    for (const frame of deferred.splice(0)) {
      const win = frame.contentWindow;
      const face = new win.FontFace('Google Sans Flex', 'url("' + source + '")', {
        weight: '1 1000', stretch: '25% 151%', display: 'swap'
      });
      face.load().then(loaded => {
        win.document.fonts.add(loaded);
        win.fitTexts?.();
      }).catch(() => { /* Keep the system face if the font cannot be decoded. */ });
    }
  }
  return {warm, restore};
}
