import { RIM } from '../pond/skin';

/**
 * The water. Lengths are in window heights, so a circle stays round in any window.
 *
 * Inks are amounts from 0 to 1 that never add up to more than 1; what is missing is clear
 * water. Eight of them travel in two textures. Every step moves them with the flow and then
 * lets the strongest one win a little, which keeps every border as sharp as cut paper.
 */

export const MOST_DROPS = 7;
export const MOST_SPECKS = 12;
/** No hand moves the water faster than this. */
export const FASTEST = 6;

/** How far the rim of drop `i` is from its middle, towards `away`. */
const RIMS = `
uniform sampler2D rims;
float rim(int i, vec2 away) {
  return texture(rims, vec2(atan(away.y, away.x) / ${(Math.PI * 2).toFixed(7)} + 0.5 / float(${RIM}), (float(i) + 0.5) / float(${MOST_DROPS}))).x;
}
`;

const HEAD = `#version 300 es
precision highp float;
precision highp sampler2D;
in vec2 uv;
uniform vec2 size;
`;

/**
 * How the drops push the water, worked out once on a coarse grid. Water cannot be squeezed, so
 * around a drop it behaves like the flow around a pillar:
 *   - a drop that lets ink out or grows pushes the water away on all sides,
 *   - a drop that moves parts the water in front and lets it close behind,
 *   - and the push of one drop flows around the others instead of through them. For that each
 *     push gets a mirror image inside every other drop (the circle theorem of Milne-Thomson).
 * Two-dimensional flow is easiest with complex numbers: vec2 is one, and `sum` is the flow upside
 * down (x, -y).
 */
export const PUSH = `${HEAD}
uniform vec4 drops[${MOST_DROPS}];
// How strongly each drop lets water out, and how it moves.
uniform vec4 pushes[${MOST_DROPS}];
uniform vec3 current;
// What moves along with a drop, and the whole flow.
out vec4 result;
vec2 times(vec2 a, vec2 b) { return vec2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x); }
vec2 over(vec2 a, vec2 b) { return vec2(a.x * b.x + a.y * b.y, a.y * b.x - a.x * b.y) / max(dot(b, b), 1e-5); }
vec2 wandering(vec2 at) {
  float a = current.x, b = current.y;
  return current.z * vec2(
    cos(at.y * 4.1 + a) + 0.6 * cos(at.y * 7.3 - at.x * 3.1 - b),
    sin(at.x * 3.7 - b) + 0.6 * cos(at.x * 3.1 - at.y * 7.3 + b) * 0.42);
}
void main() {
  vec2 at = uv * size, sum = vec2(0.0);
  // Ink inside a drop goes where the drop goes. Around the rim that passes over softly into the
  // flow outside, because a jump between two points of this coarse grid would fray the ink.
  vec4 inside = vec4(0.0);
  float within = 0.0;
  for (int i = 0; i < ${MOST_DROPS}; i++) {
    float radius = drops[i].z;
    if (radius <= 0.0) continue;
    vec2 away = at - drops[i].xy, along = pushes[i].yz;
    float part = 1.0 - smoothstep(0.84, 1.02, length(away) / radius);
    if (part <= within) continue;
    within = part;
    inside = vec4(along, along + away * pushes[i].x / (radius * radius));
  }
  if (within >= 1.0) { result = inside; return; }
  for (int i = 0; i < ${MOST_DROPS}; i++) {
    float area = drops[i].z * drops[i].z, force = pushes[i].x;
    if (area <= 0.0) continue;
    vec2 away = at - drops[i].xy, along = pushes[i].yz;
    sum += force * over(vec2(1.0, 0.0), away) + area * over(over(along, away), away);
    for (int j = 0; j < ${MOST_DROPS}; j++) {
      float radius = drops[j].z;
      if (j == i || radius <= 0.0) continue;
      vec2 apart = drops[i].xy - drops[j].xy, beside = at - drops[j].xy;
      float far = dot(apart, apart), part = smoothstep(1.02, 1.3, sqrt(far) / radius);
      vec2 mirror = beside - apart * radius * radius / far;
      vec2 turned = times(vec2(along.x, -along.y), times(apart, apart)) * area * radius * radius / (far * far);
      sum += part * (force * (over(vec2(1.0, 0.0), mirror) - over(vec2(1.0, 0.0), beside)) - over(over(turned, mirror), mirror));
    }
  }
  vec2 pressed = vec2(sum.x, -sum.y);
  vec4 around = vec4(0.0, 0.0, pressed * min(1.0, 3.0 / max(length(pressed), 1e-4)) + wandering(at));
  result = mix(around, inside, within);
}`;

