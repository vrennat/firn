struct Dust {
    p: vec4f,
    info: vec4f,
    velocity: vec4f
}

@group(2) @binding(0) var<storage, read> dust: array<Dust>;
@group(2) @binding(1) var depth: texture_depth_multisampled_2d;
@group(0) @binding(1) var terrain: texture_2d_array<f32>;

struct Sprite {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) info: vec4f,
    @location(2) light: vec3f,
}

fn hg(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1. - g2) / max(0.05, 4. * 3.14159265 * pow(max(0.001, 1. + g2 - 2. * g * mu), 1.5));
}

@vertex fn billboard(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Sprite {
    var d = dust[instance];
    if d.velocity.w < 0. {
        // Wind-blown veils ride the slope and thicken over convex ridges.
        let l = 3;
        let level = frame.levels[l];
        let uv = vec2i(round((frame.eye.xz + d.p.xz - .025) / level.z));
        let h = textureLoad(terrain, uv&vec2i(127), l, 0);
        let behind = textureLoad(terrain, (uv - vec2i(3, 0))&vec2i(127), l, 0);
        let ahead = textureLoad(terrain, (uv + vec2i(3, 0))&vec2i(127), l, 0);
        let ridge = saturate((2. * h.x - behind.x - ahead.x) * 5.);
        d.p.y = h.x + level.w + .19 + d.info.z * 1.2;
        d.info.x *= .46 + ridge * 2.3;
    }
    if d.velocity.w > .5 || d.p.w < .00001 {
        return Sprite(vec4f(-3, -3, 0, 1), vec2f(0), vec4f(0), vec3f(0));
    }
    let uv = array<vec2f, 6>(vec2f(-1, -1), vec2f(1, -1), vec2f(-1, 1), vec2f(-1, 1), vec2f(1, -1), vec2f(1, 1))[i];
    let right = normalize(frame.inverse[0].xyz);
    let up = normalize(frame.inverse[1].xyz);
    let flow = vec2f(dot(d.velocity.xyz, right), dot(d.velocity.xyz, up));
    var dir = normalize(flow + vec2f(.00001, 0));
    if d.info.y>1.5 {
        let angle=d.info.z*6.283+frame.eye.w*(8.*d.info.z-4.);
        dir=vec2f(cos(angle),sin(angle));
    }
    let axis = dir.x * right + dir.y * up;
    let across = dir.y * right - dir.x * up;
    // Clamp sub-pixel grains to ~0.85 px with area-preserving alpha fade so
    // fine spray shimmers smoothly instead of flickering between pixel centres.
    let centerClip = frame.vp * vec4f(d.p.xyz, 1.);
    let pxWorld = max(0., centerClip.w) * length(frame.inverse[1].xyz) * frame.viewport.w;
    var r = d.p.w;
    if d.info.y < .5 && pxWorld > 0. {
        let minR = pxWorld * 0.85;
        if r < minR {
            let ratio = r / minR;
            d.info.x *= clamp(ratio * ratio, 0.05, 1.0);
            r = minR;
        }
    }
    // Elongate wind-blown spindrift wisps along wind; cap grain streaks relative to radius.
    let spindrift = step(d.velocity.w, -0.5);
    let stretch = select(
        min(r * .72, length(flow) * .00072) * (1. - saturate(d.info.y)),
        r * 1.15,
        spindrift > 0.5
    );
    let p = d.p.xyz + (r + stretch) * axis * uv.x + r * across * uv.y;
    let lit = sunlight(d.p.xyz, vec3f(0, 1, 0));
    let mu = dot(normalize(d.p.xyz), frame.sun.xyz);
    let phase = hg(mu, 0.62) * 3.8;
    let color = frame.ambient.xyz * 1.38 + (lit * .69 + phase * mix(1.0, .38, saturate(d.info.y))) * frame.direct.xyz;
    let mist = d.info.y == 1. && spindrift == 0.;
    return Sprite(frame.vp * vec4f(p, 1.), uv, vec4f(d.info.xyz, r), color * select(1., 1.23, mist));
}

@fragment fn mist(t: Sprite) -> @location(0) vec4f {
    let px = vec2i(t.pos.xy);
    let z = min(
        min(textureLoad(depth, px, 0), textureLoad(depth, px, 1)),
        min(textureLoad(depth, px, 2), textureLoad(depth, px, 3))
    );
    let soft = saturate((.06 / max(z, 1e-6) - 1. / t.pos.w) / (.035 + t.info.w * .86));
    let shape = saturate(1. - dot(t.uv, t.uv));
    if t.info.y<.5 {
        return vec4f(t.light, t.info.x*shape*shape*soft);
    }
    if t.info.y>1.5 {
        let q=t.uv;
        let skew=t.info.z-.5;
        let cut=max(dot(q,vec2f(-.72,.84))+.19*skew,dot(q,vec2f(.48,.96)));
        let chip=max(dot(q,vec2f(-1.,-.29)),dot(q,vec2f(.68,-.92))-.2*skew);
        let side=max(q.x-.16*q.y,-1.23*q.y-.09);
        let r=max(max(cut,chip),side);
        let bevel=select(.71,1.2,cut>=chip);
        let light=select(bevel,.89,side>=max(cut,chip))*(1.13-.23*r);
        return vec4f(t.light*light,t.info.x*soft*(1.-smoothstep(.71,.84,r)));
    }
    let p = t.uv * 2.8 + t.info.z * 50. + frame.eye.w * .29;
    let billow = noise(p) + .54 * noise(p * 3.1);
    let alpha = shape*shape*(.19 + billow);
    return vec4f(t.light, t.info.x * alpha * soft);
}
