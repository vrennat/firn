struct DyeLane {
    bounds: vec4f,
    lips: array<vec4f, 3>, // lip xz, forward axis
    bands: array<vec4f, 3>, // half width, knuckle, landing end, painted approach (m)
}

struct Frame {
    vp: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f,
    sun: vec4f,
    levels: array<vec4f, 10>,
    lights: array<mat4x4f, 3>,
    baked: vec4f, // valley offset, size, reciprocal size, planar reflection enabled
    direct: vec4f,
    ambient: vec4f,
    effects: vec4f,
    grooves: vec4f,
    relief: vec4f,
    lines: array<vec4f, 5>,
    groom: vec4f,
    passes: array<vec4f, 16>,
    comb: array<vec4f, 6>,
    previous: mat4x4f,
    sky: array<vec4f, 32>,
    viewport: vec4f,
    skiContacts: array<array<vec4f,35>,2>,
    lens: vec4f,
    // x: falling snow (0..1). yz: mean wind of the run (m/s), which never changes, as the
    // drifts on the snow lie along it; w: tree line code.
    look: vec4f,
    // Point lights in camera space. Negative power for overhead floods, zero terminates.
    lamps: array<vec4f, 16>,
    head: vec4f, // lamp origin, night fraction
    beam: vec4f, // travel direction, strength
    shot: vec4f, // x: wearer hidden by lens, y: lake level from eye, z: sun through snow, w: still photo
    // Travelling gusts: along x and z (rad/m from the eye), phase, share. See `air.rs`.
    gusts: array<vec4f, 4>,
    // x: how hard it gusts, 0 to 1. y: how many times the mean wind blows in the present
    // squall or lull, gusts aside. `gust` has both. zw: from where to where the fine map
    // of the tracks fades, m from `relief.xy`.
    air: vec4f,
    // x: share of the sky behind broken cloud, y: light lost to snow and cloud in the
    // air (1/m), zw: how far the clouds have sailed (m). See `Outlook` in firn-sim.
    weather: vec4f,
    sea: vec2f, // x: top of the cloud in the valley (m), y: light lost in it (1/m), or 0
    clipCentre: vec2f, // unsnapped centre of the terrain rings, world xz
    // Straight pipe at night. Lip centre and half length, downhill and
    // along/across ray slope, shadow plane normal and signed pipe width.
    moonRim: array<vec4f, 3>,
    landing: vec4f, // centre xz, offset in metres, inverse radius squared
    sight: vec4f, // skier uv, view depth and picture height there (m), zero outside chase range
    dye: array<DyeLane, 4>,
    lineTiles: array<array<vec4u, 24>, 5>,
    lampTiles: array<vec4u, 32>,
    dyeBounds: vec4f,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(6) var bilinear: sampler;
// Random numbers in the first layer, and the sheets of relief.rs behind it.
@group(0) @binding(7) var grains: texture_2d_array<f32>;

// Four uncorrelated C1-smooth value fields in one hardware-filtered texture tap.
fn field(p: vec2f) -> vec4f {
    let f = fract(p);
    return textureSampleLevel(grains, bilinear, (floor(p) + .5 + f * f * (3. - 2. * f)) / 512., 0, 0.);
}

// Follows the long thin ground under a pixel, for the sheets of relief.rs.
@group(0) @binding(10) var along: sampler;
const DRIFT=1;
const CARVED=2;
const HOLLOW=3;
const GRAIN=4;
const CRAG=5;
const SHEET_SOFTEN = 1.4;
// Rise per metre across and along, height and patches of one sheet, `side` m wide.
// Read a little softer than the pixels are, or the finest lines crawl at speed.
fn sheet(layer: i32, side: f32, at: vec2f, dx: vec2f, dy: vec2f) -> vec4f {
    let k = SHEET_SOFTEN / side;
    return 2. * (textureSampleGrad(grains, along, at / side, layer, dx * k, dy * k) - 128. / 255.);
}
// A sheet thins out before pixels outgrow its shapes, so that it never ends at a line.
fn shown(thin: f32, gone: vec4f) -> vec4f {return 1. - smoothstep(.4 * gone, gone, vec4f(thin));}

// How many times the mean wind `frame.look.yz` blows at a point, from the camera in
// world axes. The same gusts push the skier: see `Air::at` in firn-sim. Multiply
// distances and forces by it, never a rate that is multiplied by the time.
fn gust(p: vec2f) -> f32 {
    var sum = 0.;
    for (var i = 0; i < 4; i++) {
        let w = frame.gusts[i];
        sum += w.w * sin(dot(w.xy, p) + w.z);
    }
    return frame.air.y * (1. + frame.air.x * (sum + .5 * sum * sum));
}

// Shared by the wet snow and the slush on the other side of the waterline.
// Wind changes the run-up, never the phase of a wave already on its way.
fn washHeight(w: vec2f, speed: f32) -> f32 {
    let t = frame.eye.w;
    let water = field(w * .72 - frame.look.yz * (.041 * t));
    let ripple = sin(dot(w, vec2f(2.6, 1.4)) - 4.2*t + water.x*3.);
    return (.005 + .061 * smoothstep(.4, 11., speed)) * (.6*ripple + water.y - .5);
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

// Fixed daylight bounce and sky reflections scale down in moonlight.
fn daylight() -> f32 {return mix(1.,.105,frame.head.w);}
// The same for colours that come from the sun: 1 on a clear day, and 0 behind thick cloud.
fn sunshine() -> f32 {return 1.08 * dot(frame.direct.rgb, vec3f(.3, .5, .2));}
// How far cloud has taken the shadows. Without the sun there are none: the light that
// snow throws into them would leave them paler than the ground beside. At 1 the
// shadow maps are not even drawn, see `SHADOWLESS` in render.rs.
fn veiled() -> f32 {return smoothstep(.3, .7, frame.sun.w);}

// Dust and ice in a long path through the atmosphere scatter the low
// sun. Suppress the warm component in moonlight and behind cloud.
fn rakingLight() -> f32 {
    return (1. - smoothstep(.12,.44,frame.sun.y)) * (1. - veiled())
        * (1. - frame.head.w);
}

// How much of the sun a slope takes, by the cosine between them. A curve
// that is full from 53 degrees on would leave a sunny slope without bumps.
fn sunOn(facing: f32) -> f32 {
    let wrapped = saturate((facing + .115) / 1.115);
    let full = smoothstep(.03, .82, wrapped);
    return .39 * full + .64 * wrapped;
}
// How much of the sky a slope takes: more on the side away from the sun and
// from above, so that bumps also show in shade and under cloud.
fn skyOn(n: vec3f) -> f32 {
    let bounce = dot(n, normalize(vec3f(-frame.sun.x, .85, -frame.sun.z)));
    let share = .27 + .24 * n.y + .84 * bounce;
    // A wall that faces the sun still sees half the sky and the snow at its foot. Without
    // an end the sum falls below nothing there, and shade on it turns olive.
    let k = saturate(.5 + (share - .34) / .7);
    return mix(.34, share, k) + .35 * k * (1. - k);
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

fn cloudDrift() -> vec2f {return frame.weather.zw;}

fn cloudField(xz: vec2f) -> f32 {
    // Long banks broken into smaller billows. Use exactly this projection
    // for the moving patches of light on the hill.
    let q = mat2x2f(.8,.6,-.6,.8) * xz;
    let a = field(q * vec2f(.00042, .00083));
    let b = field(q * .00185 + a.yz * 1.75 + 9.);
    return a.x + .43 * b.x + .16 * field(q * .0052 + b.wy + 3.).z;
}
// Where on `cloudField` the clouds of this weather begin.
fn cloudEdge() -> f32 {return 1.62 - 1.35 * sqrt(frame.weather.x);}

fn overcastHorizon(dir: vec3f) -> vec3f {
    let mu = saturate(dot(dir, frame.sun.xyz));
    let base = vec3f(.44, .55, .76);
    let veil = vec3f(.20, .21, .23) * (.35 * pow(mu, 4.) + .25 * pow(mu, 16.)) * (1. - .42 * frame.sun.w);
    return base + veil;
}

// The storm deck without its billows. Whatever is lost in the murk takes this colour, so
// that a mountain fades into the sky behind it.
fn overcastDeck(v: vec3f) -> vec3f {
    return mix(overcastHorizon(v), vec3f(.235, .325, .515), pow(saturate(v.y), .58));
}

fn overcastSky(v: vec3f, mu: f32) -> vec3f {
    let up = saturate(v.y);
    var deck = overcastDeck(v);
    let ceiling = frame.eye.xz + v.xz / max(.09, up + .05) * 950. - cloudDrift() * 1.45;
    let roll = field(ceiling * .0013);
    let detail = field(ceiling * .0037 + roll.yz * 1.4);
    let wave = (roll.x * .62 + detail.x * .38) - .5;
    let fade = smoothstep(.02, .26, up);
    deck *= 1. + wave * .26 * fade;
    let silver = vec3f(.42, .45, .50) * (.22 * pow(mu, 7.) + .34 * pow(mu, 38.)) * (1. - .52 * frame.sun.w) * (1. - .35 * wave);
    return deck + silver * fade;
}

// Snow falls in curtains, thickest where a gust is. How much light it takes, 1/m.
fn curtain(p: vec3f) -> f32 {
    if frame.weather.y < 2e-5 {return 0.;}
    // Keep the first two seconds of the run legible. Beyond the roll,
    // overlapping sheets of snow hide the next lift tower.
    let sheets = smoothstep(.002, .005, frame.weather.y) * smoothstep(60., 165., length(p));
    return frame.weather.y * (.45 + .55 * min(gust(p.xz), 1.7)) * (1. + 1.25 * sheets);
}
// How much of the cloud in the valley lies between its top and a height above that, in m
// of full cloud. It thins out over the last `brim` m, so that it laps at a slope.
fn seaTo(above: f32, brim: f32) -> f32 {
    return min(above, 0.) + brim * (1. - exp(-max(above, 0.) / brim));
}
// How high it stands at a place `off` m away, about 0 to 1.4. Small billows end before
// they would shimmer.
fn seaWave(w: vec2f, off: f32) -> f32 {
    let swell = field(w * .0019 - cloudDrift() * .0005);
    let roll = field(w * .0076 + swell.yz * .7 - cloudDrift() * .0021).x;
    return swell.x + .4 * mix(roll, .5, smoothstep(2500., 9000., off));
}
// The cloud that fills the valley, between the eye and `p`: `c` as it is seen through it.
fn overSea(p: vec3f, c: vec3f) -> vec3f {
    let lowest = min(frame.eye.y, frame.eye.y + p.y);
    if frame.sea.y == 0. || lowest > frame.sea.x + 250. {return c;}
    // Its waves are where one looks through its top, or they would lie on the land below.
    // Whoever is in it and looks down is under the wave overhead.
    // The two meet level with the eye: a step there would draw the horizon on the land.
    let height = frame.sea.x - frame.eye.y;
    let crossing = saturate(abs(height) / max(abs(p.y), 1.));
    let beside = 1. - smoothstep(0., .12, abs(p.y) / max(length(p), 1.));
    let through = smoothstep(0., 25., abs(height)) * select(beside, crossing, height * p.y > 0.);
    let w = p.xz * through + frame.eye.xz;
    let off = length(w - frame.eye.xz);
    let wave = seaWave(w, off);
    // Far off it is level, as a real one is at the foot of the mountains around it.
    let top = frame.sea.x + (1. - .85 * smoothstep(500., 2200., off)) * (wave - .7) * 105.;
    // Viewed from above, unresolved billows at the foot of distant peaks
    // spread the fringe vertically. Keep the local bank thin on the way in.
    let brim = 8. + 24. * smoothstep(900., 4800., off)
        * smoothstep(60., 300., frame.eye.y - frame.sea.x);
    let rise = max(abs(p.y), 1.);
    let share = (seaTo(lowest + rise - top, brim) - seaTo(lowest - top, brim)) / rise;
    // From inside, its light goes grey together with the rest: see `under` in render.rs.
    let above = smoothstep(-170., 0., frame.eye.y - frame.sea.x);
    let opacity = (1. - exp(-share * length(p) * frame.sea.y))
        * (1. - smoothstep(150., 250., lowest - frame.sea.x));
    let grey = mix(overcastDeck(normalize(p)), vec3f(.011, .019, .036), frame.head.w);
    if above == 0. {return mix(c, grey, opacity);}

    // Light the folds from the sunward side. Break up the broad rolls
    // where they are close enough to see, without moving the cloud top.
    let lee = wave - seaWave(w + frame.sun.xz * 110., off);
    let tuft = field(w * .032 + 1.4 * vec2f(wave, lee) - .009 * cloudDrift()).y;
    let detail = (tuft - .5) * (1. - smoothstep(1600., 5700., off));
    let lit = saturate(.52 + .20 * (wave - .7) + .41 * lee + .10 * detail);
    let white = mix(frame.direct.rgb, vec3f(dot(frame.direct.rgb, vec3f(.3, .5, .2))), .6);
    let sunny = frame.ambient.rgb + white * lit;
    // The air over the cloud softens the sunlit rolls with distance.
    let haze = smoothstep(1100., 9900., off);
    let cloud = mix(grey, sunny, above * (1. - .68 * haze));
    return mix(c, cloud, opacity);
}

// A downward ray can miss the last ridge. Continue the same bank behind
// it, fading out towards the true horizon instead of tracing the mesh.
fn valleySky(v: vec3f, clear: vec3f) -> vec3f {
    let height = frame.eye.y - frame.sea.x;
    if frame.sea.y == 0. || height <= 0. || v.y >= 0. {return clear;}
    // Project below the top so the ray crosses the whole sunlit fringe.
    let reach = (height + 190.) / max(-v.y, .001);
    if reach >= 24000. {return clear;}
    let blend = smoothstep(0., 80., height) * (1. - smoothstep(10000., 24000., reach));
    return mix(clear, overSea(v * reach, clear), blend);
}
// Under cloud the air between joins the directional snow-blink horizon of the storm deck.
fn murkDir(mist: vec3f, dir: vec3f) -> vec3f {
    let night = mix(mist * vec3f(.042,.06,.088), vec3f(.011,.019,.036), frame.sun.w);
    let day = mix(mist, overcastDeck(dir), smoothstep(0., .7, frame.sun.w));
    return mix(day, night, frame.head.w);
}

// A wide neutral spill and a longer central throw. Match the light to the
// skier in world space in all cameras, including when looking back uphill.
fn headLight(p:vec3f,n:vec3f)->vec3f{
    let delta=p-frame.head.xyz;
    let d2=dot(delta,delta);
    let along=dot(delta,frame.beam.xyz);
    if along<.1 || d2>3600. {return vec3f(0.);}
    let inv=inverseSqrt(max(d2,.01));
    let forward=along*inv;
    let wrap=saturate(.30-.73*dot(n,delta*inv));
    let spot=.40*smoothstep(.10,.92,forward)+.30*smoothstep(.72,.98,forward)+.72*smoothstep(.925,.999,forward);
    let gain=frame.beam.w*spot*wrap*(1.-smoothstep(28.,60.,d2*inv))/(1.+.0018*d2);
    return vec3f(1.,.961,.868)*gain;
}

fn warmLamps(p: vec3f, n: vec3f, gloss: f32) -> vec3f {
    var total = vec3f(0.);
    if frame.beam.w > 0. {
        total = headLight(p,n);
    }
    if frame.lamps[0].w == 0. {
        return total;
    }
    let bin = vec3u(clamp(p * .08 + 16., vec3f(0.), vec3f(31.)));
    var lights = frame.lampTiles[bin.x].x & frame.lampTiles[bin.y].y & frame.lampTiles[bin.z].z;
    let away = length(p);
    let v = -p / max(away,.01);
    while lights != 0u {
        let i = firstTrailingBit(lights);
        lights &= lights - 1u;
        let lamp = frame.lamps[i];
        let flood = lamp.w<0.;
        let reach = select(11.+13.*lamp.w,48.,flood);
        // They come by distance: the rest are out of reach too.
        if length(lamp.xyz) - 48. > away {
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
        if flood {
            let cone = smoothstep(-.22,.33,l.y)*(1.-smoothstep(24.,48.,dist));
            let diffuse = saturate((dot(n,l)+.24)/1.24);
            let sheen = pow(saturate(dot(n,normalize(l+v))),36.)*saturate(gloss);
            total += vec3f(1.,.816,.587)*(-lamp.w*1.68)*cone*(diffuse+.19*sheen)/(1.+.0018*d2);
            continue;
        }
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

fn outsideMap(w:vec2f)->f32{
    let edge=abs(w-.5*frame.baked.y)-.5*frame.baked.y;
    return max(edge.x,edge.y);
}
// Beyond the map only the range knows the horizon. Bring both skirts
// in together across the apron, starting no closer than 1254/1.4 m
// for the snow. This leaves the next ring (768 m) fully covered.
fn rangeRadius(w:vec2f)->f32{
    let d=abs(w-frame.eye.xz);
    let apron=select(0.,smoothstep(0.,150.,outsideMap(w)),frame.baked.z>0.);
    return max(d.x,d.y)*(1.+.4*apron);
}

// Shadow of the land, forest, pistes and baked sky-view factor inside a mountain map.
fn terrainMap4(p:vec3f)->vec4f{
    let uv=(p.xz+frame.eye.xz)*frame.baked.zz;
    if any(uv<vec2f(0)) || any(uv>vec2f(1.)) || frame.baked.z==0. {return vec4f(0.,0.,0.,1.);}
    let dims=vec2i(textureDimensions(horizon));
    let xy=uv*vec2f(dims-1);
    let i=min(vec2i(floor(xy)),dims-2);
    let t=xy-vec2f(i);
    let a=mix(textureLoad(horizon,i,0),textureLoad(horizon,i+vec2i(1,0),0),t.x);
    let b=mix(textureLoad(horizon,i+vec2i(0,1),0),textureLoad(horizon,i+1,0),t.x);
    return mix(a,b,t.y);
}
// Keep the last shadow and sky samples, but leave the trees and
// pistes on their own side of the boundary.
fn rimLand(w:vec3f)->vec4f{
    let at=clamp(w.xz,vec2f(.01),vec2f(frame.baked.y-.01));
    let rim=terrainMap4(vec3f(at.x,w.y,at.y)-frame.eye.xyz);
    return vec4f(rim.x,0.,0.,rim.w);
}
fn terrainMap(p:vec3f)->vec3f{
    return terrainMap4(p).xyz;
}
fn terrainSky(p:vec3f)->f32{return skyPast(terrainMap4(p));}
// Sun that a curved wall gets past the walls around it. The wide shadow map is
// too coarse for their long straight edges, and they are not in it. Everything
// else leaves this at 1.
var<private> pastWalls: f32 = 1.;
fn terrainLight(p:vec3f)->f32{
    if veiled()==1. {return 1.;}
    return sunPast(p,terrainMap4(p));
}
// How much of the sky and of the sun gets past the mountain, and the sun past the
// clouds, for those who have the `terrainMap4` of a point.
fn skyPast(land:vec4f)->f32{return mix(.48,1.03,land.w);}
fn sunPast(p:vec3f,land:vec4f)->f32{return mix((1.-land.x)*cloudShade(p),1.,veiled());}
// 1 where no tree grows on the mountain, so none do around it either.
fn bareLand()->f32{return select(0.,step(.99,frame.look.w),frame.baked.z>0. && frame.look.w>=0.);}
// How much higher trees grow here than the heights below are made for, m.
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
    let edge=cloudEdge();
    return 1.-.8*(1.-frame.sun.w)*smoothstep(edge-.02,edge+.24,cloudField(hit));
}

// A face of rock as its beds, joints and gullies shape it.
struct Crag {
    n: vec3f,
    // How far it sticks out, and the colour of the bed, about 0.
    high: f32,
    tone: f32,
    // How much of its shape changes from one pixel to the next.
    busy: f32,
}

// Height above the bedding plane, in metres. Both projections of the
// wall and the blocks at its foot meet at the same tilted seams.
const BED = vec3f(-.24, 1., .51);

fn crag(w: vec3f, n: vec3f, dx: vec3f, dy: vec3f) -> Crag {
    const SIDES = array<f32, 4>(1370., 213., 46., 6.7);
    const STEEP = array<f32, 4>(.60, 1.32, .72, .32);
    const TONES = array<f32, 4>(.34, .77, .44, .20);
    let up = dot(w, BED);
    let ux = dot(dx, BED);
    let uy = dot(dy, BED);
    let thin = min(length(dx), length(dy));
    // Which way each plane faces keeps the scale in metres round a couloir.
    let k = smoothstep(.42, .58, n.z * n.z / max(n.x * n.x + n.z * n.z, .0001));
    let seen = shown(thin, vec4f(70., 9., 1.35, .18));
    var bold = 1.;
    var rise = vec3f(0.);
    var out = Crag(n, 0., 0., 0.);
    for (var i = 0; i < 4; i++) {
        let much = seen[i] * bold;
        if much <= 0. {continue;}
        var s = vec4f(0.);
        if k > 0. {
            let c = sheet(CRAG, SIDES[i], vec2f(w.x, up), vec2f(dx.x, ux), vec2f(dy.x, uy));
            rise += much * k * STEEP[i] * vec3f(c.x, c.y, 0.);
            s += k * c;
        }
        if k < 1. {
            let c = sheet(CRAG, SIDES[i], vec2f(w.z + 311., up), vec2f(dx.z, ux), vec2f(dy.z, uy));
            rise += much * (1. - k) * STEEP[i] * vec3f(0., c.y, c.x);
            s += (1. - k) * c;
        }
        out.high += much * TONES[i] * s.z;
        out.busy += much * STEEP[i] * min(1., 50. * thin / SIDES[i]);
        out.tone += seen[i] * TONES[i] * s.w;
        // Rock is rough where a whole wall stands out, and smoother between.
        if i == 0 {bold = clamp(1. + .65 * seen.x * s.z, .68, 1.32);}
    }
    out.n = normalize(n - rise + n * dot(n, rise));
    return out;
}

// What the sun and the sky leave of the colour of the rock.
fn stone(c: Crag) -> vec3f {
    let warm = saturate(.44 + .48 * c.tone);
    return mix(vec3f(.040, .052, .070), vec3f(.225, .205, .185), warm) * clamp(.91 + .72 * c.tone + .27 * c.high, .19, 1.36);
}

// How much rock a hill shows where it is this steep, 0 to 1. It begins where the snow of the
// simulation is nearly gone, at about 62 degrees, and all of it is bare from 66 (`BARE` in
// `maps.rs`): what looks like rock has to be rock underfoot. Near and far have to agree, or
// crags would melt away as a skier comes up to them.
fn steep(up: f32) -> f32 {return 1. - smoothstep(.40, .48, up);}

// What rock is left in view of a face that can show `rock` of it.
fn bared(c: Crag, n: vec3f, rock: f32, blown: f32) -> f32 {
    // Break the snow line around ribs and hollows. A joint in a
    // fully exposed wall can only hold snow if it has a ledge.
    let edge = rock * (1. + 1.45 * c.high * (1. - rock));
    return smoothstep(.08, .89, edge) * (1. - held(c, n, blown));
}

// How much snow holds on a face, 0 to 1: all of it where it is flat enough, and
// further up only on the ledges and in the gullies. `n` is the face without its rock,
// and `blown` how much less stays where the wind has a whole range to itself.
fn held(c: Crag, n: vec3f, blown: f32) -> f32 {
    let lies = .39 * n.y + .61 * c.n.y - .02 * c.high - blown;
    // Beds only a few pixels high would jump between snow and rock at every step.
    let edge = .045 + .05 * c.busy;
    return smoothstep(.56 - edge, .56 + edge, lies);
}

// The land beyond the reach of the snow under foot.
fn alpineFace(w:vec3f,n:vec3f,lit:f32,snow:vec3f,rock:f32,blown:f32,dx:vec3f,dy:vec3f)->vec3f{
    if rock<=0. || n.y>.89 {return snow;}
    let c=crag(w,n,dx,dy);
    let facing=saturate(dot(c.n,frame.sun.xyz));
    let bounce=frame.ambient.rgb*(.94+.65*c.n.y);
    let key=frame.direct.rgb*lit*(.10+1.02*facing);
    // Snow on a rough face takes the light of the rock below it.
    let soft=1.+rock*(.55*lit*(facing-saturate(dot(n,frame.sun.xyz)))+.10*c.high);
    let face=mix(snow*soft,stone(c)*(bounce+key),bared(c,n,rock,blown));
    return mix(face,snow,smoothstep(.81,.89,n.y));
}

// At the foot of the valley the snow is scoured off broad shelves
// of lake ice. Give the long cracks their own coordinate system so
// the wind can cross them. Everything is anchored to the shore.
fn lakeSurface(view:vec3f, w:vec2f, bank:f32, channel:f32, clumps:f32, tuft:f32, base:vec3f)->vec3f{
    let axis=mat2x2f(.96,.28,-.28,.96)*w;
    let warp=field(axis*.014);
    let scud=field(axis*vec2f(.008,.046)+warp.xy*1.14);
    let shear=field(w*vec2f(.067,.017)+warp.zw*.53);
    let breakLine=abs(shear.z-.5+.16*(warp.w-.5));
    let crack=1.-smoothstep(.001,.036,breakLine);
    let shelf=bank+31.*(warp.y-.5)+13.*(scud.x-.5);
    let margin=smoothstep(-76.,-3.,shelf);
    let drift=.39*warp.w+.31*scud.y+.23*clumps+.07*tuft+.36*margin;
    let white=smoothstep(.43,.78,drift);
    // A blue-green bed below dense clear ice, then the alpine sky and
    // sun on top. The long, rough snow streaks lose their reflections.
    let thickness=.75+1.9*(1.-margin)+.51*warp.x;
    let absorbed=vec3f(.040,.116,.139)+vec3f(.30,.33,.36)*exp(-thickness*vec3f(1.7,.87,.58));
    let normal=normalize(vec3f(.071*(shear.y-.5),1.,.051*(scud.z-.5)));
    let ray=reflect(view,normal);
    let fresnel=.018+.76*pow(1.-saturate(-dot(view,normal)),5.);
    let sheen=envReflect(ray,.14+.35*white);
    let sparkle=pow(saturate(dot(ray,frame.sun.xyz)),326.)*(.12+.39*tuft);
    let sky=frame.ambient.rgb*.83+frame.direct.rgb*(.13+.61*max(0.,frame.sun.y));
    let bare=mix(absorbed*(sky+.15*daylight()),sheen,fresnel)+frame.direct.rgb*sparkle;
    let snow=base*(.86+.18*scud.y+.08*tuft);
    let seam=crack*(.25+.48*shear.x)*(1.-white);
    let ice=mix(bare,snow,saturate(.095+.62*white+.68*margin+seam*.13));
    if frame.baked.y!=5376. {return ice;}
    // Water reflects the forest on the far bank. Height on the reflected
    // ray separates the broken fringe of trees from the sky overhead.
    let breeze=smoothstep(1.,13.,length(frame.look.yz));
    let chop=field(w*vec2f(.036,.078)+1.7*warp.xy+.58*scud.xy);
    let riffle=smoothstep(.35,.76,.38*scud.y+.32*warp.w+.30*chop.z);
    let windward=(.40+.60*breeze)*riffle;
    let shore=max(0.,-shelf+36.*(warp.z-.5));
    let high=shore*max(.06,ray.y+.18*(chop.x-.5))/max(.18,abs(view.z));
    let fringe=10.+29.*scud.z+18.*chop.w+10.*tuft;
    let trees=smoothstep(0.,68.,channel*view.z)*(1.-smoothstep(.53*fringe,fringe,high));
    let shoal=1.-smoothstep(8.,60.+88.*scud.x,shore);
    let bed=mix(vec3f(.002,.048,.124),vec3f(.008,.267,.285),shoal*(1.-.80*trees)*(.52+.48*warp.w));
    let light=mix(sky,base,.58)+.16*daylight();
    let reflection=mix(sheen,vec3f(.017,.044,.062)*light,.94*trees);
    let crests=smoothstep(.45,.82,.61*chop.y+.39*shear.z);
    let scatter=saturate(fresnel*(.57+.64*chop.x)+windward*(.045+.31*crests));
    let water=mix(bed*light*(1.-.36*trees),reflection,scatter)+frame.direct.rgb*sparkle*.25;
    let floe=smoothstep(-26.,-3.,shelf+29.*(clumps-.5)+14.*(shear.x-.5))*smoothstep(.33,.82,warp.x);
    return mix(water,ice,floe*.72);
}

fn rangeAir(p:vec3f,base:vec3f,n:vec3f,land:vec3f)->vec3f{
    let d=length(p);
    let w=p+frame.eye.xyz;
    // Heights over the foot of a mountain at zero. This one lies `baked.x` higher.
    let altitude=w.y-frame.baked.x-treeRise();
    let size=frame.baked.y;
    // Rotate every octave so clearings have no shared grid axes.
    let q=mat2x2f(.8,.6,-.6,.8)*w.xz;
    let macroField=field(q*.0026).x;
    var c=base;
    if altitude<2470. && d>385. {
        let distant=smoothstep(720.,2300.,d);
        // Blend the samples, not their coordinates. The latter made trees
        // and the shoreline swim sideways as the camera passed them.
        let tuft=mix(field(w.xz*.183).x,field(q*.075).x,distant);
        let edge=max(abs(w.x-size*.5),abs(w.z-size*.5))-size*.5;
        // Around the mountain avalanches keep chutes free from the tops down.
        // The forest closes over everything else.
        let wild=smoothstep(-150.,200.,edge);
        let chutes=field(w.xz*vec2f(.0117,.0019)+2.6*macroField).y;
        let clumps=field(w.xz*.008+macroField).z;
        let detailTap=field(q*.021);
        let stands=macroField*mix(.48,.24,wild)+.34*mix(clumps,chutes,wild)+.13*detailTap.x+.05*tuft;
        let habitat=mix(land.y,1.35,wild);
        // Half coverage follows the actual trail edge. Keep the opening
        // independent of the changing footprint of the tree detail.
        let piste=1.-smoothstep(.35,.65,land.z);
        let density=stands+.19*habitat+.13*n.y+.095*n.x;
        let limit=1.-smoothstep(2010.,2350.,altitude+230.*(macroField-.5)+tuft*65.);
        let treeSlope=smoothstep(.58,.89,n.y+.09*(tuft-.5));
        let underbrush=density-.14*wild*(1.-detailTap.z);
        let forest=limit*smoothstep(.53,.67,underbrush)*piste*(1.-bareLand())*smoothstep(385.,780.,d)*treeSlope;
        let aspect=saturate(dot(n,frame.sun.xyz));
        let snow=.008+.073*tuft*tuft+.041*detailTap.y;
        let grove=mix(vec3f(.012,.049,.063),vec3f(.042,.094,.071),clumps);
        let tips=field(q*.174+clumps*.48);
        let crown=smoothstep(.45,.94,.66*tips.x+.34*tuft);
        let needles=(grove+snow*vec3f(.68,.84,1.))*(.44+aspect*.80)*(.56+.58*tips.y);
        let canopy=needles+base*(.012+.064*crown);
        let fill=mix(vec3f(1.),vec3f(.058,.089,.16),frame.head.w);
        c=mix(c,canopy*fill,forest);
        let north=size==5376. && w.z< -300. && w.z> -1450.;
        if (north || w.z>size+90.) && frame.baked.z>0. {
            var bank:f32;
            var channel:f32;
            var end=1.;
            if north {
                let x=w.x-3330.;
                channel=w.z+865.-62.*sin(x*.0042)-25.*sin(x*.0097);
                // Recess the inlets into the flat bed, clear of the fringe trees.
                bank=abs(channel)+x*x/3130.-424.+110.*smoothstep(.42,.85,macroField)
                    +65.*clumps+39.*detailTap.z+34.*(detailTap.y-.35)+8.*(tips.y-.5);
            } else {
                let x=w.x-size*.5+120.;
                channel=w.z-size-610.-148.*sin(x*.003)-54.*sin(x*.0067);
                bank=abs(channel)-33.-230.*smoothstep(0.,1.,1.-abs(x/1720.));
                bank+=103.*(stands-.5)+55.*(detailTap.z-.5)+11.*(tuft-.5);
                end=1.-smoothstep(1580.,1700.,abs(x));
            }
            if bank < 8. && end>0. {
                let lake=lakeSurface(p/d,w.xz,bank,channel,clumps,tuft,base);
                c=mix(c,lake,(1.-smoothstep(-3.,8.,bank))*smoothstep(385.,740.,d)*end);
            }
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
    let blue=mix(vec3f(.083,.204,.406),vec3f(.44,.68,.94),smoothstep(2800.,24000.,d));
    let low=rakingLight();
    let sky=mix(blue,vec3f(.34,.567,.854),valley*.71);
    let mist=sky*mix(vec3f(1.),vec3f(1.14,.91,.82),low*scatter)
        +mix(vec3f(.55,.42,.26),vec3f(.89,.49,.21),low)*scatter;
    let thick=(.23+valley*.41)*smoothstep(0.,4000.,d)+valley*.39*smoothstep(2000.,12000.,d);
    // Put the extra air beyond the ski area. A run on the opposite side
    // of the valley stays clear even when it is far from the camera.
    let outer=abs(w.xz-.5*frame.baked.y)-.5*frame.baked.y;
    let away=select(0.,smoothstep(260.,3050.,max(outer.x,outer.y)),frame.baked.z>0.);
    // Looking down from a clear ridge, keep the runs between the trees
    // legible. Let the colder air collect lower down, beyond that ridge.
    let clear=select(0.,(1.-away)*(1.-frame.sun.w)*smoothstep(240.,900.,-p.y),frame.baked.z>0.);
    var depth=(.000049*d+thick*.36)*(1.-.30*clear);
    var deep=mist*mix(vec3f(1.),vec3f(.62,.76,.93),1.-scatter);
    if frame.baked.z>0. && altitude<1900. && d>1400. {
        let swell=field(w.xz*.0014-cloudDrift()*.00018).y;
        let pool=(1.-smoothstep(1580.,1900.,altitude+macroField*90.+swell*85.))
            *smoothstep(1400.,4000.,d)*(1.-frame.sun.w*.85);
        depth+=pool*.22;
        let topLit=frame.ambient.rgb*1.12+frame.direct.rgb*(.26+.22*scatter);
        deep=mix(deep,topLit,pool*.26);
    }
    let optical=depth*frame.ambient.w/.00043+d*curtain(p)+.63*away;
    return overSea(p,mix(c,murkDir(deep,dir),1.-exp(-optical)));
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
// Where four texels each tell best whether all of these see the same, found by trying edges,
// strips and spots of light at random.
const AROUND = array<vec2f, 5>(
    vec2f(-.56, -.51),
    vec2f(.41, -.47),
    vec2f(.32, .33),
    vec2f(-.15, .78),
    vec2f(-.39, .01)
);

// Compare a small receiver footprint at contact. Widen only where
// the blocker lies several metres above the receiving surface.
fn sunlight(p: vec3f, n: vec3f) -> f32 {return softSunlight(p,n,0.);}
// Light seeps through the lip of a powder trench. `soft` blurs its edge by
// about the 5 cm the walls themselves are good for.
fn softSunlight(p: vec3f, n: vec3f, soft: f32) -> f32 {return sunThrough(p,n,soft,terrainLight(p));}
// Blockers higher above the slope cast softer shadows.
fn shadowSpread(i: i32, uv: vec2f, texels: vec2f, deep: f32, z: f32) -> f32 {
    let near=i==0;
    let wide=select(1.6,2.4,near);
    let hi=vec2i(texels)-1;
    var bSum=0.;
    var bCnt=0.;
    for(var k=0;k<4;k++){
        let b=textureLoad(shadows,clamp(vec2i(uv*texels+POISSON8[k*2]*wide),vec2i(0),hi),i,0);
        if b>z {
            bSum+=b-deep;
            bCnt+=1.;
        }
    }
    if bCnt>0. {return smoothstep(0.,select(.018,.003,near),bSum/bCnt);}
    return 0.;
}

// The four gathers test for full light or shade and supply every texel
// of the filter. Spacing taps farther apart would split thin shadows.
fn closeShadow(uv: vec2f, texels: vec2f, deep: f32, z: f32, soft: f32) -> f32 {
    let q=uv*texels-.5;
    let lo=floor(q)/texels;
    let hi=(floor(q)+2.)/texels;
    let tl=textureGatherCompare(shadows,comparison,lo,0,z);
    let tr=textureGatherCompare(shadows,comparison,vec2f(hi.x,lo.y),0,z);
    let bl=textureGatherCompare(shadows,comparison,vec2f(lo.x,hi.y),0,z);
    let br=textureGatherCompare(shadows,comparison,hi,0,z);
    let open=dot(tl+tr+bl+br,vec4f(1.));
    if open==0. || open==16. {return open/16.;}

    // A 1:2:1 tent at contact. Spread the weight to its neighbours as
    // the blocker recedes or the shadow falls into deep powder.
    let peak=2.-saturate(.78*shadowSpread(0,uv,texels,deep,z)+soft);
    // Shift the kernel between adjacent texel centres, one axis at a time.
    let w=vec4f(1.,peak,1.,0.)/(peak+2.);
    let x=mix(w,w.wxyz,fract(q.x));
    let y=mix(w,w.wxyz,fract(q.y));
    // Gather order is bottom left, bottom right, top right, top left.
    return dot(tl*x.xyyx+tr*x.zwwz,y.yyxx)+dot(bl*x.xyyx+br*x.zwwz,y.wwzz);
}

// How much sun shadow map `i` lets through at `uv` to a point `deep` in it.
fn sunInMap(i: i32, uv: vec2f, deep: f32, soft: f32) -> f32 {
    let near=i==0;
    let mid=i==1;
    let z=deep+select(select(.00090,.00042,mid),.000027,near);
    let medium=frame.effects.w>.5;
    if medium && !near {return textureSampleCompareLevel(shadows,comparison,uv,i,z);}
    let texels=vec2f(textureDimensions(shadows));
    if near && !medium {return closeShadow(uv,texels,deep,z,soft);}
    // How far around it looks at least, and how much farther where the edge is soft.
    let least=select(select(.85,.95,mid),1.25+1.1*soft,near);
    let more=select(1.05,1.45,near);
    var penumbra=0.;
    if near || mid {
        // Most points lie all in the sun or all in the shade, and 20 texels tell. They lie as
        // far around as any look below: from nearer ones a soft edge would end in a step.
        var open=0.;
        for(var k=0;k<5;k++){
            open+=dot(textureGatherCompare(shadows,comparison,uv+AROUND[k]*(least+more)/texels,i,z),vec4f(1.));
        }
        if open==0. || open==20. {return open/20.;}
        penumbra=shadowSpread(i,uv,texels,deep,z);
    }
    let r=(least+penumbra*more)/texels;
    let taps=select(4,8,!medium && mid);
    var tap=0.;
    for(var k=0;k<8;k+=8/taps){tap+=textureSampleCompareLevel(shadows,comparison,uv+POISSON8[k]*r,i,z);}
    return tap/f32(taps);
}
// The same where `baked` of the sun gets past the mountain and the clouds.
fn sunThrough(p: vec3f, n: vec3f, soft: f32, baked: f32) -> f32 {
    let veil=veiled();
    if veil==1. {return 1.;}
    // In the shade of the mountain no nearer shadow can show.
    if baked<=0. {return 0.;}
    let ndl=saturate(dot(n,frame.sun.xyz));
    let slopeScale=.45+.85*(1.-ndl*ndl);
    // A point of the two wider maps covers much height where the sun only grazes the snow,
    // which would draw the steps between points as stripes.
    let grazing=1.+1.1*(1.-smoothstep(.05,.3,ndl));
    var illumination=0.;
    var remaining=1.;
    for(var i=0;i<3;i++){
        let nOff=select(select(.24,.085,i==1)*grazing,.009,i==0)*slopeScale;
        let q=frame.lights[i]*vec4f(p+n*nOff,1.);
        let edge=max(abs(q.x),abs(q.y));
        if edge>=.99 || q.z<=0. || q.z>=1. {continue;}
        let weight=remaining*(1.-smoothstep(.80,.99,edge));
        illumination+=weight*sunInMap(i,q.xy*vec2f(.5,-.5)+.5,q.z,soft)*select(pastWalls,1.,i==0);
        remaining-=weight;
        if remaining<=0. {break;}
    }
    return mix(illumination+remaining*pastWalls,1.,veil)*baked;
}

fn lakeLight() -> vec3f {return vec3f(.006, .136, .19) * daylight();}

fn air(p: vec3f, col: vec3f) -> vec3f {
    let d = length(p);
    // At the surface the near plane can cut the lake away entirely.
    // Attenuate the submerged path to the bed and the wearer's limbs.
    if frame.shot.y > -.55 && p.y < frame.shot.y {
        let path = d * saturate((frame.shot.y - p.y) / max(.001, -p.y));
        let clarity = exp(-path * vec3f(1.85, .88, .61));
        return mix(col, mix(lakeLight(), col, clarity), smoothstep(-.55, -.18, frame.shot.y));
    }
    let dir = p / max(d, 1e-4);
    let forward = saturate(dot(dir, frame.sun.xyz));
    let mist = vec3f(.39, .635, 1.) + (vec3f(.94, .58, .26)
        + rakingLight()*vec3f(.27,.07,-.095)) * pow(forward, 9.);
    // As thin as `farAir`, which takes over from 180 to 510 m. Thicker, it would leave a
    // tree at 250 m paler than those behind it.
    let optical = d * (.16 * frame.ambient.w * exp(clamp(-p.y * .002, -1., .6)) + curtain(p));
    return overSea(p, mix(col, murkDir(mist, dir), 1. - exp(-optical)));
}

struct Screen {
    @builtin(position) pos: vec4f,
    @location(0) at: vec2f
}

@vertex fn dome(@builtin(vertex_index) i: u32) -> Screen {
    let xy = vec2f(f32(i&1u) * 4. - 1., f32(i>>1u) * 4. - 1.);
    return Screen(vec4f(xy, 0., 1.), xy);
}

// Stereographic coordinates keep the stars fixed to the sky with no seam
// above the skier. Spread each pin over at least one output pixel.
fn starlight(v:vec3f,mu:f32,veil:f32,cover:f32,rim:f32)->vec3f{
    let uv = 212.*v.xz/max(.5,1.+v.y);
    let random = field(floor(uv));
    let delta = fract(uv)-(.19+.62*random.xy);
    let radius = clamp(166.*frame.viewport.w,.047,.26);
    let pin = (1.-smoothstep(.0,radius,length(delta)))*smoothstep(.925,1.,random.z);
    let star = mix(vec3f(.60,.76,1.),vec3f(1.,.84,.63),random.w);
    let haze = exp(-max(v.y,0.)*6.);
    var light = mix(vec3f(.0009,.0028,.011),vec3f(.031,.061,.123),haze);
    light += star*pin*smoothstep(.055,.37,v.y)*(.66-.51*veil);
    let moon = smoothstep(.999955,.999981,mu);
    light += vec3f(.68,.82,1.)*(moon*3.8+.24*pow(mu,1352.)+.068*pow(mu,36.));
    let cloud = vec3f(.026,.047,.089)*(.28+rim+.92*pow(mu,12.));
    light = mix(light,cloud,.94*cover+.05*veil);
    let overcast = vec3f(.010,.018,.036)*(.60+.4*haze+.25*rim);
    return mix(light,overcast,frame.sun.w);
}

@fragment fn sky(s: Screen) -> @location(0) vec4f {
    let v = normalize(lookAlong(s.at));
    let mu = saturate(dot(v, frame.sun.xyz));
    let haze = exp(-max(v.y, 0.) * 8.4);
    let zenith = vec3f(.022, .087, .219);
    let u = 31. * sqrt(saturate(v.y));
    let idx = min(30u, u32(u));
    let scatter = mix(frame.sky[idx].xyz, frame.sky[idx + 1u].xyz, u - f32(idx));
    let rayleigh = scatter * (.75 + .75 * mu * mu) * vec3f(.36, .81, 2.6);
    let low = rakingLight();
    let horizon = mix(vec3f(.58,.81,1.06),vec3f(1.18,.66,.17),low*(.27+.73*mu*mu));
    var c = mix(mix(zenith, horizon, haze), rayleigh, .16);
    let lift = select(1700., max(450., frame.baked.x + 3600. - frame.eye.y), frame.baked.z > 0.);
    let cloudHit = frame.eye.xz + v.xz / max(.042, v.y) * lift - cloudDrift();
    // A high, wind-stretched veil above the closer cumulus deck. Sample
    // toward the sun to put the light on the up-sun edge of each bank.
    let high = cloudHit + v.xz * 1200. / max(.08, v.y) - .4*cloudDrift();
    let stream = mat2x2f(.6,-.8,.8,.6) * high;
    let hazeField = field(stream * vec2f(.00033,.00065));
    let cirrus = field(stream * vec2f(.0012,.0031) + hazeField.yz * 1.3);
    let veil = smoothstep(.85,1.29,hazeField.x+.44*cirrus.y) * smoothstep(.09,.28,v.y);
    c = mix(c,vec3f(.70,.85,1.08),.13*veil);
    // Long shadows between the horizontal streaks above the sun.
    let threads = field(stream * vec2f(.00084,.0027) + .42 * cirrus.xy);
    let streak = smoothstep(.44, .87, .52 * hazeField.x + .26 * threads.z + .22 * cirrus.y);
    let grazed = low * smoothstep(.055,.19,v.y) * (1. - smoothstep(.24,.52,v.y));
    c = mix(c, frame.direct.rgb * (.38 + .56 * mu) + vec3f(.09,.10,.14),
        .34 * streak * grazed);
    let billow = field(cloudHit * .011);
    // The sight line grazes a sunlit upper layer above the darker base.
    // Its offset grows toward the horizon, giving the banks some depth.
    let capHit = cloudHit + v.xz * 340. / max(.105,v.y);
    let cap = cloudField(capHit + 84.*(billow.xy-.5)) + .1*(field(capHit*.0083).z-.5);
    let base = cloudField(cloudHit) + .088 * (billow.z - .5);
    // Resolve the illuminated scallops on the bank, then its smaller
    // fraying edges. The ice crystals share the bank's speed. Distant
    // wisps lose contrast as their projection thins toward the horizon.
    let fine = smoothstep(.12, .57, v.y);
    let fold = field(cloudHit * .028 + 1.53 * billow.yz);
    let curl = field(cloudHit * .077 + 1.2 * fold.xy);
    let edge = cloudEdge();
    let bank = max(base, cap-.105);
    let shade = cloudField(cloudHit + 290. * frame.sun.xz);
    let back = field((cloudHit + 24. * frame.sun.xz) * .028 + 1.53 * billow.yz);
    let sunny = smoothstep(-.09,.18,bank-shade+.24*(fold.x-back.x));
    let crisp = sunny * smoothstep(edge, edge+.13, bank);
    let wisp = field(cloudHit * .21 + .86 * curl.xy);
    let tuft = .092 * (fold.x - .5) + fine * (.048 * (curl.z - .5) + .0125 * crisp * (wisp.y - .5));
    let f = bank + tuft;
    let cover = smoothstep(edge + .017, edge + .243 - .028 * crisp, f) * smoothstep(.075, .31, v.y);
    let crown = smoothstep(-.06,.18,cap-base);
    let rim = saturate(.26 + 1.63*(f-shade) + .35*(fold.x-back.x) + .35*crown
        + .29*(billow.x-.5) + .20*fine*(curl.z-.5));
    // A distant ridge and the sky behind it share the same storm colour.
    let storm = smoothstep(.002, .005, frame.weather.y) * smoothstep(.55, .8, frame.sun.w);
    var stars = vec3f(0.);
    if frame.head.w > 0. {
        stars = mix(starlight(v,mu,veil,cover,rim), vec3f(.011,.019,.036), storm);
        if frame.head.w >= 1. {return vec4f(valleySky(v, stars),1.);}
    }
    let thickCloud = smoothstep(edge+.04,edge+.41,f);
    let silver = frame.direct.rgb * .35 * pow(mu, 6.) * (1. - .74 * thickCloud);
    let cloudCol = vec3f(.26,.36,.54) + frame.direct.rgb*(.12+.79*rim-.09*thickCloud) + silver;
    c = mix(c, cloudCol, .91 * cover);
    // Delicate 22-degree high-altitude ice-crystal halo in cold winter air.
    let haloRing = exp(-pow(abs(mu - .9272) / .018, 2.));
    let haloWarm = exp(-pow(abs(mu - .9325) / .013, 2.));
    let halo = (.05 + .15 * frame.sun.w * (1. - .6 * frame.sun.w)) * smoothstep(.04, .22, frame.sun.y);
    c += (vec3f(.70, .85, 1.08) * haloRing + vec3f(.32, .17, .04) * haloWarm) * halo;
    // A cloud that takes the sun off the snow also hides it, and in murk it is a pale
    // coin first and then gone.
    // About half a degree across. Keep the optical aureole separate,
    // so its broad warmth survives even when the disc slips behind a peak.
    let disc = 13. * smoothstep(.999981, .999994, mu) * (1. - .93 * cover) * (1. - frame.sun.w) * (1. - frame.sun.w);
    let aerosol=mix(vec3f(1.,.89,.71),vec3f(1.51,.83,.15),low);
    let haloLight=.32*pow(mu,14.)+.68*pow(mu,89.)+1.95*pow(mu,1610.);
    c += vec3f(.43,.66,.83)*.26*pow(mu,7.)*(1.-.61*low) + aerosol*haloLight*(1.-.6*cover)+vec3f(1.,.92,.73)*disc;
    let day = mix(c, overcastSky(v, mu), frame.sun.w);
    return vec4f(valleySky(v, mix(mix(day, overcastDeck(v), storm), stars, frame.head.w)), 1);
}
