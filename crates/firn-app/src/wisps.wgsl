// A continuous plume. Distance up the column doubles as the age of the
// rising air. The same eddy widens and travels with it all the way up.
struct Wisp {
    @builtin(position) pos: vec4f,
    @location(0) flow: vec2f,
    @location(1) paint: vec4f,
}

@vertex fn stream(@builtin(vertex_index) i: u32,
// Foot from the eye, size. Rise and drift in metres, seconds from birth to end, opacity.
// First and last radius, whiteness, seed. Wind east and south, slope of the vent.
@location(0) foot: vec4f, @location(1) course: vec4f, @location(2) body: vec4f, @location(3) wind: vec4f) -> Wisp {
    let corner = array<vec2f, 6>(vec2f(-1, 0), vec2f(1, 0), vec2f(-1, 1),
        vec2f(-1, 1), vec2f(1, 0), vec2f(1, 1))[i % 6u];
    // The first quad is the mouth of the spring. Lay it down on the
    // slope before the rising vapour. Chimneys already have a mouth.
    if i < 6u {
        if body.z < .9 {
            return Wisp(vec4f(0.,0.,-1.,1.),vec2f(0.),vec4f(0.));
        }
        let uv = vec2f(corner.x,corner.y*2.-1.);
        let offset = uv*foot.w*vec2f(.96,.69);
        let at = foot.xyz+vec3f(offset.x,dot(offset,wind.zw)+.042,offset.y);
        let n = normalize(vec3f(-wind.z,1.,-wind.w));
        let light = frame.ambient.rgb + frame.direct.rgb*terrainLight(at)*max(0.,dot(n,frame.sun.xyz));
        return Wisp(onScreen(at),uv,vec4f(farAir(at,light*vec3f(.043,.091,.103)),-1.));
    }
    let age = (f32(i / 6u - 1u) + corner.y) / SEGMENTS;
    let flow = age - frame.eye.w / course.z;
    let drift = vec3f(wind.x, 0., wind.y) * course.y;
    let lift = vec3f(0., course.x, 0.);
    // Keep one transverse axis. When the wind blows toward the eye
    // a local tangent can turn end-on and flip the strip inside out.
    let spine = lift + .55 * drift;
    let at = foot.xyz + foot.w * age * (lift * (1.4 - .4 * age) + drift * age);
    let right = normalize(cross(spine, normalize(foot.xyz)) + vec3f(.0001, 0., .0001));
    let radius = mix(body.x, body.y, age * (1.7 - .7 * age));
    let sway = sin(flow * 12. + body.w) * .34 + sin(flow * 27. + body.w * 7.) * .13;
    let p = at + foot.w * radius * right * (corner.x + sway * smoothstep(0., .3, age));
    let throat = mix(.0, 1., smoothstep(0., .044, age));
    let opacity = course.w * throat * (1. - age) * (1. - age*.65) * smoothstep(1., 6., length(at));
    let toward = pow(saturate(dot(normalize(p), frame.sun.xyz)), 4.);
    let light = frame.ambient.rgb * 1.25 + frame.direct.rgb * terrainLight(at) * (.62 + .8 * toward);
    let col = farAir(p, light * mix(vec3f(.42, .45, .52), vec3f(.76, .84, .96), body.z));
    return Wisp(onScreen(p), vec2f(corner.x, flow * 9. + body.w * 27.), vec4f(col, opacity));
}

@fragment fn wisp(t: Wisp) -> @location(0) vec4f {
    if t.paint.a < 0. {
        let mineral = noise(t.flow*6.)*.7 + noise(t.flow*16.)*.3;
        let r = length(t.flow) + .34*(mineral-.5);
        let lip = smoothstep(.47,.61,r);
        let water = .76 + .31*noise(t.flow*vec2f(8.,26.)+frame.eye.w*.11);
        let wet = mix(water,1.05+2.7*mineral,lip);
        return vec4f(t.paint.rgb*wet,1.-smoothstep(.70,.92,r));
    }
    let q = t.flow * vec2f(2., 1.);
    let swirl = noise(q.yx * .73 + frame.eye.w * .12) - .5;
    let curl = .68 * noise(q + swirl) + .32 * noise(q * 2.8 - swirl);
    let edge = 1. - smoothstep(.0, .95, abs(t.flow.x + swirl * .35));
    return vec4f(t.paint.rgb, t.paint.a * edge * (.33 + .67 * smoothstep(.14, .69, curl)));
}
