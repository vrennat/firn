// Curved walls: pipes, bowls, quarterpipes and hips. A mesh of their own, painted
// by the same snow as the hill.
struct WallPoint {
    // Place in the world, and metres along the snow to the lip.
    @location(0) at: vec4f,
    // Way out of the snow, and distance along the blue dye pattern.
    @location(1) normal: vec4f,
    @location(2) a: vec4f,
    @location(3) b: vec4f,
    // Grain size, how much of the wall stands here, 0 to 1, and how far the sun
    // is over the highest wall in its way, as a slope.
    @location(4) more: vec3f,
}
struct Wall {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) a: vec4f,
    @location(3) b: vec4f,
    @location(4) more: vec4f,
    @location(5) clear: f32,
    @location(6) combing: vec3f,
}
@vertex fn wall(v: WallPoint) -> Wall {
    let p = v.at.xyz - frame.eye.xyz;
    return Wall(onScreen(p), p, v.normal.xyz, v.a, v.b, vec4f(v.at.w, v.normal.w, v.more.xy), v.more.z, corduroy(v.at.xz));
}
@vertex fn wall_depth(v: WallPoint) -> @invariant @builtin(position) vec4f {
    return onScreen(v.at.xyz - frame.eye.xyz);
}

// Wide lenses bend the metre-wide floor triangles much more than a ski.
// Intersect the undistorted ray with the original triangle's plane for
// nearby snow. Only release excess depth so the colour pass still covers it.
@fragment fn mask_wall(w: Wall) -> @builtin(frag_depth) f32 {
    let plane = cross(dpdx(w.p), dpdy(w.p));
    // One depth is shared by the four coverage samples. All four must
    // still pass the original colour draw, including the far edge.
    let depth = max(0., w.pos.z - .51 * fwidth(w.pos.z));
    if depth < .012 || frame.lens.x == 0. { return depth; }
    let ndc = w.pos.xy * frame.viewport.zw * vec2f(2., -2.) + vec2f(-1., 1.);
    let ray = lookAlong(ndc);
    let along = dot(plane, ray);
    let dist = dot(plane, w.p);
    if dist * along <= 0. { return depth; }
    let hit = .06 * along / dist;
    return mix(depth, min(depth, hit), smoothstep(.012, .022, depth));
}

// A line `wide` metres across, never thinner than a pixel, only paler.
fn stripe(d: f32, wide: f32) -> f32 {
    let pixel = max(fwidth(d), .002);
    let half = .5 * max(wide, pixel);
    return saturate((half - abs(d)) / pixel + .5) * min(1., wide / pixel);
}

@fragment fn painted(w: Wall) -> @location(0) vec4f {
    let n = normalize(w.normal);
    // At the outer deck return the hill's own cord, rock, wear and light.
    // Negative rock marks built snow, even when the milling fades to zero.
    let milled = smoothstep(.02, .62, w.more.w);
    let plain = w.more.x < 0. && milled == 0.;
    let cord = mix(1., smoothstep(.90, .985, n.y), milled);
    let a = vec4f(w.a.x, w.a.y * cord, w.a.z, w.a.w);
    let b = select(vec4f(w.b.xyz, -1. - milled), w.b, plain);
    let t = Tile(w.pos, w.p, n, a, b, vec3f(w.more.z, -n.xz / max(n.y, .05)), w.combing, 0.);
    pastWalls = mix(1., smoothstep(-.015, .015, w.clear), milled);
    // Blue dye along the lip and the outline or cross lines of the feature.
    let q = w.p + frame.eye.xyz;
    let soft = field(q.xz * .9 + q.y * vec2f(.7, -.5));
    let lip = stripe(w.more.x - .11 + .05 * (soft.x - .5), .34);
    let along = w.more.y - 12. * round(w.more.y / 12.);
    let across = stripe(along + .10 * (soft.y - .5), .16) * step(-.1, w.more.x);
    let dye = saturate(max(lip * .95, across * .62) * (.72 + .5 * soft.z)) * smoothstep(.25, .8, w.more.w);
    // Shallow scratches along the cutter's pass. Use distance along the
    // curved face, so the grain doesn't stretch on the nearly vertical lip.
    let groove = w.more.x + .014 * (soft.y - .5);
    let nap = field(vec2f(groove * 8., w.more.y * .62)).z - .5;
    let visible = (1. - cord) * milled * (1. - smoothstep(.035, .14, fwidth(groove)));
    let cut = 1. + visible * (.095 * nap + .045 * (soft.x - .5));
    return tintedSnow(t, cut * mix(vec3f(1.), vec3f(.13, .40, .92), dye));
}
