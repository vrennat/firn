struct Frame {
    vp: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    levels: array<vec4f, 10>,
    lights: array<mat4x4f, 3>,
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
    // x: piste offset (m); yz: wind (m/s); w: tree line code.
    look: vec4f,
    // Closest warm lanterns and mountain buildings: (rel_x, rel_y, rel_z, strength), 0-terminated.
    lamps: array<vec4f, 16>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(6) var bilinear: sampler;
@group(0) @binding(7) var grains: texture_2d<f32>;

// Four uncorrelated C1-smooth value fields in one hardware-filtered texture tap.
fn field(p: vec2f) -> vec4f {
    let f = fract(p);
    return textureSampleLevel(grains, bilinear, (floor(p) + .5 + f * f * (3. - 2. * f)) / 512., 0.);
}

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

// Interleaved gradient noise: blue-noise-like high-frequency distribution.
fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(.06711056, .00583715))));
}

fn noise(p: vec2f) -> f32 {
    return field(p).x;
}

// How much of the sun a slope takes, by the cosine between them. A curve
// that is full from 53 degrees on would leave a sunny slope without bumps.
fn sunOn(facing: f32) -> f32 {
    let wrapped = saturate((facing + .16) / 1.16);
    let full = smoothstep(.03, .66, wrapped);
    return .58 * full + .44 * wrapped;
}
// How much of the sky a slope takes: more on the side away from the sun and
// from above, so that bumps also show in shade and under cloud.
fn skyOn(n: vec3f) -> f32 {
    let bounce = dot(n, normalize(vec3f(-frame.sun.x, .85, -frame.sun.z)));
    return .33 + .28 * n.y + .72 * bounce;
}
// The sun mirrored in the snow. `facing` is the cosine between the slope and
// the direction half way from the eye to the sun, `patches` a noise from 0 to 1.
// Hard snow is no mirror: glazed patches flash, the frost between them does not,
// and dual-lobe GGX tails fade smoothly across many degrees.
fn glare(facing: f32, gloss: f32, patches: f32) -> vec3f {
    let g = saturate(gloss);
    let f2 = facing * facing;
    let a1 = mix(.16, .065, g);
    let a2 = mix(.028, .0055, g);
    let d1 = (a1 * a1) / pow(f2 * (a1 - 1.) + 1., 2.);
    let d2 = (a2 * a2) / pow(f2 * (a2 - 1.) + 1., 2.);
    let skirt = d1 * (.075 + .18 * g);
    let core = d2 * (.04 + .34 * g);
    return frame.direct.rgb * (skirt + core) * (.24 + 1.62 * smoothstep(.33, .72, patches));
}

fn cloudDrift() -> vec2f {
    return frame.eye.w * (vec2f(4.5, -2.2) + frame.look.yz * 1.15);
}

fn cloudField(xz: vec2f) -> f32 {
    let a = field(xz * .0021);
    let b = field(xz * .0058 + a.yz * 1.4 + 9.);
    return a.x + .43 * b.x + .16 * field(xz * .0145 + 3.).z;
}

fn overcastHorizon(dir: vec3f) -> vec3f {
    let mu = saturate(dot(dir, frame.sun.xyz));
    let base = vec3f(.44, .55, .76);
    let veil = vec3f(.20, .21, .23) * (.35 * pow(mu, 4.) + .25 * pow(mu, 16.)) * (1. - .42 * frame.sun.w);
    return base + veil;
}

fn overcastSky(v: vec3f, mu: f32) -> vec3f {
    let up = saturate(v.y);
    let horizon = overcastHorizon(v);
    let zenith = vec3f(.235, .325, .515);
    var deck = mix(horizon, zenith, pow(up, .58));
    let ceiling = frame.eye.xz + v.xz / max(.09, up + .05) * 950. - cloudDrift() * 1.45;
    let roll = field(ceiling * .0013);
    let detail = field(ceiling * .0037 + roll.yz * 1.4);
    let wave = (roll.x * .62 + detail.x * .38) - .5;
    let fade = smoothstep(.02, .26, up);
    deck *= 1. + wave * .26 * fade;
    let silver = vec3f(.42, .45, .50) * (.22 * pow(mu, 7.) + .34 * pow(mu, 38.)) * (1. - .52 * frame.sun.w) * (1. - .35 * wave);
    return deck + silver * fade;
}

