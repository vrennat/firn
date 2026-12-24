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
    relief: vec4f,
    lines: array<vec4f, 5>,
    groom: vec4f,
    previous: mat4x4f,
    sky: array<vec4f, 32>,
    viewport: vec4f,
    skiContacts: array<array<vec4f,2>,2>,
    lens: vec4f,
    // The picture since 2026-12-24, 1, or the classic one, 0.
    look: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;

// Where a point, from the camera in world axes, lands on the picture. Everything
// that is drawn has to go through here, or it stands beside the ground it is on
// when the camera has a wide lens. `straight` is the same without the lens.
fn onScreen(p: vec3f) -> vec4f {return bend(straight(p), frame.lens);}
fn straight(p: vec3f) -> vec4f {return frame.vp * vec4f(p, 1.);}
// The way a pixel looks, 1 m deep. `at` runs from -1 to 1, up and right.
fn lookAlong(at: vec2f) -> vec3f {return (frame.inverse * vec4f(unbend(at, frame.lens), 0., 1.)).xyz;}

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

// How much of the sun a slope takes, by the cosine between them. The classic
// curve is full from 53 degrees on, which leaves a sunny slope without bumps.
fn sunOn(facing: f32) -> f32 {
    let wrapped = saturate((facing + .16) / 1.16);
    let full = smoothstep(.03, .66, wrapped);
    return mix(full, .58 * full + .44 * wrapped, frame.look.x);
}
// How much of the sky a slope takes: more on the side away from the sun and
// from above, so that bumps also show in shade and under cloud.
fn skyOn(n: vec3f) -> f32 {
    let bounce = dot(n, normalize(vec3f(-frame.sun.x, .85, -frame.sun.z)));
    return mix(.49 + .28 * n.y + .34 * bounce, .33 + .28 * n.y + .72 * bounce, frame.look.x);
}
// The sun mirrored in the snow. `facing` is the cosine between the slope and
// the direction half way from the eye to the sun, `patches` a noise from 0 to 1.
// Hard snow is no mirror: glazed patches flash, the frost between them does not,
// and the glare fades out over many degrees. The classic one is an even strip.
fn glare(facing: f32, gloss: f32, patches: f32) -> vec3f {
    let g = saturate(gloss);
    if frame.look.x < .5 {return vec3f(pow(facing, mix(24., 155., g)) * (.14 + gloss * 2.));}
    let skirt = pow(facing, mix(16., 34., g)) * (.07 + .17 * g);
    let core = pow(facing, mix(50., 170., g)) * .30 * g;
    return frame.direct.rgb * (skirt + core) * (.25 + 1.6 * smoothstep(.34, .72, patches));
}
// Under cloud the air between is as grey as the sky.
fn murk(mist: vec3f) -> vec3f {return mix(mist, vec3f(.39, .5, .73), frame.sun.w * frame.look.x);}

@group(1) @binding(0) var shadows: texture_depth_2d_array;
@group(1) @binding(1) var comparison: sampler_comparison;
@group(1) @binding(2) var horizon: texture_2d<f32>;

// Shadow of the land, forest and pistes, inside the map of a mountain.
fn terrainMap(p:vec3f)->vec3f{
    let uv=(p.xz+frame.eye.xz)*frame.baked.zw;
    if any(uv<vec2f(0)) || any(uv>vec2f(1.)) || frame.baked.z==0. {return vec3f(0);}
    let xy=uv*(vec2f(textureDimensions(horizon))-1.);
    let i=min(vec2i(floor(xy)),vec2i(textureDimensions(horizon))-2);
    let t=xy-vec2f(i);
    let a=mix(textureLoad(horizon,i,0).rgb,textureLoad(horizon,i+vec2i(1,0),0).rgb,t.x);
    let b=mix(textureLoad(horizon,i+vec2i(0,1),0).rgb,textureLoad(horizon,i+1,0).rgb,t.x);
    return mix(a,b,t.y);
}
// Sun that a curved wall gets past the walls around it. The wide shadow map is
// too coarse for their long straight edges, and they are not in it. Everything
// else leaves this at 1.
var<private> pastWalls: f32 = 1.;
fn terrainLight(p:vec3f)->f32{return (1.-terrainMap(p).x)*cloudShade(p);}
// 1 where no tree grows on the mountain, so none do around it either.
fn bareLand()->f32{return select(0.,step(.99,textureLoad(horizon,vec2i(0),0).a),frame.baked.z>0.);}
// How much higher trees grow here than on the first mountain, m.
fn treeRise()->f32{
    if frame.baked.z==0. {return 0.;}
    return round(textureLoad(horizon,vec2i(0),0).a*255.)*10.-500.;
}
// Shadows of fair-weather clouds that drift over the mountain. None on the
// Test Hill and none under a closed sky.
fn cloudShade(p:vec3f)->f32{
    if frame.baked.z==0. {return 1.;}
    let w=p.xz+frame.eye.xz-frame.eye.w*vec2f(7.,-3.4);
    let field=noise(w*.0023)+.42*noise(w*.0061+9.);
    return 1.-.5*(1.-frame.sun.w)*smoothstep(.84,1.1,field);
}

