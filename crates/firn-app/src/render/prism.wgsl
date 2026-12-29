
// The open ridge. All positions and sight lines share the skier's camera
// and projection. The sky and distant strata are at infinity. The crest,
// its markings, takeoffs, catches and reflected light live on real snow.
fn prismNoise(p: vec2f) -> f32 {
    var q=fract(p.xyx*vec3f(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}

fn prismIce() -> vec3f {
    return mix(vec3f(.008,.176,.88),vec3f(.008,.39,1.),song.music.x);
}
fn prismMint() -> vec3f {
    return mix(vec3f(.002,.752,.32),vec3f(.111,.99,.166),song.music.x);
}
// Piecewise linear ridgelines. The bank slope also lights the facets.
fn strata(q:f32, k:f32) -> vec2f {
    let i=floor(q);
    let a=prismNoise(vec2f(i,k));
    let b=prismNoise(vec2f(i+1.,k));
    return vec2f(mix(a,b,fract(q)),b-a);
}

// Fold the field lines toward the zenith, then light a shallow lower
// hem and a much taller comb of translucent rays. The layers move at
// different speeds, with most of their colour held through the phrase.
fn polarLight(x:f32,y:f32,layer:f32)->vec3f {
    let seed=song.prism.z*7.+layer*3.14;
    let t=song.timing.x*(.124+.059*layer)+seed;
    let swell=song.music.x;
    let wave=song.timing.w*song.timing.y;
    let drift=sin(t*.65+x*3.)*.13+layer*.31;
    let a=x+drift+.106*y*cos(5.*x+t)-.23*y*(x+.25);
    let curl=sin(6.17*a+1.1*t+.91*sin(2.42*a-.9*t));
    let pleat=.48*sin(11.1*a-1.47*t+.52*curl)+.31*cos(23.2*a+1.3*t);
    let hem=.119+layer*.142+.114*curl+.065*pleat+.03*sin(3.6*a+seed);
    let u=y-hem;
    let k=58.*a-4.7*t+4.9*curl+4.1*pleat;
    let band=.65+.35*cos(14.1*a-1.9*t+3.*curl);
    let silk=.54+.31*cos(k)+.15*sin(2.13*k-.83*t);
    let filaments=.51+.33*sin(k*4.74+3.*a)+.16*cos(k*8.32+t);
    let ray=.36+.33*silk+.31*filaments;
    let height=.073+.102*band+.084*swell+.022*silk;
    let veil=smoothstep(-.025,.024,u)*exp(-max(u,0.)/height);
    let edge=brush(u-.011,.019)+.27*brush(u+.007,.046);
    let fold=brush(u-.041-.019*pleat,.044)*band;
    let flare=.6+.4*sin(7.82*a+2.3*t+layer);
    let crest=brush(u-.024-.08*(1.-wave),.041)*wave;
    let power=(.31+.49*band+.16*curl)*(.56+.39*swell+.22*flare);
    let color=mix(vec3f(.003,.204,.89),prismMint(),smoothstep(.09,.85,.8-layer*.32+.31*curl-.58*pleat-1.32*u+.14*swell));
    let radiance=(1.44*veil*ray*ray+.48*edge+.23*fold+.19*crest*flare)*power;
    return color*radiance+vec3f(.021,.031,.093)*veil*ray;
}

fn glacierSky(ray:vec3f) -> vec3f {
    let wide=song.music.x;
    let ice=prismIce();
    let mint=prismMint();
    let seed=song.prism.z;
    let t=song.timing.x;
    let travel=frame.eye.z;
    let x=atan2(ray.x,ray.z);
    let y=ray.y;
    let toward=brush(x,.52);
    let flank=smoothstep(.14,.57,abs(x));
    let sky=mix(vec3f(.005,.012,.065),vec3f(.002,.019,.062),wide);
    let dusk=mix(vec3f(.016,.103,.375),vec3f(.008,.143,.244),wide);
    let rim=vec3f(.158,.48,.77);
    var c=sky+dusk*brush(y-.014,.19);
    // A cold, off-centre moon and slow-moving aurora give a fixed
    // bearing even when the skier is completing a full rotation.
    let pole=normalize(vec3f(.28+.11*seed,.155,1.));
    let radius=length(ray-pole);
    let disc=1.-smoothstep(.0375,.0398,radius);
    let maria=prismNoise(floor(ray.xy*81.));
    let frost=maria*.69+.31*prismNoise(floor(ray.xy*236.));
    c+=vec3f(.26,.54,.82)*(.47*brush(radius,.084)+.17*brush(radius,.217));
    c=mix(c,vec3f(1.75,2.36,2.91)*(.62+.38*frost),disc);
    let grid=vec2f(x,asin(clamp(y,-1.,1.)))*65.;
    let cell=floor(grid);
    let st=prismNoise(cell);
    let dust=length(fract(grid)-.18-.64*vec2f(st,prismNoise(cell+7.)));
    c+=vec3f(.65,.8,1.)*smoothstep(.74,1.,st)*brush(dust,.051)*smoothstep(-.05,.29,y)*1.52;
    let drapes=polarLight(x,y,0.)+polarLight(x,y,1.)*.79;
    c+=drapes*(.51+.62*song.prism.y);
    c+=rim*.35*brush(y+.02,.067);

    // Three irregular saw-toothed cirques. The nearer walls travel past
    // faster, exposing the trough beneath the skier on a sideways look.
    for(var i=0u;i<3u;i++){
        let f=f32(i);
        let k=31.+f*5.+seed;
        let arch=1.+.29*sin(3.*x+k)+.14*cos(x*13.1-k*.32);
        let shift=max(0.,.3-y);
        let parallax=.23*sin(x)*sin(travel*(.0004+f*.00021)+k);
        let u=(x+parallax+shift*arch*.25)* (4.4+.8*f)+seed*34.+f*17.;
        let a=strata(u,k);
        let b=strata(u*3.2,k+1.);
        let h=strata(u*10.2+shift*4.,k+2.);
        let lip=(.31*a.x+.098*b.x+.024*h.x)*(.49+.86*flank);
        let ridge=lip-.11-f*.105+.061*sin(x*3.7+k);
        let depth=ridge-y;
        let face=a.y+.69*b.y+.19*h.y;
        let snowline=.047+.045*sin(15.*u+3.*y)+.04*a.x;
        let slice=1.-smoothstep(.006,.016,abs(depth-snowline));
        let edge=smoothstep(-.004,.002,depth);
        let light=smoothstep(-.32,.52,face*sign(x+.015));
        let dark=mix(vec3f(.004,.018,.104),vec3f(.004,.038,.135),wide);
        let albedo=mix(ice,mint,.21+.41*flank+.13*sin(u*2.));
        let crag=vec3f(.53,.77,.99)*light*brush(depth,.047)*(.32+.4*b.x);
        let drift=brush(sin(40.*depth+sin(15.*u)),.12);
        let crest=mix(ice,mint,.38+.35*sin(u*.33+t*.3))*brush(depth-snowline,.03);
        let band=crest*(.12*drift+.064+.147*slice);
        let base=(dark*.37+albedo*(.019+light*.16)+crag+band)*
            (.68+.32*brush(depth,.19));
        let aerial=(1.-f*.48)*(.064+.41*toward);
        let faceColor=mix(base,dusk+rim*toward*.43,aerial);
        let cap=brush(depth,.0035)*(.22+.37*light)*albedo;
        c=mix(c,faceColor+cap,edge);
        c+=.045*albedo*brush(depth,.014);
    }
    c=mix(c,vec3f(.005,.014,.079)+ice*.053,smoothstep(.31,.91,-y));
    return c*(.184+.175*smoothstep(.27,1.01,linearLight(c)));
}

fn axisX(z:f32)->f32 {return song.bend.x*(1.-cos(z*song.bend.y));}

fn ridgeWidth(z:f32)->f32 {
    let f=song.flight;
    let air=smoothstep(-26.,20.,z-f.x)*(1.-smoothstep(-43.,-6.,z-f.z))*step(.1,f.z-f.x);
    let width=12.6+1.35*sin(.032*z+song.prism.z*16.);
    return max(width-5.1*air, abs(song.body.x-song.bend.z)+4.6);
}

fn glacier(source:vec3f,ray:vec3f,w:vec3f,d:f32,foot:f32,n:vec3f) -> vec3f {
    let amt=song.prism.y;
    let wide=song.music.x;
    let ice=prismIce();
    let mint=prismMint();
    let sun=daylight();
    let drift=song.timing.x;
    let pulse=song.timing.w*song.timing.y;
    let z=w.z;
    let x=abs(w.x-axisX(w.z));
    let bank=ridgeWidth(z)-x;
    let ridge=smoothstep(-.025-foot*.24,.025+foot*.24,bank)*(1.-smoothstep(115.,225.,d));
    var c=vec3f(0.);
    if ridge < .999 {
        c=glacierSky(ray);
    }
    if ridge>.001 {
        let delta=w-song.feet.xyz;
        let flatness=smoothstep(.38,.79,abs(n.y)/max(length(n),.0000001));
        let over=smoothstep(.03,.25,w.y-song.feet.y);
        let body=1.-smoothstep(.97,1.54,length(w-song.body.xyz));
        let bootMask=1.-smoothstep(.58,1.23,length(delta));
        var rider=max(body*max(1.-flatness,over),max(bootMask*over,body*song.music.w));
        if length(delta)<2. {
            for(var k=0u;k<2u;k++) {
                let rel=w-song.bases[2u*k].xyz;
                let forward=song.bases[2u*k+1u].xyz;
                let skiBase=rel-forward*clamp(dot(rel,forward),-.94,.98);
                rider=max(rider,1.-smoothstep(.058,.095,length(skiBase)));
            }
        }
        let lum=clamp(linearLight(source)/sun,0.,1.8);
        // Wind-polished snow. The centre reflects the sky in broad
        // patches. Keep high-frequency light out of the landing strip.
        let shade=mix(vec3f(.011,.041,.133),vec3f(.004,.069,.121),wide);
        let reflection=mix(ice,mint,.45+.38*sin(z*.027+w.x*.27+drift*.21));
        let stripe=.46+.25*cos(z*.15+w.x*.38)+.15*cos(z*.21-w.x*.73);
        let grain=.48+.33*sin(w.x*21.+sin(z*.19)*.48)+.17*sin(w.x*8.+sin(z*.31));
        let lane=.123+.144*brush(x,3.6)+.024*grain;
        var snow=shade+(lane+stripe*.05)*mix(vec3f(.28,.55,.98),vec3f(.21,.64,.83),wide);
        let ripples=.51+.39*sin(z*.51+x*3.4+2.62*sin(x+.18*z));
        snow+=reflection*(.023+.147*stripe+.054*ripples)*brush(bank-2.,3.3);
        snow+=vec3f(.054,.097,.16)*brush(z-song.feet.z,7.7)*brush(x,1.9);
        snow*=clamp(.18+lum*1.08,.22,1.42)*.25;
        let cornice=brush(bank-.34,.18+foot*.4)+.33*brush(bank-1.19,.16+foot*.36);
        snow+=reflection*cornice*(.033+amt*.076+pulse*.163);
        // Paired outriggers pick out the bend without enclosing the run.
        let repeatZ=fract(z/20.);
        let slash=abs(fract((z+x*.66)/17.)-.5)*17.;
        let blade=brush(slash,.203+foot*.3)*smoothstep(5.,6.5,x)*(1.-smoothstep(7.,8.4,x));
        snow+=ice*blade*(.14+.29*pulse);
        let shelf=smoothstep(3.8,7.3,x)*(1.-smoothstep(57.,106.,d));
        let streak=sin(6.*x+.17*z+sin(.061*z))+.43*cos(x*11.1-z*.48);
        let rime=brush(streak,.14+min(.27,foot));
        snow+=mix(ice,mint,.34)*(.009+.027*rime)*shelf*stripe;
        let r=song.rail[0];
        if song.rail[1].w>0. {
            let lengthBox=song.rail[1].z-r.z;
            let a=w.z-r.z;
            let onBox=smoothstep(-1.2,.07,a)*(1.-smoothstep(lengthBox-.1,lengthBox+.27,a));
            let boxX=x;
            let core=(1.-smoothstep(r.w-.04,r.w+.15,boxX))*onBox;
            snow=mix(snow,vec3f(.005,.018,.042)+vec3f(.038,.51,.61)*(.042+.034*repeatZ),core);
            snow+=onBox*brush(boxX-r.w,.092+foot*.46)*vec3f(.44,1.,.31)*(.76+.4*pulse);
        }
        let ramp=song.flight;
        if ramp.z>0. {
            let lip=z-ramp.x;
            let catchZ=z-ramp.z;
            let kick=smoothstep(-112.,-57.,lip)*(1.-smoothstep(.08,3.,lip));
            let landing=smoothstep(-65.,-15.,catchZ)*(1.-smoothstep(17.,68.,catchZ));
            let gate=brush(x-4.9,.11+foot*.29)+.111*brush(x-5.2,1.3);
            let lipMark=brush(lip,.29+foot*.42)*smoothstep(.53,3.1,x);
            let mark=brush(catchZ+max(0.,x-1.)*.54,.5+foot*.45)*smoothstep(1.,2.3,x);
            snow+=vec3f(.22,.75,1.)*(.23+.13*amt)*(gate*kick+lipMark);
            snow+=vec3f(.23,1.,.64)*(.52+.14*amt)*(gate*landing+mark);
        }
        let near=1.-smoothstep(54.,145.,d);
        let fx=(contour(w,foot)*1.33)*(1.-body*.69);
        let pool=reflection*(.18+1.51*pulse)*brush(length(delta),2.41);
        snow+=(fx*.74+pool*.154)*song.timing.y*near;
        snow=mix(snow,ice*.18+mint*.1,smoothstep(69.,190.,d));
        let suit=source/sun*1.09+ice*(.07+.16*pulse)*pow(saturate(1.-abs(dot(ray,n/max(length(n),1.e-7)))),3.);
        c=mix(c,mix(snow,suit,rider),ridge);
    }
    return c*sun*(.72+.17*amt);
}

// Each crown is two facets meeting at a ridge, a pair of side planes
// running down to the abyss. Rows are emitted far to near.
fn iceBlade(index:u32) -> Glider {
    let spike=index/18u;
    let row=song.ridges[spike/4u];
    let side=select(-1.,1.,spike%2u>0u);
    let inner=f32((spike/2u)%2u);
    let seed=vec2f(row.x*side,.7+inner*4.+song.prism.z);
    let v=prismNoise(seed);
    let u=prismNoise(seed-39.);
    let j=prismNoise(seed+5.);
    let z=row.x + (u-.5)*10.;
    let width=(8.1+v*12.)*(1.-.58*inner);
    let x=axisX(z)+side*(35.+29.*u+width-inner*22.);
    let span=z-song.body.z;
    let attack=song.timing.w*song.timing.y;
    let energy=clamp(.61*row.z+.25*song.music.x+.14*row.w,0.,1.);
    let lean=side*(v*16.-5.6);
    let skew=side*width*(.5+.64*u);
    let tilt=side*(2.1+2.8*inner);
    let a=1.-smoothstep(95.,303.,span);
    let near=1.-smoothstep(20.,126.,abs(span));
    let summit=row.y + (u*u*46.+v*15.+(energy*13.-7.))*(1.-inner*.82)
        + 2.+j*5.+(inner-1.)*v*6.;
    let y=row.y-43.-29.*j;
    let bottom=vec3f(x+lean*1.8+tilt,y,z+width*u);
    let top=vec3f(x-lean+skew,summit,z);
    let low=bottom+vec3f(-tilt*1.6,0.,-width*1.3);
    let high=mix(top,low,.29+.36*j)+vec3f(tilt,-width*1.3,-width);
    let outer=top+vec3f(side*width*(.4+v),-width*(.71+1.7*v),width*j);
    let closer=top-vec3f(side*width*1.24,width*(1.38+1.24*j),width*.37);
    let r=index%18u;
    let inside=r>=9u;
    let corner=select(outer,closer,inside);
    let base=bottom+vec3f(select(1.,-1.,inside)*side*width*1.37,0.,0.);
    let n=r%9u;
    var p=corner;
    if n==0u || n==3u {p=high;}
    if n==1u {p=top;}
    if n==4u || n==6u {p=low;}
    if n==7u {p=base;}
    let h=saturate((p.y-y)/max(1.,summit-y));
    let primary=mix(prismIce(),prismMint(),smoothstep(.15,.82,j+.17*side));
    let glow=.027+energy*.086+near*attack*.025;
    let face=select(.16,1.,inside);
    let edge=select(.06,1.,n==0u || n==1u);
    let tint=vec3f(.002,.013,.047)+primary*glow*(.11+h*h*.81)*face;
    let lit=(.046+energy*.093+near*.082*attack)*edge*primary;
    let flare=pow(max(0.,h),7.)*(.125+.224*energy+.13*attack*near);
    let sunlight=mix(primary,vec3f(.37,.57,.94),.66)*flare;
    let color=select(tint,tint+lit*.71+sunlight,n<3u);
    let haze=mix(prismMint(),vec3f(.044,.11,.32),.58)*.135;
    let seam=select(0.,1.,n==1u|| n==0u || n==3u || n==4u || n==6u);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(mix(haze,color,a),seam),4u,1.);
}

// Near a jump, two sprays of pale ice bend away from the takeoff.
// Leave the centre of the jump and the sky above the lip completely open.
fn flareWing(index:u32) -> Glider {
    let item=index/(32u*6u);
    let marker=song.arches[item];
    if marker.w<.1 || song.prism.y<.5 {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),5u,1.);
    }
    let j=index%6u;
    let side=select(-1.,1.,(index/96u)%2u==1u);
    let t=(f32((index/6u)%16u)+select(0.,1.,j==2u || j>=4u))*.0625;
    let edge=select(-1.,1.,j==1u || j==3u || j==5u);
    let k=f32(item);
    let span=marker.x-song.body.z;
    let bloom=brush(span,21.)*(.45+.55*song.timing.w);
    let height=4.1+6.6*marker.z+4.7*bloom+.9*sin(k*2.1);
    let flare=(1.-t*t)*(.43+1.33*t+.67*bloom);
    let x=6.4+.65*k+3.7*t+8.3*t*t+edge*flare;
    let p=vec3f(axisX(marker.x)+x*side,marker.y+t*height,marker.x-4.1*t);
    let opacity=smoothstep(-8.,-.4,span)*(1.-smoothstep(81.,150.,span));
    let band=(1.-t*t*t)*(.35+.46*bloom)*opacity;
    let tint=.31+.36*t+.25*sin(k*1.4+song.timing.x*.37);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(edge,tint,t,band),5u,1.);
}
// A pair of curtains folds up out of the valley. Interpolate the same
// fixed rows as the ice so the lower folds stay on the bend through turns.
// Lift them clear of the snow on the big gaps.
fn boreal(index:u32) -> Glider {
    let side=select(-1.,1.,index>=600u);
    let j=index%6u;
    let k=(index%600u)/6u+select(0u,1u,j==2u||j>=4u);
    let i=min(24u,k/4u)+1u;
    let t=f32(k-(i-1u)*4u)*.25;
    let edge=select(-1.,1.,j==1u||j==3u||j==5u);
    let p=song.ridges[i-1u];
    let a=song.ridges[i];
    let b=song.ridges[i+1u];
    let q=song.ridges[i+2u];
    let z=mix(a.x,b.x,t);
    let h=a.y+.5*t*((b.y-p.y)+t*((2.*p.y-5.*a.y+4.*b.y-q.y)+t*(3.*(a.y-b.y)-p.y+q.y)));
    let f=song.flight;
    let u=saturate((z-f.x)/max(1.,f.z-f.x));
    let lift=sin(u*3.141593)*step(1.,f.z-f.x);
    let peak=mix(20.,38.,saturate((f.z-f.x-117.)/58.));
    let stamp=song.timing.x;
    let turn=.047*z+side*1.22+song.prism.z*6.-.43*stamp;
    let fold=.4*sin(.083*z+side*2.+stamp*.38)+sin(turn);
    let swell=song.music.x;
    let thick=10.2+6.65*swell+lift*5.12;
    let x=axisX(z)+side*(22.1+4.3*cos(turn)+lift*3.8+edge*thick*sin(turn*.64)*.36);
    let y=h+4.75+4.88*fold+2.8*swell+lift*peak*.81+thick*(edge+.36);
    let color=.5+.49*sin(turn*.37+side*1.47+stamp*.55);
    return Glider(onScreen(vec3f(x,y,z)-frame.eye.xyz),vec4f(edge,color,z-song.body.z,side),6u,1.);
}