// Under cloud the air between joins the directional snow-blink horizon of the storm deck.
fn murkDir(mist: vec3f, dir: vec3f) -> vec3f {
    return mix(mist, overcastHorizon(dir), frame.sun.w);
}

// Warm pools of light cast by nearby lanterns and lit mountain huts/refuges.
fn warmLamps(p: vec3f, n: vec3f, gloss: f32) -> vec3f {
    if frame.lamps[0].w <= 0. {
        return vec3f(0.);
    }
    let away = length(p);
    let v = -p / away;
    var total = vec3f(0.);
    for (var i = 0; i < 16; i++) {
        let lamp = frame.lamps[i];
        if lamp.w <= 0. {
            break;
        }
        let reach = 11. + 13. * lamp.w;
        // They come by distance: the rest are out of reach too.
        if length(lamp.xyz) - 45. > away {
            break;
        }
        let toLamp = lamp.xyz - p;
        let d2 = dot(toLamp, toLamp);
        if d2 > reach * reach {
            continue;
        }
        let invD = inverseSqrt(max(d2, .09));
        let l = toLamp * invD;
        let dist = d2 * invD;
        let window = saturate(1. - dist / reach);
        let falloff = (lamp.w * 3.4) / (1. + .22 * d2) * window * window;
        let wrap = saturate((dot(n, l) + .28) / 1.28);
        let h = normalize(l + v);
        let g = saturate(gloss);
        let spec = pow(saturate(dot(n, h)), mix(14., 64., g)) * (.06 + .32 * g);
        total += vec3f(1., .46, .13) * falloff * (wrap + spec * saturate(dot(n, l) + .1));
    }
    return total;
}

@group(1) @binding(0) var shadows: texture_depth_2d_array;
@group(1) @binding(1) var comparison: sampler_comparison;
@group(1) @binding(2) var horizon: texture_2d<f32>;
@group(1) @binding(3) var envMap: texture_cube<f32>;
@group(1) @binding(4) var envSampler: sampler;

// GGX-prefiltered realtime alpine environment reflection (mip 0 = mirror, mip 4 = rough diffuse).
fn envReflect(r: vec3f, rough: f32) -> vec3f {
    return textureSampleLevel(envMap, envSampler, r, clamp(rough, 0., 1.) * 4.).rgb;
}
fn envDiffuse(n: vec3f) -> vec3f {
    return textureSampleLevel(envMap, envSampler, n, 4.).rgb;
}

// Shadow of the land, forest, pistes and baked sky-view factor inside a mountain map.
fn terrainMap4(p:vec3f)->vec4f{
    let uv=(p.xz+frame.eye.xz)*frame.baked.zw;
    if any(uv<vec2f(0)) || any(uv>vec2f(1.)) || frame.baked.z==0. {return vec4f(0.,0.,0.,1.);}
    let dims=vec2i(textureDimensions(horizon));
    let xy=uv*vec2f(dims-1);
    let i=min(vec2i(floor(xy)),dims-2);
    let t=xy-vec2f(i);
    let a=mix(textureLoad(horizon,i,0),textureLoad(horizon,i+vec2i(1,0),0),t.x);
    let b=mix(textureLoad(horizon,i+vec2i(0,1),0),textureLoad(horizon,i+1,0),t.x);
    return mix(a,b,t.y);
}
fn terrainMap(p:vec3f)->vec3f{
    return terrainMap4(p).xyz;
}
fn terrainSky(p:vec3f)->f32{
    return mix(.48,1.03,terrainMap4(p).w);
}
// Sun that a curved wall gets past the walls around it. The wide shadow map is
// too coarse for their long straight edges, and they are not in it. Everything
// else leaves this at 1.
var<private> pastWalls: f32 = 1.;
fn terrainLight(p:vec3f)->f32{return (1.-terrainMap(p).x)*cloudShade(p);}
// 1 where no tree grows on the mountain, so none do around it either.
fn bareLand()->f32{return select(0.,step(.99,frame.look.w),frame.baked.z>0. && frame.look.w>=0.);}
// How much higher trees grow here than on the first mountain, m.
fn treeRise()->f32{
    if frame.baked.z==0. || frame.look.w<0. {return 0.;}
    return round(frame.look.w*255.)*10.-500.;
}
// Shadows of fair-weather clouds that drift over the mountain, projected from
// the same wind-advected cloud deck drawn in `sky()`.
fn cloudShade(p:vec3f)->f32{
    if frame.baked.z==0. {return 1.;}
    let w=p+frame.eye.xyz;
    let lift=max(0.,frame.baked.x+3600.-w.y);
    let hit=w.xz+frame.sun.xz/max(.22,frame.sun.y)*lift-cloudDrift();
    let f=cloudField(hit);
    return 1.-.5*(1.-frame.sun.w)*smoothstep(.86,1.18,f);
}

