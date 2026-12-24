// Smoke, steam and blown snow. Each plume is a train of soft puffs that are born
// at its foot, drift with the wind and thin out. Time alone moves them.
struct Puff {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    // Colour with haze, opacity.
    @location(1) paint: vec4f,
    @location(2) @interpolate(flat) seed: f32,
}

@vertex fn puff(@builtin(vertex_index) i: u32,
// Foot from the eye, size. Rise and drift in metres, seconds from birth to end, opacity.
// First and last radius, how white it is, seed. Wind east and south.
@location(0) foot: vec4f, @location(1) course: vec4f, @location(2) body: vec4f, @location(3) wind: vec4f) -> Puff {
    let k = f32(i / 6u);
    let seed = fract(sin(k * 12.9898 + body.w * 78.233) * 437.585);
    let age = fract(frame.eye.w / course.z + k / wind.z);
    let size = foot.w;
    let sway = vec2f(sin(age * 7. + seed * 6.), cos(age * 5. + seed * 9.)) * age * .9;
    var p = foot.xyz;
    p.y += size * course.x * pow(age, .72);
    p += size * vec3f(wind.x * course.y * age * age + sway.x, .5 * (seed - .5) * age * course.x, wind.y * course.y * age * age + sway.y);
    let r = size * mix(body.x, body.y, sqrt(age)) * (.8 + .4 * seed);
    let uv = array<vec2f, 6>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(-1, 1), vec2f(1, -1), vec2f(1, 1))[i % 6u];
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    p += (right * uv.x + up * uv.y) * r;
    // Thin where the camera is close to it.
    let near = smoothstep(1.5, 9., length(p));
    let opacity = course.w * smoothstep(0., .03, age) * pow(1. - age, 1.3) * near;
    let toward = pow(saturate(dot(normalize(p), frame.sun.xyz)), 4.);
    let light = frame.ambient.rgb * 1.25 + frame.direct.rgb * terrainLight(p) * (.62 + .24 * uv.y + .8 * toward);
    let col = farAir(p, light * mix(vec3f(.42, .45, .52), vec3f(.95, .98, 1.), body.z));
    return Puff(frame.vp * vec4f(p, 1), uv, vec4f(col, opacity), seed);
}

@fragment fn wisp(t: Puff) -> @location(0) vec4f {
    let edge = saturate(1. - dot(t.uv, t.uv));
    let q = t.uv * 1.7 + t.seed * 40.;
    let curl = .62 * noise(q) + .38 * noise(q * 2.3 + frame.eye.w * .13);
    return vec4f(t.paint.rgb, t.paint.a * smoothstep(0., .7, edge) * smoothstep(.1, .5, curl * (.45 + edge)));
}
