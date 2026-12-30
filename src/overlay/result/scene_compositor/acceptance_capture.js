// Installed only for offscreen acceptance. A live document is first feedback.
// Its siblings may still have asynchronous fitting and reveal work in flight.
window.__SGT_CAPTURE_PROGRESS__ = (() => {
  const fitted = new WeakMap();

  function settled() {
    if (activeFit || fitFrame !== null || pendingFits.size || document.fonts.status === 'loading') {
      return false;
    }
    for (const entry of cards.values()) {
      if (!entry.visible || entry.externalNavigation) continue;
      if (!entry.ready || !entry.fontReady || entry.pendingContent || entry.streaming
          || entry.awaitingSettledReveal || entry.sourceReplacementReveal
          || fitted.get(entry) !== entry.contentRevision) return false;
    }
    return true;
  }

  return (id, entry, phase, details) => {
    if (phase === 'final_fit_completed' && entry) {
      fitted.set(entry, details?.revision ?? entry.contentRevision);
    }
    if (phase !== 'interactive_surface_visible' || !entry) return;
    const revision = entry.contentRevision;
    const started = performance.now();
    let painted = false;
    function check() {
      if (cards.get(String(id)) !== entry || entry.contentRevision !== revision || !entry.visible) return;
      const ready = settled();
      if (painted && ready) {
        reportCardDiagnostic(id, entry, 'interactive_scene_ready', {});
        return;
      }
      if (performance.now() - started >= 4000) {
        reportCardDiagnostic(id, entry, 'interactive_scene_timeout', {});
        return;
      }
      painted = ready;
      requestAnimationFrame(check);
    }
    requestAnimationFrame(check);
  };
})();
