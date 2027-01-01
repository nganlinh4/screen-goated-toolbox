/** Runs the water on the graphics card: what is stirred, the inks, the ripples and the look. */

import { Pair, Program, clear, pair, release, surface, type Format, type Surface, type Uniform } from './gl';
import { RIM } from '../pond/skin';
import { SHEET } from './lettering';
import * as shaders from './shaders';
import { FASTEST, MOST_DROPS, MOST_SPECKS } from './shaders';

export const CLEAR_WATER = -1;
/** The last ink is not a style. It draws the thin lines between rings. */
export const LINE_INK = 7;
/** An ink that melted this far is wiped off the water. */
export const ALL = 1;

export interface Drop {
  x: number;
  y: number;
  radius: number;
  ink: number;
  /** The distance to its rim in `RIM` directions. */
  readonly rim: Float32Array;
  /** How much water it pushes outwards, and where it moves itself. */
  press: number;
  moveX: number;
  moveY: number;
  /** The ink of a ring that leaves the rim now, or nothing. */
  ring: number | null;
  /** A tap on the water around the rim, which starts a ripple. */
  tap: number;
}

export interface Speck { x: number; y: number; radius: number; ink: number }

/** The hand as it moved since the last step. */
export interface Stroke { fromX: number; fromY: number; x: number; y: number; width: number }

export interface Scene {
  drops: readonly Drop[];
  specks: readonly Speck[];
  stroke: Stroke | null;
  /** How far the edges of each ink draw back in this step, in window heights. `ALL` wipes it off. */
  melted: Float32Array;
  calm: number;
  currents: number;
  flash: number;
}

export interface Look {
  /** Red, green, blue and how thick it lies, for the eight inks and the clear water. */
  colors: Float32Array;
  night: boolean;
  /** Which drop is under the hand, or -1. */
  lit: number;
}

/**
 * How much work every picture may be. The first is for strong graphics. `view` is how many dots a
 * point gets, and on a small screen it may be more, as long as the picture stays below `dots`.
 */
export const QUALITIES = [
  { flow: 224, ink: 900, press: 22, ripple: 150, view: 1.5, dots: 2.0e6 },
  { flow: 160, ink: 640, press: 16, ripple: 120, view: 1.25, dots: 1.2e6 },
  { flow: 112, ink: 440, press: 12, ripple: 96, view: 1, dots: 0.7e6 },
  { flow: 80, ink: 300, press: 8, ripple: 72, view: 0.75, dots: 0.4e6 },
] as const;

/** A ring begins this narrow at the rim. The flow then pulls it out to its full width. */
const RING_START = 0.005;
const RIPPLE_STEPS = 3;
/** By the time the hand's water is this slow by the clock, in window heights a second, it really is far slower and looks still. */
const STILL = 0.012;
/** Above 0.29 the ripples grow without end, which a slow picture would otherwise reach. */
const MOST_REACH = 0.24;

export class Water {
  readonly gl: WebGL2RenderingContext;
  private readonly programs;
  private surfaces!: {
    stirred: Pair; pressure: Pair; ripples: Pair; drift: Pair; ink: Pair; push: Surface; turning: Surface; divergence: Surface; letters: Surface;
  };
  private quality = 0;
  private size: [number, number] = [1, 1];
  private time = 0;
  /** How fast the water can still move where the hand stirred it. */
  private stirred = 0;
  private readonly drops = new Float32Array(MOST_DROPS * 4);
  private readonly pushes = new Float32Array(MOST_DROPS * 4);
  private readonly rings = new Float32Array(MOST_DROPS * 4);
  private readonly rims = new Float32Array(MOST_DROPS * RIM);
  private readonly taps = new Float32Array(MOST_DROPS * 4);
  private readonly specks = new Float32Array(MOST_SPECKS * 4);
  private readonly sheet: WebGLTexture;
  private readonly rimSheet: Surface;
  private readonly mesh: { array: WebGLVertexArrayObject; buffer: WebGLBuffer };
  private corners = 0;

