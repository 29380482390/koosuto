/**
 * High-quality, zero-bloat Manga Upscaler pipeline for Koosuto.
 *
 * - "crisp": Single shared WebGL2 context executing a 3-pass manga-tuned GPU pipeline:
 *     1) Screentone-safe bilateral JPEG de-ringing
 *     2) 16-tap Catmull-Rom 2x upsample + Anime4K-style Sobel line reconstruction/thinning
 *     3) Screentone-guarded AMD FidelityFX CAS (zero halo ringing)
 * - "ai": Fetches 2x Real-CUGAN Vulkan output from Rust's `koosuto-media` handler
 *   (disk-cached in `./data/cache/up/`, with graceful fallback to Crisp GPU or Original).
 *
 * Memory safety:
 * - Strictly 1 shared WebGL2 context; all temporary textures/FBOs are destroyed in `finally`.
 * - Bounded 24-page LRU ObjectURL cache revokes evicted blobs immediately.
 */

export type UpscaleMode = "off" | "crisp" | "ai";
export type ShaderStrength = "subtle" | "balanced" | "strong";
export type UpscaledPageStatus =
  | "crisp"
  | "ai"
  | "ai-cached"
  | "skipped-hd"
  | "fallback";

export interface UpscaledPageResult {
  url: string;
  isBlob: boolean;
  status: UpscaledPageStatus;
}

const VERT_SRC = `#version 300 es
precision highp float;
const vec2 POS[3] = vec2[3](
  vec2(-1.0, -1.0),
  vec2( 3.0, -1.0),
  vec2(-1.0,  3.0)
);
out vec2 vUv;
void main() {
  gl_Position = vec4(POS[gl_VertexID], 0.0, 1.0);
  vUv = POS[gl_VertexID] * 0.5 + 0.5;
}
`;

// Pass 1: Screentone-safe bilateral JPEG mosquito-noise & de-ringing filter
const PASS1_DERING_FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform vec2 uTexel;
uniform float uDenoise;
in vec2 vUv;
out vec4 outColor;

float luma(vec3 c) {
  return dot(c, vec3(0.299, 0.587, 0.114));
}

