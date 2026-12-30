
// The open ridge. All positions and sight lines share the skier's camera
// and projection. The sky and distant strata are at infinity. The crest,
// its markings, takeoffs, catches and reflected light live on real snow.
fn prismNoise(p: vec2f) -> f32 {
    var q=fract(p.xyx*vec3f(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}

fn prismIce() -> vec3f {
    return song.sky[0].rgb*(.91+.17*song.music.x);
}
fn prismMint() -> vec3f {
    return song.sky[1].rgb*(.9+.12*song.music.x);
}

// Cobalt and amber add to near-white where their reflections overlap.
// Take out some of that common component before tone mapping. Leave
// the neutral markings, moon, skier and middle of the run alone.
fn clearIce(c:vec3f, amount:f32) -> vec3f {
    let base=max(0.,min(c.r,min(c.g,c.b)));
    let top=max(.001,max(c.r,max(c.g,c.b)));
    let fog=base*.74*amount*smoothstep(.12,.47,1.-base/top);
    let dye=c-vec3f(fog);
    return dye*(1.+min(.34,fog/(.21+linearLight(dye))));
}
// Piecewise linear ridgelines. The bank slope also lights the facets.
fn strata(q:f32, k:f32) -> vec2f {
    let i=floor(q);
    let a=prismNoise(vec2f(i,k));
    let b=prismNoise(vec2f(i+1.,k));
    return vec2f(mix(a,b,fract(q)),b-a);
}

// Sweep the spectrum from one flank of the valley to the other.
// Bow the rays toward the zenith. The body of each band hangs in
// the sky, its transients climbing from the hem as brighter knots.
fn polarLight(x:f32,y:f32,layer:f32,rough:f32)->vec3f {
    let seed=song.prism.z*7.+layer*3.14;
    let phase=song.sky[0].w;
    let gust=song.sky[1].w;
    let t=phase*(.72+.26*layer)+seed;
    let swell=song.music.x;
    let push=sin(4.6*x+t*.88+1.7*layer);
    let drift=sin(t*.73+x*3.)*.145+layer*.31;
    let a=x+drift+.14*y*cos(5.*x+t)-.23*y*(x+.25)+.041*gust*push;
    let curl=sin(5.26*a+1.1*t+.91*sin(2.42*a-.9*t));
    let pleat=.52*sin(11.1*a-1.47*t+.52*curl)+.26*cos(22.2*a+1.3*t);
    let hem=.076+layer*.128+.092*curl+.063*pleat+.032*sin(3.6*a+seed)
        +.066*gust*(.63+.37*push)+.035*sin(.61*phase+3.7*x);
    let u=y-hem;
    if u< -.112 || u>.84 {return vec3f(0.);}
    let pitch=.5+.495*sin(2.*(a-.31*layer)+.41*layer+.16*pleat);
    let age=max(0.,u)/(.43+.083*swell+.086*layer);
    let band=radianceAt(pitch,age)*(1.-smoothstep(.79,1.,age));
    let k=58.*a-2.3*t+4.9*curl+3.1*pleat;
    let silk=.55+.32*cos(k)+.13*sin(2.13*k-.53*t);
    let strands=.51+.33*sin(k*4.34+3.*a)+.16*cos(k*6.92+t);
    let ray=mix(.213+.39*silk+.397*strands,.61,rough);
    let fan=.54+.46*cos(13.*a-1.6*t+2.7*curl);
    let height=.082+.087*fan+.089*swell+.094*band.x+.051*gust;
    let veil=smoothstep(-.024-.04*rough,.024,u)*exp(-max(u,0.)/height);
    let edge=brush(u-.011,.013+.026*rough)+.26*brush(u+.007,.046+.027*rough);
    let fold=brush(u-.037-.019*pleat,.036+.022*rough)*fan;
    let cold=prismIce();
    let green=prismMint();
    let hue=.83-.44*layer+.28*curl-.46*pleat-1.63*u+.18*band.x-.21*pitch;
    let dye=mix(cold,green,smoothstep(.15,.69,hue));
    let streak=.46+.51*fan+.19*curl;
    let glow=streak*(.42+.29*swell+.67*band.x);
    // Keep a fine comb of rays above the lower edge. The surface
    // reflection only sees their combined light.
    let tips=smoothstep(.019,.131,u)*(.11+.82*strands*strands)*(1.-rough);
    let sheet=((1.56*ray*ray+tips)*veil+.41*edge+.34*fold)*glow;
    let sparks=veil*(.28+.83*ray)*band.y*(.94+.63*fan);
    let falloff=smoothstep(-.112,-.051,u)*(1.-smoothstep(.62,.84,u));
    return (dye*sheet+mix(dye,vec3f(.76,.92,1.),.21)*sparks)*falloff;
}

fn glacierSky(ray:vec3f) -> vec3f {
    let wide=song.music.x;
    let ice=prismIce();
    let mint=prismMint();
    let seed=song.prism.z;
    let t=song.sky[0].w;
    let travel=frame.eye.z;
    let x=atan2(ray.x,ray.z);
    let y=ray.y;
    let toward=brush(x,.52);
    let flank=smoothstep(.14,.57,abs(x));
    let sky=vec3f(.003,.007,.032)+ice*.046;
    let dusk=ice*.29+mint*(.06+.036*wide);
    let rim=vec3f(.087,.164,.249)+ice*.22+mint*.32;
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
    let drapes=polarLight(x,y,0.,0.)+polarLight(x,y,1.,0.)*.71;
    c+=drapes*(.53+.53*song.timing.y)*smoothstep(.034,.087,radius);
    c+=halo(ray,pole,radius);
    c+=rim*.35*brush(y+.02,.067);

    // The same bands graze the snowcaps under each shaft of light.
    let spill=radianceAt(.5+.495*sin(2.*x),.051+.36*flank);
    let gleam=mix(ice,mint,.32+.58*spill.x)*(.33*spill.x+.46*spill.y);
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
        c+=(.045*albedo+gleam*(.17+.73*light))*brush(depth,.024);
    }
    c=mix(c,vec3f(.005,.014,.079)+ice*.053,smoothstep(.31,.91,-y));
    return c*(.184+.175*smoothstep(.27,1.01,linearLight(c)));
}

fn axisX(z:f32)->f32 {return song.bend.x*(1.-cos(z*song.bend.y));}

fn ridgeWidth(z:f32)->f32 {
    // The valley stays open over the takeoff and the catch. Leave
    // several ski lengths of visible snow beyond a high traverse.
    let roll=.013*z+song.prism.z*16.;
    let width=46.+3.4*sin(roll)+2.4*cos(1.62*roll);
    return max(width,abs(song.body.x-song.bend.z)+10.);
}

// The opening and its approach stay on the snow even when the show is
// off. A short fan of three chevrons leads to the binding crossing line.
fn slalomTrack(w:vec3f, foot:f32) -> vec3f {
    var light=vec3f(0.);
    for(var j=0u;j<8u;j++){
        let g=song.gates[j];
        let a=g.z-w.z;
        if g.w==0. || a < -2.4 || a>18. {continue;}
        let ink=select(vec3f(.022,.50,1.),vec3f(.012,1.,.40),g.w>0.);
        let mist=vec3f(.64,.94,1.);
        let span=song.counts.w;
        let drift=axisX(w.z)-axisX(g.z);
        let u=(g.x+drift-w.x)*g.w;
        let to=smoothstep(0.,17.5,a);
        let x=u-span*.5+to*2.38;
        let width=span*(.5-.29*to);
        let inside=1.-smoothstep(width-.06,width+.09,abs(x));
        let wash=smoothstep(-2.3,-.25,a)*(1.-smoothstep(11.,18.,a));
        let approach=wash*(.064*inside+.224*brush(abs(x)-width,.092+foot*.2));
        let chevron=abs(fract((a-.8-abs(x)*.79)/4.8)-.5)*4.8;
        let arrow=brush(chevron,.215+foot*.24)*(1.-smoothstep(.49,1.18,abs(x)))*wash;
        let threshold=inside*(brush(a,.19+foot*.45)+.22*brush(a,.81));
        let halo=brush(a,.48)*brush(abs(x)-width,.56);
        let fade=1.-smoothstep(57.,90.,g.z-song.feet.z);
        light+=fade*(ink*(approach+.44*arrow+.49*threshold+.57*halo)+mist*(.19*threshold+.11*arrow));
    }
    return light;
}

// A line of ice feathers fans out from the rail to the raised lip.
// Above the snow the two paths share the same landing, in any light.
fn sideHit(w:vec3f,foot:f32) -> vec3f {
    let z=w.z-song.fork.x;
    let t=smoothstep(-52.,-8.,z);
    let u=(axisX(w.z)-w.x)*song.fork.z;
    let off=u-mix(2.1,6.5,t);
    let half=mix(.32,1.72,t);
    let edge=abs(off)-half;
    let lane=smoothstep(-52.,-27.,z)*(1.-smoothstep(1.,7.,z));
    let arrow=abs(fract((z+1.24*abs(off)-5.6)/8.)-.5)*8.;
    let guide=brush(arrow,.29+.46*foot)*(1.-smoothstep(.73,1.05,abs(off)/half));
    let border=brush(edge,.093+.21*foot);
    let crown=brush(z-2.5,.42+.43*foot)*(1.-smoothstep(1.28,1.98,abs(off)));
    let fill=1.-smoothstep(-.34,.52,edge);
    let wash=vec3f(.018,.38,1.)*(.103*fill+.34*border+.57*guide);
    let fade=1.-smoothstep(69.,108.,song.fork.x-song.feet.z);
    return fade*(lane*wash+vec3f(.35,.99,1.)*(.63*crown+.16*lane*guide));
}

fn glacier(source:vec3f,ray:vec3f,w:vec3f,d:f32,foot:f32,n:vec3f,rider:f32) -> vec3f {
    let amt=song.prism.y;
    let wide=song.music.x;
    let ice=prismIce();
    let mint=prismMint();
    let sun=daylight();
    let drift=song.sky[0].w;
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
        // Reconstruct the slope at the bindings. A horizontal mask
        // paints a bright semicircle of uphill snow as if it were a boot.
        var floorHeight=song.snow.z+dot(delta.xz,song.snow.xy);
        let fromRail=song.rail[0];
        let toRail=song.rail[1];
        if toRail.w>0. && x<fromRail.w+.47 && z>fromRail.z-2.54 && z<toRail.z+.36 {
            let top=mix(fromRail.y,toRail.y,saturate((z-fromRail.z)/(toRail.z-fromRail.z)));
            floorHeight=mix(floorHeight,max(floorHeight,top),smoothstep(-2.54,-1.37,z-fromRail.z));
        }
        let body=1.-smoothstep(.97,1.54,length(w-song.body.xyz));
        let lum=clamp(linearLight(source)/sun,0.,1.8);
        // Keep the underlying snow's relief, shade and ski tracks.
        // Windblown folds cross the whole face, with the brightest
        // reflections up near the rim of the bowl.
        let blue=mix(vec3f(.24,.44,.79),vec3f(.18,.53,.72),wide);
        let snowLight=clamp(lum*.87+.22,.26,1.24);
        let reflected=mix(ice,mint,.47+.36*sin(z*.018+w.x*.091+drift*.21));
        let sastrugi=w.x+.38*sin(z*.097)+.17*sin(z*.167+w.x*.52);
        let folds=.51+.26*cos(z*.16+w.x*.22)+.21*cos(z*.085-w.x*.46);
        let grain=(.61*sin(sastrugi*9.)+.39*sin(sastrugi*3.9))*(1.-smoothstep(.03,.27,foot));
        let shelf=smoothstep(-2.,14.,bank);
        var snow=blue*(.27+.08*folds+.012*grain)*snowLight+vec3f(.018,.033,.079);
        snow+=reflected*(.031+.085*folds+.066*pulse)*(1.-shelf);
        if amt>.5 {
            snow*=mix(1.,.38,smoothstep(2.1,8.,x)*song.timing.y);
            snow+=tide(w,x,foot,d,ray)*flatness*(.59+.38*snowLight);
        }
        let repeatZ=fract(z/20.);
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
        if song.fork.z!=0. && z>song.fork.x-52. && z<song.fork.x+8. {
            snow+=sideHit(w,foot);
        }
        if song.ripple.w>0. {
            snow+=frostHit(w.xz,foot,song.ripple,.94,true)*flatness;
        }
        if song.touchdown.w>0. {
            snow+=frostHit(w.xz,foot,song.touchdown,song.snow.w,false)*flatness;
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
        if d<105. && x<8. {
            snow+=slalomTrack(w,foot);
        }
        let near=1.-smoothstep(54.,145.,d);
        let fx=(contour(w,foot)*1.33)*(1.-body*.69);
        let contact=brush(length(delta.xz),.87)*(1.-smoothstep(.19,.68,song.feet.y-floorHeight));
        snow*=1.-.26*contact;
        snow+=fx*.68*song.timing.y*near;
        if song.prism.y>.5 && d<95. {
            snow*=1.-skiShadow(delta.xz,flatness,song.feet.y-floorHeight);
        }
        snow=mix(snow,ice*.18+mint*.1,smoothstep(69.,190.,d));
        let suit=source/sun*1.09+ice*(.07+.16*pulse)*pow(saturate(1.-abs(dot(ray,n/max(length(n),1.e-7)))),3.);
        c=mix(c,mix(snow,suit,rider),ridge);
    }
    let outside=mix(1.,smoothstep(1.65,6.4,x),ridge);
    let clean=clearIce(c,outside*amt*(1.-rider)*song.timing.y);
    return clean*sun*(.72+.17*amt);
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
    let x=axisX(z)+side*(70.+34.*u+width-inner*21.);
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
    let glow=.026+energy*.091+near*attack*.017;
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
    let height=7.4+9.6*marker.z+6.5*bloom+.9*sin(k*2.1);
    let flare=(1.-t*t)*(.43+1.33*t+.67*bloom);
    let x=26.6+1.17*k+6.4*t+12.5*t*t+edge*flare;
    let p=vec3f(axisX(marker.x)+x*side,marker.y+t*height,marker.x-4.1*t);
    let opacity=smoothstep(-8.,-.4,span)*(1.-smoothstep(81.,150.,span));
    let band=(1.-t*t*t)*(.35+.46*bloom)*opacity;
    let tint=.31+.36*t+.25*sin(k*1.4+song.timing.x*.37);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(edge,tint,t,band),5u,1.);
}
// Smooth downhill position and elevation along the sampled ridge.
fn bankPoint(u:f32)->vec2f {
    let i=min(24u,u32(u))+1u;
    let t=u-f32(i-1u);
    let p=song.ridges[i-1u];
    let a=song.ridges[i];
    let b=song.ridges[i+1u];
    let q=song.ridges[i+2u];
    let z=mix(a.x,b.x,t);
    let h=a.y+.5*t*((b.y-p.y)+t*((2.*p.y-5.*a.y+4.*b.y-q.y)+t*(3.*(a.y-b.y)-p.y+q.y)));
    return vec2f(z,h);
}

