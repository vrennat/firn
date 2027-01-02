// Read one of the twelve live bands.
fn bandLevel(k:u32) -> f32 {
    return song.spectrum[k/4u][k%4u];
}

// Keep the curtains out beyond the shoulders. Sound travels through
// these stationary folds even while the rider traverses the whole face.
fn beamCurtain(index:u32) -> Glider {
    let slot=index/12u;
    let wave=song.waves[slot];
    let root=song.fans[slot];
    let side=select(-1.,1.,index%12u>=6u);
    let j=index%6u;
    let edge=select(-1.,1.,j==1u || j==3u || j==5u);
    let h=select(0.,1.,j==2u || j>=4u);
    let seed=prismNoise(vec2f(root.z,side));
    let show=smoothstep(45.,98.,wave.x)*(1.-smoothstep(245.,303.,wave.x));
    let lean=14.+9.*seed+6.*song.balance.y;
    let column=acrossRidge(root.x+side*(73.+seed*23.),328.+64.*seed);
    let x=column.x+side*(h*lean+edge*(6.+4.*h));
    let y=-6.+h*(44.+11.*wave.y+7.*wave.z);
    let p=vec3f(x,root.y+y,root.z+5.*h);
    let hue=.48+side*(.16+.23*wave.w);
    let power=show*column.y*song.timing.y*song.cue.w*(.24+.24*wave.y+.18*wave.z);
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

// Broad, broken reflections over the banks. Leave the underlying
// ridges and the grain of the snow visible right up to the crest.
fn tide(w:vec3f, offset:f32, d:f32, ray:vec3f) -> vec3f {
    let x=abs(offset);
    let flank=.16+.84*smoothstep(1.4,31.,x);
    let near=(1.-smoothstep(82.,158.,d))*song.timing.y;
    if flank*near<.001 {return vec3f(0.);}
    let side=smoothstep(-7.,7.,offset)*2.-1.;
    let bow=sin(.032*w.z+side*1.6+song.prism.z*7.);
    let ripple=sin(w.z*.21+w.x*1.75+bow);
    let mirror=reflect(ray,driftNormal(w));
    let gleam=brush(mirror.y+.065+.051*ripple,.34);
    let tint=polarDye(.5+side*(.21+.16*bow));
    let wash=mix(tint,vec3f(1.,.082,.19),.46*song.cue.z);
    let row=clamp((song.ridges[0].x-w.z)/19.,0.,26.);
    let hit=mix(song.ridges[u32(row)].w,song.ridges[u32(row)+1u].w,fract(row));
    let runnel=sin(w.x*.33+w.z*.1+2.3*bow);
    let tintLevel=.042+(.082+.062*song.cue.x)*gleam+.12*hit+.048*song.timing.w;
    return wash*flank*near*tintLevel*(.76+.18*ripple+.24*runnel);
}

// Keep a blue core in the bass. The high strands take the same
// section colour on the snow, the banks and the curtains above.
fn auroraInk(strike:vec2f) -> vec3f {
    let low=mix(vec3f(.018,.53,1.22),prismIce()*1.25,.46);
    let high=prismMint()*1.18;
    return (low*strike.x+high*strike.y)*song.timing.y;
}

// The folds are part of the snow, across the whole run and out past the
// last gates. They never go out in a quiet passage, so a loud entry only
// brightens them. Bass moves out along them and treble flows in.
fn lightWings(offset:f32,p:vec2f,foot:f32) -> vec3f {
    let x=abs(offset);
    let mask=1.-smoothstep(.19,.63,foot);
    if mask<.001 || song.timing.y<=0. {return vec3f(0.);}
    let z=p.y;
    // Rest the eye a little in the middle without drawing a path there.
    let middle=mix(.5,1.,smoothstep(0.,17.,x));
    // Both sides are alike at the ridge, where they meet those of the next valley.
    let lean=offset*(1.-smoothstep(.27,.49,x/song.bend.z));
    let side=lean/sqrt(lean*lean+30.);
    let bend=sin(.062*z+side*1.27+.31*sin(z*.137+lean*.18));
    let r=sqrt(x*x+4.)*(1.+.18*bend)+1.24*bend;
    let u=.5-.5*cos(r*.168);
    let fold=.5+.5*sin(r*.58+.045*z);
    let at=max(0.,r-1.5-.84*fold)/54.;
    // A bass hit starts in the middle. Let it gather on the way out, or the
    // snow under the skier lights up all at once.
    let front=percussion(at,.034)*vec2f(smoothstep(.02,.24,at),smoothstep(.0,.16,at));
    let age=at*.9;
    // After a quiet passage let the light swell for most of a second.
    let before=radianceAt(u,age+.42);
    let band=radianceAt(u,age)*mix(.3,1.,smoothstep(.02,.35,before.x));
    let rays=brush(sin(r*2.23+.51*fold),.25+.83*foot);
    let tint=auroraInk(vec2f(1.-fold,fold));
    let calm=.15+.10*song.music.x;
    let thread=tint*(calm+.45*band.x+.70*band.y)*(.18+.96*rays);
    let flare=auroraInk(front)*(.34+.48*rays);
    let clear=openSnow(p);
    let frost=frostField(p.x-axisX(z),p,foot,band,front,clear)*song.timing.y;
    return mask*(middle*mix(.16,1.,clear)*(thread+flare)+frost*(.34+.10*song.music.x));
}

// Trace the shoulder of the same compact bank the solver displaces.
// A broad sheen climbs a rise or sinks into a hollow. No route markers.
fn catchLight(p:vec2f,foot:f32) -> vec3f {
    let b=song.swell;
    let delta=p-b.xy;
    let q=dot(delta,delta)*b.w;
    if abs(b.z)<.001 || q>=1. {return vec3f(0.);}
    let u=1.-q;
    let rise=smoothstep(.0,.68,abs(b.z));
    let slope=24.*q*u*u*sqrt(q*b.w)*abs(b.z);
    let shear=delta*sqrt(b.w);
    let wind=.5+.5*sin(12.*shear.x+5.*shear.y);
    let lit=.48+.52*saturate(.5-sign(b.z)*shear.y+.43*shear.x);
    let contour=brush(q-.42-.03*wind,.036+min(.09,foot*sqrt(b.w)));
    let hue=select(vec3f(.066,.59,1.55),vec3f(1.3,.49,.18),b.z>0.);
    let wash=mix(hue,prismMint(),.32);
    return lit*rise*(wash*(.12*u*u*u*(1.+3.*q)+slope*1.74)+hue*contour*.27);
}

// Two slivers part along the actual path away from the impact.
fn cutLight(w:vec2f, foot:f32, hit:vec4f, force:f32, dye:vec3f) -> vec3f {
    let delta=w-hit.xy;
    let path=song.feet.xz-hit.xy;
    let travel=length(path);
    // The impact and the bindings coincide on the first frame.
    let along=select(song.along.xy,path/max(.01,travel),travel>.01);
    let ahead=dot(delta,along)-travel*.82;
    let x=abs(dot(delta,vec2f(along.y,-along.x)));
    let span=2.3+hit.z*(4.+force*5.);
    let t=ahead/span;
    let gap=x-(.78+hit.z*(2.2+force*4.)+.31*ahead+.64*t*t);
    let sliver=brush(gap,.12+foot*.38+.14*hit.z)+.22*brush(gap,.72);
    let fade=smoothstep(.4,1.02,x)*(1.-smoothstep(.23,1.,abs(t)));
    return dye*sliver*fade*hit.w*(.24+.29*force);
}
