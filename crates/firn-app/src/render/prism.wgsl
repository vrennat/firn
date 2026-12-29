
// The open ridge. All positions and sight lines share the skier's camera
// and projection. The disc and distant strata are at infinity. The crest,
// its markings, takeoffs, catches and reflected light live on real snow.
fn prismNoise(p: vec2f) -> f32 {
    var q=fract(p.xyx*vec3f(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}

fn prismIce() -> vec3f {
    return mix(vec3f(.012,.84,1.),vec3f(.63,.07,.98),song.music.x);
}
fn prismRose() -> vec3f {
    return mix(vec3f(.91,.034,.58),vec3f(1.,.188,.027),song.music.x);
}

// Piecewise linear ridgelines. The bank slope also lights the facets.
fn strata(q:f32, k:f32) -> vec2f {
    let i=floor(q);
    let a=prismNoise(vec2f(i,k));
    let b=prismNoise(vec2f(i+1.,k));
    return vec2f(mix(a,b,fract(q)),b-a);
}

fn glacierSky(ray:vec3f) -> vec3f {
    let wide=song.music.x;
    let ice=prismIce();
    let rose=prismRose();
    let seed=song.prism.z;
    let t=song.timing.x;
    let travel=frame.eye.z;
    let x=atan2(ray.x,ray.z);
    let y=ray.y;
    let sunDir=normalize(vec3f(.21*(seed-.5),.128,1.));
    let off=ray-sunDir;
    let radius=length(off);
    let corona=.186+.037*wide;
    let toward=brush(radius,.45);
    let sky=mix(vec3f(.006,.014,.098),vec3f(.043,.003,.108),wide);
    let dusk=mix(vec3f(.017,.143,.68),vec3f(.55,.017,.26),wide);
    let rim=mix(vec3f(.91,.25,.52),vec3f(1.,.45,.07),wide);
    var c=sky+dusk*brush(y-.06,.29);
    c+=toward*(.081*rim+.26*rose*brush(y,.18));
    // Iridescent bands stretch from the two walls into the night.
    let curl=sin(4.3*x+.074*t+seed*9.);
    let pole=.31+.18*curl+.085*sin(8.*x-.13*t);
    let arcDistance=abs(y-pole);
    let fold=.46+.54*cos(27.*x+.38*t+5.*sin(3.*x+.1*t));
    let veil=brush(arcDistance,.171)*(.45+.42*fold)+brush(arcDistance,.014)*.38;
    let flank=smoothstep(.14,.57,abs(x));
    c+=flank*veil*(.39+.36*wide)*mix(ice,rose,fold*.68)*
        (.62+.38*sin(19.*y+8.*x+.1*t+curl));
    // The stars are anchored in direction space, never regenerated per frame.
    let grid=vec2f(x,asin(clamp(y,-1.,1.)))*78.;
    let cell=floor(grid);
    let st=prismNoise(cell);
    let dust=length(fract(grid)-.24-.52*vec2f(st,prismNoise(cell+7.)));
    c+=vec3f(.64,.78,1.)*smoothstep(.825,1.,st)*brush(dust,.062)*
        smoothstep(-.03,.35,y)*(.78-.43*toward);

    // An eclipse opens progressively through a loud section. A local
    // attack can pick out its rim without modulating the whole sky.
    let phase=atan2(off.y,off.x);
    let mask=1.-smoothstep(corona-.0016,corona+.0016,radius);
    let inside=smoothstep(.157,.161,length(off.xy-vec2f(.04+.18*wide,.099+.068*wide)));
    let disc=mix(rim,vec3f(1.,.73,.27),smoothstep(-.08,.22,off.y));
    let night=sky+vec3f(.045,.01,.078)+rose*.15*brush(radius-corona,.066);
    let cut=.45+.55*smoothstep(-.17,.28,sin(224.*off.y));
    c=mix(c,mix(night,disc*(1.+.23*cut),inside),mask);
    let halo=brush(radius-corona,.0038)+.26*brush(radius-corona,.023);
    c+=halo*disc*(1.4+.42*song.timing.w);
    let orbit=corona+.027+.015*sin(phase*5.-.34*t);
    let warp=radius-orbit;
    c+=ice*.65*brush(warp,.0016)*(.4+.6*smoothstep(-.9,.3,sin(phase*3.+.45*t)));
    c+=rim*.42*brush(warp-.033,.00096);
    c+=disc*.31*brush(radius-corona,.07);
    c+=mix(rose,rim,.81)*.45*brush(y+.003,.028);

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
        let dark=mix(vec3f(.004,.019,.22),vec3f(.068,.006,.184),wide);
        let albedo=mix(ice,rose,.21+.41*flank+.13*sin(u*2.));
        let crag=vec3f(.53,.77,.99)*light*brush(depth,.047)*(.32+.4*b.x);
        let drift=brush(sin(40.*depth+sin(15.*u)),.12);
        let crest=mix(ice,rose,.38+.35*sin(u*.33+t*.3))*brush(depth-snowline,.03);
        let band=crest*(.12*drift+.064+.147*slice);
        let base=(dark*.37+albedo*(.019+light*.16)+crag+band)*
            (.68+.32*brush(depth,.19));
        let aerial=(1.-f*.48)*(.064+.41*toward);
        let faceColor=mix(base,dusk+rim*toward*.43,aerial);
        let cap=brush(depth,.0035)*(.22+.37*light)*albedo;
        c=mix(c,faceColor+cap,edge);
        c+=.045*albedo*brush(depth,.014);
    }
    c=mix(c,vec3f(.025,.012,.094)+ice*.061,smoothstep(.31,.91,-y));
    return c*(.16+.41*smoothstep(.32,.92,linearLight(c)));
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
    let rose=prismRose();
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
        let shade=mix(vec3f(.015,.041,.133),vec3f(.064,.024,.13),wide);
        let reflection=mix(ice,rose,.5+.48*sin(z*.027+w.x*.27));
        let stripe=.41+.27*cos(z*.19)+.13*cos(z*.31);
        let grain=.5+.5*sin(w.x*21.+sin(z*.19)*.48);
        let lane=.072+.127*brush(x,3.8)+.03*grain;
        var snow=shade+(lane+stripe*.064)*mix(vec3f(.31,.57,.98),vec3f(.75,.34,.85),wide);
        snow+=reflection*(.07+.27*stripe)*brush(bank-2.,3.);
        snow+=vec3f(.067,.117,.18)*brush(z-song.feet.z,7.7)*brush(x,1.9);
        snow*=clamp(.18+lum*1.05,.22,1.41)*.25;
        let wire=brush(bank-.27,.13+foot*.38)+.55*brush(bank-1.25,.058+foot*.16);
        let border=wire+.44*brush(bank-.35,1.16);
        snow+=reflection*border*(.27+amt*.28+pulse*.42);
        let repeatZ=fract(z/20.);
        let slash=abs(fract((z+x*1.17)/20.)-.5)*20.;
        let blade=brush(slash,.235+foot*.3)*smoothstep(4.,6.6,x)*(1.-smoothstep(8.1,10.,x));
        let cord=brush(x-4.5,.052+foot*.26);
        snow+=ice*(blade*(.72+.44*pulse)+cord*.43)*(.28+.72*amt);
        let r=song.rail[0];
        if song.rail[1].w>0. {
            let lengthBox=song.rail[1].z-r.z;
            let a=w.z-r.z;
            let onBox=smoothstep(-1.2,.07,a)*(1.-smoothstep(lengthBox-.1,lengthBox+.27,a));
            let boxX=x;
            let core=(1.-smoothstep(r.w-.04,r.w+.15,boxX))*onBox;
            snow=mix(snow,vec3f(.007,.007,.019)+vec3f(.82,.091,.011)*(.061+.04*repeatZ),core);
            snow+=onBox*brush(boxX-r.w,.092+foot*.46)*vec3f(1.,.35,.004)*(.89+.6*pulse);
        }
        let ramp=song.flight;
        if ramp.z>0. {
            let lip=z-ramp.x;
            let catchZ=z-ramp.z;
            let kick=smoothstep(-112.,-57.,lip)*(1.-smoothstep(.08,3.,lip));
            let landing=smoothstep(-65.,-15.,catchZ)*(1.-smoothstep(17.,68.,catchZ));
            let gate=brush(x-4.9,.18+foot*.29)+.19*brush(x-5.2,1.3);
            let lipMark=brush(lip,.29+foot*.42)*smoothstep(.53,3.1,x);
            let mark=brush(catchZ+max(0.,x-1.)*.54,.5+foot*.45)*smoothstep(1.,2.3,x);
            snow+=vec3f(1.,.43,.044)*(.57+.24*amt)*(gate*kick+lipMark);
            snow+=vec3f(.11,1.,.7)*(.68+.28*amt)*(gate*landing+mark);
        }
        let near=1.-smoothstep(54.,145.,d);
        let fx=(contour(w,foot)*1.33)*(1.-body*.69);
        let pool=reflection*(.34+.67*pulse)*brush(length(delta),2.8);
        snow+=(fx*.67+pool*.21)*song.timing.y*near;
        snow=mix(snow,ice*.18+rose*.1,smoothstep(69.,190.,d));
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
    let width=(5.+v*10.)*(1.-.62*inner);
    let x=axisX(z)+side*(39.+32.*u+width-inner*26.);
    let span=z-song.body.z;
    let attack=song.timing.w*song.timing.y;
    let energy=clamp(.61*row.z+.25*song.music.x+.14*row.w,0.,1.);
    let lean=side*(v*16.-5.6);
    let skew=side*width*(.5+.64*u);
    let tilt=side*(2.1+2.8*inner);
    let a=1.-smoothstep(95.,303.,span);
    let near=1.-smoothstep(20.,126.,abs(span));
    let summit=row.y + (u*u*46.+v*15.+(energy*18.-7.))*(1.-inner*.82)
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
    let primary=mix(prismIce(),prismRose(),smoothstep(.15,.82,j+.17*side));
    let glow=.027+energy*.101+near*attack*.087;
    let face=select(.16,1.,inside);
    let edge=select(.06,1.,n==0u || n==1u);
    let tint=vec3f(.004,.005,.03)+primary*glow*(.14+h*h*.85)*face;
    let lit=(.073+energy*.14+near*.18*attack)*edge*primary;
    let flare=pow(max(0.,h),7.)*(.22+.59*energy+.64*attack*near);
    let sunlight=mix(primary,vec3f(.44,.64,1.),.42)*flare;
    let color=select(tint,tint+lit*.71+sunlight,n<3u);
    let haze=mix(prismRose(),vec3f(.044,.11,.32),.58)*.135;
    let seam=select(0.,1.,n==1u|| n==0u || n==3u || n==4u || n==6u);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(mix(haze,color,a),seam),4u,1.);
}