  constructor(private readonly canvas: HTMLCanvasElement, private readonly power: WebGLPowerPreference = 'default') {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, powerPreference: this.power });
    if (!gl) throw new Error('This device cannot draw the water.');
    if (!gl.getExtension('EXT_color_buffer_float') && !gl.getExtension('EXT_color_buffer_half_float')) throw new Error('This device cannot move the water.');
    this.gl = gl;
    const make = (fragment: string, vertex?: string) => new Program(gl, fragment, vertex);
    this.programs = {
      push: make(shaders.PUSH), stir: make(shaders.STIR), turn: make(shaders.TURN), spin: make(shaders.SPIN), diverge: make(shaders.DIVERGE),
      press: make(shaders.PRESS), settle: make(shaders.SETTLE), ripple: make(shaders.RIPPLE), ink: make(shaders.INK),
      drift: make(shaders.DRIFT), copy: make(shaders.COPY), look: make(shaders.LOOK), letter: make(shaders.LETTER, shaders.LETTER_VERTEX),
    };
    // Asking only now lets the driver build all programs at the same time.
    Object.values(this.programs).forEach(program => program.check());
    this.sheet = surface(gl, SHEET.width, SHEET.row * SHEET.rows, { internal: gl.RGBA8, layout: gl.RGBA, type: gl.UNSIGNED_BYTE }).textures[0];
    this.rimSheet = surface(gl, RIM, MOST_DROPS, { internal: gl.R16F, layout: gl.RED, type: gl.FLOAT });
    gl.bindTexture(gl.TEXTURE_2D, this.rimSheet.textures[0]);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    this.mesh = this.letterMesh();
    gl.disable(gl.DEPTH_TEST);
    this.resize();
  }

  get width(): number { return this.size[0]; }
  get step(): number { return this.quality; }

  /** Fits the surfaces to the canvas. Ink that is on the water stays there and keeps moving. */
  resize(quality = this.quality): void {
    const { gl, canvas } = this;
    this.quality = Math.min(quality, QUALITIES.length - 1);
    const level = QUALITIES[this.quality];
    const points = Math.max(1, canvas.clientWidth * canvas.clientHeight);
    const scale = Math.min(globalThis.devicePixelRatio || 1, Math.max(level.view, Math.sqrt(level.dots / points)));
    canvas.width = Math.max(2, Math.round(canvas.clientWidth * scale));
    canvas.height = Math.max(2, Math.round(canvas.clientHeight * scale));
    const aspect = canvas.width / canvas.height;
    this.size = [aspect, 1];
    const half = (internal: number, layout: number): Format => ({ internal, layout, type: gl.HALF_FLOAT });
    const one = half(gl.R16F, gl.RED), two = half(gl.RG16F, gl.RG), four = half(gl.RGBA16F, gl.RGBA);
    const wide = (height: number) => [Math.max(2, Math.round(height * aspect)), height] as const;
    const inkHeight = Math.min(level.ink, canvas.height);
    const old = this.surfaces;
    this.surfaces = {
      stirred: pair(gl, ...wide(level.flow), two), pressure: pair(gl, ...wide(level.flow), one),
      push: surface(gl, ...wide(level.flow), four), turning: surface(gl, ...wide(level.flow), one), divergence: surface(gl, ...wide(level.flow), one),
      ripples: pair(gl, ...wide(level.ripple), two), drift: pair(gl, ...wide(level.flow), two),
      ink: pair(gl, ...wide(inkHeight), four, 2),
      letters: surface(gl, canvas.width, canvas.height, { internal: gl.RGBA8, layout: gl.RGBA, type: gl.UNSIGNED_BYTE }),
    };
    if (!old) return;
    for (const name of ['ink', 'stirred', 'ripples', 'drift'] as const) this.turnInto(this.programs.copy, this.surfaces[name], { ink: old[name].now });
    release(gl, ...Object.values(old));
  }

  move(dt: number, scene: Scene): void {
    const { programs: run, surfaces: on, size } = this;
    this.time += dt;
    this.describe(scene);
    this.drawInto(run.push, on.push, { size, drops: this.drops, pushes: this.pushes, current: [this.time * 0.13, this.time * 0.09, scene.currents] });
    const flow = { size, push: on.push };
    this.stir(dt, scene);

    // The ripple speed is the same on every grid: 0.55 window heights a second.
    const reach = (0.55 * dt / RIPPLE_STEPS * on.ripples.now.height) ** 2;
    for (let i = 0; i < RIPPLE_STEPS; i++) {
      this.turnInto(run.ripple, on.ripples, {
        ripples: on.ripples.now, texel: [1 / on.ripples.now.width, 1 / on.ripples.now.height], size,
        step_: Math.min(reach, MOST_REACH), fade: Math.exp(-1.9 * dt / RIPPLE_STEPS), taps: i === 0 ? this.taps : this.taps.map(() => 0),
      });
    }
    this.turnInto(run.drift, on.drift, { ...flow, stirred: on.stirred.now, drift: on.drift.now, dt, home: 1.5 });
    this.turnInto(run.ink, on.ink, {
      ...flow, stirred: on.stirred.now, ink: on.ink.now, dt, sharp: 1.03, fine: 1.5 / on.ink.now.height,
      drops: this.drops, rings: this.rings, rims: this.rimSheet, specks: this.specks, melted: scene.melted.subarray(0, 4), melted2: scene.melted.subarray(4, 8), turn: this.time * 7,
    });
  }

  /** What the hand stirs. It is most of the work, and for most of the time nobody stirs. */
  private stir(dt: number, { stroke, calm }: Scene): void {
    const { programs: run, surfaces: on, size } = this;
    const speed = stroke ? [(stroke.x - stroke.fromX) / dt, (stroke.y - stroke.fromY) / dt] : [0, 0];
    this.stirred = Math.max(this.stirred * Math.exp(-calm * dt), Math.min(FASTEST, Math.hypot(speed[0], speed[1])));
    if (this.stirred === 0) return;
    if (this.stirred < STILL) {
      this.stirred = 0;
      clear(this.gl, on.stirred.now, on.pressure.now);
      return;
    }
    const texel = [1 / on.stirred.now.width, 1 / on.stirred.now.height];
    const hand = stroke ? [stroke.fromX, stroke.fromY, stroke.x, stroke.y] : [0, 0, 0, 0];
    const pull = stroke ? [...speed, stroke.width, 0.9] : [0, 0, 1, 0];
    this.turnInto(run.stir, on.stirred, { size, push: on.push, stirred: on.stirred.now, dt, calm, hand: new Float32Array(hand), pull: new Float32Array(pull) });
    this.drawInto(run.turn, on.turning, { stirred: on.stirred.now, texel });
    this.turnInto(run.spin, on.stirred, { stirred: on.stirred.now, turning: on.turning, texel, dt, strength: 0.25 });
    this.drawInto(run.diverge, on.divergence, { stirred: on.stirred.now, texel });
    for (let i = 0; i < QUALITIES[this.quality].press; i++) this.turnInto(run.press, on.pressure, { pressure: on.pressure.now, divergence: on.divergence, texel });
    this.turnInto(run.settle, on.stirred, { stirred: on.stirred.now, pressure: on.pressure.now, texel });
  }

  /** Takes one line of flat letters. */
  setLetters(strip: HTMLCanvasElement, row: number): void {
    const { gl } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.sheet);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, row * SHEET.row, gl.RGBA, gl.UNSIGNED_BYTE, strip);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
  }

  /** Triangles that bend the flat letters into their drops: x, y, place on the sheet, colour. */
  setShapes(corners: Float32Array): void {
    const { gl } = this;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.mesh.buffer);
    gl.bufferData(gl.ARRAY_BUFFER, corners, gl.DYNAMIC_DRAW);
    this.corners = corners.length / 8;
  }

  draw(look: Look, flash: number): void {
    const { gl, surfaces: on, size } = this;
    gl.bindFramebuffer(gl.FRAMEBUFFER, on.letters.frame);
    gl.viewport(0, 0, on.letters.width, on.letters.height);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.programs.letter.use({ size });
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.sheet);
    gl.bindVertexArray(this.mesh.array);
    gl.drawArrays(gl.TRIANGLES, 0, this.corners);
    gl.bindVertexArray(null);
    gl.disable(gl.BLEND);

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    const lit = look.lit < 0 ? [0, 0, 0, 0] : [this.drops[look.lit * 4], this.drops[look.lit * 4 + 1], look.lit, 1];
    this.programs.look.use({
      size, rims: this.rimSheet, lit: new Float32Array(lit), ink: on.ink.now, ripples: on.ripples.now, drift: on.drift.now, letters: on.letters, colors: look.colors,
      night: look.night ? 1 : 0, flash, grain: [this.time % 7, this.time % 5],
    });
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  private describe(scene: Scene): void {
    for (const list of [this.drops, this.pushes, this.rings, this.taps]) list.fill(0);
    scene.drops.slice(0, MOST_DROPS).forEach((drop, i) => {
      this.drops.set([drop.x, drop.y, drop.radius, drop.ink], i * 4);
      this.pushes.set([drop.press, drop.moveX, drop.moveY, 0], i * 4);
      if (drop.ring !== null) this.rings.set([drop.ring, RING_START, 0, 0], i * 4);
      this.taps.set([drop.x, drop.y, drop.radius, drop.tap], i * 4);
      this.rims.set(drop.rim, i * RIM);
    });
    const { gl } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.rimSheet.textures[0]);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, RIM, MOST_DROPS, gl.RED, gl.FLOAT, this.rims);
    this.specks.fill(0);
    scene.specks.slice(0, MOST_SPECKS).forEach((speck, i) => this.specks.set([speck.x, speck.y, speck.radius, speck.ink], i * 4));
  }

  private turnInto(program: Program, target: Pair, uniforms: Record<string, Uniform>): void {
    this.drawInto(program, target.next, uniforms);
    target.swap();
  }

  private drawInto(program: Program, target: Surface, uniforms: Record<string, Uniform>): void {
    const { gl } = this;
    program.use(uniforms);
    gl.bindFramebuffer(gl.FRAMEBUFFER, target.frame);
    // Everything is drawn over. A phone's graphics chip would fetch the old picture first.
    gl.invalidateFramebuffer(gl.FRAMEBUFFER, target.attachments);
    gl.viewport(0, 0, target.width, target.height);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  private letterMesh() {
    const { gl } = this;
    const array = gl.createVertexArray(), buffer = gl.createBuffer();
    gl.bindVertexArray(array);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    for (const place of [0, 1]) {
      gl.enableVertexAttribArray(place);
      gl.vertexAttribPointer(place, 4, gl.FLOAT, false, 32, place * 16);
    }
    gl.bindVertexArray(null);
    return { array, buffer };
  }
}
