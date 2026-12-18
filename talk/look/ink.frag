// One stroke of gold ink around a thing. size: the item in pixels. box: the half size of the ring. p: how much is drawn, 0 to 1. kind: 0 ring, 1 line along x.
in vec2 uv; out vec4 fragColor; uniform float op; uniform vec2 size; uniform vec2 box; uniform float p; uniform float t; uniform float seed; uniform float wide; uniform float kind; uniform float turn; uniform float bend;
float h31(vec3 p) { p = fract(p * vec3(.1031, .1030, .0973)); p += dot(p, p.yxz + 33.33); return fract((p.x + p.y) * p.z); }
float noise(vec3 p) {
    vec3 i = floor(p), f = fract(p); f = f * f * f * (f * (f * 6. - 15.) + 10.);
    return mix(mix(mix(h31(i), h31(i + vec3(1, 0, 0)), f.x), mix(h31(i + vec3(0, 1, 0)), h31(i + vec3(1, 1, 0)), f.x), f.y),
               mix(mix(h31(i + vec3(0, 0, 1)), h31(i + vec3(1, 0, 1)), f.x), mix(h31(i + vec3(0, 1, 1)), h31(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}
float fbm(vec3 p) { float s = 0., a = .5; for (int i = 0; i < 4; i++) { s += a * noise(p); p = p * 2.03 + 7.1; a *= .5; } return s; }
const float PI = 3.14159265;
vec4 stroke(float s, float d, float len) {  // s: place along the stroke 0 to 1, d: distance from its middle in pixels
    if (s < 0. || s > p) return vec4(0.);
    float body = pow(clamp(s / .10, 0., 1.), .55) * pow(clamp((1. - s) / .30, 0., 1.), .6), w = wide * (.16 + .84 * body) * (.82 + .36 * noise(vec3(s * 7., seed, 1.))), x = d / max(w, .6);
    float tip = smoothstep(0., .012, p - s), hair = noise(vec3(s * len * .018, x * 5.5, seed * 3.)), dry = smoothstep(.62, 1., s) * .75; float edge = 1. + (noise(vec3(s * len * .06, sign(x) * 4., seed)) - .5) * .22;
    float a = (1. - smoothstep(edge - 1.6 / w, edge + .6 / w, abs(x))) * tip * mix(1., smoothstep(.36, .60, hair), dry); if (a <= 0.) return vec4(0.);
    float n = clamp(x, -1., 1.), up = sqrt(max(0., 1. - n * n)), ridge = (noise(vec3(s * len * .05, x * 3., seed + 8.)) - .5) * .5; vec3 N = normalize(vec3(ridge, -n + ridge, up + .35));
    float key = pow(max(0., dot(N, normalize(vec3(-.25, .75, .62)))), 5.), soft = max(0., N.y * .5 + .5), run = exp(-pow((s - fract(t * .22) * 1.5 + .2) * 9., 2.)) * smoothstep(.98, 1., p), hot = exp(-(p - s) * 26.) * (1. - smoothstep(.97, 1., p));
    vec3 c = mix(vec3(.60, .32, .07), vec3(1., .76, .34), soft) + vec3(1., .90, .66) * key * .75 + vec3(1., .88, .60) * run * .55 + vec3(1., .62, .22) * hot * .9;
    return vec4(min(c, 1.25) * a, a);
}
vec4 over(vec4 a, vec4 b) { return a + b * (1. - a.a); }
void main() {  // kind: 0 ring, 1 line, 2 box, 3 arrow. turn: angle of a line or arrow. bend: how far it bows, as a part of its length
    vec2 q = (uv - .5) * size; vec4 o = vec4(0.); float g = 0., cover = 1.6;
    if (kind < .5 || (kind > 1.5 && kind < 2.5)) {
        bool ring = kind < .5; float ang = atan(q.y / box.y, q.x / box.x), from = ring ? -2.35 : -2.62, turns = ring ? 1.10 : 1.05, len = turns * PI * (box.x + box.y), rad = min(min(box.x, box.y) * .45, 16.), base = 1e9;
        for (int i = 0; i < 2; i++) {
            float th = mod(ang - from, 2. * PI) + float(i) * 2. * PI, s = th / (2. * PI * turns), d; vec2 drift = vec2(1., .8) * (s - .5) * wide * 1.5;
            if (ring) { vec2 ab = box * (1. + .020 * sin(th + seed) + .010 * sin(th * 2.3 + seed * 2.)) + drift; float k = length(q / ab); d = k * (k - 1.) / max(length(q / (ab * ab)), 1e-5); }
            else { vec2 k = abs(q) - (box + drift - rad); d = length(max(k, 0.)) + min(max(k.x, k.y), 0.) - rad + sin(s * 19. + seed) * wide * .16; }
            o = over(stroke(s, d, len), o); base = min(base, abs(d) + (s <= p ? 0. : (s - p) * len));
        }
        g = exp(-base / (wide * 1.6));
    } else {
        float c = cos(turn), n = sin(turn), L = box.x * 2.; q = vec2(c * q.x + n * q.y, -n * q.x + c * q.y); float s = (q.x + box.x) / L, at = clamp(s, 0., 1.), bow = bend * L * 4. * at * (1. - at), slope = bend * 4. * (1. - 2. * at);
        float d = (q.y + bow + (sin(at * 3.1 + seed) * .5 + sin(at * 7. + seed) * .18) * wide * .55) / sqrt(1. + slope * slope); o = stroke(s * .90, d, L); g = exp(-length(vec2(max(0., max(-s, s - p) * L), d)) / (wide * 1.6));
        if (kind > 2.5) {  // the head: two quick strokes that meet at the point
            vec2 tip = vec2(box.x, 0.), dir = normalize(vec2(1., bend * 4.)); float r = min(L * .34, wide * 7.5), hp = clamp((p - .86) / .14, 0., 1.);
            for (int i = 0; i < 2; i++) { float a = (i == 0 ? 2.56 : -2.56); vec2 e = vec2(cos(a) * dir.x - sin(a) * dir.y, sin(a) * dir.x + cos(a) * dir.y), v = q - tip; float h = dot(v, e) / r, w = wide * (1. - .55 * clamp(h, 0., 1.)), dd = length(v - e * clamp(h, 0., 1.) * r), x = dd / w, a1 = (1. - smoothstep(1. - 1.4 / w, 1. + .6 / w, x)) * step(h, hp) * step(.01, hp), up = sqrt(max(0., 1. - x * x)); vec3 col = mix(vec3(.72, .42, .10), vec3(1., .84, .46), up); o = over(vec4(col * a1, a1), o); g = max(g, exp(-dd / (wide * 1.6)) * hp); }
        }
    }
    float dark = g * g * .30; vec4 glow = vec4(vec3(1., .58, .16) * g * .30, g * .20); o = over(o, glow); fragColor = over(o, vec4(0., 0., 0., dark)) * op;
}
