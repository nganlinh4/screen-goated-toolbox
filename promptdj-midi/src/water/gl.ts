/** Small WebGL2 helpers: programs, and textures that can be drawn into. */

export type Uniform = number | readonly number[] | Float32Array | Surface;

/** One or more textures of the same size that a program can draw into. */
export interface Surface {
  readonly width: number;
  readonly height: number;
  readonly textures: readonly WebGLTexture[];
  /** Where a program's results for the textures go. */
  readonly attachments: readonly number[];
  readonly frame: WebGLFramebuffer;
}

/** The surface that was drawn last, and the one to draw into next. */
export class Pair {
  constructor(public now: Surface, public next: Surface) {}

  swap(): void {
    [this.now, this.next] = [this.next, this.now];
  }
}

export interface Format {
  readonly internal: number;
  readonly layout: number;
  readonly type: number;
}

const CORNERS = `#version 300 es
out vec2 uv;
void main() {
  uv = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}`;

export class Program {
  readonly handle: WebGLProgram;
  private readonly places = new Map<string, WebGLUniformLocation | null>();

  constructor(private readonly gl: WebGL2RenderingContext, fragment: string, vertex = CORNERS) {
    this.handle = gl.createProgram();
    const parts = [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const;
    for (const [kind, source] of parts) {
      const shader = gl.createShader(kind)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(this.handle, shader);
      gl.deleteShader(shader);
    }
    gl.linkProgram(this.handle);
  }

  /** Throws with the driver's words when the program cannot run on this graphics card. */
  check(): void {
    const { gl, handle } = this;
    if (gl.getProgramParameter(handle, gl.LINK_STATUS) || gl.isContextLost()) return;
    const shaders = gl.getAttachedShaders(handle) ?? [];
    const words = shaders.map(shader => gl.getShaderInfoLog(shader)).join('\n');
    throw new Error(`${gl.getProgramInfoLog(handle)}\n${words}`);
  }

  use(uniforms: Record<string, Uniform>): void {
    const { gl } = this;
    gl.useProgram(this.handle);
    let unit = 0;
    for (const [name, value] of Object.entries(uniforms)) {
      const place = this.place(name);
      if (typeof value === 'number') gl.uniform1f(place, value);
      else if (isSurface(value)) {
        value.textures.forEach((texture, index) => {
          gl.activeTexture(gl.TEXTURE0 + unit);
          gl.bindTexture(gl.TEXTURE_2D, texture);
          gl.uniform1i(index === 0 ? place : this.place(`${name}${index + 1}`), unit);
          unit += 1;
        });
      } else if (value.length === 2) gl.uniform2f(place, value[0], value[1]);
      else if (value.length === 3) gl.uniform3f(place, value[0], value[1], value[2]);
      else gl.uniform4fv(place, value as Float32Array);
    }
  }

  private place(name: string): WebGLUniformLocation | null {
    if (!this.places.has(name)) this.places.set(name, this.gl.getUniformLocation(this.handle, name));
    return this.places.get(name)!;
  }
}

function isSurface(value: Uniform): value is Surface {
  return typeof value === 'object' && 'frame' in value;
}

export function surface(gl: WebGL2RenderingContext, width: number, height: number, format: Format, layers = 1): Surface {
  const frame = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
  const textures = Array.from({ length: layers }, (_, layer) => {
    const texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texImage2D(gl.TEXTURE_2D, 0, format.internal, width, height, 0, format.layout, format.type, null);
    for (const [name, value] of [
      [gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR],
      [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE],
    ]) gl.texParameteri(gl.TEXTURE_2D, name, value);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + layer, gl.TEXTURE_2D, texture, 0);
    return texture;
  });
  const attachments = textures.map((_, layer) => gl.COLOR_ATTACHMENT0 + layer);
  gl.drawBuffers(attachments);
  const made = { width, height, textures, attachments, frame };
  clear(gl, made);
  return made;
}

/** Empties the surfaces. */
export function clear(gl: WebGL2RenderingContext, ...surfaces: Surface[]): void {
  gl.clearColor(0, 0, 0, 0);
  for (const { frame } of surfaces) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
    gl.clear(gl.COLOR_BUFFER_BIT);
  }
}

export function pair(gl: WebGL2RenderingContext, width: number, height: number, format: Format, layers = 1): Pair {
  return new Pair(surface(gl, width, height, format, layers), surface(gl, width, height, format, layers));
}

export function release(gl: WebGL2RenderingContext, ...surfaces: (Surface | Pair)[]): void {
  for (const item of surfaces) {
    for (const one of item instanceof Pair ? [item.now, item.next] : [item]) {
      one.textures.forEach(texture => gl.deleteTexture(texture));
      gl.deleteFramebuffer(one.frame);
    }
  }
}
