// Reports when the document's current state has reached the screen.
//
// requestAnimationFrame callbacks run before their frame is presented, so a
// host that counts them can uncover a surface the browser has not drawn yet.
// Element Timing reports after presentation, once per new element, so each call
// adds a one-frame marker and waits for that marker's own entry.
(function () {
  if (window.__sgtAfterPresent) return;
  const FALLBACK_MS = 500;
  let sequence = 0;

  // `hiddenCounts`: a page that is not being rendered has nothing on screen,
  // which is what a caller waiting for content to disappear needs to know. A
  // caller about to reveal the page must leave it off.
  window.__sgtAfterPresent = function (done, { hiddenCounts = false } = {}) {
    const identifier = 'sgt-presented-' + (++sequence);
    const marker = document.createElement('span');
    let finished = false;
    let observer = null;
    let fallback = 0;

    function finish() {
      if (finished) return;
      finished = true;
      clearTimeout(fallback);
      observer?.disconnect();
      document.removeEventListener('visibilitychange', finishIfHidden);
      marker.remove();
      done();
    }
    function finishIfHidden() {
      if (hiddenCounts && document.hidden) finish();
    }

    document.addEventListener('visibilitychange', finishIfHidden);
    fallback = setTimeout(finish, FALLBACK_MS);
    observer = new PerformanceObserver(list => {
      if (list.getEntries().some(entry => entry.identifier === identifier)) finish();
    });
    observer.observe({ type: 'element' });
    marker.setAttribute('elementtiming', identifier);
    marker.setAttribute('aria-hidden', 'true');
    marker.textContent = '.';
    marker.style.cssText =
      'position:fixed;left:0;top:0;font:8px sans-serif;opacity:.01;pointer-events:none';
    (document.body || document.documentElement).append(marker);
    finishIfHidden();
  };
})();
