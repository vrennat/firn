// Read one of the twelve live bands around each airborne cue.
fn bandLevel(k:u32) -> f32 {
    return song.spectrum[k/4u][k%4u];
}

// Three leaning sheets share each beat plane. Light them far to near
// and let the snow hide the bases as they pass behind a rise.
fn beamCurtain(index:u32) -> Glider {
    let slot=8u-index/36u;
    let beat=song.waves[slot];
    let show=smoothstep(.08,.53,beat.x)*(1.-smoothstep(1.64,2.36,beat.x));
    if show<=0. {return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),9u,1.);}
    let root=song.fans[slot];
    let side=select(-1.,1.,index%36u>=18u);
    let j=index%6u;
    let edge=select(-1.,1.,j==1u || j==3u || j==5u);
    let h=select(0.,1.,j==2u || j>=4u);
    let u=.5*f32((index/6u)%3u);
    let note=radianceAt(.09+.8*u,.36*u);
    let rise=brush(beat.x-.53-.31*u,.36);
    let spread=4.+9.*song.balance.y+6.*u+2.*sin(root.x*.05+song.sky[0].w);
    let x=13.8+12.*u+h*spread+edge*(1.9+1.7*h);
    let z=root.x+5.*h;
    let floorY=mix(root.z,root.w,u);
    let y=floorY-2.+h*(15.+11.*u+12.*song.music.x+5.*rise);
    let p=vec3f(axisX(z)+side*x,y,z);
    let hue=.48+side*(.08+.39*u);
    let power=show*beat.z*song.timing.y*song.cue.w*(.36+.36*rise+.37*note.x+.22*note.y);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(edge,h,hue,power),9u,1.);
}

fn curtainLight(uv:vec4f) -> vec4f {
    let h=uv.y;
    let veil=(1.-smoothstep(.1,1.,abs(uv.x)))*(1.-smoothstep(.06,1.,h));
    let slit=brush(uv.x+.46,.084)*brush(h,.37);
    let ink=mix(dispersion(uv.z),prismMint(),.32*h);
    return vec4f(ink+.36*slit,min(.72,(.46*veil+.64*slit)*uv.w));
}

// The front row is the current instant. Each step up a ray takes
// us another 40 ms back in the recording. Interpolate in both axes,
// including at the seam between the packed groups of four bands.
fn columnAt(row:u32, band:u32) -> vec2f {
    return unpack2x16unorm(song.spectrogram[row*6u+band/4u][band%4u]);
}

fn radianceAt(band:f32, age:f32) -> vec2f {
    let uv=saturate(vec2f(band,age))*vec2f(23.,47.);
    let a=vec2u(uv);
    let b=min(a+vec2u(1u),vec2u(23u,47u));
    let t=fract(uv);
    let now=mix(columnAt(a.y,a.x),columnAt(a.y,b.x),t.x);
    let then=mix(columnAt(b.y,a.x),columnAt(b.y,b.x),t.x);
    return mix(now,then,t.y)*song.timing.y;
}

// Follow the long slope of the actual ridge. Blend centred differences
// between successive samples so individual mesh facets never chop the
// reflected sky into steps.
fn driftNormal(w:vec3f) -> vec3f {
    let idx=clamp((song.ridges[0].x-w.z)/19.,1.,25.);
    let i=u32(idx);
    let a=song.ridges[i-1u].y-song.ridges[i+1u].y;
    let b=song.ridges[i].y-song.ridges[i+2u].y;
    let grade=mix(a,b,fract(idx))/38.;
    return normalize(vec3f(0.,1.,-grade));
}

// The two ends of a fold keep the section's actual colours. A narrow
// cool seam separates complementary hues that would otherwise turn grey.
fn polarDye(heat:f32) -> vec3f {
    let cold=prismIce()*1.19;
    let hem=prismMint();
    let seam=mix(vec3f(.024,.58,1.07),cold,.36);
    return mix(mix(cold,seam,smoothstep(.21,.49,heat)),hem,smoothstep(.49,.71,heat));
}

