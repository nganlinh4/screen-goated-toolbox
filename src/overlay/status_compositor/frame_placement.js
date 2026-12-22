// Puts a frame where the host wants it. `rect` is in physical pixels; the page is
// drawn at the primary display's scale.
//
// A frame with a design size is always laid out at that size and scaled as a
// whole. On another display with its own scaling it then keeps its shape, instead
// of getting that display's width around contents of the primary display's size.
function placeFrame(frame, rect, page, design) {
  const width = rect.width / page.scale;
  const height = rect.height / page.scale;
  const fit = design ? Math.min(width / design.width, height / design.height) : 1;
  // Rounding to whole pixels must not cost the usual case a scaled layer.
  const scaled = Math.abs(fit - 1) > 0.01;
  Object.assign(frame.style, {
    left: `${(rect.x - page.x) / page.scale}px`,
    top: `${(rect.y - page.y) / page.scale}px`,
    width: `${design ? design.width : width}px`,
    height: `${design ? design.height : height}px`,
    transformOrigin: '0 0',
    transform: scaled ? `scale(${fit})` : 'none',
  });
}