// A pair of curtains folds up out of the valley. Interpolate the same
// fixed rows as the ice so the lower folds stay on the bend through turns.
// Lift them clear of the snow on the big gaps.
fn boreal(index:u32) -> Glider {
    let side=select(-1.,1.,index>=600u);
    let j=index%6u;
    let k=(index%600u)/6u+select(0u,1u,j==2u||j>=4u);
    let edge=select(-1.,1.,j==1u||j==3u||j==5u);
    let point=bankPoint(f32(k)*.25);
    let z=point.x;
    let h=point.y;
    let f=song.flight;
    let u=saturate((z-f.x)/max(1.,f.z-f.x));
    let lift=sin(u*3.141593)*step(1.,f.z-f.x);
    let peak=mix(20.,38.,saturate((f.z-f.x-117.)/58.));
    let stamp=song.sky[0].w*2.18;
    let gust=song.sky[1].w;
    let turn=.047*z+side*1.22+song.prism.z*6.-.43*stamp;
    let fold=.4*sin(.083*z+side*2.+stamp*.38)+sin(turn)+.45*sin(turn*2.6+stamp*1.3);
    let swell=song.music.x;
    let signal=spectrumEnergy();
    let thick=14.5+9.65*swell+lift*7.12+gust*2.8+signal.y*7.;
    let x=axisX(z)+side*(49.1+5.9*cos(turn)+lift*5.8+edge*thick*sin(turn*.64)*.36);
    let y=h+4.75+5.51*fold+2.8*swell+lift*peak*.81+thick*(edge+.36)+gust*(2.6+1.82*cos(turn));
    let color=.5+.49*sin(turn*.37+side*1.47+stamp*.55);
    return Glider(onScreen(vec3f(x,y,z)-frame.eye.xyz),vec4f(edge,color,z-song.body.z,side),6u,1.);
}

