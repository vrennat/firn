// Afterglow. First triangle is the mountain. The remaining triangles
// sweep the two ski tails through the same lens and depth buffer.
struct Pair { left: vec4f, right: vec4f, accent: vec4f }
struct Shard { at: vec4f, velocity: vec4f }
struct Lights {
    timing: vec4f, // clock, opacity, level, nearby attack
    music: vec4f, // wide energy, treble share, grind, flight
    feet: vec4f,
    body: vec4f,
    along: vec4f,
    reward: vec4f,
    touchdown: vec4f,
    lip: vec4f,
    rail: array<vec4f,2>,
    waves: array<vec4f,9>,
    tails: array<Pair,72>,
    counts: vec4f,
    chips: array<Shard,128>,
    prism: vec4f,
    bend: vec4f,
    flight: vec4f,
    ridges: array<vec4f,28>,
    arches: array<vec4f,6>,
    gates: array<vec4f,8>,
    fork: vec4f,
    ice: array<vec4f,4>,
    ripple: vec4f,
    sky: array<vec4f,2>,
    snow: vec4f,
    spectrum: array<vec4f,3>,
    spectrogram: array<vec4u,288>, // 48 rows of 24 (body, crest) pairs
    fans: array<vec4f,9>,
    velocity: vec4f,
    balance: vec4f,
    strokes: array<vec4f,4>,
}
@group(0) @binding(1) var original: texture_2d<f32>;
@group(0) @binding(2) var mountainDepth: texture_depth_multisampled_2d;
@group(0) @binding(3) var<uniform> song: Lights;

struct Glider {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec4f,
    @location(1) @interpolate(flat) ski: u32,
    @location(2) halfWidth:f32,
}

fn strand(i:u32, ski:u32) -> vec3f {
    let sample = song.tails[i];
    let a = song.tails[max(i,1u)-1u];
    let b = song.tails[min(i+1u,71u)];
    let prev = select(a.left.xyz,a.right.xyz,ski == 2u);
    let next = select(b.left.xyz,b.right.xyz,ski == 2u);
    let at = select(sample.left.xyz, sample.right.xyz, ski == 2u);
    let tail = mix(at,(prev+next)*.5,select(.42,0.,i <= 1u));
    let elapsed = max(0.,song.timing.x-sample.left.w);
    let side = vec3f(song.along.y,0.,-song.along.x)*select(1.,-1.,ski == 2u);
    let spread = 1.-exp(-elapsed*7.);
    let air = mix(song.music.w,sample.accent.z,.44);
    let fan = spread*(.12 + .26*sample.accent.y + .24*sample.right.w + .23*song.prism.x) +
        air*(.91+.35*song.along.z)*smoothstep(.0,.26,elapsed);
    // Loose snow carried by a ski falls at half g times age squared.
    // Keep the original light trails for ordinary mountain runs.
    let fall = mix(.95,4.905,song.prism.x);
    return tail + side*fan + vec3f(0.,.055*spread-air*fall*elapsed*elapsed+.17*spread*sample.accent.x,0.);
}

