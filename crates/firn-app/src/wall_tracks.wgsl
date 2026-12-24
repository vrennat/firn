// Lines of skis on a curved wall, one strip between two points.
struct Strip {
    @builtin(position) pos: vec4f,
    // Across the line, -1 to 1, and how dark it is.
    @location(0) at: vec2f,
}
@vertex fn track(
    @builtin(vertex_index) corner: u32,
    @location(0) a: vec4f,
    @location(1) a_side: vec4f,
    @location(2) b: vec4f,
    @location(3) b_side: vec4f,
) -> Strip {
    var strip = array<vec2f, 6>(vec2f(0., -1.), vec2f(1., -1.), vec2f(0., 1.), vec2f(0., 1.), vec2f(1., -1.), vec2f(1., 1.));
    let c = strip[corner];
    // 1 goes on from the point before it, 0 begins a line, -1 is no point.
    let joined = step(.5, b_side.w) * step(-.5, a_side.w);
    let side = mix(a_side.xyz, b_side.xyz, c.x);
    var p = mix(a.xyz, b.xyz, c.x) + side * c.y - frame.eye.xyz;
    // A little toward the eye, so that the wall never covers it in part.
    p *= 1. - .0015 - .006 / max(length(p), 1.);
    return Strip(frame.vp * vec4f(p, 1.) * joined, vec2f(c.y, mix(a.w, b.w, c.x)));
}
@fragment fn pressed(s: Strip) -> @location(0) vec4f {
    let groove = 1. - smoothstep(.2, 1., abs(s.at.x));
    return vec4f(mix(vec3f(1.), vec3f(.68, .78, .91), groove * s.at.y), 1.);
}