// At landscape scale, slope controls where snow can settle. Dipping
// strata form ledges across the face. Sparse joints interrupt the bands
// without using the close-up grain map or sampling individual rocks.
fn alpineFace(w:vec3f,n:vec3f,lit:f32,snow:vec3f)->vec3f{
    if n.y>.92 {return snow;}
    let q=vec2f(.92*w.x+.39*w.z,w.y+.13*w.x-.07*w.z);
    let fold=noise(w.xz*.013);
    let seam=noise(q*vec2f(.025,.067)+fold);
    let dist=length(w-frame.eye.xyz);
    let close=1.-smoothstep(410.,1420.,dist);
    let resolved=1.-smoothstep(3800.,9500.,dist);
    let tilt=q.y+16.*fold+5.*seam;
    var chip=0.;
    var cleft=0.;
    if close>0. {
        let fissure=noise(vec2f((q.x-.25*w.y)*.43,tilt*.24));
        let strata=noise(vec2f(q.x*.32,tilt*1.17)+fissure*.60);
        chip=close*(.64*strata+.36*fissure-.5);
        cleft=close*(1.-smoothstep(.008,.10,abs(fissure-.51)))*smoothstep(.27,.66,strata);
    }
    let bed=mix(seam,noise(vec2f(q.x*.043,tilt*.19)+.38*chip),resolved);
    let joint=mix(.5,noise(vec2f((q.x-.21*q.y)*.138,q.y*.032)+.34*seam),resolved);
    let shelf=smoothstep(.48,.69,bed)*smoothstep(.31,.73,seam);
    let settle=n.y+.22*(fold-.5)+.13*(seam-.5)+.17*shelf+.087*(joint-.5)+.19*chip;
    let cover=smoothstep(.59,.735,settle-.047*close);
    let grain=.34*seam+.33*bed+.33*joint+.23*chip;
    let stone=mix(vec3f(.046,.061,.094),vec3f(.30,.235,.187),grain);
    let bevel=(.54+.48*smoothstep(.22,.68,bed)+.21*joint+.54*chip)*(1.-mix(.34,.12,frame.look.x)*cleft);
    let bounce=frame.ambient.rgb*(.94+.65*n.y);
    let key=frame.direct.rgb*lit*(.21+.96*saturate(dot(n,frame.sun.xyz)));
    let face=mix(stone*bevel*(bounce+key),snow*(1.+.19*chip),cover);
    return mix(face,snow,smoothstep(.81,.92,n.y));
}

fn rangeAir(p:vec3f,base:vec3f,n:vec3f)->vec3f{
    let d=length(p);
    let w=p+frame.eye.xyz;
    // Heights as on the first mountain. This place lies `baked.x` higher.
    let altitude=w.y-frame.baked.x-treeRise();
    let size=frame.baked.y;
    // Rotate every octave so clearings have no shared grid axes.
    let q=mat2x2f(.8,.6,-.6,.8)*w.xz;
    let field=noise(q*.0026);
    var c=base;
    if altitude<2470. && d>385. {
        let distant=smoothstep(720.,2300.,d);
        let tuft=mix(noise(w.xz*.183),noise(q*.075),distant);
        let edge=max(abs(w.x-size*.5),abs(w.z-size*.5))-size*.5;
        // Around the mountain avalanches keep chutes free from the tops down.
        // The forest closes over everything else.
        let wild=smoothstep(-150.,200.,edge);
        let chutes=noise(w.xz*vec2f(.0117,.0019)+2.6*field);
        let clumps=noise(w.xz*.008+field);
        let stands=field*mix(.48,.24,wild)+.34*mix(clumps,chutes,wild)+.13*noise(q*.024)+.05*tuft;
        let land=terrainMap(p);
        let habitat=mix(land.y,1.35,wild);
        let piste=1.-smoothstep(.12,.5,land.z-tuft*.2);
        let density=stands+.19*habitat+.13*n.y+.095*n.x;
        let limit=1.-smoothstep(2010.,2350.,altitude+230.*(field-.5)+tuft*65.);
        let forest=limit*smoothstep(mix(.54,.575,wild),mix(.67,.612,wild),density)*piste*(1.-bareLand())*smoothstep(385.,780.,d);
        let aspect=saturate(dot(n,normalize(vec3f(-.78,.53,.35))));
        let snow=.018+.067*tuft*tuft+.045*noise(q*.019);
        let canopy=(vec3f(.024,.068,.092)+snow*vec3f(.68,.84,1.))*(.32+aspect*1.24)+base*.046;
        c=mix(c,canopy,forest);
        if w.z>size+90. && frame.baked.z>0. {
            let x=w.x-size*.5+120.;
            let river=w.z-size-610.-148.*sin(x*.003)-54.*sin(x*.0067);
            let bank=abs(river)-33.-230.*smoothstep(0.,1.,1.-abs(x/1720.))+103.*(stands-.5)+55.*(noise(q*.011)-.5)+11.*(tuft-.5);
            let scud=noise(w.xz*vec2f(.003,.034)+stands*1.4);
            let frost=.16*field+.31*scud+.42*smoothstep(-120.,9.,bank);
            let ice=mix(vec3f(.023,.168,.29),vec3f(.66,.88,.98),frost);
            c=mix(c,ice,(1.-smoothstep(-3.,8.,bank))*smoothstep(385.,740.,d)*(1.-smoothstep(1580.,1700.,abs(x))));
        }
    }
    return farAir(p,c);
}
// The air between the camera and something `p` away of colour `c`: thin and blue
// in the heights, thicker in the valleys, grey in a storm.
fn farAir(p:vec3f,c:vec3f)->vec3f{
    let d=length(p);
    let w=p+frame.eye.xyz;
    let altitude=w.y-frame.baked.x;
    let field=noise(mat2x2f(.8,.6,-.6,.8)*w.xz*.0026);
    let scatter=pow(saturate(dot(normalize(p),frame.sun.xyz)),8.);
    let valley=1.-smoothstep(1450.,2730.,altitude+field*128.);
    let blue=mix(vec3f(.084,.26,.65),vec3f(.4,.68,1.),smoothstep(2000.,32000.,d));
    let mist=mix(blue,vec3f(.41,.657,.985),valley*.72)+vec3f(.84,.61,.36)*scatter;
    let thick=(.23+valley*.41)*smoothstep(0.,4000.,d)+valley*.39*smoothstep(2000.,12000.,d);
    // Clean winter air: less of a grey veil over the valley, and darker, bluer
    // air between the ridges, so that each stands out from the next.
    let clear=mix(1.,.62,frame.look.x);
    let optical=(.000043*d+thick*clear)*frame.ambient.w/.00043;
    let deep=mist*mix(vec3f(1.),vec3f(.62,.76,.93),frame.look.x*(1.-scatter));
    return mix(c,murk(deep),1.-exp(-optical));
}

