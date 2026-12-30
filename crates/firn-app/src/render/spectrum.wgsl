// Read one of the twelve live bands. The lower four flex the
// snow and the higher bands lift the rim of the bowl.
fn bandLevel(k:u32) -> f32 {
    return song.spectrum[k/4u][k%4u];
}

fn spectrumEnergy() -> vec3f {
    let weight=vec4f(.25);
    return vec3f(dot(song.spectrum[0],weight),dot(song.spectrum[1],weight),dot(song.spectrum[2],weight));
}

// A fold of light travels out across each bank on a beat. Neighbouring
// vertices share position and height, like a continuous contour in the
// snow. Keep the open face and both sides of each fork free of geometry.
fn swell(index:u32) -> Glider {
    let slot=index/144u;
    let root=song.fans[slot];
    let beat=song.waves[slot];
    if beat.z<.01 {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),9u,1.);
    }
    let side=select(-1.,1.,index%144u>=72u);
    let j=index%6u;
    let k=(index/6u)%12u+select(0u,1u,j==2u || j>=4u);
    let u=f32(k)/12.;
    let h=select(-1.,1.,j==1u || j==3u || j==5u);
    // The inner shoulder plays the live bass. The outer tips carry
    // the earlier high frequencies away from the passing beat.
    let trace=radianceAt(u,.39*u);
    let level=.5*bandLevel(min(11u,k))+.5*trace.x;
    let bass=bandLevel(1u);
    let phase=song.sky[0].w;
    let bow=sin(u*3.141593);
    let offset=root.x*.051+song.prism.z*3.+side*.74;
    let rise=brush(beat.x-.084+.25*u,.26);
    let crest=.55+.45*cos(4.9*u+offset-phase*.84);
    let across=10.6+23.*u+bow*(2.6*sin(offset-phase*.91)+2.1*rise);
    let v=saturate((across-6.8)/21.);
    let y=mix(mix(root.y,root.z,saturate(2.*v)),root.w,saturate(2.*v-1.));
    let z=root.x-2.9*bow+3.4*u;
    let lift=bow*(.47+4.1*crest+2.4*level+2.*bass+3.7*rise+3.*trace.y);
    let thickness=.76+.95*crest+1.36*rise+1.1*level;
    let p=vec3f(axisX(z)+side*across, y+.27+lift+h*thickness,z);
    let show=smoothstep(-.27,.08,beat.x)*(1.-smoothstep(1.73,2.38,beat.x));
    let heat=.5+.49*sin(5.6*u+offset+phase*1.4+1.4*trace.y);
    let strength=bow*(.43+.43*level+.24*song.music.x+.38*rise+.39*trace.y)*show*song.timing.y;
    return Glider(onScreen(p-frame.eye.xyz),vec4f(h,u,heat,strength),9u,1.);
}