// The wave brightens a moving fold of the curtain. The upper rays
// taper as they climb, leaving the mountain visible through the veil.
fn shimmer(uv:vec4f) -> vec4f {
    let t=song.sky[0].w*1.81;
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
    let x=axisX(z)+side*(9.55+26.8*c);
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

// Eight flat facets, anchored over their measured beats in either mode.
// Cull the far faces here because the overlay pass has no depth writes.
fn crystal(index:u32) -> Glider {
    let gem=song.ice[index/24u];
    let face=(index/3u)%8u;
    let corner=index%3u;
    let side=select(-1.,1.,face>=4u);
    let mid=(f32(face%4u)+.5)*1.57079633;
    let normal=vec3f(cos(mid),side*.46,sin(mid));
    let view=frame.eye.xyz-gem.xyz;
    if gem.w==0. || dot(view,normal)<=0. {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),11u,1.);
    }
    let theta=mid+select(-.78539816,.78539816,corner==1u);
    let belt=.46*vec3f(cos(theta),0.,sin(theta));
    let peak=corner==2u;
    let vertex=select(belt,vec3f(0.,.69*side,0.),peak);
    let facet=.79+.28*side-.44*normal.x;
    let hue=select(vec3f(.12,.63,1.),vec3f(.08,1.,.61),gem.w>0.);
    let glint=select(.10,.77,peak);
    let color=hue*facet+vec3f(.79,1.,1.)*glint;
    let fade=1.-smoothstep(62.,89.,gem.z-song.feet.z);
    return Glider(onScreen(vertex-view),vec4f(color,fade),11u,1.);
}

