// Draws a screen nobody designed. The number after "?" in the address decides everything on it.
// Words come from the browser's own language data, and rare letters from old character sets,
// so no list here has to be long.
(() => {
  const SIZES = [[1920, 1080], [1600, 900], [1366, 768], [1280, 1600], [2560, 1440]];
  // Smallest letters that a person can still read after each kind of damage.
  const SMALLEST = { clean: 10, faded: 11, video: 15, remote: 15, photo: 19 };
  const DENSE = /ko|ja|zh|hant|arabic|th|devanagari|ta|te/;
  const LATIN = ['Segoe UI', 'Arial', 'Georgia', 'Times New Roman', 'Verdana', 'Consolas', 'Calibri', 'Trebuchet MS', 'Impact', '+Roboto Slab', '+Playfair Display', '+Oswald', '+Merriweather', '+Lobster', '+Fira Code', '+Exo 2', '+Comfortaa', '+Inter', '+Nunito', '+EB Garamond', '+Barlow Condensed'];
  const FONTS = {
    latin: LATIN,
    vi: ['Segoe UI', 'Arial', 'Times New Roman', 'Verdana', '+Be Vietnam Pro', '+Lora', '+Patrick Hand', '+Dancing Script', '+Oswald', '+Bungee', '+Montserrat'],
    cyrillic: ['Segoe UI', 'Arial', 'Georgia', 'Times New Roman', 'Consolas', '+PT Serif', '+Oswald', '+Comfortaa', '+Lobster', '+Russo One', '+Ubuntu'],
    greek: ['Segoe UI', 'Arial', 'Georgia', 'Times New Roman', '+GFS Didot', '+Comfortaa', '+Ubuntu'],
    ko: ['Malgun Gothic', 'Batang', 'Gulim', '+Nanum Myeongjo', '+Black Han Sans', '+Jua', '+Do Hyeon', '+Gowun Dodum', '+Nanum Pen Script', '+Song Myung', '+Gugi'],
    ja: ['Yu Gothic UI', 'MS Gothic', 'MS UI Gothic', '+Shippori Mincho', '+Zen Maru Gothic', '+Dela Gothic One', '+Kiwi Maru', '+Yusei Magic', '+Potta One', '+Klee One', '+DotGothic16'],
    zh: ['Microsoft YaHei', 'SimSun', '+Noto Serif SC', '+ZCOOL XiaoWei', '+ZCOOL QingKe HuangYou', '+Ma Shan Zheng', '+LXGW WenKai TC'],
    hant: ['Microsoft JhengHei', 'PMingLiU', '+Noto Serif TC', '+LXGW WenKai TC', '+Chocolate Classical Sans'],
    arabic: ['Segoe UI', 'Tahoma', 'Arial', '+Cairo', '+Amiri', '+Tajawal', '+Lalezar', '+Reem Kufi', '+Scheherazade New'],
    th: ['Leelawadee UI', 'Tahoma', '+Sarabun', '+Kanit', '+Mitr', '+Charm', '+Trirong', '+Itim'],
    devanagari: ['Nirmala UI', '+Hind', '+Tiro Devanagari Hindi', '+Baloo 2', '+Kalam', '+Mukta'],
    ta: ['Nirmala UI', '+Catamaran', '+Meera Inimai', '+Noto Serif Tamil'],
    te: ['Nirmala UI', '+Mallanna', '+Ramabhadra', '+Noto Serif Telugu'],
  };
  const LANGUAGES = {
    latin: 'en de fr es pt tr pl cs hu ro lt lv et fi sv da nl id sw hr sk sl ca'.split(' '),
    vi: ['vi'], cyrillic: 'ru uk bg sr'.split(' '), greek: ['el'], ko: ['ko'], ja: ['ja'], zh: ['zh'], hant: ['zh-TW'],
    arabic: 'ar fa ur'.split(' '), th: ['th'], devanagari: 'hi mr'.split(' '), ta: ['ta'], te: ['te'],
  };
  // The scripts that the app's users meet most come up more often.
  const WEIGHTS = { latin: 5, vi: 3, ko: 4, ja: 4, zh: 3, hant: 2, cyrillic: 2, arabic: 2, th: 1, devanagari: 1, greek: 1, ta: 1, te: 1 };
  // Character sets that hold the letters in everyday use: [encoding, first lead byte, last lead byte].
  const EVERYDAY = { ko: ['euc-kr', 0xb0, 0xc8], ja: ['euc-jp', 0xb0, 0xcf], zh: ['gb2312', 0xb0, 0xd7], hant: ['big5', 0xa4, 0xc6] };
  const REGIONS = 'JP KR VN US FR DE BR IN EG RU TH ID MX NG PL SE TR UA PE KE NZ IS GR PT CL MA NO KZ MN FI'.split(' ');
  const SPOKEN = 'vi ja ko en fr de es ar hi ru th id tr pl sv el sw it fa uk'.split(' ');
  const MONEY = 'USD EUR JPY KRW VND INR THB BRL GBP CHF TRY RUB'.split(' ');
  const UNITS = 'kilometer-per-hour celsius megabyte kilogram minute percent liter meter'.split(' ');

  const seed = Number(location.search.slice(1));
  const next = SGT_RANDOM(seed * 7919 + 13);
  // The first numbers of close seeds are alike.
  for (let i = 0; i < 20; i++) next();
  const below = n => Math.floor(next() * n), pick = list => list[below(list.length)], chance = p => next() < p;
  const between = (low, high) => low + next() * (high - low);
  const pickScript = () => {
    let left = next() * Object.values(WEIGHTS).reduce((a, b) => a + b);
    return Object.keys(WEIGHTS).find(script => (left -= WEIGHTS[script]) < 0);
  };
  const everyday = script => {
    const [encoding, first, last] = EVERYDAY[script], decoder = new TextDecoder(encoding);
    return Array.from({ length: 2 + below(7) }, () => {
      const c = decoder.decode(new Uint8Array([first + below(last - first + 1), 0xa1 + below(94)]));
      return /^\p{L}$/u.test(c) ? c : '';
    }).join('');
  };
  const code = () => Array.from({ length: 5 + below(9) }, () => pick('ABCDEFGHJKLMNPQRSTUVWXYZ0123456789-')).join('').replace(/^-|-$/g, '7');
  const phrase = (script, language) => {
    const name = (type, list) => new Intl.DisplayNames([language], { type }).of(pick(list));
    const makers = [
      () => name('region', REGIONS), () => name('language', SPOKEN), () => name('currency', MONEY),
      () => new Date(Date.UTC(1950 + below(90), below(12), 1 + below(28), 12)).toLocaleDateString(language, { dateStyle: pick(['full', 'long', 'medium']) }),
      () => new Intl.RelativeTimeFormat(language).format(-1 - below(40), pick(['minute', 'hour', 'day', 'week', 'month', 'year'])),
      () => new Intl.NumberFormat(language, { style: 'unit', unit: pick(UNITS), unitDisplay: 'long' }).format(below(9000) / 10),
      () => new Intl.NumberFormat(language, { style: 'currency', currency: pick(MONEY) }).format(below(900000)),
      () => new Intl.ListFormat(language).format([name('region', REGIONS), name('region', REGIONS), name('language', SPOKEN)]),
    ];
    if (script in EVERYDAY) makers.push(...Array(script === 'ko' ? 2 : 5).fill(() => everyday(script)));
    return pick(makers)();
  };
  const channel = v => (v /= 255) <= .04 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
  const light = ([r, g, b]) => .2126 * channel(r) + .7152 * channel(g) + .0722 * channel(b);
  const contrast = (a, b) => (Math.max(light(a), light(b)) + .05) / (Math.min(light(a), light(b)) + .05);
  const color = () => [below(256), below(256), below(256)], css = c => `rgb(${c.map(Math.round)})`;
  const colors = least => {
    for (let i = 0; i < 60; i++) { const paper = color(), ink = color(); if (contrast(paper, ink) >= least) return [paper, ink]; }
    return [[250, 250, 250], [20, 20, 20]];
  };
  const escape = text => text.replace(/[&<>]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c]);

  const damage = chance(.5) ? pick(['photo', 'remote', 'video', 'faded']) : 'clean';
  const webFonts = new Set();
  const line = (script, width) => {
    const language = pick(LANGUAGES[script]), font = pick(FONTS[script]), hard = [`language ${language}`];
    if (font[0] === '+') webFonts.add(font.slice(1));
    const smallest = SMALLEST[damage] + (DENSE.test(script) ? 2 : 0);
    const size = Math.round(Math.exp(between(Math.log(smallest), Math.log(chance(.08) ? 90 : smallest + 24))));
    if (size < 13) hard.push('tiny');
    if (size > 50) hard.push('huge');
    const style = [`font-family:'${font.replace('+', '')}','Segoe UI'`, `font-size:${size}px`, `line-height:${between(1.15, 1.8).toFixed(2)}`, `font-weight:${pick([400, 400, 400, 700])}`];
    const add = (name, rule) => { hard.push(name); style.push(rule); };
    if (chance(.06) && /latin|vi|cyrillic|greek/.test(script)) add('slanted', 'font-style:italic');
    if (chance(.05) && !/arabic|devanagari|ta|te|th/.test(script)) add('spaced', `letter-spacing:${Math.round(size * between(.15, .6))}px`);
    if (chance(.06)) add('shadow', 'text-shadow:2px 2px 3px #0009');
    if (chance(.05) && damage === 'clean') add('see-through', `opacity:${between(.5, .8).toFixed(2)}`);
    if (chance(.06)) add('underlined', 'text-decoration:underline');
    if (chance(.05)) add('boxed', 'border:1px solid;padding:0 8px;display:inline-block');
    let text = chance(.1) ? code() : phrase(script, language);
    while (text.length * size < width && chance(.55)) text += pick([' ', ' · ', ', ', ' - ', ': ']) + phrase(script, language);
    return `<p data-hard="${hard}" style="${style.join(';').replaceAll('"', "'")}"${script === 'arabic' ? ' dir="rtl"' : ''}>${escape(text)}</p>`;
  };
  const panel = (left, top, width, height) => {
    const script = pickScript(), least = damage === 'clean' && chance(.15) ? 2.2 : 4.5, [paper, ink] = colors(least);
    const hard = least < 4 ? ['low-contrast'] : [], art = chance(.12) ? pick(['bokeh', 'wood', 'paper', 'tiles']) : '';
    const turn = chance(.1) ? between(-14, 14) : 0;
    if (turn) hard.push('tilted');
    let background = css(paper), text = css(ink), behind = '';
    if (art) {
      hard.push('on-a-picture');
      text = art === 'paper' ? '#111' : '#fff';
      behind = `<canvas class="fill art" data-art="${art}" data-seed="${below(999)}"></canvas>`;
    } else if (chance(.2)) background = `linear-gradient(${below(360)}deg,${css(paper)},${css(paper.map(v => v * .8 + 25))})`;
    let lines = '';
    for (let used = 10; used < height - 30;) {
      const made = line(chance(.15) ? pickScript() : script, width);
      used += Number(made.match(/font-size:(\d+)px/)[1]) * 1.7;
      if (used < height) lines += made;
    }
    return `<div class="abs panel"${hard.length ? ` data-hard="${hard}"` : ''} style="left:${left}px;top:${top}px;width:${width}px;height:${height}px;background:${background};color:${text};transform:rotate(${turn.toFixed(1)}deg)">${behind}${lines}</div>`;
  };

  const [width, height] = pick(SIZES), panels = [];
  const split = (left, top, w, h) => {
    if (w > 620 && (w > h || h < 420) && chance(.92)) { const at = Math.round(w * between(.35, .65)); split(left, top, at, h); split(left + at, top, w - at, h); }
    else if (h > 400 && chance(.9)) { const at = Math.round(h * between(.35, .65)); split(left, top, w, at); split(left, top + at, w, h - at); }
    else panels.push(panel(left + 8, top + 8, w - 16, h - 16));
  };
  split(0, 0, width, height);
  const fonts = [...webFonts].map(font => `family=${font.replaceAll(' ', '+')}`).join('&');
  if (fonts) document.write(`<link rel="stylesheet" href="https://fonts.googleapis.com/css2?${fonts}&display=block">`);
  document.write(`<section data-case="random-${seed}" data-size="${width}x${height}" data-tags="random"${damage === 'clean' ? '' : ` data-damage="${damage}:${seed}"`}>${panels.join('')}</section>`);
})();
