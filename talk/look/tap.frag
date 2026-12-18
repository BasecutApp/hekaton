// A click: a ring of gold that opens and is gone. q: 0 to 1.
in vec2 uv; out vec4 fragColor; uniform float op; uniform float q;
void main() {
    float d = length(uv - .5) * 2., e = 1. - pow(1. - q, 3.), r = .10 + .62 * e, w = .075 * (1. - q) + .012, line = exp(-pow((d - r) / w, 2.)), fill = smoothstep(r, 0., d) * .35, k = pow(1. - q, 1.4);
    float a = clamp(line + fill, 0., 1.) * k; fragColor = vec4(mix(vec3(.93, .60, .18), vec3(1., .90, .62), line) * a, a * .95) * op;
}