/** Where the water goes at a point: what the hand stirred and what the drops push. */
const FLOW = `
uniform sampler2D stirred, push;
vec2 flow(vec2 at) {
  return texture(stirred, at / size).xy + texture(push, at / size).zw;
}
vec2 origin(vec2 at, float dt) {
  return at - dt * flow(at - 0.5 * dt * flow(at));
}
`;

/** Carries what was stirred along with itself, and lets the hand drag it. */
export const STIR = `${HEAD}${FLOW}
uniform float dt, calm;
uniform vec4 hand, pull;
out vec4 result;
void main() {
  vec2 at = uv * size;
  vec2 v = texture(stirred, origin(at, dt) / size).xy * exp(-calm * dt);
  // The hand is a rod: the water right at it moves exactly as it does.
  vec2 path = hand.zw - hand.xy;
  float along = clamp(dot(at - hand.xy, path) / max(dot(path, path), 1e-9), 0.0, 1.0);
  float off = distance(at, hand.xy + path * along);
  v = mix(v, pull.xy, pull.w * exp(-off * off / (pull.z * pull.z)));
  result = vec4(clamp(v, -float(${FASTEST}), float(${FASTEST})), 0.0, 1.0);
}`;

/** How strongly the water turns. */
export const TURN = `${HEAD}
uniform sampler2D stirred;
uniform vec2 texel;
out vec4 result;
void main() {
  float l = texture(stirred, uv - vec2(texel.x, 0.0)).y, r = texture(stirred, uv + vec2(texel.x, 0.0)).y;
  float d = texture(stirred, uv - vec2(0.0, texel.y)).x, u = texture(stirred, uv + vec2(0.0, texel.y)).x;
  result = vec4(0.5 * (r - l - u + d), 0.0, 0.0, 1.0);
}`;

/** Gives small whirls back the spin that the coarse grid takes from them. */
export const SPIN = `${HEAD}
uniform sampler2D stirred, turning;
uniform vec2 texel;
uniform float dt, strength;
out vec4 result;
void main() {
  float l = abs(texture(turning, uv - vec2(texel.x, 0.0)).x), r = abs(texture(turning, uv + vec2(texel.x, 0.0)).x);
  float d = abs(texture(turning, uv - vec2(0.0, texel.y)).x), u = abs(texture(turning, uv + vec2(0.0, texel.y)).x);
  vec2 slope = vec2(r - l, u - d);
  slope /= length(slope) + 1e-4;
  float turn = texture(turning, uv).x;
  result = vec4(texture(stirred, uv).xy + dt * strength * turn * vec2(slope.y, -slope.x), 0.0, 1.0);
}`;

export const DIVERGE = `${HEAD}
uniform sampler2D stirred;
uniform vec2 texel;
out vec4 result;
void main() {
  vec2 here = texture(stirred, uv).xy;
  float l = uv.x < texel.x ? -here.x : texture(stirred, uv - vec2(texel.x, 0.0)).x;
  float r = uv.x > 1.0 - texel.x ? -here.x : texture(stirred, uv + vec2(texel.x, 0.0)).x;
  float d = uv.y < texel.y ? -here.y : texture(stirred, uv - vec2(0.0, texel.y)).y;
  float u = uv.y > 1.0 - texel.y ? -here.y : texture(stirred, uv + vec2(0.0, texel.y)).y;
  result = vec4(0.5 * (r - l + u - d), 0.0, 0.0, 1.0);
}`;

export const PRESS = `${HEAD}
uniform sampler2D pressure, divergence;
uniform vec2 texel;
out vec4 result;
void main() {
  float sum = texture(pressure, uv - vec2(texel.x, 0.0)).x + texture(pressure, uv + vec2(texel.x, 0.0)).x
    + texture(pressure, uv - vec2(0.0, texel.y)).x + texture(pressure, uv + vec2(0.0, texel.y)).x;
  result = vec4(0.25 * (sum - texture(divergence, uv).x), 0.0, 0.0, 1.0);
}`;

export const SETTLE = `${HEAD}
uniform sampler2D stirred, pressure;
uniform vec2 texel;
out vec4 result;
void main() {
  float l = texture(pressure, uv - vec2(texel.x, 0.0)).x, r = texture(pressure, uv + vec2(texel.x, 0.0)).x;
  float d = texture(pressure, uv - vec2(0.0, texel.y)).x, u = texture(pressure, uv + vec2(0.0, texel.y)).x;
  result = vec4(texture(stirred, uv).xy - 0.5 * vec2(r - l, u - d), 0.0, 1.0);
}`;