void main() {
  vec3 c  = texture(uTex, vUv).rgb;
  float lc = luma(c);

  vec3 n  = texture(uTex, vUv + vec2( 0.0,  uTexel.y)).rgb;
  vec3 s  = texture(uTex, vUv + vec2( 0.0, -uTexel.y)).rgb;
  vec3 e  = texture(uTex, vUv + vec2( uTexel.x,  0.0)).rgb;
  vec3 w  = texture(uTex, vUv + vec2(-uTexel.x,  0.0)).rgb;
  vec3 ne = texture(uTex, vUv + vec2( uTexel.x,  uTexel.y)).rgb;
  vec3 nw = texture(uTex, vUv + vec2(-uTexel.x,  uTexel.y)).rgb;
  vec3 se = texture(uTex, vUv + vec2( uTexel.x, -uTexel.y)).rgb;
  vec3 sw = texture(uTex, vUv + vec2(-uTexel.x, -uTexel.y)).rgb;

  // Detect dense high-frequency screentone/halftone dot oscillation.
  // Halftones alternate bright/dark between center and all 4 cardinal neighbors.
  float avgCross = 0.25 * (luma(n) + luma(s) + luma(e) + luma(w));
  float avgDiag  = 0.25 * (luma(ne) + luma(nw) + luma(se) + luma(sw));
  float halftoneSignal = abs(lc - avgCross) + abs(avgCross - avgDiag);
  float halftoneGuard = 1.0 - smoothstep(0.10, 0.26, halftoneSignal);

  float sigmaR = mix(0.032, 0.072, uDenoise);
  float inv2SigmaR2 = 1.0 / max(2.0 * sigmaR * sigmaR, 1e-5);

  vec3 accum = c;
  float wSum = 1.0;

  vec3 taps[8] = vec3[8](n, s, e, w, ne, nw, se, sw);
  float spatial[8] = float[8](0.65, 0.65, 0.65, 0.65, 0.38, 0.38, 0.38, 0.38);

  for (int i = 0; i < 8; i++) {
    float dl = luma(taps[i]) - lc;
    float rw = exp(-(dl * dl) * inv2SigmaR2);
    float wt = spatial[i] * rw * halftoneGuard * uDenoise;
    accum += taps[i] * wt;
    wSum += wt;
  }

  outColor = vec4(accum / wSum, 1.0);
}
`;

// Pass 2: 16-tap Catmull-Rom 2x upsample + Anime4K-inspired Sobel dark-ink line tightening
const PASS2_RECONSTRUCT_FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform vec2 uSrcSize;
uniform vec2 uSrcTexel;
uniform float uLineTighten;
in vec2 vUv;
out vec4 outColor;

float luma(vec3 c) {
  return dot(c, vec3(0.299, 0.587, 0.114));
}

vec4 cubicWeights(float x) {
  float x2 = x * x;
  float x3 = x2 * x;
  return vec4(
    -0.5 * x3 + x2 - 0.5 * x,
     1.5 * x3 - 2.5 * x2 + 1.0,
    -1.5 * x3 + 2.0 * x2 + 0.5 * x,
     0.5 * x3 - 0.5 * x2
  );
}

vec3 sampleCatmullRom(vec2 uv) {
  vec2 pos = uv * uSrcSize - 0.5;
  vec2 f = fract(pos);
  vec2 base = (floor(pos) + 0.5) * uSrcTexel;

  vec4 wx = cubicWeights(f.x);
  vec4 wy = cubicWeights(f.y);

  vec3 res = vec3(0.0);
  vec3 cMin = vec3(1.0);
  vec3 cMax = vec3(0.0);

  for (int j = -1; j <= 2; j++) {
    vec3 row = vec3(0.0);
    float wyj = wy[j + 1];
    for (int i = -1; i <= 2; i++) {
      vec3 s = texture(uTex, base + vec2(float(i), float(j)) * uSrcTexel).rgb;
      if (i >= 0 && i <= 1 && j >= 0 && j <= 1) {
        cMin = min(cMin, s);
        cMax = max(cMax, s);
      }
      row += s * wx[i + 1];
    }
    res += row * wyj;
  }
  // Anti-ringing clamp strictly to local 2x2 neighborhood bounds
  return clamp(res, cMin, cMax);
}

void main() {
  vec3 base = sampleCatmullRom(vUv);

  // Sobel gradient on source texture to locate ink line edges
  float tl = luma(texture(uTex, vUv + vec2(-uSrcTexel.x,  uSrcTexel.y)).rgb);
  float t  = luma(texture(uTex, vUv + vec2( 0.0,          uSrcTexel.y)).rgb);
  float tr = luma(texture(uTex, vUv + vec2( uSrcTexel.x,  uSrcTexel.y)).rgb);
  float l  = luma(texture(uTex, vUv + vec2(-uSrcTexel.x,  0.0)).rgb);
  float r  = luma(texture(uTex, vUv + vec2( uSrcTexel.x,  0.0)).rgb);
  float bl = luma(texture(uTex, vUv + vec2(-uSrcTexel.x, -uSrcTexel.y)).rgb);
  float b  = luma(texture(uTex, vUv + vec2( 0.0,         -uSrcTexel.y)).rgb);
  float br = luma(texture(uTex, vUv + vec2( uSrcTexel.x, -uSrcTexel.y)).rgb);

  float gx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
  float gy = (tl + 2.0 * t + tr) - (bl + 2.0 * b + br);
  float mag = length(vec2(gx, gy));

  // Protect fine halftone textures (where gradient is chaotic rather than a clean line)
  float edgeMask = smoothstep(0.12, 0.45, mag);
  if (edgeMask > 0.001) {
    vec2 dir = vec2(gx, gy) / max(mag, 1e-4);
    vec2 stepUv = dir * (uSrcTexel * 0.45);
    vec3 p1 = sampleCatmullRom(vUv + stepUv);
    vec3 p2 = sampleCatmullRom(vUv - stepUv);

    // Push slightly toward the darker ink side along gradient normal to tighten blurry lines,
    // while keeping bright paper pixels bright (prevents bleeding into speech bubble text).
    float lb = luma(base);
    float l1 = luma(p1);
    float l2 = luma(p2);
    vec3 darker = l1 < l2 ? p1 : p2;
    vec3 lighter = l1 < l2 ? p2 : p1;

    // On mid-grey blurry transition pixels, snap gently toward the closer extreme (crisp edge!)
    float distDark = abs(lb - luma(darker));
    float distLight = abs(lb - luma(lighter));
    vec3 target = distDark < distLight ? darker : lighter;
    base = mix(base, target, uLineTighten * edgeMask * 0.42);
  }

  outColor = vec4(base, 1.0);
}
`;

