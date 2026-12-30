// Each ray gets its own depth, motion, bloom and film response. Add in
// display-linear light, before grain, transfer function or 8-bit rounding.
@fragment fn accumulate(q: Whole) -> @location(0) vec4f {
    return vec4f(developed(q).rgb, 1.);
}

@fragment fn printExposure(q: Quad) -> @location(0) vec4f {
    let total = textureLoad(source, vec2i(q.p.xy), 0);
    return shown(total.rgb / max(total.a, 1.), q.p.xy);
}