/** Ripples on top of the water: height and speed. */
export const RIPPLE = `${HEAD}
uniform sampler2D ripples;
uniform vec2 texel;
uniform float step_, fade;
uniform vec4 taps[${MOST_DROPS}];
out vec4 result;
void main() {
  vec2 here = texture(ripples, uv).xy;
  vec2 around = texture(ripples, uv - vec2(texel.x, 0.0)).xy + texture(ripples, uv + vec2(texel.x, 0.0)).xy
    + texture(ripples, uv - vec2(0.0, texel.y)).xy + texture(ripples, uv + vec2(0.0, texel.y)).xy - 4.0 * here;
  // Thick water swallows the shortest waves first and leaves the round ones.
  float speed = (here.y + step_ * around.x + 0.09 * around.y) * fade;
  for (int i = 0; i < ${MOST_DROPS}; i++) {
    if (taps[i].w == 0.0) continue;
    float off = (distance(uv * size, taps[i].xy) - taps[i].z) / 0.022;
    speed += taps[i].w * exp(-off * off);
  }
  result = vec4((here.x + speed) * 0.998 + 0.02 * around.x, speed, 0.0, 1.0);
}`;

/** Moves the inks, sharpens their borders and lets new ink in. */
export const INK = `${HEAD}${FLOW}${RIMS}
uniform sampler2D ink, ink2;
uniform float dt, sharp, fine;
uniform vec4 drops[${MOST_DROPS}];
// The ink of a ring that leaves the rim now and how wide it starts, or nothing.
uniform vec4 rings[${MOST_DROPS}];
uniform vec4 specks[${MOST_SPECKS}];
// How far the edges of inks that leave draw back now.
uniform vec4 melted, melted2;
uniform float turn;
layout(location = 0) out vec4 first;
layout(location = 1) out vec4 second;

// Reads between the points with a curve instead of a line, which keeps fine threads alive.
void curve(vec2 at, out vec4 a, out vec4 b) {
  vec2 grid = vec2(textureSize(ink, 0));
  vec2 place = at / size * grid, middle = floor(place - 0.5) + 0.5, f = place - middle;
  vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f)), w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
  vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f), w12 = w1 + w2;
  vec2 t0 = (middle - 1.0) / grid, t3 = (middle + 2.0) / grid, t12 = (middle + w2 / w12) / grid;
  // One by one, because the drivers of many phones (Mali) refuse a list that is written at once.
  vec3 spots[5];
  spots[0] = vec3(t12.x, t0.y, w12.x * w0.y);
  spots[1] = vec3(t0.x, t12.y, w0.x * w12.y);
  spots[2] = vec3(t12, w12.x * w12.y);
  spots[3] = vec3(t3.x, t12.y, w3.x * w12.y);
  spots[4] = vec3(t12.x, t3.y, w12.x * w3.y);
  a = vec4(0.0); b = vec4(0.0);
  float sum = 0.0;
  for (int i = 0; i < 5; i++) {
    a += texture(ink, spots[i].xy) * spots[i].z;
    b += texture(ink2, spots[i].xy) * spots[i].z;
    sum += spots[i].z;
  }
  a = clamp(a / sum, 0.0, 1.0); b = clamp(b / sum, 0.0, 1.0);
}

// Ink stays only where there is ink all around it. The four directions turn from picture to
// picture, so that no corner of a shape is favoured.
void melt(vec2 from) {
  vec4 near = melted * step(melted, vec4(0.99)), near2 = melted2 * step(melted2, vec4(0.99));
  float far = max(max(max(near.x, near.y), max(near.z, near.w)), max(max(near2.x, near2.y), max(near2.z, near2.w)));
  if (far > 0.0) {
    vec4 a = first, b = second;
    vec2 way = far * vec2(cos(turn), sin(turn));
    for (int i = 0; i < 4; i++) {
      a = min(a, texture(ink, (from + way) / size));
      b = min(b, texture(ink2, (from + way) / size));
      way = vec2(-way.y, way.x);
    }
    first = mix(first, a, near / far); second = mix(second, b, near2 / far);
  }
  first *= step(melted, vec4(0.99)); second *= step(melted2, vec4(0.99));
}

void pour(float channel, float amount) {
  // Channel -1 is clear water.
  vec4 a = vec4(equal(vec4(channel), vec4(0.0, 1.0, 2.0, 3.0)));
  vec4 b = vec4(equal(vec4(channel), vec4(4.0, 5.0, 6.0, 7.0)));
  first = mix(first, a, amount);
  second = mix(second, b, amount);
}

void main() {
  vec2 at = uv * size, from = origin(at, dt);
  curve(from, first, second);
  if (any(lessThan(from, vec2(0.0))) || any(greaterThan(from, size))) { first = vec4(0.0); second = vec4(0.0); }
  melt(from);
  float water = max(0.0, 1.0 - dot(first + second, vec4(1.0)));
  vec4 a = pow(first, vec4(sharp)), b = pow(second, vec4(sharp));
  float all = dot(a + b, vec4(1.0)) + pow(water, sharp);
  first = a / all; second = b / all;
  // All rings come first and then the one drop that is nearest. So no drop ever stamps its
  // round shape onto another one: where two meet they share one border.
  float nearest = 1e6, own = -1.0;
  for (int i = 0; i < ${MOST_DROPS}; i++) {
    vec2 away = at - drops[i].xy;
    float far = length(away);
    if (drops[i].z <= 0.0 || far > drops[i].z * 1.8 + 0.05) continue;
    float off = far - rim(i, away);
    if (rings[i].y > 0.0) pour(rings[i].x, clamp(0.5 + (rings[i].y - off) / fine, 0.0, 1.0) * clamp(0.5 + off / fine, 0.0, 1.0));
    if (off < nearest) { nearest = off; own = drops[i].w; }
  }
  if (nearest < fine) pour(own, clamp(0.5 - nearest / fine, 0.0, 1.0));
  for (int i = 0; i < ${MOST_SPECKS}; i++) {
    if (specks[i].z > 0.0) pour(specks[i].w, clamp(0.5 - (distance(at, specks[i].xy) - specks[i].z) / fine, 0.0, 1.0));
  }
}`;

