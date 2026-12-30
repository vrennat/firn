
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

// Two low, slightly offset ellipses through the blue haze. Convert
// radial error to angular distance to keep the ends as fine as the arcs.
fn rimDistance(p:vec2f, radius:vec2f) -> f32 {
    let q=p/radius;
    return abs(dot(q,q)-1.)/max(.01,2.*length(q/radius));
}

fn blueRims(x:f32,y:f32) -> vec3f {
    let p=vec2f(x,y-.039);
    let a=rimDistance(p,vec2f(.57,.106));
    let b=rimDistance(p-vec2f(0.,.009),vec2f(.46,.063));
    let gap=min(a,b);
    let core=brush(gap,.0022);
    let haze=brush(gap,.016)+.41*brush(gap,.083);
    let glow=vec3f(.029,.27,1.)*haze*(.26+.17*song.music.x);
    return glow+vec3f(.65,1.04,1.46)*core;
}

// Open three windows onto one bank of sunset. The centre rises first,
// with a little time for the two shoulders to catch it on the downbeat.
fn sunset(x:f32,y:f32) -> vec3f {
    let side=step(.13,abs(x));
    let u=abs(x)-side*.26;
    let open=smoothstep(.03+.21*side,.75+.21*side,song.cue.z);
    let top=mix(-.18,.23-.076*side+.085*song.music.x,open);
    let sill=y+.17;
    let edge=max(abs(u)-.117,max(y-top,-sill));
    let pane=1.-smoothstep(-.006,.006,edge);
    let sun=brush(sill-.18+.054*x,.089+.023*song.music.x);
    let gold=mix(vec3f(1.04,.053,.097),vec3f(1.94,.99,.24),sun);
    let flare=vec3f(.87,.004,.32)*brush(max(0.,edge),.097);
    return open*(pane*gold+flare*.64);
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
    let cue=song.cue*song.timing.y;
    let sky=vec3f(.003,.007,.032)+ice*.031;
    let dusk=mix(ice*.24+mint*.065,vec3f(.016,.068,.54),cue.y);
    let rim=mix(vec3f(.087,.164,.249)+ice*.22+mint*.32,vec3f(.92,.016,.34),cue.z);
    var c=sky+dusk*brush(y-.014,.19);
    if cue.z>0. {
        c+=cue.z*(sunset(x,y)+vec3f(.62,.003,.31)*brush(x,.71)*brush(y,.33));
    }
    // Leave the moon as a bearing on the open road. It gives the
    // horizon to the rims and sunset during their phrases.
    let pole=normalize(vec3f(.28+.11*seed,.155,1.));
    let radius=length(ray-pole);
    let disc=1.-smoothstep(.0375,.0398,radius);
    let maria=prismNoise(floor(ray.xy*81.));
    let frost=maria*.69+.31*prismNoise(floor(ray.xy*236.));
    let moon=1.-cue.y-cue.z;
    c+=vec3f(.26,.54,.82)*(.47*brush(radius,.084)+.17*brush(radius,.217))*moon;
    c=mix(c,vec3f(1.75,2.36,2.91)*(.62+.38*frost),disc*moon);
    let grid=vec2f(x,asin(clamp(y,-1.,1.)))*65.;
    let cell=floor(grid);
    let st=prismNoise(cell);
    let dust=length(fract(grid)-.18-.64*vec2f(st,prismNoise(cell+7.)));
    c+=vec3f(.65,.8,1.)*smoothstep(.74,1.,st)*brush(dust,.051)*smoothstep(-.05,.29,y)*1.52;
    let hem=y-.16-.064*sin(x*4.+seed*5.+t*.22);
    c+=mint*.14*moon*brush(hem,.068)*smoothstep(.09,.41,abs(x));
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
    c*=.184+.175*smoothstep(.27,1.01,linearLight(c));
    if cue.y>0. {c+=blueRims(x,y)*cue.y;}
    return c;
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
    let offset=w.x-axisX(z);
    let x=abs(offset);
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
            let ground=mix(.51,.21,smoothstep(2.1,8.,x));
            snow*=mix(1.,ground,song.timing.y);
            snow+=tide(w,offset,foot,d,ray)*flatness*(.48+.51*snowLight);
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
            snow+=cutLight(w.xz,foot,song.ripple,.94,vec3f(1.24,.64,.076))*flatness;
        }
        if song.touchdown.w>0. {
            snow+=cutLight(w.xz,foot,song.touchdown,song.snow.w,vec3f(.35,.81,1.))*flatness;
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
        let contact=brush(length(delta.xz),.87)*(1.-smoothstep(.19,.68,song.feet.y-floorHeight));
        snow*=1.-.26*contact;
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

// Sparse wind streaks at the edge of the lens give scale in flight.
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