// Pass 3: Screentone-guarded AMD FidelityFX CAS (Contrast Adaptive Sharpening, zero halo)
const PASS3_CAS_FRAG = `#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform vec2 uOutTexel;
uniform float uSharpness;
in vec2 vUv;
out vec4 outColor;

float luma(vec3 c) {
  return dot(c, vec3(0.299, 0.587, 0.114));
}

void main() {
  vec3 c = texture(uTex, vUv).rgb;
  vec3 n = texture(uTex, vUv + vec2( 0.0,         uOutTexel.y)).rgb;
  vec3 s = texture(uTex, vUv + vec2( 0.0,        -uOutTexel.y)).rgb;
  vec3 e = texture(uTex, vUv + vec2( uOutTexel.x, 0.0)).rgb;
  vec3 w = texture(uTex, vUv + vec2(-uOutTexel.x, 0.0)).rgb;

  vec3 mn = min(c, min(min(n, s), min(e, w)));
  vec3 mx = max(c, max(max(n, s), max(e, w)));

  // CAS adaptive sharpening weight: boosts lower-contrast detail, prevents clipping on high contrast
  vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
  amp = sqrt(amp);

  // Dampen sharpening over dense screentone dot checkerboards to eliminate moire shimmer
  float lc = luma(c);
  float avg4 = 0.25 * (luma(n) + luma(s) + luma(e) + luma(w));
  float dotActivity = abs(lc - avg4);
  float toneGuard = 1.0 - smoothstep(0.16, 0.34, dotActivity);

  float peak = -1.0 / mix(8.5, 4.8, uSharpness);
  vec3 weight = amp * peak * toneGuard;

  vec3 sum = (n + s + e + w) * weight + c;
  vec3 sharpened = sum / (1.0 + 4.0 * weight);

  // Strictly clamp to neighborhood [mn, mx] so black ink lines never get white ringing halos
  outColor = vec4(clamp(sharpened, mn, mx), 1.0);
}
`;

interface StrengthParams {
  denoise: number;
  lineTighten: number;
  sharpness: number;
}

function strengthParams(strength: ShaderStrength): StrengthParams {
  switch (strength) {
    case "subtle":
      return { denoise: 0.38, lineTighten: 0.42, sharpness: 0.38 };
    case "strong":
      return { denoise: 0.78, lineTighten: 0.88, sharpness: 0.82 };
    default:
      return { denoise: 0.58, lineTighten: 0.66, sharpness: 0.62 };
  }
}

class MangaWebGLUpscaler {
  private canvas: HTMLCanvasElement | null = null;
  private gl: WebGL2RenderingContext | null = null;
  private prog1: WebGLProgram | null = null;
  private prog2: WebGLProgram | null = null;
  private prog3: WebGLProgram | null = null;
  private vao: WebGLVertexArrayObject | null = null;
  private maxTexSize = 4096;
  private failed = false;

