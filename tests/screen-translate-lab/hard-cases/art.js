// Deterministic backgrounds. None of them draws a character: text belongs in the DOM.
(() => {
  const random = seed => () => ((seed = Math.imul(seed ^ (seed >>> 15), 2246822519) + 0x9e3779b9 | 0) >>> 0) / 4294967296;
  const speckle = (g, w, h, r, amount) => {
    const image = g.getImageData(0, 0, w, h);
    for (let i = 0; i < image.data.length; i += 4) {
      const d = (r() - .5) * amount;
      for (let c = 0; c < 3; c++) image.data[i + c] += d;
    }
    g.putImageData(image, 0, 0);
  };
  const paint = {
    tiles(g, w, h, r) {
      const palette = ['#2c5b2e', '#356b35', '#7a5a2f', '#23456b', '#4b4b57'];
      for (let y = 0; y < h; y += 8) for (let x = 0; x < w; x += 8) {
        g.fillStyle = palette[Math.min(4, r() * r() * 6 | 0)]; g.fillRect(x, y, 8, 8);
        g.fillStyle = r() > .5 ? '#0003' : '#fff2'; g.fillRect(x + (r() * 6 | 0), y + (r() * 6 | 0), 2, 2);
      }
    },
    bokeh(g, w, h, r) {
      const sky = g.createLinearGradient(0, 0, w, h);
      ['#1a1440', '#6a2a5b', '#d9774a', '#23365f'].forEach((c, i) => sky.addColorStop(i / 3, c));
      g.fillStyle = sky; g.fillRect(0, 0, w, h);
      for (let i = 0; i < w * h / 9000; i++) {
        g.fillStyle = `hsla(${r() * 360},80%,${50 + r() * 35}%,${.05 + r() * .3})`;
        g.beginPath(); g.arc(r() * w, r() * h, 4 + r() * 60, 0, 7); g.fill();
      }
    },
    halftone(g, w, h, r, node) {
      g.fillStyle = node.dataset.tint ? '#f4d9b0' : '#fff'; g.fillRect(0, 0, w, h);
      g.fillStyle = node.dataset.tint ? '#d0573f' : '#555';
      for (let y = 0; y < h; y += 6) for (let x = (y / 6 % 2) * 3; x < w; x += 6) {
        const k = (Math.sin(x / 170) * Math.cos(y / 210) + 1) * 1.55;
        if (k > .4) { g.beginPath(); g.arc(x, y, k, 0, 7); g.fill(); }
      }
      g.strokeStyle = '#111'; g.lineWidth = 2;
      for (let i = 0; i < 70; i++) {
        const a = r() * 7, d = Math.min(w, h) * (.55 + r() * .2);
        g.beginPath(); g.moveTo(w / 2 + Math.cos(a) * d, h / 2 + Math.sin(a) * d);
        g.lineTo(w / 2 + Math.cos(a) * w, h / 2 + Math.sin(a) * w); g.stroke();
      }
    },
    wood(g, w, h, r) {
      g.fillStyle = '#5d3215'; g.fillRect(0, 0, w, h);
      for (let y = 0; y < h; y += 2) { g.fillStyle = `rgba(${r() > .5 ? '20,8,0' : '190,120,60'},${r() * .22})`; g.fillRect(0, y, w, 2); }
      speckle(g, w, h, r, 26);
    },
    paper(g, w, h, r) { g.fillStyle = '#d9ccaa'; g.fillRect(0, 0, w, h); speckle(g, w, h, r, 44); },
    stains(g, w, h, r) {
      for (let i = 0; i < 9; i++) {
        const x = r() * w, y = r() * h, d = 40 + r() * 170, s = g.createRadialGradient(x, y, d * .2, x, y, d);
        s.addColorStop(0, 'rgba(120,80,30,.38)'); s.addColorStop(1, 'rgba(120,80,30,0)');
        g.fillStyle = s; g.fillRect(0, 0, w, h);
      }
      g.strokeStyle = 'rgba(60,40,20,.5)'; g.beginPath(); g.moveTo(0, h * .47); g.lineTo(w, h * .465); g.stroke();
    },
    weave(g, w, h, r) {
      g.fillStyle = '#c9b48c'; g.fillRect(0, 0, w, h);
      for (let y = 0; y < h; y += 14) for (let x = 0; x < w; x += 22) {
        g.fillStyle = `rgba(70,45,20,${.35 + r() * .5})`;
        r() > .5 ? g.fillRect(x + 2, y + 2, 16, 3) : g.fillRect(x + 7 + r() * 4, y + 1, 3, 11);
        if (r() > .6) g.fillRect(x + 3, y + 8, 12, 2);
      }
    },
    instruments(g, w, h, r) {
      g.fillStyle = '#10151b'; g.fillRect(0, 0, w, h); g.strokeStyle = '#3ddc97'; g.lineWidth = 1.5;
      g.beginPath(); for (let x = 0; x < w; x += 2) g.lineTo(x, h * .22 + (r() - .5) * 90 * Math.sin(x / 90)); g.stroke();
      const module = 9;
      for (let y = 0; y < 29; y++) for (let x = 0; x < 29; x++) if (r() > .5) { g.fillStyle = '#eee'; g.fillRect(60 + x * module, h * .42 + y * module, module, module); }
      for (let x = 380, n; x < w - 60; x += n + 1 + r() * 5) { n = 1 + r() * 5; g.fillStyle = '#eee'; g.fillRect(x, h * .45, n, 150); }
      g.strokeStyle = '#99a'; for (let i = 0; i < 5; i++) { g.beginPath(); g.moveTo(380, h * .8 + i * 9); g.lineTo(w - 60, h * .8 + i * 9); g.stroke(); }
      for (let x = 400; x < w - 70; x += 34) { const y = h * .8 + (r() * 9 | 0) * 4.5; g.fillStyle = '#dde'; g.beginPath(); g.ellipse(x, y, 6, 4, -.4, 0, 7); g.fill(); g.fillRect(x + 5, y - 28, 1.5, 28); }
    }
  };
  window.SGT_RANDOM = random;
  addEventListener('DOMContentLoaded', () => document.querySelectorAll('canvas[data-art]').forEach(node => {
    const [w, h] = node.closest('section').dataset.size.split('x').map(Number);
    node.width = w; node.height = h;
    paint[node.dataset.art](node.getContext('2d', { willReadFrequently: true }), w, h, random(+node.dataset.seed), node);
  }));
})();
