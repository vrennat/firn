// Afterglow. First triangle is the mountain. The remaining triangles
// sweep the two ski tails through the same lens and depth buffer.
struct Pair { left: vec4f, right: vec4f, accent: vec4f }
struct Shard { at: vec4f, velocity: vec4f }
const GATE_PAIRS=5u;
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
    ridges: array<vec4f,28>,
    cue: vec4f, // glass, rims, evening glow, curtains
    sky: array<vec4f,2>,
    snow: vec4f,
    swell: vec4f,
    spectrum: array<vec4f,3>,
    spectrogram: array<vec4u,288>, // 48 rows of 24 (body, crest) pairs
    fans: array<vec4f,9>,
    balance: vec4f,
    strokes: array<vec4f,4>,
    snare: vec4f, // age, strength
    gates: array<array<vec4f,3>,GATE_PAIRS>,
    walls: vec4f, // height left and right, gap, peaks
    crystals: vec4f, // size, share left and right, grouping
    moon: vec4f, // across, height, radius, flat summits
    mood: vec4f, // tint
    // Lip and landing: place (xz), seconds left and strength, then half the
    // length and how unsure the place is.
    signs: array<array<vec4f,2>,2>,
}
@group(0) @binding(1) var original: texture_2d<f32>;
@group(0) @binding(2) var mountainDepth: texture_depth_multisampled_2d;
@group(0) @binding(3) var<uniform> song: Lights;

struct Glider {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec4f,
    @location(1) @interpolate(flat) ski: u32,
    @location(2) weight:f32, // Ribbon half-width, crown visibility or panel direction.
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
    // Let the two measured paths braid naturally on spins and rolls.
    // Turning now must never swing an old sample around the new heading.
    let air = sample.accent.z;
    let rise = .036*smoothstep(0.,.09,elapsed);
    return tail + vec3f(0.,rise-.72*air*elapsed*elapsed,0.);
}

// Two race panels face uphill. Both grow outwards from the scoring
// edges, leaving clear snow between the inner poles.
fn gatePanel(index:u32) -> Glider {
    let gate=song.gates[index/12u];
    let g=gate[0];
    if g.z==0. { return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),6u,1.); }
    let j=index%6u;
    let left=index%12u<6u;
    let out=select(-.13,1.03,j==1u || j==3u || j==5u);
    let h=select(-.32,1.98,j==2u || j>=4u);
    let x=g.x+select(-1.,1.,left)*(g.z+out);
    let y=select(gate[1].y,gate[1].x,left)+h;
    // A flag the skier went through lies over down the hill and lights up.
    let lean=max(0.,gate[1].w*select(-1.,1.,left));
    let up=max(0.,h);
    let at=vec3f(x,y-up*(1.-cos(lean)),g.y+up*sin(lean));
    let clip=onScreen(at-frame.eye.xyz);
    // Cloth coordinates run outwards on each side. Both stripes point to
    // where the next gate lies, and there are none if it is straight ahead.
    let direction=select(-1.,1.,left)*gate[2].x;
    let light=gate[1].z+2.2*saturate(lean)*song.prism.y;
    return Glider(clip,vec4f(out,h,g.w,light),6u,direction);
}

fn gateInk(side:f32) -> vec3f {
    return select(vec3f(.004,.43,.18),vec3f(.018,.14,.82),side>0.);
}

// Rings of colour drift over the cloth and bend as they go, and keep off the
// arrow. Blue stays among blues and violets and green among greens and gold, so
// the side is still told at a glance.
fn gateDye(side:f32, u:f32, h:f32, arrow:f32) -> vec3f {
    let ink=gateInk(side);
    if song.prism.y<.5 {return ink;}
    let t=song.timing.x;
    let out=length(vec2f(u-.45,h-1.31));
    let bend=1.3*sin(2.9*h+.9*t)+1.1*sin(3.7*u-.7*t+1.6*sin(2.3*h));
    let flow=.5+.5*sin(9.*out-2.4*t+bend);
    let warm=select(vec3f(.36,.50,.01),vec3f(.34,.03,.78),side>0.);
    let cold=select(vec3f(.0,.50,.40),vec3f(.0,.36,.86),side>0.);
    let dye=mix(mix(ink,warm,smoothstep(.5,.9,flow)),cold,1.-smoothstep(.1,.5,flow));
    return mix(dye,.7*ink,1.-smoothstep(.1,.3,arrow));
}