  private ensureContext(): WebGL2RenderingContext | null {
    if (this.failed) return null;
    if (this.gl && !this.gl.isContextLost()) {
      return this.gl;
    }

    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: true,
      powerPreference: "high-performance",
    });
    if (!gl) {
      this.failed = true;
      return null;
    }

    try {
      this.prog1 = this.linkProgram(gl, VERT_SRC, PASS1_DERING_FRAG);
      this.prog2 = this.linkProgram(gl, VERT_SRC, PASS2_RECONSTRUCT_FRAG);
      this.prog3 = this.linkProgram(gl, VERT_SRC, PASS3_CAS_FRAG);
      this.vao = gl.createVertexArray();
      this.maxTexSize = Math.min(gl.getParameter(gl.MAX_TEXTURE_SIZE) || 4096, 4096);
      this.canvas = canvas;
      this.gl = gl;
      return gl;
    } catch {
      this.failed = true;
      return null;
    }
  }

  private compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader {
    const sh = gl.createShader(type);
    if (!sh) throw new Error("Failed to allocate WebGL2 shader");
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      const log = gl.getShaderInfoLog(sh) || "shader compile error";
      gl.deleteShader(sh);
      throw new Error(log);
    }
    return sh;
  }

  private linkProgram(gl: WebGL2RenderingContext, vsSrc: string, fsSrc: string): WebGLProgram {
    const vs = this.compileShader(gl, gl.VERTEX_SHADER, vsSrc);
    const fs = this.compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
    const prog = gl.createProgram();
    if (!prog) {
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      throw new Error("Failed to allocate WebGL2 program");
    }
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      const log = gl.getProgramInfoLog(prog) || "program link error";
      gl.deleteProgram(prog);
      throw new Error(log);
    }
    return prog;
  }

  private createTexture(
    gl: WebGL2RenderingContext,
    w: number,
    h: number,
    source?: TexImageSource
  ): WebGLTexture {
    const tex = gl.createTexture();
    if (!tex) throw new Error("Failed to create WebGL2 texture");
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    if (source) {
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 1);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, source);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
    } else {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
    }
    return tex;
  }

  async upscaleImage(
    img: HTMLImageElement,
    strength: ShaderStrength,
    maxInputWidth: number
  ): Promise<Blob | "skipped-hd" | null> {
    const srcW = img.naturalWidth;
    const srcH = img.naturalHeight;
    if (srcW < 64 || srcH < 64) return null;
    if (maxInputWidth > 0 && srcW >= maxInputWidth) {
      return "skipped-hd";
    }

    const gl = this.ensureContext();
    if (!gl || !this.canvas || !this.prog1 || !this.prog2 || !this.prog3 || !this.vao) {
      return null;
    }

    // Clamp cleanly to GPU texture limits (handles tall webtoon strips gracefully)
    const scale = Math.min(2.0, this.maxTexSize / Math.max(srcW, srcH));
    if (scale < 1.0) return null;
    const outW = Math.max(srcW, Math.round(srcW * scale));
    const outH = Math.max(srcH, Math.round(srcH * scale));

    const p = strengthParams(strength);
    let texSrc: WebGLTexture | null = null;
    let texPass1: WebGLTexture | null = null;
    let texPass2: WebGLTexture | null = null;
    let fbo1: WebGLFramebuffer | null = null;
    let fbo2: WebGLFramebuffer | null = null;

    try {
      this.canvas.width = outW;
      this.canvas.height = outH;

      texSrc = this.createTexture(gl, srcW, srcH, img);
      texPass1 = this.createTexture(gl, srcW, srcH);
      texPass2 = this.createTexture(gl, outW, outH);

      fbo1 = gl.createFramebuffer();
      fbo2 = gl.createFramebuffer();
      if (!fbo1 || !fbo2) return null;

      gl.bindVertexArray(this.vao);
      gl.activeTexture(gl.TEXTURE0);

      // Pass 1: Bilateral De-ringing at source resolution
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo1);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texPass1, 0);
      gl.viewport(0, 0, srcW, srcH);
      gl.useProgram(this.prog1);
      gl.bindTexture(gl.TEXTURE_2D, texSrc);
      gl.uniform1i(gl.getUniformLocation(this.prog1, "uTex"), 0);
      gl.uniform2f(gl.getUniformLocation(this.prog1, "uTexel"), 1 / srcW, 1 / srcH);
      gl.uniform1f(gl.getUniformLocation(this.prog1, "uDenoise"), p.denoise);
      gl.drawArrays(gl.TRIANGLES, 0, 3);

      // Pass 2: Catmull-Rom 2x Upsample + Sobel Ink Line Tightening
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo2);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texPass2, 0);
      gl.viewport(0, 0, outW, outH);
      gl.useProgram(this.prog2);
      gl.bindTexture(gl.TEXTURE_2D, texPass1);
      gl.uniform1i(gl.getUniformLocation(this.prog2, "uTex"), 0);
      gl.uniform2f(gl.getUniformLocation(this.prog2, "uSrcSize"), srcW, srcH);
      gl.uniform2f(gl.getUniformLocation(this.prog2, "uSrcTexel"), 1 / srcW, 1 / srcH);
      gl.uniform1f(gl.getUniformLocation(this.prog2, "uLineTighten"), p.lineTighten);
      gl.drawArrays(gl.TRIANGLES, 0, 3);

      // Pass 3: Screentone-Guarded CAS to default framebuffer (output canvas)
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, outW, outH);
      gl.useProgram(this.prog3);
      gl.bindTexture(gl.TEXTURE_2D, texPass2);
      gl.uniform1i(gl.getUniformLocation(this.prog3, "uTex"), 0);
      gl.uniform2f(gl.getUniformLocation(this.prog3, "uOutTexel"), 1 / outW, 1 / outH);
      gl.uniform1f(gl.getUniformLocation(this.prog3, "uSharpness"), p.sharpness);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.finish();

      const canvas = this.canvas;
      const blob = await new Promise<Blob | null>((resolve) => {
        canvas.toBlob((b) => resolve(b), "image/webp", 0.94);
      });
      if (blob) return blob;
      return await new Promise<Blob | null>((resolve) => {
        canvas.toBlob((b) => resolve(b), "image/png");
      });
    } catch {
      return null;
    } finally {
      if (fbo1) gl.deleteFramebuffer(fbo1);
      if (fbo2) gl.deleteFramebuffer(fbo2);
      if (texSrc) gl.deleteTexture(texSrc);
      if (texPass1) gl.deleteTexture(texPass1);
      if (texPass2) gl.deleteTexture(texPass2);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.bindTexture(gl.TEXTURE_2D, null);
      // Release the up-to-4096x4096 (~64 MB) output framebuffer between pages
      if (this.canvas) {
        this.canvas.width = 1;
        this.canvas.height = 1;
      }
    }
  }

  releaseBuffers(): void {
    if (this.gl) {
      const ext = this.gl.getExtension("WEBGL_lose_context");
      if (this.prog1) this.gl.deleteProgram(this.prog1);
      if (this.prog2) this.gl.deleteProgram(this.prog2);
      if (this.prog3) this.gl.deleteProgram(this.prog3);
      if (this.vao) this.gl.deleteVertexArray(this.vao);
      ext?.loseContext();
    }
    if (this.canvas) {
      this.canvas.width = 0;
      this.canvas.height = 0;
    }
    this.gl = null;
    this.canvas = null;
    this.prog1 = null;
    this.prog2 = null;
    this.prog3 = null;
    this.vao = null;
  }
}