// The uprights and their scoring plane share world Z. One end of
// the pennant points toward the required side of the ridge.
fn post(index:u32) -> Glider {
    let flag=song.gates[index/6u];
    if flag.w==0. {return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),8u,1.);}
    let j=index%6u;
    let x=select(-.37,song.counts.w+.37,j==1u || j==3u || j==5u);
    let y=select(-.17,3.84,j==2u || j>=4u);
    let p=flag.xyz+vec3f(-flag.w*x,y,0.);
    let dt=(flag.z-song.feet.z)/36.;
    return Glider(onScreen(p-frame.eye.xyz),vec4f(x,y,dt,flag.w),8u,1.);
}

fn pennant(uv:vec4f, pixel:f32) -> vec4f {
    let span=song.counts.w;
    let x=uv.x;
    let y=uv.y;
    let beat=brush(uv.z,.112)*song.prism.y;
    let ink=select(vec3f(.018,.25,.81),vec3f(.006,.51,.26),uv.w>0.);
    let hem=select(vec3f(.08,.69,1.),vec3f(.3,1.,.52),uv.w>0.);
    let snow=vec3f(.89,.98,1.);
    let night=vec3f(.006,.025,.065);
    let mast=min(abs(x),abs(x-span));
    let postWidth=.059+.022*(1.-saturate(y/3.5));
    let edge=max(max(mast-postWidth,y-3.56),-y-.15);
    let pole=1.-smoothstep(-pixel,pixel,edge);
    let cap=smoothstep(3.31,3.34,y);
    let tape=1.-smoothstep(.061,.085,min(abs(y-.53),min(abs(y-.83),abs(y-2.24))));
    let stripe=mix(ink,snow,max(tape,cap));
    var color=mix(night,stripe,.59+.56*brush(mast,.044))+cap*beat*hem;
    let u=x/span;
    let wave=sin(6.8*u+song.timing.x*2.9)*u*(1.-u);
    let v=y-2.92-.14*wave;
    let w=max(abs(v)-.49,abs(x-.5*span)-.5*span);
    let cloth=1.-smoothstep(-pixel,pixel,w);
    let inset=x-(.42-abs(v))*.87-.5*span;
    let mark=max(abs(v)-.35,abs(abs(inset+.18)-.31)-.14);
    let arrow=1.-smoothstep(-pixel,pixel,mark);
    let outline=1.-smoothstep(.026,.026+pixel,abs(w));
    let slash=brush(abs(inset)-1.59,.071);
    var bib=ink*(.59+.63*wave+.22*u+.22*beat)+hem*slash*.63;
    bib=mix(bib,night,.4*brush(w+.105,.069));
    bib=mix(bib,hem,outline);
    bib=mix(bib,snow*(1.13+.26*beat),arrow);
    color=mix(color,bib,cloth);
    let lit=brush(mast,.14)*(1.-smoothstep(3.3,3.74,y))*(.18+.28*beat)*song.prism.y;
    // Hand the line off to the two poles and the mark in the snow.
    // At 36 m/s an opaque banner would fill the lens in a few frames.
    let banner=cloth*smoothstep(.05,.26,uv.z);
    let posts=max(pole,lit)*smoothstep(-.045,.097,uv.z);
    let fade=1.-smoothstep(1.78,2.46,uv.z);
    return vec4f(mix(hem,color,max(pole,cloth)),fade*max(posts,banner));
}

