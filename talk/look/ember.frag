// A ball of molten gold. level: how loud the voice is. heat: 0 cool and quiet, 1 working. hurt: 1 stopped.
in vec2 uv; out vec4 fragColor; uniform float op; uniform float t; uniform float level; uniform float heat; uniform float hurt;
float h31(vec3 p) { p = fract(p * vec3(.1031, .1030, .0973)); p += dot(p, p.yxz + 33.33); return fract((p.x + p.y) * p.z); }
float noise(vec3 p) {
    vec3 i = floor(p), f = fract(p); f = f * f * f * (f * (f * 6. - 15.) + 10.);
    return mix(mix(mix(h31(i), h31(i + vec3(1, 0, 0)), f.x), mix(h31(i + vec3(0, 1, 0)), h31(i + vec3(1, 1, 0)), f.x), f.y),
               mix(mix(h31(i + vec3(0, 0, 1)), h31(i + vec3(1, 0, 1)), f.x), mix(h31(i + vec3(0, 1, 1)), h31(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}
float fbm(vec3 p) { float s = 0., a = .5; for (int i = 0; i < 4; i++) { s += a * noise(p); p = p * 2.03 + 7.1; a *= .5; } return s; }
vec3 studio(vec3 r) {  // the soft lights a jeweller would set around it
    float top = smoothstep(.30, .95, r.y) * 1.7, strip = smoothstep(.16, .0, abs(r.x + .62 - .2 * r.y)) * smoothstep(-.5, .5, r.z) * 1.5, floor_ = smoothstep(-.1, -.9, r.y) * .34;
    return vec3(1., .93, .82) * top + vec3(1., .86, .66) * strip + vec3(1., .52, .22) * floor_ + .05;
}
void main() {
    vec2 p = (uv - .5) * 3.3; p.y = -p.y; float l = length(p); vec3 dir = vec3(p / max(l, 1e-4), 0.);
    float wob = (noise(dir * 1.6 + vec3(0, 0, t * 1.9)) - .5) * (.05 + .34 * level) + .05 * level, R = 1. * (.90 + wob), d = l / R;
    vec3 c = vec3(0.); float a = 0., px = fwidth(d) * 1.2;
    if (d < 1. + px) {
        vec3 N = vec3(p / R, sqrt(max(0., 1. - min(d, 1.) * min(d, 1.)))); vec3 q = N * 1.15 + vec3(t * .07, -t * .16, t * .11); float e = .035;
        vec3 w = vec3(fbm(q), fbm(q + 5.2), fbm(q + 9.7)); q += w * 1.5; float n = fbm(q);
        vec3 g = (vec3(fbm(q + vec3(e, 0, 0)), fbm(q + vec3(0, e, 0)), fbm(q + vec3(0, 0, e))) - n) / e; vec3 M = normalize(N - .62 * (g - N * dot(g, N)));
        vec3 gold = mix(vec3(1., .70, .29), vec3(1., .86, .58), pow(1. - N.z, 3.)), r = reflect(vec3(0, 0, -1), M); r.z = abs(r.z);
        c = gold * studio(r) * .92 + gold * .10 * max(0., M.y + .4);
        float vein = pow(1. - abs(n * 2. - 1.), 9.) * smoothstep(.05, .75, N.z); c += (vec3(1., .36, .07) * vein + vec3(1., .80, .45) * pow(vein, 4.)) * (.25 + 1.5 * heat + 1.6 * level);
        c += gold * pow(1. - N.z, 4.) * .55; c = mix(c, vec3(dot(c, vec3(.4))) * vec3(1., .28, .20) * 1.5, hurt); c = c / (1. + .38 * c) * 1.22; a = 1. - smoothstep(1. - px, 1. + px, d);
    }
    float glow = exp(-max(0., d - 1.) * (5.2 - 2.2 * level)) * (.16 + .34 * heat + .55 * level) * smoothstep(1.65, 1.05, l); vec3 gc = mix(vec3(1., .56, .16), vec3(1., .22, .15), hurt) * glow;
    fragColor = vec4(c * a + gc * (1. - a), a + glow * .55 * (1. - a)) * op;
}