// Split a blue-green inner edge through the cool half of the spectrum
// on one bank and the warm half on the other. Work in linear light.
fn dispersion(hue:f32) -> vec3f {
    let wheel=abs(fract(hue+vec3f(0.,.666667,.333333))*6.-3.);
    let rgb=saturate(wheel-1.);
    return rgb*rgb+.012;
}

// A single broad ribbon separates into three lanes around the outside
// of each turn. Keep their paths fixed to the ridge as the colour flows.
fn tide(w:vec3f, offset:f32, foot:f32, d:f32, ray:vec3f) -> vec3f {
    let x=abs(offset);
    let near=(1.-smoothstep(82.,158.,d))*song.timing.y;
    if near<.001 || x<1.8 {return vec3f(0.);}
    let side=sign(offset);
    let outside=.5-.5*side*cos(w.z*song.bend.y);
    let bow=sin(.032*w.z+side*1.6+song.prism.z*7.);
    // Widen around the fork and open both sides through the big gaps.
    let lip=w.z-song.fork.x;
    let fork=max(0.,-side*song.fork.z)*smoothstep(-57.,-12.,lip)*(1.-smoothstep(5.,35.,lip));
    let jump=song.flight;
    let lift=step(1.,jump.z)*smoothstep(-62.,0.,w.z-jump.x)*(1.-smoothstep(0.,61.,w.z-jump.z));
    let padding=3.45*fork+3.*lift;
    let inner=6.4+.62*bow+.45*outside+padding;
    let width=5.8+4.3*outside+1.4*bow;
    let u=(x-inner)/width;
    let margin=smoothstep(1.8,4.65,x-padding);
    let room=smoothstep(.96,3.7,length((w-song.feet.xyz).xz*vec2f(1.,.46)));
    let fade=near*margin*room*(1.-smoothstep(31.,44.,x));
    if fade<.001 {return vec3f(0.);}

    let phase=song.sky[0].w;
    let flow=.052*sin(w.z*.021-phase*.57+side);
    // Reflect the spectrum back into the near corners of the chase view.
    let hue=.49+flow+side*(.045+.48*saturate(max(u,-1.43*u)));
    let dye=dispersion(hue);
    let cold=vec3f(.044,.34,1.);
    let tint=mix(dye,cold,.52*song.cue.y);
    let aa=.026+.38*foot/width;
    let strip=smoothstep(-aa,aa,u)*(1.-smoothstep(.93-aa,1.+aa,u));
    let split=min(abs(u-.29-.062*bow),abs(u-.63+.07*bow));
    let shade=smoothstep(.01,.034+aa,split);
    let lanes=strip*(.19+.81*shade)*(.84-.38*saturate(u));
    var power=.29+.31*song.music.x;
    if strip>0. {
        let band=radianceAt(u,.012*max(0.,w.z-song.feet.z));
        power+=.23*band.x+.15*band.y;
    }
    let body=tint*lanes*power;
    // Subdivisions run along the inlay, leaving the broad bands steady.
    let edge=x-inner;
    var pulse=0.;
    if abs(edge)<2. {
        let hit=percussion((w.z-song.feet.z+4.)/54.,.078);
        pulse=select(hit.x,hit.y,side>0.)*(1.-smoothstep(.8,2.,abs(edge)));
    }
    let seam=brush(edge,.096+.31*foot)+.21*brush(edge,.49);
    let line=mix(dye,vec3f(.63,.89,1.),.34+.56*song.cue.y);
    let thread=line*seam*(.43+.33*outside+.57*pulse);
    let outer=brush(u-1.09-.07*bow,.043+aa);
    let lipColor=dispersion(.49+flow+side*.54)*outer*(.22+.32*song.music.x);

    // Broken, grazing reflections on the snow between the seams. Blur
    // them along the grade so the grooves in the original snow survive.
    let mirror=reflect(ray,driftNormal(w));
    let ripple=sin(w.z*.21+w.x*1.75+bow);
    let gleam=brush(mirror.y+.065+.051*ripple,.34);
    let pool=brush(u+.11,.52)+.54*brush(u-1.32,.52);
    let wash=mix(tint,vec3f(1.,.082,.19),.56*song.cue.z);
    let glass=wash*pool*(.035+(.11+.08*song.cue.x)*gleam)*(.8+.2*ripple);
    return (body+thread+lipColor+glass)*fade;
}