// Compare a small receiver footprint at contact. Widen only where
// the blocker lies several metres above the receiving surface.
fn sunlight(p: vec3f, n: vec3f) -> f32 {return softSunlight(p,n,0.);}
// Light seeps through the lip of a powder trench. `soft` blurs its edge by
// about the 5 cm the walls themselves are good for.
fn softSunlight(p: vec3f, n: vec3f, soft: f32) -> f32 {
    let baked=terrainLight(p);
    var illumination=0.;
    var remaining=1.;
    for(var i=0;i<2;i++){
        let near=i==0;
        let q=frame.lights[i]*vec4f(p+n*select(.183,.024,near),1.);
        let edge=max(abs(q.x),abs(q.y));
        if edge>=.99 || q.z<=0. || q.z>=1. {continue;}
        let uv=q.xy*vec2f(.5,-.5)+.5;
        let bias=select(.00068,.000071,near);
        let texels=vec2f(textureDimensions(shadows));
        let blocker=textureLoad(shadows,vec2i(uv*texels),i,0);
        let penumbra=smoothstep(.0,.014,blocker-q.z);
        let r=(select(.59,1.05,near)+penumbra*.81+select(0.,1.3*soft,near))/texels;
        let z=q.z+bias;
        var tap=textureSampleCompareLevel(shadows,comparison,uv,i,z);
        if frame.effects.w<.5 || near {
            let a=r*vec2f(.94,.33);
            let b=r*vec2f(-.33,.94);
            tap=(tap+textureSampleCompareLevel(shadows,comparison,uv+a,i,z)+textureSampleCompareLevel(shadows,comparison,uv-a,i,z)+textureSampleCompareLevel(shadows,comparison,uv+b,i,z)+textureSampleCompareLevel(shadows,comparison,uv-b,i,z))*.2;
        }
        let weight=remaining*(1.-smoothstep(.80,.99,edge));
        illumination+=weight*tap*select(pastWalls,1.,near);
        remaining-=weight;
        if remaining<=0. {break;}
    }
    return (illumination+remaining*pastWalls)*baked;
}

fn air(p: vec3f, col: vec3f) -> vec3f {
    let d = length(p);
    let forward = saturate(dot(p / d, frame.sun.xyz));
    let mist = vec3f(.39, .635, 1.) + vec3f(.94, .58, .26) * pow(forward, 9.);
    let optical = d * frame.ambient.w * exp(clamp(-p.y * .002, -1., .6));
    return mix(col, murk(mist), 1. - exp(-optical));
}

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) at: vec2f
}

@vertex fn dome(@builtin(vertex_index) i: u32) -> Screen {
    let xy = vec2f(f32(i&1u) * 4. - 1., f32(i>>1u) * 4. - 1.);
    return Screen(vec4f(xy, 0., 1.), xy);
}

@fragment fn sky(s: Screen) -> @location(0) vec4f {
    let v = normalize(lookAlong(s.at));
    let mu = saturate(dot(v, frame.sun.xyz));
    let haze = exp(-max(v.y, 0.) * 14.2);
    let zenith = mix(vec3f(.004, .024, .375), vec3f(.011, .058, .335), frame.look.x);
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