fn iceBow(index:u32) -> Glider {
    let item=index/(32u*6u);
    let marker=song.arches[item];
    if marker.w<.1 || song.prism.y<.5 {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),5u,1.);
    }
    let j=index%6u;
    let t=f32((index/6u)%32u)+select(0.,1.,j==2u || j>=4u);
    let k=f32(item);
    let edge=select(-1.,1.,j==1u || j==3u || j==5u);
    let angle=(t/32.-.5)*3.24;
    let r=13.2+1.05*k+edge*(1.01+.46*song.timing.w);
    let nudge=sin(.91*k+song.timing.x*.29)*.69;
    let p=vec3f(axisX(marker.x)+r*sin(angle)+nudge,marker.y+r*cos(angle),marker.x-1.1*cos(angle));
    let away=length(p-frame.eye.xyz);
    let span=marker.x-song.body.z;
    let opacity=smoothstep(-6.,8.,span)*(1.-smoothstep(125.,232.,span));
    let cut=smoothstep(.12,.42,abs(angle))*(1.-smoothstep(1.34,1.57,abs(angle)));
    let band=(.37+.63*cut)*(.59+.27*marker.z)*opacity;
    let tint=.5+.47*sin(angle*3.+k*.74+song.timing.x*.77);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(edge,tint,away,band),5u,1.);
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
    let thick=1.83+1.55*swell+lift*1.65;
    let x=axisX(z)+side*(18.7+3.4*cos(turn)+lift*3.8+edge*thick*sin(turn*.74));
    let y=h+3.5+3.08*fold+2.6*swell+lift*peak*.78+edge*thick;
    let color=.5+.49*sin(turn*.37+side*1.47+stamp*.55);
    return Glider(onScreen(vec3f(x,y,z)-frame.eye.xyz),vec4f(edge,color,z-song.body.z,side),6u,1.);
}