// The wave brightens a moving fold of the curtain. The upper rays
// taper as they climb, leaving the mountain visible through the veil.
fn shimmer(uv:vec4f) -> vec4f {
    let t=song.timing.x;
    let span=uv.z;
    let open=smoothstep(-61.,-32.,span)*(1.-smoothstep(100.,229.,span));
    let z=span+song.body.z;
    let k=z*.216+.19*t+uv.w*2.53;
    let fold=sin(k)+.28*sin(k*3.1+.44*t);
    let d=uv.x+.49+.091*fold;
    let u=2.62*k+2.08*fold+t*.46+uv.x*.46;
    let fine=.49+.31*sin(u*3.32)+.19*sin(u*8.45);
    let strand=(.68+.29*sin(u))*(.46+.54*fine);
    let edge=brush(d,.055)*.66+.32*brush(d-.089,.068);
    let veil=smoothstep(-.22,.075,d)*(1.-smoothstep(.047,1.49,d));
    var wave=0.;
    var color=mix(prismIce(),prismMint(),saturate(.13+.92*uv.y+.29*fold-d*.16));
    for(var i=0u;i<9u;i++) {
        let a=song.waves[i];
        if a.z<.001 { break; }
        let front=max(a.x*36.,-a.x*145.);
        let near=brush(span-front-d*4.4,6.);
        let power=smoothstep(-.49,-.156,a.x)*(1.-smoothstep(.6,1.45,a.x));
        wave+=near*power*(.62+.38*a.z);
    }
    let reward=brush(span-song.reward.z*117.,8.)*song.along.z;
    let surge=saturate(wave+.084*song.timing.w);
    let crest=brush(d-.06-.31*(1.-surge),.061);
    let bright=edge*.7+veil*strand*(.79+.23*surge)+crest*surge*.58;
    let shine=color*(.31+.42*surge)+vec3f(.16,.31,.19)*reward;
    let fade=(1.-smoothstep(.77,1.,abs(uv.x)))*song.timing.y*open;
    return vec4f(shine,min(.7,bright*(.48+.099*song.music.x+.14*surge+.17*reward))*fade);
}

