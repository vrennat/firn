struct Slice {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) axis: vec2f,
    @location(2) across: vec4f,
    @location(3) contact: vec4f,
    @location(4) window: vec2f,
}

@vertex fn stamp(@builtin(vertex_index) i: u32, @location(0) path: vec4f, @location(1) across: vec4f,
@location(2) profile: vec4f, @location(3) relative: vec4f) -> Slice {
    let uv = array<vec2f, 6>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(-1, 1), vec2f(1, -1), vec2f(1, 1))[i];
    let local = uv * (abs(path.zw) * .5 + across.z + .23);
    let clip = (path.xy + local / across.w) * vec2f(2, -2) + vec2f(-1, 1);
    return Slice(vec4f(clip, 0, 1), local, path.zw, across, profile, relative.xy + local);
}

// Maximum blending unions overlapping slices. Separate positive and
// negative lobes keep a later cut from inheriting a bright raised rim.
@fragment fn imprint(s: Slice) -> @location(0) vec4f {
    if any(abs(s.window) >= vec2f(s.across.w * .5)) {
        discard;
    }
    let width = s.across.z;
    let across = s.across.xy;
    let along = vec2f(-across.y, across.x);
    let u = clamp(dot(s.local, along) / max(.001, dot(s.axis, along)), -.5, .5);
    let q = s.local - s.axis * u;
    let x = dot(q, across);
    let y = dot(q, along);
    let deep = max(s.contact.x, s.contact.y);
    if deep <= 0. {
        discard;
    }
    let side = select(-1., 1., s.contact.x>s.contact.y);
    let tilt = mix(s.contact.y, s.contact.x, saturate(.5 + .5 * x / width));
    let soft = smoothstep(.026, .078, .5 * (s.contact.x + s.contact.y));
    // The solver emits slices along the entire running length while
    // sliding sideways. Overlap these before the first metre per second.
    let wipe=smoothstep(.087,.124,length(s.axis));
    let skid = smoothstep(mix(.58,.17,wipe), mix(1.25,.76,wipe), abs(s.contact.z));
    let base = width + skid * .048;
    let edge = width * side;
    // Encode a broad squared-distance lobe in the polish channel. It
    // survives bilinear interpolation even for a sub-texel edge centre.
    // Grow a single swept band from the loaded edge. Cross-fading two
    // profiles would pop from narrow to wide at the polish threshold.
    let offset = max(0., abs(x - edge * (1.-skid)) - base * .86 * skid);
    let uEdge = offset / (.041 + .065*skid);
    let line = saturate(1. - uEdge * uEdge);
    let cut = 1. - smoothstep(.001, .019, offset);
    let channel = 1. - smoothstep(width * .58, width + .055, abs(x));
    let track = mix(cut, channel, soft);
    let blur=skid*(1.-soft);
    let blend = 1. - smoothstep(.009, .028+.075*blur, abs(y));
    let depth = mix(min(deep, .0045), max(0., tilt), soft) * track;
    let outside = side * x;
    let rimX = mix(mix(width + .019, base + .022, skid), width + .062, soft);
    let rim = 1. - smoothstep(.0, mix(.024, .056, soft), abs(outside - rimX));
    let polish = saturate(.52 + s.contact.w / 110000. + skid * .15);
    // Polish fades more gradually than depth at the ends of a wipe.
    // Round the corners where the edge and tip falloffs meet.
    let tail=max(0.,abs(y)-.009);
    let endPolish=saturate(1.-tail*tail*5.6);
    let polished=line*(1.-.129*skid)*mix(blend,endPolish,blur);
    let imprint=mix(polished,channel*blend,soft);
    let lip = mix(.068 * polish * (1.-skid*.8), min(1.,deep * 7.),soft);
    // Cover the entire derivative footprint of the mechanical cut.
    // A tighter mask lets one corner of a 5 cm cell poke through the wall.
    let mask = (1. - smoothstep(base + .122, base + .211, abs(x))) * blend;
    return vec4f(sqrt(depth / .38) * blend, rim * blend * lip, imprint, mask);
}
