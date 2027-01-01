// Returns every readable character of a screen with its real position.
// Text that is cut off or covered by another window goes to `ignore`, never to the key.
// Lines come from the layout without transforms, so tilted text still groups the way it reads.
(root, { natives = {}, live = false } = {}) => {
  const bounds = root.getBoundingClientRect(), W = live ? innerWidth : bounds.width, H = live ? innerHeight : bounds.height;
  const split = new Intl.Segmenter('und', { granularity: 'grapheme' });
  const picture = /\p{Emoji_Presentation}|\p{Extended_Pictographic}\u{FE0F}/u;
  const inline = new Set(['inline', 'ruby', 'contents']);
  const blockOf = node => {
    let e = node.parentElement;
    while (e !== root && inline.has(getComputedStyle(e).display)) e = e.parentElement;
    return e;
  };
  const clip = node => {
    let box = [0, 0, W, H];
    for (let e = node.parentElement; e && e !== root; e = e.parentElement) {
      if (getComputedStyle(e).overflowX === 'visible') continue;
      const r = e.getBoundingClientRect();
      box = [Math.max(box[0], r.left), Math.max(box[1], r.top), Math.min(box[2], r.right), Math.min(box[3], r.bottom)];
    }
    return box;
  };
  const paints = new Map();
  const isPainted = e => {
    if (!paints.has(e)) {
      const s = getComputedStyle(e), alpha = s.backgroundColor.match(/[\d.]+/g).map(Number)[3] ?? 1;
      paints.set(e, alpha > .5 || s.backgroundImage !== 'none' || /^(IMG|VIDEO|CANVAS|IFRAME)$/.test(e.tagName));
    }
    return paints.get(e);
  };
  const isCovered = (element, x, y) => {
    for (const e of document.elementsFromPoint(x, y)) {
      if (e.contains(element) || element.contains(e)) return false;
      if (isPainted(e)) return true;
    }
    return true;
  };
  // Text drawn see-through on top of a scene cannot be covered; hit testing skips it.
  const covered = (element, l, t, r, b) => getComputedStyle(element).pointerEvents !== 'none'
    && [.15, .5, .85].some(f => isCovered(element, l + (r - l) * f, (t + b) / 2));

  const nodes = [], walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n; n = walker.nextNode();) {
    const e = n.parentElement;
    if (n.data.trim() && !e.closest('script,style,noscript,textarea,option,.art') && e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) nodes.push(n);
  }
  const range = document.createRange();
  const rects = node => [...split.segment(node.data)].map(s => {
    range.setStart(node, s.index); range.setEnd(node, s.index + s.segment.length);
    return [s.segment, range.getBoundingClientRect()];
  });
  const flat = document.createElement('style');
  flat.textContent = '*{transform:none!important}';
  if (!live) document.head.append(flat);
  const lineOf = new Map(), lines = [], byBlock = new Map();
  for (const node of nodes) {
    if (node.parentElement.closest('svg')) continue;
    const block = blockOf(node), vertical = getComputedStyle(block).writingMode.startsWith('vertical');
    if (!byBlock.has(block)) byBlock.set(block, []);
    const own = byBlock.get(block);
    lineOf.set(node, rects(node).map(([, r]) => {
      const at = vertical ? (r.left + r.right) / 2 : (r.top + r.bottom) / 2, size = vertical ? r.width : r.height;
      // A column break starts a new line even when both columns share the same coordinate.
      const along = vertical ? r.top : r.left;
      let line = own.findLast(l => Math.abs(l.at - at) < Math.max(l.size, size) * .55 && Math.abs(along - l.end) < Math.max(60, size * 6));
      if (!line) { own.push(line = { block, at, size, vertical, glyphs: [] }); lines.push(line); }
      line.end = vertical ? r.bottom : r.right;
      return line;
    }));
  }
  flat.remove();
  for (const node of nodes) {
    const element = node.parentElement;
    if (element.closest('svg')) {
      const text = element.closest('text');
      if (!text) continue;
      const matrix = text.getScreenCTM(), glyphs = [];
      for (let i = 0; i < text.getNumberOfChars(); i++) {
        const r = text.getExtentOfChar(i), c = new DOMPoint(r.x + r.width / 2, r.y + r.height / 2).matrixTransform(matrix);
        const half = Math.max(r.width, r.height) / 2, ch = text.textContent[i];
        if (ch.trim() && r.width > 0 && r.height > 0) glyphs.push([ch, c.x - half, c.y - half, c.x + half, c.y + half]);
        else if (ch === ' ' || ch === '　') glyphs.push([ch, 0, 0, 0, 0]);
      }
      lines.push({ block: text, element: text, vertical: false, curved: !!text.querySelector('textPath'), glyphs });
      continue;
    }
    const box = clip(node), owner = lineOf.get(node);
    rects(node).forEach(([ch, r], i) => owner[i].glyphs.push([ch, r.left, r.top, r.right, r.bottom, box, element]));
  }
  for (const image of root.querySelectorAll('img[data-native]')) {
    const { left, top } = image.getBoundingClientRect();
    for (const region of natives[image.dataset.native].regions) {
      const glyphs = [];
      for (const [ch, l, t, r, b] of region.glyphs) {
        const last = glyphs.at(-1);
        if (last && l + left - last[3] > 2) glyphs.push([' ', 0, 0, 0, 0]);
        glyphs.push([ch, l + left, t + top, r + left, b + top]);
      }
      lines.push({ block: image, element: image, vertical: false, glyphs, native: true });
    }
  }
  const ignore = [], blocks = [], out = [];
  if (live) for (const e of root.querySelectorAll('img,video,canvas,iframe,svg,input,textarea,select,[style*="background-image"]')) {
    const r = e.getBoundingClientRect();
    if (r.width > 11 && r.height > 11 && r.right > 0 && r.bottom > 0 && r.left < W && r.top < H) ignore.push({ box: [r.left, r.top, r.right, r.bottom], reason: 'picture or field' });
  }
  for (const line of lines) {
    const reason = line.block.closest('[data-ignore]')?.dataset.ignore;
    let text = '', kept = [];
    for (const [ch, l, t, r, b, box = [0, 0, W, H], element = line.element] of line.glyphs) {
      if (!ch.trim()) { if (kept.length && !/\s$/.test(text)) text += ' '; continue; }
      const width = Math.min(r, box[2]) - Math.max(l, box[0]), height = Math.min(b, box[3]) - Math.max(t, box[1]);
      if (!(r > l && b > t) || width <= 0 || height <= 0) continue;
      const seen = width * height / ((r - l) * (b - t));
      const why = reason || element.closest('[data-ignore]')?.dataset.ignore || (seen < .7 ? 'cut off' : picture.test(ch) ? 'pictograph' : covered(element, l, t, r, b) ? 'covered' : '');
      if (why) { ignore.push({ box: [l, t, r, b], reason: why }); continue; }
      text += ch; kept.push([ch, l, t, r, b]);
    }
    if (!kept.length) continue;
    const key = line.native ? line : line.block;
    if (!blocks.includes(key)) blocks.push(key);
    const direction = line.block.closest('[data-direction]')?.dataset.direction
      || (line.vertical ? 'vertical-rl' : line.curved ? 'curved' : getComputedStyle(line.block).direction === 'rtl' ? 'horizontal-rl' : 'horizontal-lr');
    // What makes this line hard, from the line outwards, so that a score can name the cause.
    const hard = new Set();
    for (let e = line.block.closest('[data-hard]'); e; e = e.parentElement?.closest('[data-hard]')) e.dataset.hard.split(',').forEach(h => hard.add(h));
    out.push({ text: text.trim(), direction, block: blocks.indexOf(key), ...(hard.size && { hard: [...hard] }), glyphs: kept });
  }
  return { regions: out, ignore };
}