// Wind catches the light in the space between the two curtains. Each
// needle belongs to a fixed pocket of air, long enough to trace parallax
// through a banking camera. It fades before reaching the lens.
fn spindrift(index:u32) -> Glider {
    let particle=index/6u;
    let row=song.ridges[15u+particle/18u];
    let seed=vec2f(row.x,f32(particle%18u)+song.prism.z);
    let side=select(-1.,1.,particle%2u!=0u);
    let a=prismNoise(seed);
    let b=prismNoise(seed+31.);
    let c=prismNoise(seed-17.);
    let z=row.x+(a-.5)*19.;
    let f=song.flight;
    let u=saturate((z-f.x)/max(1.,f.z-f.x));
    let lift=sin(u*3.141593)*step(1.,f.z-f.x);
    let gap=mix(18.,38.,saturate((f.z-f.x-117.)/58.));
    let h=row.y-.28*(z-row.x)+lift*gap;
    let x=axisX(z)+side*(5.25+10.8*c);
    let wind=sin(.073*z+song.timing.x*1.42+8.*a);
    let y=h+1.81+14.*b-6.*lift+wind*.63;
    let p=vec3f(x,y,z)-frame.eye.xyz;
    let dist=length(p);
    let span=z-song.body.z;
    let energy=song.timing.w;
    let fast=.18+.32*song.music.x+.18*energy+.68*song.music.w+.43*song.along.z;
    let j=index%6u;
    let edge=select(-1.,1.,j==1u||j==3u||j==5u);
    let t=select(-1.,1.,j==2u||j>=4u);
    let toward=normalize(vec3f(song.bend.w+.14*wind,-.30+.13*wind,1.));
    let across=normalize(cross(p,toward)+vec3f(.00001));
    let halfWidth=.022+.05*b+.0018*dist;
    let tail=(.31+1.24*c)*(.39+fast);
    let pos=onScreen(p+edge*across*halfWidth+t*toward*tail);
    let alpha=smoothstep(4.8,9.,dist)*(1.-smoothstep(31.,68.,dist))*
        smoothstep(-40.,-21.,span)*(.26+.46*fast)*(.5+.5*a);
    return Glider(pos,vec4f(edge,t,c,alpha),7u,1.);
}