// Each passing accent sends a soft crest through the curtain ahead.
// A successful move carries a second, gold thread out along the bend.
fn shimmer(uv:vec4f) -> vec4f {
    let t=song.timing.x;
    let span=uv.z;
    let open=smoothstep(-68.,-34.,span)*(1.-smoothstep(110.,275.,span));
    let knot=.39*sin(span*.056+1.28*t+uv.w);
    let d=uv.x;
    let rim=brush(d,.055)+.75*brush(d+knot,.036)+.47*brush(d-knot-.31,.026);
    let cloud=.34*brush(d,.45)+.21*brush(d+knot,.19);
    var wave=0.;
    var color=mix(prismIce(),prismRose(),uv.y);
    for(var k=0u;k<9u;k++) {
        let a=song.waves[k];
        if a.z<.001 { break; }
        // The highlighted fold closes on the skis, then fans away.
        let front=max(a.x*38.,-a.x*143.);
        let near=brush(span-front-d*4.4,9.);
        let power=smoothstep(-.55,-.24,a.x)*(1.-smoothstep(1.1,2.,a.x));
        let heat=near*power*(.67+.33*a.z);
        color=mix(color,mix(vec3f(.014,.89,.99),vec3f(.96,.045,.54),smoothstep(.31,.53,a.w)),heat*.72);
        wave+=heat;
    }
    let reward=brush(span-song.reward.z*117.,8.)*song.along.z;
    let bloom=min(1.,.19+wave+.14*song.timing.w);
    let vivid=color*color*(1.23+.48*bloom);
    let shine=(.21+.94*bloom+.28*song.music.x)*vivid+.095*rim*bloom;
    let success=vec3f(1.,.42,.04)*reward*(.36+rim*.78);
    let alpha=(rim+cloud)*(.24+.18*song.music.x+.42*bloom+.28*reward)*open;
    let soft=1.-smoothstep(.7,.996,abs(d));
    return vec4f(shine+success,min(.84,alpha)*soft*song.timing.y);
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
