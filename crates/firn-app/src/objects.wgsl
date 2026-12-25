@group(2) @binding(0) var trees: texture_2d_array<f32>;
@group(2) @binding(1) var treeSampler: sampler;

struct Object {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) n: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(perspective, centroid) surface: vec4f,
    @location(4) fade: vec2f,
    @location(5) uv: vec2f,
    @location(6) @interpolate(flat) bill: vec3f,
}

// Rise per metre east and south, packed into one number. 0 is level.
fn slopeOf(packed: f32) -> vec2f {
    let east = floor(packed / 2048.);
    return select(vec2f(0.), (vec2f(east, packed - east * 2048.) - 1024.) / 256., packed > 0.);
}

@vertex fn prop(@location(0) pos: vec3f, @location(1) n: vec3f, @location(2) color: vec4f,
@location(3) origin: vec4f, @location(4) axis: vec4f, @location(5) atlas: vec4f) -> Object {
    let rot = mat2x2f(axis.xy, vec2f(-axis.y, axis.x));
    var localPos = pos;
    let windVec = frame.look.yz;
    let windSpeed = length(windVec);
    // Pennant cloth flutter on bamboo lip/cliff markers (`0 < atlas.y < 0.6`).
    if atlas.y > 0. && atlas.y < .6 && pos.x > .05 {
        let rate = 7.5 + windSpeed * .65;
        let wave = sin(frame.eye.w * rate - pos.x * 8.2 + atlas.w)
            + .45 * sin(frame.eye.w * (rate * 1.63) - pos.x * 14.5 + atlas.w * 1.7);
        localPos.z += wave * pos.x * (.022 + .0045 * min(windSpeed, 18.));
    }
    let xz = rot * localPos.xz;
    let gust = .75 + .14 * min(windSpeed, 18.);
    let osc = sin(frame.eye.w * (1.52 + .06 * min(windSpeed, 15.)) + atlas.w + pos.y)
        + .35 * sin(frame.eye.w * 3.1 + atlas.w * 1.9 + pos.y * 2.1);
    let h2 = max(0., pos.y) * max(0., pos.y);
    let sway = osc * .0045 * gust * h2 * atlas.y;
    let windLean = windVec * (.00055 * h2 * max(atlas.y, 0.));
    var p = origin.xyz + vec3f(xz.x + sway + windLean.x, localPos.y, xz.y + .32 * sway + windLean.y) * origin.w;
    // What stands on a slope goes on below its foot as far as the snow falls away.
    if atlas.z<0. && pos.y<0. {p.y+=atlas.z;}
    // What lies there follows it. Only it has a slope and does not sway.
    if atlas.y==0. {p.y+=dot(p.xz-origin.xz,slopeOf(atlas.w));}
    // A cable is never thinner than a pixel.
    if atlas.y<0. {p=origin.xyz+pos+n*max(0.,length(origin.xyz+pos)*.00045-.03);}
    let bare=max(atlas.z,0.)*step(.85,color.w);
    let tint=mix(color.rgb,vec3f(.012,.074,.056),bare);
    let normal = rot * n.xz;
    // From 2 up it is not snow that lies on it but how much it shines.
    let metal = color.w >= 2.;
    let snow = select(max(color.w, 0.) * (1. - bare), 0., metal);
    let shine = select(.065, color.w - 2., metal);
    // Impostor billboards read atlas UVs; 3D meshes carry world height above foot for contact collars & AO.
    let uv = select(
        vec2f(localPos.y * origin.w, origin.w),
        vec2f(pos.x / .68 + .5, (pos.y + .1) / 1.2),
        atlas.x >= 0.
    );
    return Object(onScreen(p), p, vec3f(normal.x, n.y, normal.y), tint, vec4f(shine, max(atlas.z,0.), snow, max(-color.w, 0.)), axis.zw, uv, vec3f(axis.xy, atlas.x));
}

fn atlasSample(t: Object) -> vec4f {
    if t.bill.z < 0. {
        return vec4f(0);
    }
    let texel = textureSampleLevel(trees, treeSampler, clamp(t.uv, vec2f(0.), vec2f(1.)), i32(t.bill.z), 0.);
    if texel.w < .25 {
        discard;
    }
    return texel;
}

// Adjacent LODs own disjoint subsets of the four samples. Bit zero
// changes near the midpoint for the one-sample shadow cascades.
fn coverage(t: Object) -> u32 {
    let prefix = array<u32, 5>(0u, 4u, 5u, 13u, 15u);
    let bounds = vec2u(round(saturate(t.fade) * 4.));
    return prefix[bounds.y]^prefix[bounds.x];
}

@fragment fn mask(t: Object) -> @builtin(sample_mask) u32 {
    _ = atlasSample(t);
    return coverage(t);
}

struct Paint {
    @location(0) color: vec4f,
    @builtin(sample_mask) samples: u32
}