fn crestLight(uv:vec4f)->vec4f {
    let edge=uv.x;
    let strand=sin(8.*uv.y+song.sky[0].w*1.36);
    let sheen=brush(edge-.17*strand,.124)+.38*brush(edge,.52);
    let echo=brush(edge+.46+.19*strand,.066)+.58*brush(edge-.51,.074);
    let ink=polarDye(uv.z);
    let frost=ink+.24*vec3f(.41,.81,1.)*sheen;
    let light=mix(frost,polarDye(1.-uv.z),saturate(echo));
    let fade=1.-smoothstep(.68,1.,abs(edge));
    return vec4f(light,min(.81,(.65*sheen+.47*echo)*uv.w)*fade);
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

// The beat leaves the course and opens a bow on each side of the
// skier. Its two rims travel together for half a second. Crossfade the
// overlapping wakes before the oldest one leaves the beat list.
fn wakeFront(distance:f32, foot:f32) -> vec2f {
    var light=vec2f(0.);
    for(var i=0u;i<3u;i++) {
        let beat=song.waves[i];
        if beat.z<.001 || beat.x>.09 { break; }
        let t= -beat.x;
        let gap=distance-1.8-(33.+8.*song.music.x)*t;
        let rise=smoothstep(-.09,.072,t)*(1.-smoothstep(.31,.545,t));
        let span=.49+.93*foot+.73*max(0.,t);
        let curl=brush(gap,span)+.47*brush(gap,2.9*span);
        let echo=brush(gap+1.93,span*.62)+.48*brush(gap+3.4,span*.52);
        light+=vec2f(curl,echo)*beat.z*rise;
    }
    return light;
}

// Reflect the curtain, then let each frequency flow across the bowl
// in source time. Most of the colour lives outside the guide lines.
fn tide(w:vec3f, x:f32, foot:f32, d:f32, ray:vec3f) -> vec3f {
    let open=smoothstep(1.28,4.55,x)*smoothstep(.97,3.7,abs(w.x-song.body.x));
    let near=(1.-smoothstep(69.,142.,d))*(1.-smoothstep(.21,.73,foot));
    if near*song.timing.y<.001 { return vec3f(0.); }
    let phase=song.sky[0].w;
    let section=song.music.x;
    let energy=spectrumEnergy();
    let a=sin(.117*w.z+.31*w.x+.82*phase);
    let b=cos(.084*w.z-.39*w.x-.58*phase+.82*a);
    let wave=.63*a+.37*b;
    let swell=sin(.17*w.z+.48*w.x+1.58*wave-.68*phase);
    let normal=driftNormal(w);
    let mirror=reflect(ray,normal);
    let u=atan2(mirror.x,mirror.z)+.128*wave;
    let v=mirror.y+.19+.093*swell+.072*wave;
    let image=polarLight(u,v,0.,1.);
    let grazing=1.-saturate(abs(dot(ray,normal)));
    let sheen=.28+.53*grazing*grazing;
    let glass=image*sheen*(.73+.25*wave+.29*energy.y);

    let ahead=w.z-song.body.z;
    let fold=x+.062*ahead+1.74*wave+.74*swell;
    let pitch=.5+.49*sin(.079*ahead+.23*x+.74*b-.96*phase);
    let age=saturate(fold/39.);
    let band=radianceAt(pitch,age)*(1.-smoothstep(.83,1.,age));
    let front=wakeFront(fold,foot);
    let hit=percussion((x+.13*ahead+.96*wave)/28.,.043+.025*foot);
    let heat=.5+.49*sin(.32*x+.094*w.z-1.7*phase+1.33*swell+2.7*section);
    let dye=polarDye(heat);
    let rim=polarDye(1.-heat);
    let roll=.132*w.z+.52*x+(1.46+.87*section)*wave+.89*swell
        -1.74*phase+energy.x*.91+.93*band.y;
    let width=.113+foot*.72;
    let edge=brush(sin(roll),width);
    let split=brush(sin(roll+.42+.17*b),width*.72);
    let fine=brush(sin(2.*roll-.57*swell),width*.69)*(1.-smoothstep(.076,.31,foot));
    let veins=dye*(.59*edge+.23*fine*energy.z)+rim*.39*split;
    let current=veins*(.33+.42*section+.67*band.x+.63*band.y);
    let surge=(dye*front.x+rim*front.y)*(.61+.39*energy.x+.45*band.y);
    let pool=dye*(.07+.08*b+.052*swell+.32*band.y)*(.51+.73*section+.47*band.x);
    let frost=frostField(w,x,foot,band,front);
    let attack=polarDye(.04)*hit.x+polarDye(.95)*hit.y;
    let snow=(.08+.31*open)*glass+(.36*current+.76*surge+.22*max(pool,vec3f(0.)))*open
        +frost*(.44+.19*section)+attack*open*(.44+.37*section);
    // Compress the overlaps without bleaching the individual strands.
    return snow*(near*song.timing.y/(1.+.59*linearLight(snow)));
}

// A higher ribbon crosses the main curtains. The bands travel from
// the hem along the folds, leaving the last 1.88 s of attacks visible.
fn upperCurrent(ray:vec3f) -> vec3f {
    let x=atan2(ray.x,ray.z);
    let y=ray.y;
    let phase=song.sky[0].w;
    let section=song.music.x;
    let p=phase*1.17+song.prism.z*4.;
    let roll=sin(3.6*x+p*.94+.73*sin(5.2*x-.7*p));
    let k=x+.11*roll-.18*y*sin(3.*x+1.3*p);
    let wave=sin(7.4*k-1.46*p+.85*roll);
    let hem=.163+.072*roll+.055*wave+.071*section+.074*song.sky[1].w;
    let h=y-hem;
    let pitch=.5+.494*sin(2.72*k-.62*p+.46*wave);
    let age=saturate(.094+.34*abs(k)+1.7*h);
    let band=radianceAt(pitch,age);
    let edge=h-.041*band.x-.057*band.y;
    let split=.039+.073*section+.022*wave+.059*band.y;
    let stream=brush(edge,.009)+.34*brush(edge,.038);
    let glint=brush(edge-split,.0062)+.46*brush(edge+split*.58,.0054);
    let veil=brush(edge-.43*split,.57*split);
    let rays=.5+.5*sin(104.*k+5.3*wave-3.7*p);
    let heat=.5+.495*cos(6.*k+1.5*p+.92*wave+2.98*section);
    let body=polarDye(heat)*(stream+veil*(.39+.51*rays));
    let crown=polarDye(1.-heat)*(glint+.31*veil*rays);
    let power=(.21+.39*section+.65*band.x+.84*band.y)*(.69+.31*roll);
    return (body+.81*crown)*power;
}

fn halo(ray:vec3f, pole:vec3f, radius:f32)->vec3f {
    if song.timing.y<.001 { return vec3f(0.); }
    let trails=upperCurrent(ray)*smoothstep(.044,.143,radius);
    if radius<.038 || radius>.28 { return trails*song.timing.y; }
    let east=normalize(cross(vec3f(0.,1.,0.),pole));
    let north=cross(pole,east);
    let a=atan2(dot(north,ray),dot(east,ray));
    let q=a+.14*song.sky[0].w;
    let level=radianceAt(.5-.5*cos(2.*q),.037);
    let reach=.088+.047*level.x+.091*level.y;
    let radiusInIce=radius/(.9+.26*song.music.x+.09*song.sky[1].w);
    let spoke=brush(sin(36.*q),.36)*smoothstep(.052,.081,radiusInIce)
        *(1.-smoothstep(reach-.032,reach+.027,radiusInIce));
    let r=radiusInIce-.122-.009*sin(q*3.);
    let rim=brush(r,.0041)+.47*brush(r+.024,.0029);
    let ice=polarDye(.52+.41*cos(q*3.));
    let corona=ice*(.39*rim+.81*spoke)*(.39+.64*level.x+.49*level.y);
    return (trails+corona*(1.-smoothstep(.22,.28,radius)))*song.timing.y;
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