// A two-pole cloth panel anchored across the real track. Positive stick
// travel is screen right, i.e. toward negative world X in the chase view.
fn post(index:u32) -> Glider {
    let flag=song.gates[index/6u];
    if flag.w==0. {return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),8u,1.);}
    let j=index%6u;
    let x=select(-.31,2.24,j==1u || j==3u || j==5u);
    let y=select(-.12,2.91,j==2u || j>=4u);
    let along=song.bend.x*song.bend.y*sin(flag.z*song.bend.y)*x*flag.w;
    let p=flag.xyz+vec3f(-flag.w*x,y-.22*along,along);
    let dt=(flag.z-song.body.z)/36.;
    return Glider(onScreen(p-frame.eye.xyz),vec4f(x,y,dt,flag.w),8u,1.);
}

fn pennant(uv:vec4f, pixel:f32) -> vec4f {
    let x=uv.x;
    let y=uv.y;
    let beat=brush(uv.z,.112)*song.prism.y;
    let ink=select(vec3f(.014,.225,.74),vec3f(.006,.44,.253),uv.w>0.);
    let hem=select(vec3f(.08,.69,1.),vec3f(.3,1.,.52),uv.w>0.);
    let snow=vec3f(.83,.98,1.);
    let night=vec3f(.006,.025,.065);
    let mast=min(abs(x),abs(x-1.91));
    let postWidth=.048+.011*(1.-saturate(y/2.7));
    let edge=max(max(mast-postWidth,y-2.69),-y-.1);
    let pole=1.-smoothstep(-pixel,pixel,edge);
    let cap=smoothstep(2.46,2.49,y);
    let tape=1.-smoothstep(.043,.067,min(abs(y-.57),abs(y-.74)));
    let stripe=mix(ink,snow,max(tape,cap));
    var color=mix(night,stripe,.46+.54*brush(mast,.032))+cap*beat*hem;
    let wave=sin(5.*x+song.timing.x*3.)*x*(1.91-x);
    let v=y-1.7-.046*wave;
    let w=max(abs(v)-.66,abs(x-.955)-.955);
    let cloth=1.-smoothstep(-pixel,pixel,w);
    // White chevrons distinguish the cues even in monochrome.
    let inset=x- (.51-abs(v))*.84;
    let mark=max(abs(v)-.46,min(abs(inset-.49),abs(inset-1.08))-.15);
    let arrow=1.-smoothstep(-pixel,pixel,mark);
    let outline=1.-smoothstep(.026,.026+pixel,abs(w));
    var bib=ink*(.52+.19*wave+.28*x+.28*beat);
    bib=mix(bib,night,.39*brush(w+.105,.071));
    bib=mix(bib,hem,outline);
    bib=mix(bib,snow*(.99+.37*beat),arrow);
    color=mix(color,bib,cloth);
    let lit=brush(mast,.12)*(1.-smoothstep(2.62,2.87,y))*(.15+.28*beat)*song.prism.y;
    let fade=smoothstep(-.11,.032,uv.z)*(1.-smoothstep(1.78,2.49,uv.z));
    return vec4f(mix(hem,color,max(pole,cloth)),fade*max(lit,max(pole,cloth)));
}