const sharedWebGL = new MangaWebGLUpscaler();

// Bounded LRU ObjectURL cache (max 8 upscaled 2x pages) to keep WebKit RAM tight during long chapters.
const MAX_CACHE_ITEMS = 8;
const lruCache = new Map<string, UpscaledPageResult>();

function cacheGet(key: string): UpscaledPageResult | undefined {
  const hit = lruCache.get(key);
  if (!hit) return undefined;
  lruCache.delete(key);
  lruCache.set(key, hit);
  return hit;
}

function cacheSet(key: string, value: UpscaledPageResult): void {
  const prev = lruCache.get(key);
  if (prev && prev.isBlob && prev.url !== value.url) {
    URL.revokeObjectURL(prev.url);
  }
  lruCache.delete(key);
  lruCache.set(key, value);
  while (lruCache.size > MAX_CACHE_ITEMS) {
    const oldestKey = lruCache.keys().next().value;
    if (!oldestKey) break;
    const oldest = lruCache.get(oldestKey);
    lruCache.delete(oldestKey);
    if (oldest?.isBlob) {
      URL.revokeObjectURL(oldest.url);
    }
  }
}

export function clearUpscalerMemoryCache(): void {
  for (const item of lruCache.values()) {
    if (item.isBlob) {
      URL.revokeObjectURL(item.url);
    }
  }
  lruCache.clear();
  sharedWebGL.releaseBuffers();
}

export function buildAiUpscaleUrl(
  pageUrl: string,
  denoise: string,
  maxInputWidth: number
): string {
  try {
    const u = new URL(pageUrl);
    u.searchParams.set("upscale", "ai");
    u.searchParams.set("denoise", denoise || "conservative");
    u.searchParams.set("maxw", String(Math.max(0, maxInputWidth)));
    return u.toString();
  } catch {
    const sep = pageUrl.includes("?") ? "&" : "?";
    return `${pageUrl}${sep}upscale=ai&denoise=${encodeURIComponent(
      denoise || "conservative"
    )}&maxw=${Math.max(0, maxInputWidth)}`;
  }
}

function loadImageElement(src: string, signal?: AbortSignal): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new DOMException("Aborted", "AbortError"));
      return;
    }
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.decoding = "async";
    const onAbort = () => {
      img.src = "";
      reject(new DOMException("Aborted", "AbortError"));
    };
    signal?.addEventListener("abort", onAbort, { once: true });
    img.onload = () => {
      signal?.removeEventListener("abort", onAbort);
      resolve(img);
    };
    img.onerror = () => {
      signal?.removeEventListener("abort", onAbort);
      reject(new Error("Failed to load image for upscaling"));
    };
    img.src = src;
  });
}