@vertex fn emit(@builtin(vertex_index) i:u32) -> Glider {
    if i < 3u {
        let xy = vec2f(f32(i & 1u)*4.-1., f32(i >> 1u)*4.-1.);
        return Glider(vec4f(xy,0.,1.), vec4f(xy,0.,0.),0u,1.);
    }
    let icicles=28u*4u*18u;
    let arches=select(0u,6u*32u*6u,song.prism.y>.5);
    let curtains=select(0u,2u*100u*6u,song.prism.y>.5);
    let wind=select(0u,12u*18u*6u,song.prism.y>.5);
    let fans=select(0u,9u*144u,song.prism.y>.5);
    let shards=select(0u,9u*288u*5u,song.prism.y>.5);
    let rings=select(0u,9u*12u,song.prism.y>.5);
    let currents=select(0u,4u*200u*6u,song.prism.y>.5);
    let scenery=select(0u,icicles+arches+curtains+wind+currents+fans+rings+shards+8u*6u+4u*24u,song.prism.x>.5);
    if i-3u<scenery {
        if i-3u<icicles {return iceBlade(i-3u);}
        if i-3u<icicles+arches {return flareWing(i-3u-icicles);}
        if i-3u<icicles+arches+curtains {return boreal(i-3u-icicles-arches);}
        if i-3u<icicles+arches+curtains+wind {return spindrift(i-3u-icicles-arches-curtains);}
        let rest=i-3u-icicles-arches-curtains-wind;
        if rest<shards {return iceFan(rest);}
        if rest<shards+currents {return current(rest-shards);}
        let k=rest-shards-currents;
        if k<fans {return swell(k);}
        if k<fans+rings {return airCue(k-fans);}
        if k<fans+rings+8u*6u {return post(k-fans-rings);}
        return crystal(k-fans-rings-8u*6u);
    }
    let index = i-3u-scenery;
    let j = index % 6u;
    let along = select(0u, 1u, j == 2u || j >= 4u);
    let u = select(-1., 1., j == 1u || j == 3u || j == 5u);
    let span = u32(song.counts.x)*6u;
    if index >= span*2u {
        let chip = song.chips[(index-span*2u)/6u];
        let age = max(0.,song.timing.x-chip.at.w);
        let velocity = chip.velocity.xyz;
        let gravity = vec3f(0.,-9.81,0.);
        let path = chip.at.xyz - frame.eye.xyz + age*(velocity + .5*gravity*age);
        let metal=smoothstep(.65,.84,chip.velocity.w)*song.prism.x;
        // Drag leaves hot metal behind the moving ski. Project its
        // exposure relative to the rider so the streak fans out laterally.
        let skier=vec3f(song.along.x,-.28,song.along.y)*song.feet.w;
        let travel = velocity + gravity*age - metal*skier;
        let axis = normalize(cross(path,travel) + vec3f(.00001));
        let t = f32(along)*2.-1.;
        let gem=chip.velocity.w<0.;
        let radius=select(.013+.011*chip.velocity.w,.009-.026*chip.velocity.w,gem)*(1.+.64*song.prism.x);
        let halfSize = mix(radius,.028+.007*t,metal);
        let exposure=select(.009,.007,gem)+metal*(.009+.009*sin(116.*chip.velocity.w));
        let clip = onScreen(path + t*travel*exposure + u*halfSize*axis);
        return Glider(clip, vec4f(u,t,age,chip.velocity.w),3u,1.);
    }
    let ski = 1u + index / max(span,1u);
    let n = (index % max(span,1u))/6u + along;
    let p = strand(n,ski)-frame.eye.xyz;
    let v = strand(max(n,1u)-1u,ski)-strand(min(n+1u,71u),ski);
    let across = cross(v,p);
    let axis = across / max(.0001,length(across));
    let age = song.timing.x-song.tails[n].left.w;
    let rail = song.tails[n].right.w;
    // Each attack travels down both ribbons as the skis move on.
    let light = song.tails[n].accent.x;
    let chain = song.tails[n].accent.w;
    let spread = .12 + .04*song.music.w + .053*rail + .028*song.along.z + .277*light + .055*chain;
    // Grow from the ski base to full width over the first few metres.
    let growth = mix(.119,.148,song.prism.x);
    let ribbon = spread*(1.-.69*saturate(age))*(.038+.962*smoothstep(0.,growth,age))*
        (1.+song.prism.x*(1.02+.94*song.music.w+.26*song.timing.w));
    // A flip can carry an older part of the trail right through the
    // lens. Bound the angle it covers without cutting the strip in two.
    let limit = max(.01,.235*straight(p).w);
    let ratio = ribbon / limit;
    let wide = ribbon * inverseSqrt(1.+song.prism.x*ratio*ratio);
    let clip = onScreen(p + axis*(u*wide));
    // Interpolate distance and width separately. Using ±1 at each
    // corner kinks the centre stripe at every diagonal of a tapered quad.
    return Glider(clip,vec4f(u*wide,age,rail,light),ski,wide);
}

fn linearLight(c:vec3f) -> f32 {return dot(c,vec3f(.213,.715,.072));}
fn brush(distance:f32, width:f32) -> f32 {
    let x = distance / max(.001,width);
    return 1. / (1. + x*x);
}

