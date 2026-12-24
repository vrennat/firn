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
    let xz = rot * pos.xz;
    let sway=sin(frame.eye.w*1.52+atlas.w+pos.y)*.0045*pos.y*pos.y*atlas.y;
    var p = origin.xyz + vec3f(xz.x+sway, pos.y, xz.y+.32*sway) * origin.w;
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
    return Object(onScreen(p), p, vec3f(normal.x, n.y, normal.y), tint, vec4f(shine, max(atlas.z,0.), snow, max(-color.w, 0.)), axis.zw, vec2f(pos.x / .68 + .5, (pos.y + .1) / 1.2), vec3f(axis.xy, atlas.x));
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
    if t.bill.z >= 0. {
        let local = texel.xyz * 2. - 1.;
        let xz = mat2x2f(t.bill.xy, vec2f(-t.bill.y, t.bill.x)) * local.xz;
        n = normalize(vec3f(xz.x, local.y, xz.y));
        if texel.w > .8 {
            pigment = mix(vec3f(.87,.95,1.),vec3f(.012,.074,.056),t.surface.y);
        }
        if texel.w < .35 {
            pigment = vec3f(.13, .06, .045);
        }
    }
    let v = normalize(-t.p);
    let sun = frame.sun.xyz;
    let light = sunlight(t.p, n);
    let ndl = saturate(dot(n, sun));
    let diffuse = saturate(dot(n, sun) * .78 + .32);
    let rim = pow(saturate(1. - abs(dot(n, v))), 3.);
    let shine = pow(saturate(dot(n, normalize(sun + v))), 38.) * t.surface.x;
    var stuck = saturate(t.surface.z * (.42 + n.y + .4 * noise((t.p + frame.eye.xyz).xz * 22.)));
    var edge=.09 + .48*t.surface.x;
    let dye = mix(pigment, vec3f(.94, .98, 1.), stuck);
    let col = dye * (mix(vec3f(.235,.293,.46), frame.ambient.rgb, frame.sun.w) + frame.direct.rgb * 1.22 * diffuse * light + t.surface.w) +
        vec3f(1., .87, .66) * light * shine * (1. + t.surface.y) + vec3f(.3, .53, 1.) * rim * edge;
    // Spare resolved alpha carries background coverage through MSAA.
    // The same haze as on the ground behind it.
    let dist=length(t.p);
    var hazed=air(t.p, col);
    if dist>180. {hazed=mix(hazed,farAir(t.p,col),smoothstep(180.,510.,dist));}
    return Paint(vec4f(hazed, step(-1.5, t.bill.z)), coverage(t));
}