// A reward parts the snow along the direction of travel. The two
// tapered edges follow the skis briefly and leave the contact dark.
fn cutLight(w:vec2f, foot:f32, hit:vec4f, force:f32, dye:vec3f) -> vec3f {
    let delta=w-hit.xy;
    let along=song.along.xy;
    let ahead=dot(delta,along)-hit.z*song.feet.w*.86;
    let x=abs(dot(delta,vec2f(along.y,-along.x)));
    let span=3.+hit.z*(7.+force*9.);
    let t=ahead/span;
    let gap=x-(1.1+hit.z*(5.+force*8.)+.41*ahead+.96*t*t);
    let sliver=brush(gap,.12+foot*.38+.14*hit.z)+.22*brush(gap,.72);
    let fade=smoothstep(.67,1.5,x)*(1.-smoothstep(.23,1.,abs(t)));
    return dye*sliver*fade*hit.w*(.36+.48*force);
}

// A pair of rings runs towards the skis on the current trajectory.
// The opening between them follows the jump. It never picks a landing.
fn airCue(index:u32)->Glider {
    let beat=song.waves[index/12u];
    let t=beat.x;
    let room=song.velocity.w-max(0.,t);
    if beat.w>=0. || t>1.04 || t< -.21 || room<.42 {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),10u,1.);
    }
    let j=index%6u;
    let side=select(-1.,1.,index%12u>=6u);
    let u=select(-1.,1.,j==1u || j==3u || j==5u);
    let h=select(-1.,1.,j==2u || j>=4u);
    let ahead=max(t,0.);
    let along=song.velocity.xyz*ahead+vec3f(0.,-4.905*ahead*ahead,0.);
    let across=vec3f(-song.along.y,0.,song.along.x);
    let spread=1.46+4.8*ahead+max(0.,-t)*13.7;
    let lead=.16-.62*ahead;
    let size=.84+2.19*ahead;
    let p=song.body.xyz+along+(spread+size*u)*side*across+vec3f(0.,lead+h*size,0.);
    let fade=smoothstep(-.2,.015,t)*(1.-smoothstep(.68,1.04,t))*smoothstep(.42,.78,room);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(u,h,side,fade*song.music.w*song.timing.y),10u,t);
}

fn sundog(uv:vec4f,dt:f32)->vec4f {
    let r=length(uv.xy);
    let theta=atan2(uv.y,uv.x+.00001);
    let near=brush(dt,.14);
    // A grab splits the rim into twelve sparks. Late readings still
    // belong to the original beat, not to the next pair of rings.
    let caught=song.along.w==2. && abs(dt+song.reward.z)<.181;
    let hit=select(0.,song.along.z,caught);
    let spin=theta+uv.z*(.8*dt+.31*hit);
    let tick=(spin+3.142)*1.909859;
    let k=u32(floor(tick+12.))%12u;
    let ink=select(vec3f(.024,.47,1.),vec3f(.018,1.,.46),uv.z>0.);
    let edge=vec3f(.62,1.,.98);
    let white=brush(r-.36-.23*hit,.045)+.32*brush(r-.24,.024);
    let extent=.57+.32*bandLevel(k)+.12*hit;
    let spoke=brush(fract(tick)-.5,.135)*smoothstep(.38,.53,r)*(1.-smoothstep(extent-.08,extent,r));
    let tail=brush(r-.68,.022)*smoothstep(-.35,.89,sin(2.*spin-3.6*dt));
    let light=white+.73*spoke+.36*tail;
    let color=mix(ink,edge,white*.75+.24*hit)*(.87+.43*near+.31*spoke);
    let aura=brush(r-.38,.17);
    let power=(.78*light+.25*aura)*(1.-smoothstep(.84,1.,r));
    return vec4f(color,uv.w*min(.94,power));
}