// Broken bands of colour suspended at different depths in the valley.
// Reconstruct the direction including Firn's lens so the folds turn with
// the mountain. There is no screen wobble or change to the field of view.
fn valley(c:vec3f, ray:vec3f, d:f32) -> vec3f {
    let open = song.music.x;
    let clock = song.timing.x;
    let deep = smoothstep(18.,215.,d);
    let exposed = smoothstep(800.,4200.,d);
    let y = ray.y;
    let u = ray.x*3.2 - ray.z*1.7 + .058*clock;
    let fold = sin(2.4*u + .15*clock + 1.3*sin(1.4*u))*.083;
    let ridge = .05 + .10*sin(u-.12*clock) + fold;
    let lift = y - ridge - open*.072;
    let b = brush(lift,.105);
    let l = brush(lift+.09+.068*sin(u*2.65+clock*.17),.045);
    let veil = brush(lift-.12+.11*sin(u*1.9),.21);
    let thread = .5 + .5*sin(21.*u + 4.8*fold + 2.3*sin(7.*u + y*3.));
    let ice = mix(vec3f(.002,.32,1.),vec3f(.002,1.,.55),song.music.y);
    let drift = .42*sin(1.73*u + .32*clock + 3.*song.music.y);
    let mint = mix(vec3f(.002,.44,.82),vec3f(.12,.98,.36),.52+drift);
    let aurora = mix(ice,mint,open);
    let rim = mix(vec3f(.05,.19,.94),vec3f(.04,.71,.6),open);
    let lum = linearLight(c);
    let scale = daylight();
    let rift = brush(lift+.008+.03*sin(u*3.),.014);
    let frill = brush(lift+.037+.03*sin(u*3.),.0035);
    let streaks = pow(thread,3.);
    let curtain = .29 + .085*song.timing.z;
    let field = (.08 + curtain*streaks)*b*aurora + (.28*l + .032*veil)*rim +
        (.22*rift + .11*frill)*aurora;
    let snow = c*mix(vec3f(.054,.18,.49),vec3f(.029,.27,.35),open);
    let sky = vec3f(.009,.006,.042) + vec3f(.012,.017,.057)*saturate(.8-y);
    let haze = field*(.18+.81*exposed) + .025*b*aurora;
    let shaded = mix(snow,sky*(.45*scale+.55*lum),exposed*.98);
    let scattered = haze*(scale*.46+min(lum,scale*1.25));
    let mist = .08*brush(y+.16,.055)*aurora*(.4*scale+lum);
    return mix(c,shaded+scattered+mist,deep);
}

// The launch and rails are the existing features. Split light along either
// edge leaves the approach, the surface of the lip and the runout visible.
fn parkLight(w:vec3f, foot:f32) -> vec3f {
    var c = vec3f(0.);
    let pulse = song.timing.w;
    let halfWidth = length(song.lip.zw);
    if halfWidth > .01 {
        let axis = song.lip.zw/halfWidth;
        let q = w.xz - song.lip.xy;
        let x = abs(dot(q,axis));
        let z = dot(q,vec2f(-axis.y,axis.x));
        let ramp = smoothstep(-23.,-11.,z)*(1.-smoothstep(-.12,1.1,z));
        let trail = brush(x-halfWidth*.86,.105+foot*.44)*ramp;
        let tip = brush(z,.14+foot*.6)*smoothstep(.45,1.8,x)*(1.-smoothstep(halfWidth-.2,halfWidth+.3,x));
        c += vec3f(.49,1.,.26)*(.72+.64*pulse)*(trail+tip);
    }
    let r = song.rail[0];
    let lengthRail = song.rail[1].w;
    if lengthRail > .01 {
        let end = song.rail[1].xyz;
        let dir = normalize(end-r.xyz);
        let f = clamp(dot(w-r.xyz,dir),0.,lengthRail);
        let delta = w-r.xyz-dir*f;
        let track = abs(length(delta.xz)-r.w);
        let run = brush(track,.092+foot*.32)*brush(delta.y,.48);
        let flow = .8+.2*cos(f*1.8-7.*song.timing.x);
        c += vec3f(.08,.83,1.)*run*flow*(.58+pulse*.46+song.music.z*.66);
    }
    return c;
}

fn ring(delta:vec2f, age:f32, size:f32, foot:f32)->f32 {
    let dt = length(delta) - size*(1.-exp(-age*3.7));
    return brush(dt,.166+foot*.39)+.239*brush(dt-.88,.108+foot*.36);
}

