export function clamp01(v: number): number {
  return Math.max(0, Math.min(1, v));
}

export function mix(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

export function smoothstep(edge0: number, edge1: number, x: number): number {
  const t = clamp01((x - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
}

function linearToSrgb(c: number): number {
  if (c <= 0.0031308) return c * 12.92;
  return 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
}

const SRGB_STEPS = 16384;
const srgbBytes = new Uint8Array(SRGB_STEPS + 1);
for (let i = 0; i <= SRGB_STEPS; i++) {
  srgbBytes[i] = Math.round(linearToSrgb(i / SRGB_STEPS) * 255);
}

// The transfer curve is monotone at byte precision. Only intervals that
// straddle a rounding boundary need the full transfer function per pixel.
export function linearToSrgbByte(value: number): number {
  if (!(value > 0)) return 0;
  if (value >= 1) return 255;
  const index = Math.floor(value * SRGB_STEPS);
  const low = srgbBytes[index];
  return low === srgbBytes[index + 1] ? low : Math.round(linearToSrgb(value) * 255);
}

// The preset geometry uses bounded, normalized coordinates.
export function distance2D(x: number, y: number): number {
  return Math.sqrt(x * x + y * y);
}

export function hashNoise(x: number, y: number): number {
  const noiseSeed = Math.sin((x * 12.9898) + (y * 78.233)) * 43758.5453;
  return noiseSeed - Math.floor(noiseSeed);
}

export function parseHexChannels(hex: string): [number, number, number] {
  const raw = hex.replace('#', '');
  const r = parseInt(raw.slice(0, 2), 16);
  const g = parseInt(raw.slice(2, 4), 16);
  const b = parseInt(raw.slice(4, 6), 16);
  return [r, g, b];
}

export function hexToLinear(hex: string): [number, number, number] {
  const [r8, g8, b8] = parseHexChannels(hex);
  const r = r8 / 255;
  const g = g8 / 255;
  const b = b8 / 255;
  const toLinear = (c: number) => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  return [toLinear(r), toLinear(g), toLinear(b)];
}