// Serialize WebGL2 jobs so GPU passes never contend on the shared canvas.
let webglQueue: Promise<void> = Promise.resolve();

function enqueueWebGL<T>(fn: () => Promise<T>): Promise<T> {
  const next = webglQueue.then(fn, fn);
  webglQueue = next.then(
    () => undefined,
    () => undefined
  );
  return next;
}

/**
 * Upscale a single manga page using either built-in Crisp GPU shader or Real-CUGAN AI 2x.
 * Always returns gracefully (never breaks page display).
 */
export async function upscaleMangaPage(opts: {
  pageUrl: string;
  mode: UpscaleMode;
  shaderStrength: ShaderStrength;
  aiDenoise: string;
  maxInputWidth: number;
  aiInstalled: boolean;
  signal?: AbortSignal;
}): Promise<UpscaledPageResult> {
  const {
    pageUrl,
    mode,
    shaderStrength,
    aiDenoise,
    maxInputWidth,
    aiInstalled,
    signal,
  } = opts;

  if (mode === "off") {
    return { url: pageUrl, isBlob: false, status: "fallback" };
  }

  // If AI mode is requested while Real-CUGAN isn't installed yet, seamlessly fall back to Crisp GPU.
  const effectiveMode: "crisp" | "ai" =
    mode === "ai" && aiInstalled ? "ai" : "crisp";

  const cacheKey =
    effectiveMode === "ai"
      ? `ai|${pageUrl}|${aiDenoise}|${maxInputWidth}`
      : `crisp|${pageUrl}|${shaderStrength}|${maxInputWidth}`;

  const cached = cacheGet(cacheKey);
  if (cached) return cached;

  if (effectiveMode === "ai") {
    try {
      const aiUrl = buildAiUpscaleUrl(pageUrl, aiDenoise, maxInputWidth);
      const resp = await fetch(aiUrl, { signal });
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const hdr = resp.headers.get("X-Koosuto-Upscaled") || "ai";
      if (hdr === "skipped-hd" || hdr === "skipped-bounds") {
        const res: UpscaledPageResult = {
          url: pageUrl,
          isBlob: false,
          status: "skipped-hd",
        };
        cacheSet(cacheKey, res);
        return res;
      }
      if (hdr === "ai" || hdr === "ai-cached") {
        const blob = await resp.blob();
        if (signal?.aborted) {
          return { url: pageUrl, isBlob: false, status: "fallback" };
        }
        const blobUrl = URL.createObjectURL(blob);
        const res: UpscaledPageResult = {
          url: blobUrl,
          isBlob: true,
          status: hdr === "ai-cached" ? "ai-cached" : "ai",
        };
        cacheSet(cacheKey, res);
        return res;
      }
      // If Vulkan failed or returned fallback, automatically run Crisp GPU shader instead!
    } catch (err) {
      if (signal?.aborted || (err instanceof DOMException && err.name === "AbortError")) {
        return { url: pageUrl, isBlob: false, status: "fallback" };
      }
    }
  }

  // Built-in 3-pass WebGL2 Crisp Manga Shader
  const crispKey = `crisp|${pageUrl}|${shaderStrength}|${maxInputWidth}`;
  const crispCached = cacheGet(crispKey);
  if (crispCached) return crispCached;

  try {
    const img = await loadImageElement(pageUrl, signal);
    if (signal?.aborted) {
      return { url: pageUrl, isBlob: false, status: "fallback" };
    }
    const blobOrSkip = await enqueueWebGL(async () => {
      if (signal?.aborted) return null;
      return sharedWebGL.upscaleImage(img, shaderStrength, maxInputWidth);
    });
    if (blobOrSkip === "skipped-hd") {
      const res: UpscaledPageResult = {
        url: pageUrl,
        isBlob: false,
        status: "skipped-hd",
      };
      cacheSet(crispKey, res);
      return res;
    }
    if (blobOrSkip) {
      const blobUrl = URL.createObjectURL(blobOrSkip);
      const res: UpscaledPageResult = {
        url: blobUrl,
        isBlob: true,
        status: "crisp",
      };
      cacheSet(crispKey, res);
      return res;
    }
  } catch {
    // Graceful fallback to original page
  }

  return { url: pageUrl, isBlob: false, status: "fallback" };
}
