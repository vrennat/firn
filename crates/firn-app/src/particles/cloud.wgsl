// Read the occupied part of the local, slope-following powder field.
// Kicks from transport.wgsl are complete by this point.
@group(2) @binding(7) var<storage, read> bounds: array<vec4i>;
@group(2) @binding(8) var powderField: texture_3d<f32>;

struct Cloud {
    @builtin(position) pos: vec4f,
    @location(0) ndc: vec2f,
    @location(1) @interpolate(flat) lo: vec3f,
    @location(2) @interpolate(flat) hi: vec3f,
}

@vertex fn cloud(@builtin(vertex_index) i: u32) -> Cloud {
    var out: Cloud;
    out.pos = hidden();
    if grid.lean.z == 0. || bounds[1].x == 0 {return out;}
    let size = vec3i(textureDimensions(powderField));
    // Include the neighbourhood that receives the impulse and filtering.
    out.lo = vec3f(max(size - bounds[0].xyz - vec3i(2), vec3i(0))) * grid.corner.w;
    out.hi = vec3f(min(bounds[1].xyz + vec3i(2), size)) * grid.corner.w;
    var lo = vec2f(1.);
    var hi = vec2f(-1.);
    for (var j = 0; j < 8; j++) {
        let corner = vec3i(j & 1, (j >> 1) & 1, j >> 2);
        var p = mix(out.lo, out.hi, vec3f(corner));
        p.y += dot(grid.lean.xy, p.xz);
        let clip = straight(grid.corner.xyz + p);
        if clip.w < .06 {
            // The eye can be inside the plume.
            lo = vec2f(-1.);
            hi = vec2f(1.);
            break;
        }
        lo = min(lo, clip.xy / clip.w);
        hi = max(hi, clip.xy / clip.w);
    }
    // Lens compression pulls points inward along radii.
    if frame.lens.x > 0. {
        lo = min(lo, vec2f(0.));
        hi = max(hi, vec2f(0.));
    }
    out.ndc = clamp(mix(lo, hi, .5 + .5 * QUAD[i]), vec2f(-1.), vec2f(1.));
    out.pos = vec4f(out.ndc, 0., 1.);
    return out;
}

@fragment fn cloud_paint(t: Cloud) -> @location(0) vec4f {
    let view = lookAlong(t.ndc);
    let unit = length(view);
    let ray = view / unit;
    var dir = ray;
    dir.y -= dot(grid.lean.xy, ray.xz);
    var origin = -grid.corner.xyz;
    origin.y -= dot(grid.lean.xy, origin.xz);
    // Clip the ray in metres to the exact sloping box.
    let inv = select(vec3f(-1.), vec3f(1.), dir >= vec3f(0.)) / max(abs(dir), vec3f(.00001));
    let a = (t.lo - origin) * inv;
    let b = (t.hi - origin) * inv;
    let near = min(a, b);
    let far = max(a, b);
    let start = max(.72, max(near.x, max(near.y, near.z)));
    var end = min(far.x, min(far.y, far.z));
    if end <= start {discard;}

    // Stop each MSAA sample independently at the skier, clods or ground.
    let pixel = vec2i(t.pos.xy);
    let z = vec4f(textureLoad(zbuf, pixel, 0), textureLoad(zbuf, pixel, 1),
        textureLoad(zbuf, pixel, 2), textureLoad(zbuf, pixel, 3));
    let stop = (.06 * unit) / max(z, vec4f(.00001));
    end = min(end, max(max(stop.x, stop.y), max(stop.z, stop.w)));
    if end <= start {discard;}

    let dims = vec3f(textureDimensions(powderField)) * grid.corner.w;
    let steps = min(44., ceil((end - start) * length(dir) / grid.corner.w));
    let ds = (end - start) / steps;
    let shift = .30 + .4 * ign(t.pos.xy);
    var light = vec3f(0.);
    var distanceSum = 0.;
    var transmittance = 1.;
    for (var i = 0; i < i32(steps); i++) {
        let segment = start + ds * f32(i);
        let d = segment + ds * shift;
        let uvw = (origin + dir * d) / dims;
        let amount = textureSampleLevel(powderField, bilinear, uvw, 0.).xyz;
        if amount.x < .001 {continue;}
        let coverage = dot(saturate((stop - segment) / ds), vec4f(.25));
        let loss = 1. - exp(-amount.x * ds);
        let weight = coverage * transmittance * loss;
        light += weight * vec3f(1., amount.yz / amount.x);
        distanceSum += d * weight;
        transmittance *= 1. - loss;
        if transmittance < .016 {break;}
    }
    if light.x < .003 {discard;}

    // The volume supplies internal shade. Sample the hill, cloud shadows
    // and lamps once at the optical centre of the visible snow.
    let p = ray * (distanceSum / light.x);
    let sun = openSun(p) * light.y / light.x;
    let sky = light.z / light.x;
    let up = normalize(vec3f(-grid.lean.x, 1., -grid.lean.y));
    let n = normalize(up - .4 * ray);
    // Only thin sunward edges scatter the beam almost unchanged. At
    // the foot of a dense plume, light travels through several grains.
    let thin = saturate(.35*sky+.65*sun);
    let core = mix(vec3f(.71,.78,.95),vec3f(1.),thin);
    let color = snowLight(n, sun, 0., thin, behind(ray)) * sky * core
        + through(ray, sun) * (.51+.92*thin) + .75 * warmLamps(p, n, .08);
    let alpha = min(light.x, .82);
    return vec4f(air(p, color) * alpha, alpha);
}