/** Brings the inks onto surfaces of another size. */
export const COPY = `${HEAD}
uniform sampler2D ink, ink2;
layout(location = 0) out vec4 first;
layout(location = 1) out vec4 second;
void main() {
  first = texture(ink, uv);
  second = texture(ink2, uv);
}`;

/** How far the liquid has carried the letters from where they belong. */
export const DRIFT = `${HEAD}${FLOW}
uniform sampler2D drift;
uniform float dt, home;
out vec4 result;
void main() {
  vec2 at = uv * size;
  vec2 pulled = texture(stirred, uv).xy;
  vec4 pushed = texture(push, uv);
  // Letters follow the hand. Of a beat they feel only a part, or nobody could read them. What
  // bent them travels along when their drop is carried away.
  vec2 moved = texture(drift, (at - dt * (pulled + pushed.xy)) / size).xy + dt * (pulled + 0.12 * (pushed.zw - pushed.xy));
  result = vec4(moved * exp(-home * dt), 0.0, 1.0);
}`;

export const LETTER_VERTEX = `#version 300 es
layout(location = 0) in vec4 place;
layout(location = 1) in vec4 tint;
uniform vec2 size;
out vec2 cell;
out vec4 color;
void main() {
  cell = place.zw;
  color = tint;
  gl_Position = vec4(place.xy / size * 2.0 - 1.0, 0.0, 1.0);
}`;

export const LETTER = `#version 300 es
precision highp float;
in vec2 cell;
in vec4 color;
uniform sampler2D sheet;
out vec4 result;
void main() {
  result = color * texture(sheet, cell).a;
}`;