// A pulse is a contour on the visible surface, timed relative to the
// boots. Its distance varies with travel speed and shrinks to zero on beat.
fn contour(w:vec3f,foot:f32)->vec3f {
    if song.feet.w <= 0. || dot(song.along.xy,song.along.xy)<.5 {
        return vec3f(0.);
    }
    let delta = w.xz - song.feet.xz;
    let across = vec2f(song.along.y,-song.along.x);
    let x = abs(dot(delta,across));
    let z = dot(delta,song.along.xy);
    var color = vec3f(0.);
    let opened = song.music.x;
    let cold = mix(vec3f(.016,.35,1.),vec3f(.02,.56,1.),opened);
    let mint = mix(vec3f(.004,.53,.28),vec3f(.061,.635,.16),opened);
    for (var k=0u;k<9u;k++) {
        let a = song.waves[k];
        if a.z < .001 {break;}
        let width = 6.2 + 1.7*max(a.x,0.);
        let edge = x/width;
        let vis = (1.-smoothstep(.78,1.,edge))*smoothstep(-.55,-.06,a.x)
            * (1.-smoothstep(1.65,2.4,a.x));
        let dy = z - a.y - edge*edge*2.4;
        let notch = .25+.75*smoothstep(.4,1.65,x);
        let band = brush(dy,.128+min(foot*.47,.28));
        let hair = brush(dy+.62,.041+min(foot*.33,.17));
        let wing = brush(dy,.49)*.174;
        let hue = select(a.w,-1.-a.w,a.w<0.);
        let paint = mix(cold,mint,smoothstep(.36,.57,hue));
        color += paint*vis*notch*(band+wing+hair*.49)*(.55+.31*a.z);
        // A new beat passes through the feet and rolls away sideways.
        // This is a moving ring on the snow, not a whole-screen flash.
        if a.x < 0. && a.x > -.43 {
            let age=-a.x;
            let wake=length(vec2f(x,z*.83))-(.38+age*25.);
            let sweep=brush(wake,.12+age*.49+foot*.23)+.16*brush(wake+.79,.15+foot*.26);
            let fade=smoothstep(0.,.073,age)*(1.-smoothstep(.16,.43,age));
            // Keep the leading and trailing rims out of the skier's
            // silhouette. A successful turn fills in just one flank.
            let sides=.11+.89*smoothstep(.76,2.68,x);
            color+=paint*sweep*fade*(.366+.224*a.z)*(1.-song.music.w)*sides;
        }
    }
    // On regular mountains, keep the landing ring at the contact point.
    let land = song.touchdown;
    if land.w > 0. && song.prism.x < .5 {
        color += .56*vec3f(.61,1.,.45)*land.w*ring(w.xz-land.xy,land.z,8.84,foot);
    }
    // A scored gate launches two feathered wakes. The first few metres
    // move with the boots so the chase camera can see the contact.
    if song.along.z>0. && abs(song.body.w)>.5 {
        let age=song.reward.z;
        let travelled=1.-exp(-3.6*age);
        let side=-dot(delta,across);
        let hand=smoothstep(-1.6,1.6,side);
        let tint=mix(cold,mint,hand);
        let arc=3.6+travelled*10.-x*.79+1.6*sin(.76*x-5.9*age);
        let sweep=brush(z-arc,.31+.54*foot);
        let aura=brush(z-arc,1.62);
        let rake=abs(fract((z-arc+x)*.51)-.5);
        let feathers=brush(rake,.085+.21*foot)*brush(z-arc+2.3,1.83);
        let lead=1.-smoothstep(1.3,4.7,z-arc);
        let clear=smoothstep(.68,2.28,x)*(1.-smoothstep(10.,18.,x))*lead;
        let flourish=.48+.53*smoothstep(-.5,.5,sign(side)*song.body.w);
        let line=tint*(.72*sweep+.31*aura+.73*feathers)+vec3f(.15,.34,.40)*sweep;
        color+=line*(song.along.z*flourish*clear*(1.-song.music.w));
    }
    // Only edges and rail contacts draw a second arc on the snow.
    // Mid-air scores travel on the ski ribbons.
    if song.along.z > 0. && song.along.w < 2. {
        let delta = w.xz-song.reward.xy;
        let radius = ring(delta,song.reward.z,5.+song.along.w*1.28,foot);
        let turn=song.body.w;
        let side=-dot(delta,across)*turn;
        let flare=mix(cold,mint,.5+.5*turn);
        let fill=mix(mint,vec3f(.61,1.,.45),song.along.w/3.);
        let arc=select(.56*fill,flare*smoothstep(.39,1.47,side),abs(turn)>.5);
        color += song.along.z*radius*arc;
    }
    return color;
}

