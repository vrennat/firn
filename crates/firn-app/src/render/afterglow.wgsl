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
    lip: vec4f,
    rail: array<vec4f,2>,
    waves: array<vec4f,9>,
    tails: array<Pair,72>,
    counts: vec4f,
    chips: array<Shard,128>,
    prism: vec4f,
    bend: vec4f,
    flight: vec4f,
    bases: array<vec4f,4>,
    ridges: array<vec4f,28>,
    arches: array<vec4f,6>,
    gates: array<vec4f,8>,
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
    let fan = spread*(.12 + .26*sample.accent.y + .24*sample.right.w) +
        air*(.91+.35*song.along.z)*smoothstep(.0,.26,elapsed);
    return tail + side*fan + vec3f(0.,.055*spread-air*.95*elapsed*elapsed,0.);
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
    let scenery=select(0u,icicles+arches+curtains+wind+8u*6u,song.prism.x>.5);
    if i-3u<scenery {
        if i-3u<icicles {return iceBlade(i-3u);}
        if i-3u<icicles+arches {return iceBow(i-3u-icicles);}
        if i-3u<icicles+arches+curtains {return boreal(i-3u-icicles-arches);}
        if i-3u<icicles+arches+curtains+wind {return spindrift(i-3u-icicles-arches-curtains);}
        return post(i-3u-icicles-arches-curtains-wind);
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
        let travel = velocity + gravity*age;
        let axis = normalize(cross(path,travel) + vec3f(.00001));
        let t = f32(along)*2.-1.;
        let halfSize = (.013 + .011*chip.velocity.w)*(1.+1.2*song.prism.x);
        let clip = onScreen(path + t*travel*.009 + u*halfSize*axis);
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
    let spread = .12 + .04*song.music.w + .053*rail + .028*song.along.z + .146*light + .055*chain;
    let wide = spread*(1.-.69*saturate(age))*(.20+.80*smoothstep(0.,.085,age))*
        (1.+song.prism.x*(.89+.91*song.music.w));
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
    let blossom = mix(vec3f(.61,.001,.76),vec3f(1.,.105,.016),.52+drift);
    let aurora = mix(ice,blossom,open);
    let rim = mix(vec3f(.34,.04,.94),vec3f(.05,.62,.86),open);
    let lum = linearLight(c);
    let scale = daylight();
    let rift = brush(lift+.008+.03*sin(u*3.),.014);
    let frill = brush(lift+.037+.03*sin(u*3.),.0035);
    let streaks = pow(thread,3.);
    let curtain = .29 + .085*song.timing.z;
    let field = (.08 + curtain*streaks)*b*aurora + (.28*l + .032*veil)*rim +
        (.22*rift + .11*frill)*aurora;
    let snow = c*mix(vec3f(.054,.18,.49),vec3f(.31,.073,.32),open);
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
        c += vec3f(1.,.29,.043)*(.72+.64*pulse)*(trail+tip);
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

// A pulse is a contour on the visible surface, timed relative to the
// boots. Its distance varies with travel speed and shrinks to zero on beat.
fn contour(w:vec3f,foot:f32)->vec3f {
    let delta = w.xz - song.feet.xz;
    let across = vec2f(song.along.y,-song.along.x);
    let x = abs(dot(delta,across));
    let z = dot(delta,song.along.xy);
    var color = vec3f(0.);
    let opened = song.music.x;
    let cold = mix(vec3f(.01,.85,.87),vec3f(.12,.50,1.),opened);
    let warm = mix(vec3f(.89,.045,.72),vec3f(1.,.096,.25),opened);
    for (var k=0u;k<9u;k++) {
        let a = song.waves[k];
        if a.z < .001 {break;}
        let width = 6.2 + 1.7*max(a.x,0.);
        let edge = x/width;
        let vis = (1.-smoothstep(.78,1.,edge))*smoothstep(-.55,-.06,a.x)
            * (1.-smoothstep(1.65,2.4,a.x));
        let dy = z - a.y - edge*edge*2.4;
        let notch = .25+.75*smoothstep(.4,1.65,x);
        let band = brush(dy,.11+min(foot*.47,.28));
        let hair = brush(dy+.62,.043+min(foot*.38,.17));
        let wing = brush(dy,.72)*.28;
        let paint = mix(cold,warm,smoothstep(.36,.57,a.w));
        color += paint*vis*notch*(band+wing+hair*.52)*(.71+.42*a.z);
    }
    if song.along.z > 0. {
        let age = song.reward.z;
        let size = 5.+song.along.w*1.8;
        let dt = length(w.xz-song.reward.xy) - size*(1.-exp(-age*3.7));
        let radius = brush(dt,.19+foot*.4)+.28*brush(dt-.88,.11+foot*.45);
        color += song.along.z*radius*mix(warm,vec3f(1.,.58,.1),song.along.w/3.);
    }
    return color;
}

@fragment fn afterglow(v:Glider) -> @location(0) vec4f {
    let pixel = vec2i(v.pos.xy);
    let z = textureLoad(mountainDepth,pixel,0);
    let d = .06/max(z,.00001);
    let xy = (v.pos.xy/vec2f(textureDimensions(mountainDepth))-.5)*vec2f(2.,-2.);
    let look = lookAlong(xy);
    let p = look*d;
    let w = p+frame.eye.xyz;
    let dx = dpdx(w);
    let dy = dpdy(w);
    let foot = min(1.,length(fwidth(w.xz)));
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
        if v.ski==8u {
            shade=pennant(v.uv,panelPixel);
            shade.w*=smoothstep(.36,.83,gap);
        }
        if v.ski==4u {
            let q=frame.eye.xyz+look/v.pos.w;
            let span=q.z-song.body.z;
            let visible=smoothstep(-77.,-39.,span)*(1.-smoothstep(196.,369.,span));
            let rim=brush(1.-v.uv.w,.007+min(.018,abs(span)*.00012));
            let heat=mix(prismIce(),prismRose(),.5+.48*sin(q.z*.056+.041*q.y));
            let sweep=brush(sin(.19*(q.y-song.prism.w)+.065*span-.76*song.timing.x),.183);
            let color=shade.rgb+heat*(rim*(.056+.19*sweep)+.008*sweep)*
                (.38+song.timing.w*.52+song.music.x*.35);
            shade=vec4f(color,visible);
        }
        if v.ski==7u {
            let edge=abs(v.uv.x);
            let tail=1.-abs(v.uv.y);
            let spark=brush(edge,.083+.21*tail)*tail;
            let ice=mix(vec3f(.14,.74,1.),vec3f(1.,.22,.5),v.uv.z);
            let color=mix(ice,vec3f(1.,.55,.08),song.music.z);
            let alpha=spark*min(1.,v.uv.w)*smoothstep(.38,.86,length(xy))*song.timing.y;
            shade=vec4f(color*(.67+.69*spark),alpha);
        }
        if v.ski==6u {
            shade=shimmer(v.uv);
            shade.w*=.16+.84*clear;
        }
        if v.ski==5u {
            let arc=abs(v.uv.x);
            let fire=mix(prismIce(),prismRose(),v.uv.y);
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
        let ice = mix(vec3f(.03,.62,1.),vec3f(.87,.26,.84),v.uv.w);
        let amber = vec3f(1.,.44,.04);
        let ink = mix(ice,amber,smoothstep(.65,.84,v.uv.w));
        let tint = (ink*1.7 + .22*tip)*daylight();
        return vec4f(tint,tip*visible*clear*mixIn*subject);
    }
    if v.ski != 0u {
        let u = abs(v.uv.x)/max(.0001,v.halfWidth);
        let age = max(0.,v.uv.y);
        let tail = (1.-smoothstep(.04,1.035,age))*mix(smoothstep(0.,.022,age),1.,song.prism.x);
        let hidden = 1.-smoothstep(.07,.25,1./v.pos.w-d);
        let bright = brush(u,.12) + .41*brush(u,.4);
        let hot = v.uv.w;
        let echo = brush(u-.39,.052)*song.reward.w;
        let amber = vec3f(1.,.24,.003);
        let spray = mix(vec3f(.002,.61,1.),vec3f(1.,.003,.26),f32(v.ski-1u));
        let ink = mix(spray,amber,v.uv.z*.82);
        let c = ink*(.78+1.14*hot+.37*song.along.z) + vec3f(.22*brush(u,.068)+.5*echo);
        let a = min(.94,bright+.42*echo+.16*song.prism.x*brush(u-.41,.11))*(1.-smoothstep(.67,1.,u));
        let suit=.25+.75*smoothstep(.27,.8,length(w-song.body.xyz));
        return vec4f(c*daylight()*(1.+song.prism.x*.15),a*tail*mixIn*hidden*mix(subject,suit,song.prism.x));
    }
    let source = textureLoad(original,pixel,0).rgb;
    if song.prism.x>.5 {
        let valleyColor=glacier(source,normalize(p),w,d,foot,cross(dx,dy));
        return vec4f(mix(valleyColor,vec3f(.014,.011,.046)*daylight(),song.counts.z),1.);
    }
    let local = source*mix(vec3f(.12,.265,.58),vec3f(.32,.151,.49),song.music.x);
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
        let sat = mix(vec3f(.005,.24,.48),vec3f(.62,.024,.16),song.music.x);
        let accent = .85*song.timing.w+.15*song.timing.z;
        let pool = brush(length(delta),2.8)*sat*(.19+accent*.88);
        let x = dot(delta.xz,vec2f(song.along.y,-song.along.x));
        let edge = smoothstep(3.2,11.,abs(x))*(1.-smoothstep(30.,68.,abs(x)));
        let phase = w.y*.65 + .75*sin(.24*x+.045*w.z) + song.timing.x*.88;
        let line = brush(sin(phase),.089);
        let facet = .12+.14*sin(phase*.5)+.38*line;
        let frost = mix(vec3f(.006,.42,.58),vec3f(.56,.011,.30),song.music.x);
        let shimmer = mix(frost,frost.bgr,.32*song.timing.w);
        let reflected = facet * edge * shimmer * (.77+.42*song.timing.z+.32*song.timing.w);
        let ink = paint*.76*subject+(pool+reflected)*(1.-wearer);
        c += ink*snow*(daylight()*.73+min(linearLight(c),daylight())*.36);
    }
    return vec4f(mix(source,c,mixIn),1.);
}
