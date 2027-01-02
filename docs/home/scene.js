'use strict';
// The home page's one picture: a cloud of light that is the corona of an
// eclipse, and takes the shape of each project as the visitor scrolls. Plain
// WebGL 2, no library. `Scene.start(canvas)` returns null where it cannot run.

const Scene = (() => {
  // Where the camera is in each chapter, where it looks, how large the moon
  // is, how strong its corona, and how far the subject sits from the middle of
  // the screen: on a wide screen to the side, on a tall one upwards.
  const SHOTS = [
    {eye: [0, 0, 5.1], at: [0, 0, 0], moon: 1, corona: 1, wide: [.34, .06], tall: [.1, .24]},
    {eye: [1.3, 1, 7.6], at: [0, 0, 0], moon: .36, corona: .32, wide: [.42, 0], tall: [0, .46]},
    {eye: [-1.7, 1.9, 6], at: [0, .1, 0], moon: 0, corona: 0, wide: [.46, 0], tall: [0, .36]},
    {eye: [0, 1.15, 3.9], at: [0, -.15, 0], moon: 0, corona: 0, wide: [.3, .1], tall: [0, .34]},
    {eye: [.5, -.6, 4.5], at: [0, 0, 0], moon: 1, corona: .8, wide: [.44, 0], tall: [.1, .46]},
  ];

  const COMMON = `#version 300 es
precision highp float;
uniform float time, hold;
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float noise(vec2 p){
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.), f.x), f.y);
}
float fbm(vec2 p){ float s = 0., a = .5; for (int i = 0; i < 4; i++) { s += a * noise(p); p = p * 2.03 + 7.1; a *= .5; } return s; }
// How far the corona reaches at this angle.
float ray(float a){
  vec2 d = vec2(cos(a), sin(a));
  return .14 + 2.3 * pow(fbm(d * 2.1 + time * .025), 3.) * 1.6 + .7 * pow(noise(d * 11. - time * .04), 4.);
}
`;

  const POINTS = `${COMMON}
in vec4 r;                       // four random numbers of this light
uniform mat4 view, lens;
uniform vec3 eye;
uniform vec2 shift, pointer;
uniform float chapter, moon, dot_size, push;
uniform bool tall;
out vec4 tint;

const float TAU = 6.2831853;
vec3 color;
float size;
const vec3 WHITE = vec3(1., .95, 1.), VIOLET = vec3(.55, .34, 1.), DEEP = vec3(.26, .14, .78),
  TEAL = vec3(.2, .86, .78), ROSE = vec3(1., .3, .62), AMBER = vec3(1., .56, .16);

vec3 ball(vec2 u){ float z = u.x * 2. - 1., a = u.y * TAU; return vec3(sqrt(1. - z * z) * vec2(cos(a), sin(a)), z); }
vec3 on_side(vec3 p){ return tall ? vec3(p.y, p.x * .64, p.z) : p; }

// 0 and 4: the corona. Light leaves the moon along its rays.
vec3 corona(bool last){
  float a = r.x * TAU, out_ = fract(r.y + time * (.012 + .03 * r.z) * (1. + 2. * hold));
  float reach = ray(a) * (1.5 + 1.1 * hold);
  float d = 1.01 + pow(out_, 1.7) * reach * 1.5;
  if (last) a += (d - 1.) * 1.5 + time * .05;
  color = mix(mix(WHITE, VIOLET, smoothstep(0., .25, out_)), DEEP, out_) * (1. - out_) * 1.1;
  // Loops of fire at the edge, some of them rose.
  if (r.w > .9) { color = mix(ROSE, WHITE, r.z * .6); d = 1. + .09 * sin(r.y * 3.1416) * noise(vec2(a * 9., 1.)) * 2.2; }
  size = .8 + r.w * .8;
  return vec3(cos(a) * d, sin(a) * d, (r.z - .5) * (.12 + (d - 1.) * (last ? 1.3 : .5)));
}

// 1: a secret leaves for two helpers, as two streams of noise.
vec3 veil(){
  size = 1.;
  if (r.w < .24) {                                   // the secret: ordered
    vec3 p = ball(vec2(r.x, fract(r.y + time * .02)));
    p.xy += .01 * sin(p.yx * 40. + time);
    color = mix(VIOLET, WHITE, r.z) * .75;
    return p * (.47 + .03 * sin(p.z * 14. + time));
  }
  float side = r.z < .5 ? -1. : 1., u = fract(r.z * 2.);
  vec3 tone = side < 0. ? TEAL : ROSE;
  vec3 home = vec3(side * 2.05, .1 * sin(time * .6 + side), 0.);
  if (r.w < .66) {                                   // on the way
    float t = fract(r.x + time * (.05 + .05 * u));
    float wide = .05 + .3 * sin(t * 3.1416);
    float a = r.y * TAU + t * 7. + time * .4;
    vec3 p = vec3(side * mix(.45, 1.72, t), sin(t * 3.1416) * .12, 0.);
    p += vec3(0., cos(a), sin(a)) * wide * (.35 + .65 * u);
    color = mix(WHITE, tone, smoothstep(0., .5, t)) * (.35 + .5 * u);
    return on_side(p);
  }
  // a helper: a box full of static
  vec3 c = vec3(r.x, r.y, u) * 2. - 1.;
  if (r.w < .86) { vec3 b = abs(c); c = b.x > b.y && b.x > b.z ? vec3(sign(c.x), c.yz) : b.y > b.z ? vec3(c.x, sign(c.y), c.z) : vec3(c.xy, sign(c.z)); }
  float turn = time * .25 * side; c.xz = mat2(cos(turn), sin(turn), -sin(turn), cos(turn)) * c.xz;
  color = tone * (.15 + 1.1 * step(.6, hash(vec2(r.x * 99., floor(time * 7. + r.y * 9.)))));
  return on_side(home) + c * .36;
}

// 2: a search tree. One path is lit, and ends at the lie.
const float LIE = .637;
vec3 knot(float level, float i){
  float a = (i + .5) / exp2(level) * TAU + time * .07, d = pow(level / 9., .8) * 2.15;
  return vec3(cos(a) * d, 1.25 - level * .27, sin(a) * d);
}
vec3 court(){
  float level = floor(pow(r.x, .62) * 9.), i = floor(r.y * exp2(level));
  bool lit = r.w > .86;
  if (lit) { level = floor(r.x * 9.); i = floor(LIE * exp2(level)); }
  float child = lit ? floor(LIE * exp2(level + 1.)) : i * 2. + step(.5, fract(r.y * exp2(level)));
  float t = fract(r.z + time * (lit ? .35 : .02));
  vec3 a = knot(level, i), b = knot(level + 1., child), p = mix(a, b, t);
  p.y += .09 * sin(t * 3.1416);
  color = mix(VIOLET, DEEP, level / 9.) * .62; size = .8;
  if (lit) {
    float run = fract(time * .16) * 11., here = level + t;
    color = mix(AMBER, WHITE, .35) * (.3 + 1.3 * exp(-abs(run - here) * 1.3)); size = 1.5;
    p += (ball(r.yz) * .012);
  }
  if (r.w > .972) {
    p = knot(9., floor(LIE * 512.)) + ball(r.xy) * (.03 + .17 * pow(r.z, 3.)) * (1. + .25 * sin(time * 3.));
    color = mix(ROSE, AMBER, r.z) * 1.1; size = 1.5;
  }
  return p;
}

// 3: a chip as a landscape. Waves of work run out from its middle.
vec3 chip(){
  vec2 g = floor(vec2(r.x, r.y) * 150.) / 150. * 2. - 1.;
  g *= 3.1;
  float d = max(abs(g.x), abs(g.y)), wave = sin(d * 4.2 - time * 1.7);
  float block = step(.45, hash(floor(g * 2.4) + 3.));
  float y = -.8 + .07 * wave + .32 * block * hash(floor(g * 2.4)) * smoothstep(.7, 1., d) + .3 * smoothstep(.66, .6, d);
  color = mix(DEEP, VIOLET, block) * (.55 + 1.5 * smoothstep(.2, 1., wave)); size = 1.1;
  if (d < .64) { color = mix(VIOLET, TEAL, smoothstep(.2, 1., sin(g.x * 20. + time) * sin(g.y * 20. - time))) * .9; }
  if (r.w > .8) {                                    // along the traces
    float line = floor(r.y * 22.) / 22. * 6.2 - 3.1, run = fract(r.x + time * (.04 + .09 * r.z)) * 6.2 - 3.1;
    g = r.z > .5 ? vec2(run, line) : vec2(line, run);
    color = mix(TEAL, WHITE, r.z * .6) * 1.3; y = -.76; size = 1.5;
  }
  if (r.w > .955) {                                  // rising from the core
    float up = fract(r.z + time * .1);
    g = (vec2(r.x, r.y) - .5) * .9; y = -.5 + up * 2.2; g *= 1. - up * .6;
    color = mix(WHITE, VIOLET, up) * (1. - up) * 1.6; size = 1.5;
  }
  return vec3(g.x, y, g.y);
}

vec3 shape(int i){
  if (i == 0) return corona(false);
  if (i == 1) return veil();
  if (i == 2) return court();
  if (i == 3) return chip();
  return corona(true);
}

void main(){
  vec3 p; 
  if (r.w < .035) {                                  // far stars, always there
    p = ball(r.xy) * (9. + r.z * 9.); color = mix(VIOLET, WHITE, r.z) * .8; size = 1.;
  } else {
    int i = int(chapter);
    float f = clamp(fract(chapter) * 1.5 - fract(r.z * 7. + r.x * 3.) * .5, 0., 1.);
    f = f * f * (3. - 2. * f);
    p = shape(i);
    if (f > 0. && i < 4) {
      vec3 c = color; float s = size;
      p = mix(p, shape(i + 1), f); color = mix(c, color, f); size = mix(s, size, f);
      float loose = sin(f * 3.1416);
      vec3 q = p * 1.1 + time * .1;
      p += loose * .75 * vec3(sin(q.y * 2.3 + r.x * 3.), sin(q.z * 2.1 + r.y * 3.), cos(q.x * 2.7 + r.z * 3.));
      color *= 1. + loose * .25;
    }
  }
  vec4 v = view * vec4(p, 1.);
  gl_Position = lens * v;
  vec2 on = gl_Position.xy / gl_Position.w + shift;
  // The pointer parts the light.
  vec2 away = on - pointer; away.x *= lens[1][1] / lens[0][0];
  float near = exp(-dot(away, away) * 16.) * push;
  on += normalize(away + 1e-4) * near * .13;
  gl_Position.xy = on * gl_Position.w;
  // Behind the moon?
  vec3 to = p - eye; float len = length(to), b = dot(-eye, to / len);
  float miss = length(eye + to / len * b);
  float seen = moon > .01 && b > 0. && len > b && miss < moon ? 0. : 1.;
  // Lights away from the plane in focus grow and fade, as through a lens.
  float focus = length(eye), blur = clamp(abs(-v.z - focus) / focus - .12, 0., 1.5);
  float px = dot_size * size * (.55 + r.z * .7) * focus / max(.35, -v.z);
  float big = px * (1. + blur * 3.2);
  gl_PointSize = clamp(big, 1., 46.);
  float fade = min(1., big) * (px * px) / (big * big);
  tint = vec4(color * (1. + near * 1.5), seen * (.25 + .75 * fade) * mix(1., .55, min(1., blur)) * smoothstep(.2, .8, -v.z));
}`;

  const POINT_COLOR = `#version 300 es
precision mediump float;
in vec4 tint; out vec4 o; uniform float gain;
void main(){ float d = length(gl_PointCoord - .5) * 2.; o = vec4(tint.rgb * tint.a * smoothstep(1., .25, d) * gain, 1.); }`;

  const QUAD = `#version 300 es
out vec2 uv; void main(){ uv = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.; gl_Position = vec4(uv * 2. - 1., 0., 1.); }`;

  const SKY = `${COMMON}
in vec2 uv; out vec4 o;
uniform vec3 eye, right, up, ahead; uniform vec2 shift, tangent; uniform float moon, corona_, chapter;
void main(){
  vec2 s = (uv * 2. - 1. - shift) * tangent;
  vec3 d = normalize(ahead + right * s.x + up * s.y);
  // Two thin clouds, so that black has depth.
  float mist = fbm(s * 1.5 + vec2(time * .012, chapter * .9)) * fbm(s * 3.1 - time * .015 + 4.);
  vec3 c = mix(vec3(.05, .02, .16), vec3(.015, .07, .12), .5 + .5 * sin(chapter * 2.1)) * mist * 1.5;
  float b = dot(-eye, d), miss = length(eye + d * b);
  if (moon > .01) {
    vec3 n = eye + d * b; float a = atan(dot(n, up), dot(n, right)), gap = (miss - moon) / moon;
    float reach = ray(a);
    float glow = exp(-max(gap, 0.) / (.1 + .24 * reach)) * .42 + exp(-max(gap, 0.) * 26.) * 1.15;
    vec3 tone = mix(vec3(.4, .24, 1.), vec3(1., .93, 1.), exp(-max(gap, 0.) * 9.));
    float disc = smoothstep(.006, -.006, gap);
    // The last light to go: one bead on the rim.
    vec2 bead = normalize(vec2(-.62, .78)); vec2 at = vec2(dot(n, right), dot(n, up)) / moon - bead;
    float gem = (exp(-dot(at, at) * 90.) * 3. + exp(-length(at) * 5.) * .5) * (.55 + .45 * sin(time * .7) + hold * 1.6);
    c = c * (1. - disc) + tone * glow * corona_ * (1. - disc) * (1. + 1.4 * hold) + vec3(1., .9, 1.) * gem * corona_ * (1. - disc * .75);
  }
  o = vec4(c, 1.);
}`;

  const SHRINK = `#version 300 es
precision mediump float; in vec2 uv; out vec4 o; uniform sampler2D a; uniform vec2 px; uniform float cut;
void main(){ vec3 c = (texture(a, uv + px * vec2(-1)).rgb + texture(a, uv + px * vec2(1, -1)).rgb + texture(a, uv + px * vec2(-1, 1)).rgb + texture(a, uv + px).rgb) * .25; o = vec4(max(c - cut, 0.), 1.); }`;
  const BLUR = `#version 300 es
precision mediump float; in vec2 uv; out vec4 o; uniform sampler2D a; uniform vec2 px;
void main(){ vec3 c = texture(a, uv).rgb * .227; c += (texture(a, uv + px * 1.385).rgb + texture(a, uv - px * 1.385).rgb) * .316; c += (texture(a, uv + px * 3.231).rgb + texture(a, uv - px * 3.231).rgb) * .07; o = vec4(c, 1.); }`;
  const FINISH = `#version 300 es
precision highp float; in vec2 uv; out vec4 o; uniform sampler2D a, b, c, d; uniform float time, warp; uniform bool tall;
void main(){
  vec2 m = uv - .5, off = m * dot(m, m) * (.014 + warp * .05);
  vec3 s = vec3(texture(a, uv - off).r, texture(a, uv).g, texture(a, uv + off).b);
  vec3 g = texture(b, uv).rgb * .45 + texture(c, uv).rgb * .36 + texture(d, uv).rgb * .26;
  s += g; s = (s * (2.51 * s + .03)) / (s * (2.43 * s + .59) + .14);
  // Darker where the words are.
  float words = tall ? smoothstep(.62, .2, uv.y) : smoothstep(.62, .05, uv.x);
  s *= (1. - .5 * words) * (1. - dot(m, m) * .7);
  s += (fract(sin(dot(gl_FragCoord.xy + fract(time) * 61., vec2(12.9898, 78.233))) * 43758.5453) - .5) * .028;
  o = vec4(s, 1.);
}`;

  const sub = (a, b) => a.map((x, i) => x - b[i]);
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const unit = (a) => { const l = Math.hypot(...a); return a.map((x) => x / l); };
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const mix = (a, b, t) => (Array.isArray(a) ? a.map((x, i) => x + (b[i] - x) * t) : a + (b - a) * t);

  function start(canvas) {
    const gl = canvas.getContext('webgl2', {antialias: false, alpha: false, powerPreference: 'high-performance'});
    if (!gl) return null;
    const deep = gl.getExtension('EXT_color_buffer_float') || gl.getExtension('EXT_color_buffer_half_float');
    gl.getExtension('OES_texture_float_linear');

    function program(vertex, fragment) {
      const p = gl.createProgram();
      for (const [type, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
        const s = gl.createShader(type);
        gl.shaderSource(s, text);
        gl.compileShader(s);
        gl.attachShader(p, s);
      }
      gl.bindAttribLocation(p, 0, 'r');
      gl.linkProgram(p);
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
        const logs = gl.getAttachedShaders(p).map((s) => gl.getShaderInfoLog(s)).join('\n');
        throw new Error(`${gl.getProgramInfoLog(p)}\n${logs}`);
      }
      const at = {};
      for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i += 1) {
        const {name} = gl.getActiveUniform(p, i);
        at[name] = gl.getUniformLocation(p, name);
      }
      return {p, at};
    }
    let programs;
    try {
      programs = {
        points: program(POINTS, POINT_COLOR), sky: program(QUAD, SKY), shrink: program(QUAD, SHRINK),
        blur: program(QUAD, BLUR), finish: program(QUAD, FINISH),
      };
    } catch (error) {
      console.error(error);
      return null;
    }

    // A phone gets fewer lights. If frames come slowly, `quality` falls.
    const small = Math.min(screen.width, screen.height) < 700;
    const most = small ? 52000 : 130000;
    const random = new Float32Array(most * 4);
    let seed = 7;
    for (let i = 0; i < random.length; i += 1) {
      seed = (seed + 0x6d2b79f5) | 0;
      let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      random[i] = ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    }
    const lights = gl.createVertexArray();
    const empty = gl.createVertexArray();
    gl.bindVertexArray(lights);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, random, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0);

    let quality = 1;
    let targets = [];
    let width = 0;
    let height = 0;
    function target(w, h) {
      const t = {w: Math.max(1, w | 0), h: Math.max(1, h | 0), tex: gl.createTexture(), fb: gl.createFramebuffer()};
      gl.bindTexture(gl.TEXTURE_2D, t.tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, deep ? gl.RGBA16F : gl.RGBA8, t.w, t.h, 0, gl.RGBA, deep ? gl.HALF_FLOAT : gl.UNSIGNED_BYTE, null);
      for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, gl.LINEAR);
      for (const k of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, k, gl.CLAMP_TO_EDGE);
      gl.bindFramebuffer(gl.FRAMEBUFFER, t.fb);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t.tex, 0);
      return t;
    }
    function fit() {
      const scale = Math.min(devicePixelRatio || 1, small ? 1.75 : 1.5) * quality;
      const w = Math.round(canvas.clientWidth * scale);
      const h = Math.round(canvas.clientHeight * scale);
      if (w === width && h === height) return;
      [width, height] = [w, h];
      canvas.width = w;
      canvas.height = h;
      for (const t of targets) { gl.deleteTexture(t.tex); gl.deleteFramebuffer(t.fb); }
      targets = [target(w, h)];
      for (const n of [4, 8, 16]) targets.push(target(w / n, h / n), target(w / n, h / n));
    }

    const put = ({at}, values) => {
      for (const [name, v] of Object.entries(values)) {
        const where = at[name];
        if (where === undefined) continue;
        if (typeof v === 'boolean') gl.uniform1i(where, v);
        else if (typeof v === 'number') gl.uniform1f(where, v);
        else if (v.length === 2) gl.uniform2fv(where, v);
        else if (v.length === 3) gl.uniform3fv(where, v);
        else gl.uniformMatrix4fv(where, false, v);
      }
    };
    const pass = (what, to, values, ...from) => {
      gl.bindFramebuffer(gl.FRAMEBUFFER, to ? to.fb : null);
      gl.viewport(0, 0, to ? to.w : width, to ? to.h : height);
      gl.useProgram(what.p);
      from.forEach((t, i) => {
        gl.activeTexture(gl.TEXTURE0 + i);
        gl.bindTexture(gl.TEXTURE_2D, t.tex);
        gl.uniform1i(what.at['abcd'[i]], i);
      });
      put(what, values);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    };

    /** Draws one frame. `state` has time, chapter, pointer, push, hold, warp. */
    function draw({time, chapter, pointer, push, hold, warp}) {
      fit();
      const aspect = width / height;
      const tall = aspect < .9;
      const i = Math.min(Math.floor(chapter), SHOTS.length - 1);
      const next = SHOTS[Math.min(i + 1, SHOTS.length - 1)];
      const t = chapter - i;
      const ease = t * t * (3 - 2 * t);
      const shot = {};
      for (const k of Object.keys(SHOTS[0])) shot[k] = mix(SHOTS[i][k], next[k], ease);
      const shift = tall ? shot.tall : shot.wide.map((x) => x * Math.min(1, aspect / 1.6));
      const back = tall ? Math.min(1.75, .8 / aspect) * mix(1, .84, Math.max(0, 1 - Math.abs(chapter - 1))) : 1;
      // The camera swings out between two chapters, and leans to the pointer.
      const swing = Math.sin(t * Math.PI) * (i % 2 ? -1 : 1);
      let eye = shot.eye.map((x) => x * back);
      eye = [eye[0] + swing * 1.5 + pointer[0] * push * .22 + Math.sin(time * .13) * .1,
        eye[1] + pointer[1] * push * .16 + Math.cos(time * .11) * .07, eye[2] - Math.abs(swing) * .9 - hold * .35];
      const ahead = unit(sub(shot.at, eye));
      const right = unit(cross(ahead, [swing * .12, 1, 0]));
      const up = cross(right, ahead);
      const view = [right[0], up[0], -ahead[0], 0, right[1], up[1], -ahead[1], 0, right[2], up[2], -ahead[2], 0,
        -dot(right, eye), -dot(up, eye), dot(ahead, eye), 1];
      const tan = Math.tan(.42);
      const tangent = [tan * aspect, tan];
      const lens = [1 / tangent[0], 0, 0, 0, 0, 1 / tangent[1], 0, 0, 0, 0, -1.01, -1, 0, 0, -.2, 0];
      const all = {time, hold, chapter, eye, right, up, ahead, view, lens, tangent, shift, pointer, push, tall, moon: shot.moon, corona_: shot.corona};

      gl.disable(gl.BLEND);
      gl.bindVertexArray(empty);
      pass(programs.sky, targets[0], all);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE);
      gl.useProgram(programs.points.p);
      const count = Math.floor(most * quality);
      put(programs.points, {...all, dot_size: height / 560 * (tall ? .72 : 1), gain: (deep ? .62 : .4) * Math.min(1.6, 130000 / count) ** .6});
      gl.bindVertexArray(lights);
      gl.drawArrays(gl.POINTS, 0, count);

      gl.disable(gl.BLEND);
      gl.bindVertexArray(empty);
      let from = targets[0];
      for (let n = 1; n < 7; n += 2) {
        const [a, b] = [targets[n], targets[n + 1]];
        pass(programs.shrink, a, {px: [1 / from.w, 1 / from.h], cut: n === 1 ? .12 : 0}, from);
        pass(programs.blur, b, {px: [1 / a.w, 0]}, a);
        pass(programs.blur, a, {px: [0, 1 / a.h]}, b);
        from = a;
      }
      pass(programs.finish, null, {time, warp, tall}, targets[0], targets[1], targets[3], targets[5]);
    }

    return {draw, chapters: SHOTS.length, get quality() { return quality; }, set quality(q) { quality = Math.max(.35, Math.min(1, q)); }};
  }
  return {start};
})();