// At landscape scale, slope controls where snow can settle. Dipping
// strata form ledges across the face. Sparse joints interrupt the bands
// without using the close-up grain map or sampling individual rocks.
fn alpineFace(w:vec3f,n:vec3f,lit:f32,snow:vec3f)->vec3f{
    if n.y>.92 {return snow;}
    let q=vec2f(.92*w.x+.39*w.z,w.y+.13*w.x-.07*w.z);
    let fold=field(w.xz*.013).x;
    let seam=field(q*vec2f(.025,.067)+fold).y;
    let dist=length(w-frame.eye.xyz);
    let close=1.-smoothstep(410.,1420.,dist);
    let resolved=1.-smoothstep(3800.,9500.,dist);
    let tilt=q.y+16.*fold+5.*seam;
    var chip=0.;
    var cleft=0.;
    if close>0. {
        let fissure=field(vec2f((q.x-.25*w.y)*.43,tilt*.24)).z;
        let strata=field(vec2f(q.x*.32,tilt*1.17)+fissure*.60).w;
        chip=close*(.64*strata+.36*fissure-.5);
        cleft=close*(1.-smoothstep(.008,.10,abs(fissure-.51)))*smoothstep(.27,.66,strata);
    }
    let bed=mix(seam,field(vec2f(q.x*.043,tilt*.19)+.38*chip).z,resolved);
    let joint=mix(.5,field(vec2f((q.x-.21*q.y)*.138,q.y*.032)+.34*seam).w,resolved);
    let shelf=smoothstep(.48,.69,bed)*smoothstep(.31,.73,seam);
    let settle=n.y+.22*(fold-.5)+.13*(seam-.5)+.17*shelf+.087*(joint-.5)+.19*chip;
    let cover=smoothstep(.59,.735,settle-.047*close);
    let grain=.34*seam+.33*bed+.33*joint+.23*chip;
    let stone=mix(vec3f(.046,.061,.094),vec3f(.30,.235,.187),grain);
    let bevel=(.54+.48*smoothstep(.22,.68,bed)+.21*joint+.54*chip)*(1.-.12*cleft);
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
    let macroField=field(q*.0026).x;
    var c=base;
    if altitude<2470. && d>385. {
        let distant=smoothstep(720.,2300.,d);
        let fineTap=field(mix(w.xz*.183,q*.075,distant));
        let tuft=fineTap.x;
        let edge=max(abs(w.x-size*.5),abs(w.z-size*.5))-size*.5;
        // Around the mountain avalanches keep chutes free from the tops down.
        // The forest closes over everything else.
        let wild=smoothstep(-150.,200.,edge);
        let chutes=field(w.xz*vec2f(.0117,.0019)+2.6*macroField).y;
        let clumps=field(w.xz*.008+macroField).z;
        let detailTap=field(q*.021);
        let stands=macroField*mix(.48,.24,wild)+.34*mix(clumps,chutes,wild)+.13*detailTap.x+.05*tuft;
        let land=terrainMap(p);
        let habitat=mix(land.y,1.35,wild);
        let piste=1.-smoothstep(.12,.5,land.z-tuft*.2);
        let density=stands+.19*habitat+.13*n.y+.095*n.x;
        let limit=1.-smoothstep(2010.,2350.,altitude+230.*(macroField-.5)+tuft*65.);
        let forest=limit*smoothstep(mix(.54,.575,wild),mix(.67,.612,wild),density)*piste*(1.-bareLand())*smoothstep(385.,780.,d);
        let aspect=saturate(dot(n,normalize(vec3f(-.78,.53,.35))));
        let snow=.018+.067*tuft*tuft+.045*detailTap.y;
        let canopy=(vec3f(.024,.068,.092)+snow*vec3f(.68,.84,1.))*(.32+aspect*1.24)+base*.046;
        c=mix(c,canopy,forest);
        if w.z>size+90. && frame.baked.z>0. {
            let x=w.x-size*.5+120.;
            let river=w.z-size-610.-148.*sin(x*.003)-54.*sin(x*.0067);
            let bank=abs(river)-33.-230.*smoothstep(0.,1.,1.-abs(x/1720.))+103.*(stands-.5)+55.*(detailTap.z-.5)+11.*(tuft-.5);
            let scud=field(w.xz*vec2f(.003,.034)+stands*1.4).w;
            let frost=.16*macroField+.31*scud+.42*smoothstep(-120.,9.,bank);
            let ice=mix(vec3f(.023,.168,.29),vec3f(.66,.88,.98),frost);
            c=mix(c,ice,(1.-smoothstep(-3.,8.,bank))*smoothstep(385.,740.,d)*(1.-smoothstep(1580.,1700.,abs(x))));
        }
    }
    return farAirWith(p,c,macroField);
}
// The air between the camera and something `p` away of colour `c`: thin and blue
// in the heights, thicker in the valleys, grey in a storm.
fn farAir(p:vec3f,c:vec3f)->vec3f{
    let w=p+frame.eye.xyz;
    return farAirWith(p,c,field(mat2x2f(.8,.6,-.6,.8)*w.xz*.0026).x);
}
fn farAirWith(p:vec3f,c:vec3f,macroField:f32)->vec3f{
    let d=length(p);
    let dir=p/max(d,1e-4);
    let w=p+frame.eye.xyz;
    let altitude=w.y-frame.baked.x;
    let scatter=pow(saturate(dot(dir,frame.sun.xyz)),8.);
    let valley=1.-smoothstep(1450.,2730.,altitude+macroField*128.);
    let blue=mix(vec3f(.084,.26,.65),vec3f(.4,.68,1.),smoothstep(2000.,32000.,d));
    let mist=mix(blue,vec3f(.41,.657,.985),valley*.72)+vec3f(.84,.61,.36)*scatter;
    let thick=(.23+valley*.41)*smoothstep(0.,4000.,d)+valley*.39*smoothstep(2000.,12000.,d);
    // Clean winter air: less of a grey veil over the valley, and darker, bluer
    // air between the ridges, so that each stands out from the next.
    let optical=(.000043*d+thick*.62)*frame.ambient.w/.00043;
    var deep=mist*mix(vec3f(1.),vec3f(.62,.76,.93),1.-scatter);
    // Cold valley cloud-inversion ribbon pooling below the lower forests in fair weather.
    if frame.baked.z>0. && altitude<1760. && d>420. {
        let swell=field(w.xz*.0014-cloudDrift()*.00018).y;
        let pool=(1.-smoothstep(1480.,1690.,altitude+macroField*85.+swell*55.))*smoothstep(420.,2600.,d)*(1.-frame.sun.w*.85);
        let topLit=frame.ambient.rgb*1.12+frame.direct.rgb*(.26+.22*scatter);
        deep=mix(deep,topLit,pool*.52);
    }
    return mix(c,murkDir(deep,dir),1.-exp(-optical));
}