@fragment fn painted(t: Object) -> Paint {
    let texel = atlasSample(t);
    var n = normalize(t.n);
    var pigment = t.color;
    let dist = length(t.p);
    let w = t.p + frame.eye.xyz;
    var shineAmt = t.surface.x;
    var baseAo = 1.;
    var collar = 0.;
    var iceGlow = vec3f(0.);

    if t.bill.z >= 0. {
        let local = texel.xyz * 2. - 1.;
        let crownAo = clamp(length(local), .48, 1.04);
        let xz = mat2x2f(t.bill.xy, vec2f(-t.bill.y, t.bill.x)) * local.xz;
        n = normalize(vec3f(xz.x, local.y, xz.y));
        if texel.w > .8 {
            pigment = mix(vec3f(.87,.95,1.),vec3f(.012,.074,.056),t.surface.y);
        }
        if texel.w < .35 {
            pigment = vec3f(.13, .06, .045);
        }
        pigment *= crownAo;
    } else if t.surface.w == 0. {
        let near = 1. - smoothstep(45., 115., dist);
        // Triplanar world-space surface coordinates for wood grain, masonry strata and glacial ice.
        let faceUv = select(
            select(w.xy, w.zy, abs(n.x) > abs(n.z)),
            w.xz,
            abs(n.y) > .78
        );
        // Told by colour: ice is light, needles and window panes are dark, red paint is no wood.
        let isIce = pigment.b > pigment.r * 1.55 && pigment.g > max(.2, pigment.r * 1.22) && t.surface.z < .6;
        let isPlain = !isIce && pigment.b > pigment.r * 3.;
        let needles = t.surface.z < .1 && pigment.g > pigment.r * 2. && pigment.g > pigment.b * .76 && pigment.g < .15;
        let isWood = pigment.r > pigment.b * 1.85 && pigment.g > pigment.r * .3 && pigment.r > .08 && t.surface.x < .15 && t.surface.z < .1;
        let isStone = !isIce && !isWood && !isPlain && max(pigment.r, max(pigment.g, pigment.b)) < .48 && t.surface.x < .15 && t.surface.z < .6;

        if near > 0. {
            if needles {
                // Let the outer shoots catch the sun in clumps.
                let sprig = field(faceUv * vec2f(7.2, 3.1)) - .5;
                pigment *= 1. + near * (.64 * sprig.x + .31 * sprig.z);
                n = normalize(n + sprig.xyz * (.21 * near));
            } else if isWood {
                let plank = field(faceUv * vec2f(1.8, 11.5));
                let fiber = field(faceUv * vec2f(6.5, 34.) + plank.xy);
                let streak = (plank.x * .6 + fiber.y * .4) - .5;
                let seam = smoothstep(.04, .14, abs(fract(faceUv.y * 3.6) - .5));
                pigment *= 1. + near * (.20 * streak - .14 * (1. - seam));
                n = normalize(n + vec3f(streak, (1. - seam) * .35, -streak) * (.11 * near));
            } else if isStone {
                let bed = field(vec2f(faceUv.x * .55, (faceUv.y + faceUv.x * .17) * 1.8));
                let grit = field(faceUv * 7.4 + bed.zw);
                let fleck = (bed.x * .58 + grit.y * .42) - .5;
                let fissure = 1. - smoothstep(.03, .16, abs(bed.y + .15 * (grit.z - .5) - .36));
                pigment *= 1. + near * (.51 * fleck - .31 * fissure);
                n = normalize(n + (vec3f(grit.x, bed.y, grit.z) - .5) * (.29 * near));
            } else if isIce {
                let facet = field(faceUv * vec2f(2.2, 1.4));
                let crack = field(faceUv * 6.8 + facet.xy * 1.3);
                shineAmt = max(shineAmt, .62);
                n = normalize(n + (vec3f(facet.z, crack.x, crack.y) - .5) * (.22 * near));
            }
        }
        if isIce {
            shineAmt = max(shineAmt, .48);
            iceGlow = vec3f(.045, .30, .52) * (.45 + .55 * saturate(n.y + .4));
        }
        // Ground-contact snow collar and soft base occlusion where standing props meet the slope.
        if t.uv.y > .25 && t.surface.z < .85 {
            let driftNoise = field(w.xz * 1.7).x - .5;
            let footH = t.uv.x + driftNoise * .14;
            // Cabins and chairs hang metres below the point that carries them.
            let stands = smoothstep(-1.1, -.7, footH);
            baseAo = mix(1., mix(.76, 1., smoothstep(-.05, .55, footH)), stands);
            if !isIce && t.surface.x < .25 {
                collar = stands * (1. - smoothstep(-.04, .28, footH)) * .55 * (1. - smoothstep(60., 160., dist));
            }
        }
    }

    let v = normalize(-t.p);
    let sun = frame.sun.xyz;
    let light = sunlight(t.p, n);
    let diffuse = saturate(dot(n, sun) * .78 + .32);
    let rim = pow(saturate(1. - abs(dot(n, v))), 3.);
    let shine = pow(saturate(dot(n, normalize(sun + v))), 38.) * shineAmt;
    let stuck = saturate(max(collar, t.surface.z * (.42 + n.y + .4 * noise(w.xz * 22.))));
    let edge = .09 + .48 * shineAmt;
    let dye = mix(pigment, vec3f(.94, .98, 1.), stuck);
    let svf = terrainSky(t.p);
    let amb = mix(vec3f(.235,.293,.46), frame.ambient.rgb, max(frame.sun.w,frame.head.w)) * svf * baseAo;
    let refractGlow = iceGlow * (1. - stuck) * (amb + frame.direct.rgb * (.22 + .78 * light) * pow(saturate(dot(v, -sun) * .5 + .5), 2.));
    let emission = select(t.surface.w,4.*frame.head.w,t.surface.w==4.);
    let col = dye * (amb + frame.direct.rgb * 1.22 * diffuse * light + warmLamps(t.p, n, shineAmt) + emission)
        + refractGlow
        + vec3f(1., .87, .66) * light * shine * (1. + t.surface.y)*daylight()
        + vec3f(.3, .53, 1.) * rim * edge * svf*daylight();
    // Spare resolved alpha carries background coverage through MSAA.
    // The same haze as on the ground behind it.
    var hazed=air(t.p, col);
    if dist>180. {hazed=mix(hazed,farAir(t.p,col),smoothstep(180.,510.,dist));}
    return Paint(vec4f(hazed, step(-1.5, t.bill.z)), coverage(t));
}
