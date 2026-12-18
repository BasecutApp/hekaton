// A thread of light between two points. a, b: its ends, c: the bend, all in pixels of the item. wave: a pulse runs along it, 0 to 1 (under 0: none).
in vec2 uv; out vec4 fragColor; uniform float op; uniform vec2 size; uniform vec2 a; uniform vec2 c; uniform vec2 b; uniform float t; uniform float live; uniform float wave; uniform float seed;
void main() {
    vec2 q = uv * size; float best = 1e9, at = 0.; vec2 last = a;
    for (int i = 1; i <= 28; i++) { float k = float(i) / 28.; vec2 n = mix(mix(a, c, k), mix(c, b, k), k), e = n - last, v = q - last; float h = clamp(dot(v, e) / max(dot(e, e), 1e-4), 0., 1.), d = length(v - e * h); if (d < best) { best = d; at = (float(i) - 1. + h) / 28.; } last = n; }
    float beads = pow(.5 + .5 * sin(at * 34. - t * 9. + seed), 14.) * live, pulse = wave < 0. ? 0. : exp(-pow((at - wave * 1.2 + .05) * 11., 2.)), ends = smoothstep(0., .05, at) * mix(1., .45, at);
    float line = (1. - smoothstep(.9, 2.1, best)) * (.50 + .50 * live), lit = clamp(beads + 1.4 * pulse, 0., 1.), haze = exp(-best / 7.) * (.10 + .16 * live + .75 * pulse) + exp(-best / 3.) * beads * .5, dark = exp(-best * best / 16.) * .20 * live;
    float wide_ = (1. - smoothstep(1.6, 3.4, best)) * lit; line = max(line, wide_); vec3 c = mix(vec3(.82, .50, .13), vec3(1., .90, .62), lit) * line; haze = min(haze, .9) * (1. - line); c += vec3(1., .56, .14) * haze; float al = line + haze * .72; al += dark * (1. - al);
    fragColor = vec4(c, clamp(al, 0., 1.)) * ends * op; }
