struct Rig {
    origin: vec4f,
    bones: array<array<vec4f, 2>, 96>
}

@group(2) @binding(0) var<uniform> rig: Rig;
@group(2) @binding(1) var trees: texture_2d_array<f32>;
@group(2) @binding(2) var treeSampler: sampler;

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

@vertex fn skin(@location(0) pos: vec3f, @location(1) n: vec3f, @location(2) color: vec4f,
@location(3) mat: vec4f, @location(4) j: vec4u, @location(5) wt: vec4f) -> Object {
    let q0 = rig.bones[j.x][0];
    let d0 = rig.bones[j.x][1];
    let q1 = rig.bones[j.y][0];
    let d1 = rig.bones[j.y][1];
    let q2 = rig.bones[j.z][0];
    let d2 = rig.bones[j.z][1];
    let q3 = rig.bones[j.w][0];
    let d3 = rig.bones[j.w][1];
    let s1 = select(1., -1., dot(q0, q1) < 0.) * wt.y;
    let s2 = select(1., -1., dot(q0, q2) < 0.) * wt.z;
    let s3 = select(1., -1., dot(q0, q3) < 0.) * wt.w;
    var qr = q0 * wt.x + q1 * s1 + q2 * s2 + q3 * s3;
    var qd = d0 * wt.x + d1 * s1 + d2 * s2 + d3 * s3;
    let invLen = inverseSqrt(max(dot(qr, qr), 1e-10));
    qr *= invLen;
    qd *= invLen;
    qd -= qr * dot(qr, qd);
    let rotated = pos + 2. * cross(qr.xyz, cross(qr.xyz, pos) + qr.w * pos);
    let trans = 2. * (qr.w * qd.xyz - qd.w * qr.xyz + cross(qr.xyz, qd.xyz));
    let p = rig.origin.xyz + rotated + trans;
    let normal = normalize(n + 2. * cross(qr.xyz, cross(qr.xyz, n) + qr.w * n));
    return Object(frame.vp * vec4f(p, 1), p, normal, color.rgb, vec4f(mat.xy, mat.z * rig.origin.w * .47, mat.w), vec2f(0, 1), vec2f(pos.x+.62*pos.z,pos.y-.45*pos.z), vec3f(0, 0, -2));
}

@vertex fn prop(@location(0) pos: vec3f, @location(1) n: vec3f, @location(2) color: vec4f,
@location(3) origin: vec4f, @location(4) axis: vec4f, @location(5) atlas: vec4f) -> Object {
    let rot = mat2x2f(axis.xy, vec2f(-axis.y, axis.x));
    let xz = rot * pos.xz;
    let sway=sin(frame.eye.w*1.52+atlas.w+pos.y)*.0045*pos.y*pos.y*atlas.y;
    var p = origin.xyz + vec3f(xz.x+sway, pos.y, xz.y+.32*sway) * origin.w;
    // A cable is never thinner than a pixel.
    if atlas.y<0. {p=origin.xyz+pos+n*max(0.,length(origin.xyz+pos)*.00045-.03);}
    let bare=atlas.z*step(.85,color.w);
    let tint=mix(color.rgb,vec3f(.012,.074,.056),bare);
    let normal = rot * n.xz;
    return Object(frame.vp * vec4f(p, 1), p, vec3f(normal.x, n.y, normal.y), tint, vec4f(.065, atlas.z, max(color.w,0.)*(1.-bare), max(-color.w,0.)), axis.zw, vec2f(pos.x / .68 + .5, (pos.y + .1) / 1.2), vec3f(axis.xy, atlas.x));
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
    var col = vec3f(0.);
    if t.bill.z < -1.5 {
        // Snow collects in patches on the upward-facing fabric. Bind
        // space keeps the pattern attached to bent limbs as they move.
        let fleck=noise(t.uv*23.)+.42*noise(t.uv*87.);
        stuck=t.surface.z*(.13+1.31*smoothstep(.73,1.18,fleck+.36*n.y));
        let dye = mix(pigment, vec3f(.94, .98, 1.), stuck);
        let skyAmb = mix(vec3f(.21, .28, .46), frame.ambient.rgb, frame.sun.w) * (.55 + .45 * saturate(n.y * .5 + .5));
        let snowBounce = vec3f(.72, .83, .98) * (saturate(.5 - .5 * n.y) * (.22 + .36 * light) * (1. - frame.sun.w * .5));
        let key = frame.direct.rgb * (1.35 * (ndl * .88 + .12 * saturate(dot(n, sun) * .5 + .5)) * light);
        let specPow = mix(18., 140., t.surface.x);
        let spec = pow(saturate(dot(n, normalize(sun + v))), specPow) * (t.surface.x * (.45 + 1.35 * t.surface.x)) * light;
        let fres = pow(1. - saturate(dot(n, v)), 4.);
        let specCol = mix(vec3f(1., .94, .84), dye, t.surface.y * .75);
        col = dye * (skyAmb + snowBounce + key + t.surface.w)
            + specCol * spec
            + vec3f(.46, .66, .95) * fres * (.06 + .32 * t.surface.x);
    } else {
        let dye = mix(pigment, vec3f(.94, .98, 1.), stuck);
        col = dye * (mix(vec3f(.235,.293,.46), frame.ambient.rgb, frame.sun.w) + frame.direct.rgb * 1.22 * diffuse * light + t.surface.w) +
            vec3f(1., .87, .66) * light * shine * (1. + t.surface.y) + vec3f(.3, .53, 1.) * rim * edge;
    }
    // Spare resolved alpha carries background coverage through MSAA.
    // The same haze as on the ground behind it.
    let dist=length(t.p);
    var hazed=air(t.p, col);
    if dist>180. {hazed=mix(hazed,farAir(t.p,col),smoothstep(180.,510.,dist));}
    return Paint(vec4f(hazed, step(-1.5, t.bill.z)), coverage(t));
}
