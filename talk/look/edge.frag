// The soft gold edge of the window a hand is working in. inset: how far in from the item the window starts.
in vec2 uv; out vec4 fragColor; uniform float op; uniform vec2 size; uniform float inset; uniform float radius; uniform float t; uniform float live; uniform float flash;
void main() {
    vec2 q = (uv - .5) * size, h = size * .5 - inset - radius, k = abs(q) - h; float d = length(max(k, 0.)) + min(max(k.x, k.y), 0.) - radius, ang = atan(q.y / size.y, q.x / size.x) / 6.2831853;
    float sweep = pow(.5 + .5 * cos((ang - t * .28) * 6.2831853), 10.), line = exp(-d * d / 1.6), out_ = d > 0. ? exp(-d / 9.) : exp(d / 5.) * .55, pw = .30 + .9 * sweep * live + 1.5 * flash;
    float l = clamp(line * pw * 1.1, 0., 1.), o = clamp(out_ * pw * .5, 0., .85) * (1. - l); vec3 c = mix(vec3(.88, .56, .16), vec3(1., .90, .62), clamp(sweep * live + flash, 0., 1.)) * l + vec3(1., .56, .15) * o; fragColor = vec4(c, l + o * .75) * (.25 + .75 * live) * op; }
