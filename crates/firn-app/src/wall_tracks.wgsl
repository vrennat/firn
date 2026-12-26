// Lines of skis on a curved pipe/bowl wall with directional sun-lit 3D groove bevel shading.
struct Strip {
    @builtin(position) pos: vec4f,
    // x: across the line (-1..1), y: depth/strength (0..1)
    @location(0) at: vec2f,
    // Eye-relative world position for sunlight & distance checks.
    @location(1) p: vec3f,
    // Unit tangent across the groove to orient lit vs shadowed groove bevels.
    @location(2) across: vec3f,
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
    let acrossDir = normalize(side + vec3f(1e-5, 0., 0.));
    var p = mix(a.xyz, b.xyz, c.x) + side * c.y - frame.eye.xyz;
    // A little toward the eye, so that the wall never covers it in part.
    p *= 1. - .0015 - .006 / max(length(p), 1.);
    return Strip(onScreen(p) * joined, vec2f(c.y, mix(a.w, b.w, c.x)), p, acrossDir);
}
@fragment fn pressed(s: Strip) -> @location(0) vec4f {
    let u = s.at.x;
    let groove = 1. - smoothstep(.18, 1., abs(u));
    // Asymmetric groove wall bevel: side facing away from the sun darkens into a crisp
    // glacial blue cavity, while the opposite sun-catching lip brightens subtly.
    let sunAcross = dot(normalize(s.across), frame.sun.xyz);
    let lit = terrainLight(s.p) * (1. - frame.sun.w * .75);
    let bevel = -u * sunAcross * (1. - abs(u)) * 1.45 * lit;
    let cavity = mix(vec3f(1.), vec3f(.64, .76, .91), groove * s.at.y);
    let rimLight = 1. + bevel * s.at.y * .22;
    return vec4f(clamp(cavity * rimLight, vec3f(.45), vec3f(1.12)), 1.);
}