// 8-tap Vogel disk for smooth, shimmer-free contact-hardening PCSS shadows.
const POISSON8 = array<vec2f, 8>(
    vec2f(.250, .000),
    vec2f(-.312, .289),
    vec2f(.043, -.539),
    vec2f(.453, .456),
    vec2f(-.717, -.174),
    vec2f(.573, -.578),
    vec2f(-.084, .878),
    vec2f(-.667, -.666)
);

// Compare a small receiver footprint at contact. Widen only where
// the blocker lies several metres above the receiving surface.
fn sunlight(p: vec3f, n: vec3f) -> f32 {return softSunlight(p,n,0.);}
// Light seeps through the lip of a powder trench. `soft` blurs its edge by
// about the 5 cm the walls themselves are good for.
fn softSunlight(p: vec3f, n: vec3f, soft: f32) -> f32 {
    let baked=terrainLight(p);
    let ndl=saturate(dot(n,frame.sun.xyz));
    let slopeScale=.45+.85*(1.-ndl*ndl);
    var illumination=0.;
    var remaining=1.;
    let texels=vec2f(textureDimensions(shadows));
    for(var i=0;i<3;i++){
        let near=i==0;
        let mid=i==1;
        let nOff=select(select(.24,.085,mid),.018,near)*slopeScale;
        let q=frame.lights[i]*vec4f(p+n*nOff,1.);
        let edge=max(abs(q.x),abs(q.y));
        if edge>=.99 || q.z<=0. || q.z>=1. {continue;}
        let uv=q.xy*vec2f(.5,-.5)+.5;
        let bias=select(select(.00090,.00042,mid),.000065,near);
        let z=q.z+bias;
        var penumbra=0.;
        if near || mid {
            // 4-tap blocker search for smooth contact-hardening penumbrae.
            let bRad=select(1.6,2.4,near);
            let baseTc=uv*texels;
            let hi=vec2i(texels)-1;
            var bSum=0.;
            var bCnt=0.;
            for(var k=0;k<4;k++){
                let off=POISSON8[k*2]*bRad;
                let b=textureLoad(shadows,clamp(vec2i(baseTc+off),vec2i(0),hi),i,0);
                if b>z {
                    bSum+=b-q.z;
                    bCnt+=1.;
                }
            }
            if bCnt>0. {
                penumbra=smoothstep(0.,select(.018,.012,near),bSum/bCnt);
            }
        }
        let baseR=select(select(.85,.95,mid),1.05,near);
        let r=(baseR+penumbra*select(1.05,1.45,near)+select(0.,1.3*soft,near))/texels;
        var tap=0.;
        let medium=frame.effects.w>.5;
        if !medium && (near || mid) {
            for(var k=0;k<8;k++){
                tap+=textureSampleCompareLevel(shadows,comparison,uv+POISSON8[k]*r,i,z);
            }
            tap*=.125;
        } else if near || !medium {
            for(var k=0;k<4;k++){
                tap+=textureSampleCompareLevel(shadows,comparison,uv+POISSON8[k*2]*r,i,z);
            }
            tap*=.25;
        } else {
            tap=textureSampleCompareLevel(shadows,comparison,uv,i,z);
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
    let dir = p / max(d, 1e-4);
    let forward = saturate(dot(dir, frame.sun.xyz));
    let mist = vec3f(.39, .635, 1.) + vec3f(.94, .58, .26) * pow(forward, 9.);
    let optical = d * frame.ambient.w * exp(clamp(-p.y * .002, -1., .6));
    return mix(col, murkDir(mist, dir), 1. - exp(-optical));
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
    let zenith = vec3f(.011, .058, .335);
    let u = 31. * sqrt(saturate(v.y));
    let idx = min(30u, u32(u));
    let scatter = mix(frame.sky[idx].xyz, frame.sky[idx + 1u].xyz, u - f32(idx));
    let rayleigh = scatter * (.75 + .75 * mu * mu) * vec3f(.36, .81, 2.6);
    var c = mix(mix(zenith, vec3f(.42, .87, 1.35), haze), rayleigh, .24);
    let lift = select(1700., max(450., frame.baked.x + 3600. - frame.eye.y), frame.baked.z > 0.);
    let cloudHit = frame.eye.xz + v.xz / max(.042, v.y) * lift - cloudDrift();
    let f = cloudField(cloudHit);
    let cover = smoothstep(.88, 1.25, f) * smoothstep(.025, .22, v.y);
    let thickCloud = smoothstep(1.04, 1.38, f);
    let silver = frame.direct.rgb * .52 * pow(mu, 6.) * (1. - .55 * thickCloud);
    let cloudCol = mix(vec3f(1.20, 1.27, 1.48), vec3f(.56, .67, .86), thickCloud * .42) + silver;
    c = mix(c, cloudCol, .88 * cover);
    // Delicate 22-degree high-altitude ice-crystal halo in cold winter air.
    let haloRing = exp(-pow((mu - .9272) / .018, 2.));
    let haloWarm = exp(-pow((mu - .9325) / .013, 2.));
    let halo = (.05 + .15 * frame.sun.w * (1. - .6 * frame.sun.w)) * smoothstep(.04, .22, frame.sun.y);
    c += (vec3f(.70, .85, 1.08) * haloRing + vec3f(.32, .17, .04) * haloWarm) * halo;
    c += vec3f(.43,.66,.83)*.43*pow(mu,7.) + vec3f(1., .86, .58) * (.35 * pow(mu, 23.) + .74 * pow(mu, 96.) + 13. * smoothstep(.99956, .99973, mu));
    return vec4f(mix(c, overcastSky(v, mu), frame.sun.w), 1);
}