// The fullscreen triangle replaces a clear target. Its alpha carries
// Firn's blur mask (zero on the skier). Only the glowing geometry over
// that picture uses opacity, with premultiplied colour for the blend.
@fragment fn afterglow(v:Glider) -> @location(0) vec4f {
    let c=illuminate(v);
    let a=saturate(c.a);
    return select(vec4f(c.rgb*a,a),c,v.ski==0u);
}

fn illuminate(v:Glider) -> vec4f {
    let pixel = vec2i(v.pos.xy);
    let z = textureLoad(mountainDepth,pixel,0);
    let d = .06/max(z,.00001);
    let xy = (v.pos.xy/vec2f(textureDimensions(mountainDepth))-.5)*vec2f(2.,-2.);
    let look = lookAlong(xy);
    let p = look*d;
    let w = p+frame.eye.xyz;
    // Measure the footprint in camera-relative metres to keep precision
    // on a slope extending tens of kilometres from the start.
    let dx = dpdx(p);
    let dy = dpdy(p);
    let foot = min(1.,length(abs(dx.xz)+abs(dy.xz)));
    let panelPixel=clamp(.57*length(fwidth(v.uv.xy)),.002,.073);
    let mixIn = song.timing.y*(1.-song.counts.z);
    let subject = smoothstep(.91,1.35,length(w-song.body.xyz));
    if v.ski >= 4u {
        let front=1./v.pos.w-d;
        let solid=(1.-smoothstep(-.19,.31,abs(w.x-axisX(w.z))-ridgeWidth(w.z)))*(1.-smoothstep(120.,220.,d));
        let blocked=smoothstep(.0,.083,front)*solid;
        // In a side-on view a fold can cross the helmet. Let the colour
        // breathe behind the skier, including when upside down.
        let relative=song.body.xyz-frame.eye.xyz;
        let ray=normalize(look);
        let gap=length(relative-ray*dot(ray,relative));
        let clear=smoothstep(.54,1.97,gap);
        var shade=v.uv;
        if v.ski==14u {
            shade=spireFacet(v.uv,v.halfWidth,panelPixel);
            shade.w*=clear*smoothstep(6.,18.,1./v.pos.w);
        }
        if v.ski==13u {
            shade=fanFacet(v.uv,v.halfWidth);
            shade.w*=clear*smoothstep(5.,18.,1./v.pos.w);
        }
        if v.ski==12u {
            shade=filaments(v.uv,panelPixel);
            shade.w*=clear*smoothstep(8.,22.,1./v.pos.w);
        }
        if v.ski==11u {
            shade.w*=smoothstep(.29,.61,gap)*smoothstep(.65,1.65,1./v.pos.w);
        }
        if v.ski==10u {
            shade=sundog(v.uv,v.halfWidth);
            shade.w*=smoothstep(.64,1.15,gap)*smoothstep(1.1,2.6,1./v.pos.w);
        }
        if v.ski==9u {
            shade=crestLight(v.uv);
            shade.w*=clear*smoothstep(5.,13.,1./v.pos.w);
        }
        if v.ski==8u {
            shade=pennant(v.uv,panelPixel);
            shade.w*=smoothstep(.36,.83,gap)*smoothstep(.75,2.65,1./v.pos.w);
        }
        if v.ski==4u {
            let q=frame.eye.xyz+look/v.pos.w;
            let span=q.z-song.body.z;
            let visible=smoothstep(-77.,-39.,span)*(1.-smoothstep(196.,369.,span));
            let rim=brush(1.-v.uv.w,.007+min(.018,abs(span)*.00012));
            let heat=mix(prismIce(),prismMint(),.5+.48*sin(q.z*.056+.041*q.y));
            let sweep=brush(sin(.19*(q.y-song.prism.w)+.065*span-.76*song.timing.x),.183);
            let color=shade.rgb+heat*(rim*(.056+.17*sweep)+.008*sweep)*
                (.235+song.timing.w*.21+song.music.x*.25);
            shade=vec4f(clearIce(color,song.timing.y*.71),visible);
        }
        if v.ski==7u {
            let edge=abs(v.uv.x);
            let tail=1.-abs(v.uv.y);
            let spark=brush(edge,.083+.21*tail)*tail;
            let ice=mix(vec3f(.14,.74,1.),vec3f(.06,1.,.46),v.uv.z);
            let color=mix(ice,vec3f(.54,1.,.27),song.music.z);
            let alpha=spark*min(1.,v.uv.w)*smoothstep(.38,.86,length(xy))*song.timing.y;
            shade=vec4f(color*(.67+.69*spark),alpha);
        }
        if v.ski==6u {
            shade=shimmer(v.uv);
            shade.w*=.16+.84*clear;
        }
        if v.ski==5u {
            let arc=abs(v.uv.x);
            let fire=mix(prismIce(),prismMint(),v.uv.y);
            let strands=brush(arc,.087)+brush(arc-.49,.035)*.55;
            let halo=brush(arc,.45)*.4;
            shade=vec4f(fire*(.71+strands*.78+.48*song.timing.w)+.45*strands,
                min(1.,strands+halo)*v.uv.w*(.31+.69*clear));
        }
        return vec4f(shade.rgb*daylight(),(1.-blocked)*shade.w*(1.-song.counts.z));
    }
    if v.ski == 3u {
        let age = v.uv.z;
        let tip = saturate(1.-dot(v.uv.xy,v.uv.xy));
        let visible = smoothstep(.0,.042,age)*(1.-smoothstep(.09,.58,age));
        let clear = (1.-smoothstep(.015,.08,1./v.pos.w-d))*smoothstep(.8,2.6,1./v.pos.w);
        if v.uv.w < 0. {
            let cut=abs(v.uv.x)+abs(v.uv.y)*1.15;
            let tint=mix(vec3f(1.38,.52,.07),vec3f(.92,1.,.72),-v.uv.w);
            let facet=select(.68,1.08,v.uv.x>0.)+.31*tip;
            let edge=1.-smoothstep(.81,1.,cut);
            return vec4f(tint*daylight()*facet,edge*visible*clear*mixIn*subject);
        }
        let ice = mix(vec3f(.03,.62,1.),vec3f(.054,1.,.27),v.uv.w);
        let lime = vec3f(.51,1.,.33);
        let ink = mix(ice,lime,smoothstep(.65,.84,v.uv.w));
        let metal=smoothstep(.65,.84,v.uv.w)*song.prism.x;
        let along=1.-abs(v.uv.y);
        let streak=brush(v.uv.x,.068+.096*along)*smoothstep(0.,.51,along);
        let halo=brush(v.uv.x,.33)*along;
        let hot=mix(vec3f(.13,.64,1.),vec3f(.58,1.,.87),smoothstep(.85,.99,v.uv.w));
        let jet=hot*(.91+.36*halo)+vec3f(.28,.41,.47)*streak;
        let tint=mix(ink*1.7+.22*tip,jet,metal);
        let alpha=mix(tip,min(1.,.96*streak+.22*halo),metal);
        let free=mix(subject,smoothstep(.36,.87,length(w-song.body.xyz)),metal);
        return vec4f(tint*daylight(),alpha*visible*clear*mixIn*free);
    }
    if v.ski != 0u {
        let u = abs(v.uv.x)/max(.0001,v.halfWidth);
        let age = max(0.,v.uv.y);
        // Leave clean snow between the bindings and their wake.
        // On a box the skier and the sliding edge are the whole cue.
        let lift=saturate(song.music.w);
        let space=mix(.044,.082,saturate(v.uv.z))-lift*.023;
        let wake=smoothstep(space,space+mix(.088,.045,lift),age);
        let tail = (1.-smoothstep(.14,1.035,age))*mix(smoothstep(0.,.067,age),wake,song.prism.x)
            *(1.-.83*v.uv.z*song.prism.x);
        let hidden = 1.-smoothstep(.07,.25,1./v.pos.w-d);
        let bright = brush(u,.128) + .51*brush(u,.395) + song.prism.x*.15*brush(u,.58);
        let hot = v.uv.w;
        let flare = .081*sin(age*14.+f32(v.ski)*2.+hot*3.7)*song.prism.x;
        let echo = brush(u-.39-flare,.065)*song.reward.w;
        let lime = vec3f(.52,.97,.23);
        let hand=f32(v.ski-1u);
        let spray = mix(mix(vec3f(.003,.37,1.),vec3f(.019,1.,.316),hand),
            polarDye(hand),song.prism.x*.84);
        let ink = mix(spray,lime,v.uv.z*.82);
        let edge=select(-1.,1.,v.ski==2u);
        let lean=max(0.,song.body.w*edge);
        let c = ink*(.69+1.21*hot+(.32+.55*lean)*song.along.z) + vec3f(.22*brush(u,.068)+.44*echo);
        let a = min(.94,bright+.42*echo+.18*song.prism.x*brush(u-.41-flare,.11))*(1.-smoothstep(.67,1.,u));
        // Leave the skier clear even when silhouetted against the sky.
        let body=song.body.xyz-frame.eye.xyz;
        let ray=normalize(look);
        let gap=length(body-ray*dot(body,ray));
        let near=smoothstep(.45,2.48,1./v.pos.w);
        let suit=smoothstep(.37,.88,length(w-song.body.xyz));
        let clearFeet=smoothstep(.90,1.46,length(w-song.feet.xyz));
        let aperture=near*suit*clearFeet*smoothstep(.34,.85,gap);
        return vec4f(c*daylight()*(1.+song.prism.x*.15),a*tail*mixIn*hidden*mix(subject,aperture,song.prism.x));
    }
    let scene = textureLoad(original,pixel,0);
    let source = scene.rgb;
    if song.prism.x>.5 {
        // Use Firn's resolved skier coverage. A capsule around each
        // binding also caught the snow, deck and sparkles between skis.
        let distance=length(w-song.body.xyz);
        let solid=1.-smoothstep(1.38,2.1,distance);
        let rider=(1.-saturate(scene.a))*solid;
        let valleyColor=glacier(source,normalize(p),w,d,foot,cross(dx,dy),rider);
        return vec4f(mix(valleyColor,vec3f(.003,.009,.033)*daylight(),song.counts.z),scene.a);
    }
    let local = source*mix(vec3f(.12,.265,.58),vec3f(.052,.336,.409),song.music.x);
    let above = smoothstep(.09,.36,w.y-song.feet.y);
    let wearer = (1.-subject)*max(above,song.music.w);
    let clean = mix(local,source,saturate(wearer+.02));
    var c = valley(source,normalize(p),length(p));
    c = mix(clean,c,smoothstep(38.,176.,d));
    if d<146. && song.feet.w>0. {
        let delta = w-song.feet.xyz;
        let near = 1.-smoothstep(73.,139.,d);
        let n = cross(dx,dy);
        let ground = smoothstep(.32,.88,abs(n.y)/max(length(n),.0000001));
        // Preserve the skier and the centre of the landing.
        let clearance = smoothstep(.46,1.22,length(delta.xz))
            + .65*(1.-smoothstep(.08,.45,delta.y));
        let snow = ground*min(clearance,1.)*near;
        let paint = contour(w,foot)+parkLight(w,foot);
        let sat = mix(vec3f(.005,.24,.48),vec3f(.019,.471,.187),song.music.x);
        let accent = .85*song.timing.w+.15*song.timing.z;
        let pool = brush(length(delta),2.8)*sat*(.19+accent*.88);
        let x = dot(delta.xz,vec2f(song.along.y,-song.along.x));
        let edge = smoothstep(3.2,11.,abs(x))*(1.-smoothstep(30.,68.,abs(x)));
        let phase = w.y*.65 + .75*sin(.24*x+.045*w.z) + song.timing.x*.88;
        let line = brush(sin(phase),.089);
        let facet = .12+.14*sin(phase*.5)+.38*line;
        let frost = mix(vec3f(.006,.42,.58),vec3f(.04,.41,.19),song.music.x);
        let shimmer = mix(frost,frost.bgr,.32*song.timing.w);
        let reflected = facet * edge * shimmer * (.77+.42*song.timing.z+.32*song.timing.w);
        let ink = paint*.76*subject+(pool+reflected)*(1.-wearer);
        c += ink*snow*(daylight()*.73+min(linearLight(c),daylight())*.36);
    }
    return vec4f(mix(source,c,mixIn),scene.a);
}