/** Everything together, as seen from above with a lamp at the upper left. */
export const LOOK = `${HEAD}
${RIMS}
uniform sampler2D ink, ink2, ripples, drift, letters;
// The drop under the hand: its place, its row among the rims, and 1 when there is one.
uniform vec4 lit;
uniform vec4 colors[9];
uniform float night, flash;
uniform vec2 grain;
out vec4 result;

vec2 slope(vec2 at) {
  // Eight points of the coarse ripple grid, so its squares never show.
  vec2 t = 1.5 / vec2(textureSize(ripples, 0));
  float nw = texture(ripples, at + vec2(-t.x, t.y)).x, ne = texture(ripples, at + t).x;
  float sw = texture(ripples, at - t).x, se = texture(ripples, at + vec2(t.x, -t.y)).x;
  float n = texture(ripples, at + vec2(0.0, t.y)).x, s = texture(ripples, at - vec2(0.0, t.y)).x;
  float w = texture(ripples, at - vec2(t.x, 0.0)).x, e = texture(ripples, at + vec2(t.x, 0.0)).x;
  return 0.2 * vec2(ne + 2.0 * e + se - nw - 2.0 * w - sw, nw + 2.0 * n + ne - sw - 2.0 * s - se);
}
void soft(vec2 at, out vec4 a, out vec4 b) {
  vec2 grid = vec2(textureSize(ink, 0)), place = at * grid - 0.5, f = fract(place), base = floor(place);
  vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0, w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
  vec2 w3 = f * f * f / 6.0, w2 = 1.0 - w0 - w1 - w3, g0 = w0 + w1, g1 = w2 + w3;
  vec2 h0 = (base - 0.5 + w1 / g0) / grid, h1 = (base + 1.5 + w3 / g1) / grid;
  a = g0.y * (g0.x * texture(ink, h0) + g1.x * texture(ink, vec2(h1.x, h0.y)))
    + g1.y * (g0.x * texture(ink, vec2(h0.x, h1.y)) + g1.x * texture(ink, h1));
  b = g0.y * (g0.x * texture(ink2, h0) + g1.x * texture(ink2, vec2(h1.x, h0.y)))
    + g1.y * (g0.x * texture(ink2, vec2(h0.x, h1.y)) + g1.x * texture(ink2, h1));
}
void main() {
  vec2 wave = slope(uv);
  vec2 bent = uv - wave * 0.55 / size;
  vec4 a, b;
  soft(bent, a, b);
  float amounts[9];
  for (int i = 0; i < 4; i++) { amounts[i] = a[i]; amounts[i + 4] = b[i]; }
  amounts[8] = max(0.0, 1.0 - dot(a + b, vec4(1.0)));
  float most = -1.0, next = -1.0;
  int winner = 8, second = 8;
  for (int i = 0; i < 9; i++) {
    if (amounts[i] > most) { next = most; second = winner; most = amounts[i]; winner = i; }
    else if (amounts[i] > next) { next = amounts[i]; second = i; }
  }
  // The border runs where two inks are equally strong. One pixel of it is blended.
  float lead = most - next, width = max(length(vec2(dFdx(lead), dFdy(lead))), 1e-4);
  float edge = clamp(0.5 + lead / (1.7 * width), 0.5, 1.0);
  vec3 color = mix(colors[second].rgb, colors[winner].rgb, edge);
  float body = mix(colors[second].a, colors[winner].a, edge);

  // Ink stands a little above the water, so its borders catch the lamp.
  vec2 rise = vec2(dFdx(lead), dFdy(lead)) / (width * (1.0 + 60.0 * lead)) * body;
  float shine = dot(rise, vec2(-0.7, 0.7));
  color += shine * mix(0.13, 0.20, night);

  // A line just inside the rim shows what the hand would take. Ripples do not bend it, because
  // a strong one would squeeze it to a hair.
  if (lit.w > 0.0) {
    vec2 away = uv * size - lit.xy;
    float off = abs(length(away) - rim(int(lit.z), away) + 0.016) - 0.0036;
    color = mix(color, colors[8].rgb, 0.9 * clamp(0.5 - off * float(textureSize(letters, 0).y), 0.0, 1.0));
  }

  // Letters bend less than the ink, so a beat never makes them hard to read.
  vec2 lettered = uv - wave * 0.16 / size;
  vec4 word = texture(letters, lettered - texture(drift, lettered).xy / size);
  color = mix(color, word.rgb / max(word.a, 1e-4), word.a);

  // Ripples bend light into bright lines and glints.
  vec3 normal = normalize(vec3(-wave * 9.0, 1.0));
  float glint = pow(max(dot(normal, normalize(vec3(-0.42, 0.5, 0.9))), 0.0), 60.0);
  float flat_ = pow(max(normalize(vec3(-0.42, 0.5, 0.9)).z, 0.0), 60.0);
  color += (glint - flat_) * mix(0.55, 0.75, night);
  color *= 1.0 + clamp(dot(wave, vec2(-0.7, 0.7)) * 1.9, -0.22, 0.22);
  color += flash * 0.05;
  color += (fract(sin(dot(gl_FragCoord.xy + grain, vec2(12.9898, 78.233))) * 43758.5453) - 0.5) / 255.0;
  result = vec4(color, 1.0);
}`;