// Light climbs the poles and runs along the line between them. On a snare a
// pink pulse goes up the poles and in from both ends of the line.
fn gateTube(side:f32, along:f32, pulse:f32) -> vec3f {
    let ink=gateInk(side);
    if song.prism.y<.5 {return ink;}
    let other=select(vec3f(.50,.72,.05),vec3f(.50,.10,1.05),side>0.);
    let run=.5+.5*sin(4.6*along-5.2*song.timing.x);
    let age=song.snare.x;
    let hit=song.snare.y*(1.-smoothstep(.22,.5,age));
    return mix(mix(ink,other,run*run),snareInk(),saturate(hit*brush(pulse,.5)*1.3));
}

@vertex fn emit(@builtin(vertex_index) i:u32) -> Glider {
    if i < 3u {
        let xy = vec2f(f32(i & 1u)*4.-1., f32(i >> 1u)*4.-1.);
        return Glider(vec4f(xy,0.,1.), vec4f(xy,0.,0.),0u,1.);
    }
    // Match Lights::vertices. Only the generated course uses scenery.
    let animated=song.prism.y>.5;
    let wind=select(0u,12u*18u*6u,animated);
    let curtains=select(0u,9u*2u*6u,animated && song.cue.w>0.);
    var index=i-3u;
    if song.prism.x>.5 {
        let icicles=28u*4u*18u;
        if index<icicles {return iceBlade(index);}
        index-=icicles;
        if index<wind {return spindrift(index);}
        index-=wind;
        if index<curtains {return beamCurtain(index);}
        index-=curtains;
        if index<GATE_PAIRS*12u {return gatePanel(index);}
        index-=GATE_PAIRS*12u;
        if animated {
            if index<GATE_PAIRS*6u {return gateArch(index);}
            index-=GATE_PAIRS*6u;
        }
    }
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
        let radius=(.013+.011*chip.velocity.w)*(1.+.46*song.prism.x);
        let halfSize = mix(radius,.028+.007*t,metal);
        let exposure=.009+metal*(.009+.009*sin(116.*chip.velocity.w));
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
    // A held edge draws a fine, brighter core on the outside ski. Keep
    // the pressure, music and combo of that moment in the older snow.
    let accent = song.tails[n].accent;
    let outside = max(0.,accent.y*select(1.,-1.,ski == 2u));
    let light = .23*accent.x + .57*outside + .19*accent.z + .11*accent.w;
    let spread = .087 + .125*outside + .14*accent.z + .061*rail + .069*light;
    let root = select(song.tails[0].left.xyz,song.tails[0].right.xyz,ski == 2u);
    let lengthBehind = length(p-(root-frame.eye.xyz));
    let ribbon = spread*(1.-.71*saturate(age))*(.08+.92*smoothstep(0.,.86,lengthBehind));
    // A flip can carry an older part of the trail right through the
    // lens. Bound the angle it covers without cutting the strip in two.
    let limit = max(.01,.09*straight(p).w);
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

// On the mountain the snow echoes a physical contact at its origin.
fn contour(w:vec3f,foot:f32)->vec3f {
    var color = vec3f(0.);
    let mint = mix(vec3f(.004,.53,.28),vec3f(.061,.635,.16),song.music.x);
    let land = song.touchdown;
    if land.w > 0. {
        color += .56*vec3f(.61,1.,.45)*land.w*ring(w.xz-land.xy,land.z,8.84,foot);
    }
    // Only edges and rail contacts draw a second arc on the snow.
    // Mid-air scores travel on the ski ribbons.
    if song.along.z > 0. && song.along.w < 2. {
        let delta = w.xz-song.reward.xy;
        let radius = ring(delta,song.reward.z,5.+song.along.w*1.28,foot);
        let fill=mix(mint,vec3f(.61,1.,.45),song.along.w/3.);
        color += song.along.z*radius*(.56*fill);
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

// Firn's resolved coverage keeps both skis distinct. A capsule around
// the boots would also hide the deck and the sparks between them.
fn riderCoverage(w:vec3f,mask:f32) -> f32 {
    return (1.-saturate(mask))*(1.-smoothstep(1.38,2.1,length(w-song.body.xyz)));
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
    let mixIn = song.timing.y*(1.-song.counts.z);
    let subject = smoothstep(.91,1.35,length(w-song.body.xyz));
    if v.ski==6u {
        let away=1./v.pos.w;
        let u=v.uv.x;
        let edge=abs(u-.45)-.45;
        let h=v.uv.y+.045*sin(3.49*u);
        let cloth=max(edge,abs(h-1.31)-.41);
        let r=clamp(.0018*away,.026,.09);
        let coverage=1.-smoothstep(-.4*r,.4*r,min(abs(edge)-r,cloth));
        let glow=.81+.32*v.uv.w;
        let tube=gateTube(v.uv.z,h,h-6.*song.snare.x)*glow;
        let arrow=abs(v.weight);
        let fold=(u-.45)*sign(v.weight)+1.15*abs(h-1.31);
        let band=arrow*(1.-smoothstep(.15,.2,abs(fold-.19)));
        let fabric=mix(gateDye(v.uv.z,u,h,abs(fold-.19)+1.-arrow)*glow,vec3f(.81,.93,1.),band)*(.93+.07*sin(u*17.+h));
        let pole=mix(vec3f(.009,.024,.05),tube,smoothstep(.13,.17,h));
        let color=mix(pole*(1.-.64*saturate(abs(edge)/r)),fabric,smoothstep(r,1.33*r,-edge));
        let clear=(1.-smoothstep(.01,.06,away-d))*smoothstep(1.,3.,away);
        return vec4f(color*daylight(),coverage*abs(v.uv.z)*clear*(1.-song.counts.z));
    }
    if v.ski>=10u && v.ski<=12u {
        let away=1./v.pos.w;
        let arch=archLight(v.uv,v.weight,away,f32(v.ski==11u)-f32(v.ski==12u));
        let clear=(1.-smoothstep(.01,.06,away-d))*smoothstep(1.,3.,away);
        return vec4f(arch.rgb*daylight(),arch.a*abs(v.uv.z)*clear*(1.-song.counts.z));
    }
    if v.ski >= 4u {
        let front=1./v.pos.w-d;
        let solid=snowCover(snowDistance(w));
        let blocked=smoothstep(.0,.083,front)*solid;
        // In a side-on view a fold can cross the helmet. Let the colour
        // breathe behind the skier, including when upside down.
        let relative=song.body.xyz-frame.eye.xyz;
        let ray=normalize(look);
        let gap=length(relative-ray*dot(ray,relative));
        let clear=smoothstep(.54,1.97,gap);
        var shade=v.uv;
        if v.ski==9u {
            shade=curtainLight(v.uv);
            shade.w*=clear*smoothstep(5.,13.,1./v.pos.w);
        }
        if v.ski==4u {
            let q=frame.eye.xyz+look/v.pos.w;
            let span=q.z-song.body.z;
            let visible=smoothstep(-77.,-39.,span)*(1.-smoothstep(196.,369.,span));
            let rim=brush(1.-v.uv.w,.007+min(.018,abs(span)*.00012));
            let heat=mix(prismIce(),prismMint(),.5+.48*sin(q.z*.056+.041*q.y));
            let sweep=brush(sin(.19*(q.y-song.prism.w)+.065*span-.76*song.timing.x),.183);
            let fault=sin(q.y*.16+q.x*.45+q.z*.19+1.3*sin(q.x*.17));
            let vein=brush(fault,.16);
            let color=shade.rgb*(.83+.15*fault)+heat*(rim*(.056+.17*sweep)+.008*sweep+.049*vein)*
                (.235+song.timing.w*.21+song.music.x*.25);
            // The stroke crosses the facets before it reaches the sky.
            let rise=.28+.011*(q.y-song.prism.w)+.0031*span+.051*fault;
            let surge=auroraInk(percussion(rise,.054));
            let trim=surge*(.065+.46*rim+.32*vein+.15*brush(fault,.32));
            let backdrop=1.-.47*(song.cue.y+song.cue.z)*song.timing.y;
            let glass=(.63+.18*vein+.17*rim)*smoothstep(6.,21.,1./v.pos.w);
            let snare=snareInk()*snareIce()*(1.-smoothstep(90.,170.,abs(span)))*
                (.62*rim+.30*vein+.05);
            shade=vec4f(clearIce(color+trim,song.timing.y*.71)+snare,visible*backdrop*v.weight*glass);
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
        return vec4f(shade.rgb*daylight(),(1.-blocked)*shade.w*(1.-song.counts.z));
    }
    if v.ski == 3u {
        let age = v.uv.z;
        let tip = saturate(1.-dot(v.uv.xy,v.uv.xy));
        let visible = smoothstep(.0,.042,age)*(1.-smoothstep(.09,.58,age));
        let clear = (1.-smoothstep(.015,.08,1./v.pos.w-d))*smoothstep(.8,2.6,1./v.pos.w);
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
        let gear=riderCoverage(w,textureLoad(original,pixel,0).a);
        let free=mix(subject,smoothstep(.36,.87,length(w-song.body.xyz))*(1.-gear),metal);
        return vec4f(tint*daylight(),alpha*visible*clear*mixIn*free);
    }
    if v.ski != 0u {
        let u = abs(v.uv.x)/max(.0001,v.weight);
        let age = max(0.,v.uv.y);
        // As the skis turn across a box the trail roots meet under the
        // bindings. Let the edges throw sparks there. Fade by contact
        // at each sample so the tracks on the approach stay behind.
        let wake=smoothstep(0.,mix(.053,.018,song.prism.x),age);
        let tail = (1.-smoothstep(.14,1.035,age))*wake
            *(1.-smoothstep(.08,.45,v.uv.z)*song.prism.x);
        let hidden = 1.-smoothstep(.07,.25,1./v.pos.w-d);
        let core = brush(u,.125);
        let haze = brush(u,.49);
        let hot = v.uv.w;
        let hand = f32(v.ski-1u);
        let spray = mix(mix(vec3f(.003,.37,1.),vec3f(.019,1.,.316),hand),
            polarDye(hand),song.prism.x*.84);
        let ink = mix(spray,vec3f(.52,.97,.23),v.uv.z*.82);
        let glint = song.along.z*(1.-smoothstep(.06,.48,age));
        let c = ink*(.79+1.18*hot+.26*glint) + vec3f(.36*core+.21*glint);
        let a = min(.92,core+.48*haze)*(1.-smoothstep(.65,1.,u));
        // Leave the skier clear even when silhouetted against the sky.
        let body=song.body.xyz-frame.eye.xyz;
        let ray=normalize(look);
        let gap=length(body-ray*dot(body,ray));
        let near=smoothstep(.45,2.48,1./v.pos.w);
        let suit=smoothstep(.37,.88,length(w-song.body.xyz));
        let clearFeet=smoothstep(.6,1.02,length(w-song.feet.xyz));
        let aperture=near*suit*clearFeet*smoothstep(.34,.85,gap);
        let trace = mix(mixIn,song.counts.w*(1.-song.counts.z),song.prism.x);
        return vec4f(c*daylight(),a*tail*trace*hidden*mix(subject,aperture,song.prism.x));
    }
    let scene = textureLoad(original,pixel,0);
    let source = scene.rgb;
    if song.prism.x>.5 {
        let rider=riderCoverage(w,scene.a);
        let valleyColor=glacier(source,normalize(p),w,foot,cross(dx,dy),rider);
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
