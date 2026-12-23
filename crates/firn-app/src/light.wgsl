struct Frame {
    vp: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    levels: array<vec4f, 10>,
    lights: array<mat4x4f, 2>,
    baked: vec4f,
    direct: vec4f,
    ambient: vec4f,
    effects: vec4f,
    grooves: vec4f,
    groom: vec4f,
    previous: mat4x4f,
    sky: array<vec4f, 32>
}

@group(0) @binding(0) var<uniform> frame: Frame;

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * vec3f(.1031, .1030, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3. - 2. * f);
    return mix(mix(hash(i), hash(i + vec2f(1, 0)), u.x), mix(hash(i + vec2f(0, 1)), hash(i + 1.), u.x), u.y);
}

@group(1) @binding(0) var shadows: texture_depth_2d_array;
@group(1) @binding(1) var comparison: sampler_comparison;
@group(1) @binding(2) var horizon: texture_2d<f32>;

fn terrainMap(p:vec3f)->vec2f{
    let uv=(p.xz+frame.eye.xz-frame.baked.xy)*frame.baked.zw;
    let xy=uv*(vec2f(textureDimensions(horizon))-1.);
    let i=vec2i(floor(xy));
    let t=fract(xy);
    let a=mix(textureLoad(horizon,i,0).rg,textureLoad(horizon,i+vec2i(1,0),0).rg,t.x);
    let b=mix(textureLoad(horizon,i+vec2i(0,1),0).rg,textureLoad(horizon,i+1,0).rg,t.x);
    return mix(a,b,t.y);
}
fn terrainLight(p:vec3f)->f32{return 1.-terrainMap(p).x;}

fn rangeAir(p:vec3f,base:vec3f)->vec3f{
    let d=length(p);
    let w=p+frame.eye.xyz;
    let altitude=w.y+select(1870.,0.,frame.baked.z>0.);
    let field=noise(w.xz*.0037);
    let woods=noise(w.xz*.103)*.47+noise(w.xz*.017)*.33+field*.2;
    let edge=max(abs(w.x-1600.),abs(w.z-1600.));
    let tree=mix(terrainMap(p).y,.5,smoothstep(1520.,1810.,edge));
    let forest=(1.-smoothstep(2050.,2410.,altitude+field*210.))*smoothstep(.26,.58,woods+tree*.57)*smoothstep(450.,810.,d);
    let c=mix(base,vec3f(.024,.081,.127)*(.3+woods*1.4)+base*.09,forest);
    let scatter=pow(saturate(dot(normalize(p),frame.sun.xyz)),8.);
    let valley=1.-smoothstep(1450.,2730.,altitude+field*128.);
    let blue=mix(vec3f(.084,.26,.65),vec3f(.4,.68,1.),smoothstep(2000.,32000.,d));
    let mist=mix(blue,vec3f(.41,.657,.985),valley*.72)+vec3f(.84,.61,.36)*scatter;
    let optical=(.000043*d+(.23+valley*.58)*smoothstep(0.,4000.,d)+valley*.52*smoothstep(2000.,12000.,d))*frame.ambient.w/.00043;
    return mix(c,mist,1.-exp(-optical));
}

// Compare a small receiver footprint at contact. Widen only where
// the blocker lies several metres above the receiving surface.
fn sunlight(p: vec3f, n: vec3f) -> f32 {
    let baked=terrainLight(p);
    var illumination=1.;
    for(var i=1;i>=0;i--){
        let near=i==0;
        let q=frame.lights[i]*vec4f(p+n*select(.183,.024,near),1.);
        let edge=max(abs(q.x),abs(q.y));
        if edge>=.99 || q.z<=0. || q.z>=1. {continue;}
        let uv=q.xy*vec2f(.5,-.5)+.5;
        let bias=select(.00068,.000071,near);
        let texels=vec2f(textureDimensions(shadows));
        let blocker=textureLoad(shadows,vec2i(uv*texels),i,0);
        let penumbra=smoothstep(.0,.014,blocker-q.z);
        let r=(.59+penumbra*.81)/texels;
        let z=q.z+bias;
        var tap=textureSampleCompareLevel(shadows,comparison,uv,i,z);
        if frame.effects.w<.5 || near {
            let a=r*vec2f(.94,.33);
            let b=r*vec2f(-.33,.94);
            tap=(tap+textureSampleCompareLevel(shadows,comparison,uv+a,i,z)+textureSampleCompareLevel(shadows,comparison,uv-a,i,z)+textureSampleCompareLevel(shadows,comparison,uv+b,i,z)+textureSampleCompareLevel(shadows,comparison,uv-b,i,z))*.2;
        }
        illumination=mix(illumination,tap,1.-smoothstep(.80,.99,edge));
    }
    return illumination*baked;
}

fn air(p: vec3f, col: vec3f) -> vec3f {
    let d = length(p);
    let forward = saturate(dot(p / d, frame.sun.xyz));
    let mist = vec3f(.39, .635, 1.) + vec3f(.94, .58, .26) * pow(forward, 9.);
    let optical = d * frame.ambient.w * exp(clamp(-p.y * .002, -1., .6));
    return mix(col, mist, 1. - exp(-optical));
}

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) ray: vec3f
}

@vertex fn dome(@builtin(vertex_index) i: u32) -> Screen {
    let xy = vec2f(f32(i&1u) * 4. - 1., f32(i>>1u) * 4. - 1.);
    let p = vec4f(xy, 0., 1.);
    return Screen(p, (frame.inverse * p).xyz);
}

@fragment fn sky(s: Screen) -> @location(0) vec4f {
    let v = normalize(s.ray);
    let mu = saturate(dot(v, frame.sun.xyz));
    let haze = exp(-max(v.y, 0.) * 14.2);
    let zenith = vec3f(.004, .024, .375);
    let u = 31. * sqrt(saturate(v.y));
    let idx = min(30u, u32(u));
    let scatter = mix(frame.sky[idx].xyz, frame.sky[idx + 1u].xyz, u - f32(idx));
    let rayleigh = scatter * (.75 + .75 * mu * mu) * vec3f(.36, .81, 2.6);
    var c = mix(mix(zenith, vec3f(.42, .87, 1.35), haze), rayleigh, .24);
    let cloud = v.xz / max(.02, v.y) * vec2f(1.5, 3.) + frame.eye.xz * .0003;
    let field = noise(cloud) + .43 * noise(cloud * 2.9) + .17 * noise(cloud * 7.8);
    c = mix(c, vec3f(1.2, 1.27, 1.5), .87 * smoothstep(.91, 1.27, field) * smoothstep(.03, .24, v.y));
    c += vec3f(.43,.66,.83)*.43*pow(mu,7.) + vec3f(1., .86, .58) * (.35 * pow(mu, 23.) + .74 * pow(mu, 96.) + 13. * smoothstep(.99956, .99973, mu));
    return vec4f(mix(c, vec3f(.39, .5, .73), frame.sun.w), 1);
}