// Two twisting streams of light over each bank. The bends belong to
// the hill. The brighter filaments follow the recent treble, with the
// earlier attacks farther down the valley. Keep the centre open even
// at the closest point of a full sweep.
fn current(index:u32) -> Glider {
    let lane=index/1200u;
    let side=select(-1.,1.,lane%2u==1u);
    let layer=f32(lane/2u);
    let j=index%6u;
    let k=f32((index/6u)%200u)+select(0.,1.,j==2u || j>=4u);
    let edge=select(-1.,1.,j==1u || j==3u || j==5u);
    let track=bankPoint(k*.125);
    let z=track.x;
    let dz=z-song.body.z;
    let phase=song.sky[0].w;
    let shift=song.music.x;
    let swell=smoothstep(.14,.91,shift);
    let hue=song.prism.z*8.3+side*.83;
    let spin=z*.055-.74*phase+.68*sin(.031*z-.29*phase+hue);
    let phi=spin+hue+3.14*layer;
    let bow=.5+.5*cos(1.26*spin+.51*hue);
    let pitch=.62+.36*sin(.081*z+1.53*layer+hue);
    let sound=radianceAt(pitch,clamp((dz+14.)*.0058,0.,.98));
    // Use the smoothed pressure for displacement, and the more
    // rapidly changing spectral data for detail along the surface.
    let high=song.sky[1].w;
    let spread=(5.5+4.*bow+4.2*swell);
    let s=sin(phi);
    let c=cos(phi);
    let radius=33.+4.*cos(spin*.47)-swell*3.+c*spread;
    let height=7.+13.*bow+swell*9.+s*spread+high*(1.+1.6*bow);
    let f=song.flight;
    let ramp=sin(3.141593*saturate((z-f.x)/max(1.,f.z-f.x)))*step(1.,f.z-f.x);
    let width=1.62+2.2*bow+2.8*swell;
    let across=radius+edge*width*s*.87;
    let y=track.y+height+edge*width*(.42+.80*c)+ramp*27.;
    let p=vec3f(axisX(z)+side*across,y,z);
    let fade=smoothstep(-7.,22.,dz)*(1.-smoothstep(131.,248.,dz));
    let echo=brush(dz-song.reward.z*130.,11.)*song.along.z;
    let energy=.25+.36*swell+.59*sound.x+.64*sound.y+echo*.59;
    let power=fade*song.timing.y*min(1.18,energy)*(.82-.24*layer);
    let hueAt=.5+.5*sin(hue+1.8*layer+.062*z-phase*1.1+3.4*shift);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(edge,hueAt,z,power),12u,1.);
}

fn filaments(uv:vec4f, pixel:f32) -> vec4f {
    let k=uv.z*.19-song.sky[0].w*2.81;
    let curl=.22*sin(k+.96*sin(k*.52));
    let u=uv.x-curl;
    // Keep narrow filaments continuous as the ribbon turns edge-on.
    let core=brush(u,.074+pixel);
    let mist=brush(u,.42);
    let lower=brush(u+.45+.13*sin(k*1.68),.038+pixel);
    let upper=brush(u-.33,.048+pixel);
    let envelope=1.-smoothstep(.68,1.,abs(uv.x));
    let pins=brush(sin(k*1.83+.17),.33);
    let energy=(.52*core+.24*mist+.39*lower+(.31+.39*pins)*upper)*envelope;
    let colour=mix(polarDye(uv.y),polarDye(1.-uv.y),saturate(lower+.35*upper));
    let tint=colour*(.75+.47*core+.37*upper)+vec3f(.31,.62,.68)*core*uv.w;
    return vec4f(tint,min(.92,energy*uv.w));
}
