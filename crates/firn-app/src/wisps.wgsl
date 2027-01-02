// A continuous plume. Distance up the column doubles as the age of the
// rising air. The same eddy widens and travels with it all the way up.

// Rise and drift in metres, seconds from birth to end.
const SMOKE_RISE = 10.;
const SMOKE_DRIFT = 16.;
const SMOKE_SECONDS = 9.;
const SMOKE_OPACITY = .78;
// Radius at the mouth and at the end.
const SMOKE_FIRST = .32;
const SMOKE_LAST = 2.2;

struct Wisp {
    @builtin(position) pos: vec4f,
    @location(0) flow: vec2f,
    @location(1) paint: vec4f,
}

@vertex fn stream(@builtin(vertex_index) i: u32,
// Foot from the eye, size. Wind east and south, seed.
@location(0) foot: vec4f, @location(1) wind: vec3f) -> Wisp {
    let corner = array<vec2f, 6>(vec2f(-1, 0), vec2f(1, 0), vec2f(-1, 1),
        vec2f(-1, 1), vec2f(1, 0), vec2f(1, 1))[i % 6u];
    let age = (f32(i / 6u) + corner.y) / SEGMENTS;
    let flow = age - frame.eye.w / SMOKE_SECONDS;
    let drift = vec3f(wind.x, 0., wind.y) * SMOKE_DRIFT;
    let lift = vec3f(0., SMOKE_RISE, 0.);
    // Keep one transverse axis. When the wind blows toward the eye
    // a local tangent can turn end-on and flip the strip inside out.
    let spine = lift + .55 * drift;
    let at = foot.xyz + foot.w * age * (lift * (1.4 - .4 * age) + drift * age);
    let right = normalize(cross(spine, normalize(foot.xyz)) + vec3f(.0001, 0., .0001));
    let radius = mix(SMOKE_FIRST, SMOKE_LAST, age * (1.7 - .7 * age));
    let sway = sin(flow * 12. + wind.z) * .34 + sin(flow * 27. + wind.z * 7.) * .13;
    let p = at + foot.w * radius * right * (corner.x + sway * smoothstep(0., .3, age));
    let throat = mix(.0, 1., smoothstep(0., .044, age));
    let opacity = SMOKE_OPACITY * throat * (1. - age) * (1. - age*.65) * smoothstep(1., 6., length(at));
    let toward = pow(saturate(dot(normalize(p), frame.sun.xyz)), 4.);
    let light = frame.ambient.rgb * 1.25 + frame.direct.rgb * terrainLight(at) * (.62 + .8 * toward);
    let col = farAir(p, light * vec3f(.505, .5475, .63));
    return Wisp(onScreen(p), vec2f(corner.x, flow * 9. + wind.z * 27.), vec4f(col, opacity));
}

@fragment fn wisp(t: Wisp) -> @location(0) vec4f {
    let q = t.flow * vec2f(2., 1.);
    let swirl = noise(q.yx * .73 + frame.eye.w * .12) - .5;
    let curl = .68 * noise(q + swirl) + .32 * noise(q * 2.8 - swirl);
    let edge = 1. - smoothstep(.0, .95, abs(t.flow.x + swirl * .35));
    return vec4f(t.paint.rgb, t.paint.a * edge * (.33 + .67 * smoothstep(.14, .69, curl)));
}
