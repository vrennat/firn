
// The open ridge. All positions and sight lines share the skier's camera
// and projection. The sky and distant strata are at infinity. The crest,
// its takeoffs, catches and reflected light live on real snow.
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
    let t=fract(q);
    return vec2f(mix(a,b,mix(t,smoothstep(.3,.7,t),song.moon.w)),b-a);
}

// Two low, slightly offset ellipses through the blue haze. Convert
// radial error to angular distance to keep the ends as fine as the arcs.
// The edge of the sound rolls along a folded aurora. Thin rays
// sample the upper spectrum, with the low end in the wider veil.
fn aurora(x:f32,y:f32) -> vec3f {
    let phase=song.sky[0].w*.24+song.prism.z*6.;
    let arc=sin(x*4.8+phase);
    let fold=.052*arc+.024*sin(9.4*x-1.7*phase)+.011*sin(28.*x+phase);
    let h=y-.034-fold;
    let u=x+.48*h+.012*sin(9.*x+3.*phase);
    let band=.5+.5*sin(u*4.1+song.prism.z);
    let signal=radianceAt(band,clamp(h*3.,.01,.98));
    let streaks=.5+.31*sin(338.*u)+.19*cos(537.*u+phase);
    let curtain=smoothstep(-.016,.036,h)*brush(h,.115+.14*signal.x);
    let tint=mix(vec3f(.054,.57,1.12),prismMint()*1.48,band);
    let cap=mix(tint,vec3f(.83,.044,1.61),smoothstep(.03,.176,h));
    let bottom=brush(h,.006)*(.22+.79*signal.y)+brush(h,.027)*.29;
    // Follow each attack along the pleats. A bass hit climbs the
    // curtain while treble combs back down toward its lower edge.
    let strike=percussion(h*3.6+.16*band+.048*sin(39.*u),.063);
    let stream=auroraInk(strike)*(.32+1.64*streaks*streaks);
    let silk=cap*(.24+.84*signal.x+.65*signal.y)*(.28+.72*streaks);
    return (tint*bottom+curtain*(silk+stream))
        *(.59+.41*brush(x,.68));
}

// Turn the hue but keep the brightness, so a mood is never a darker hill.
fn moodLight(c:vec3f, amount:f32) -> vec3f {
    let tinted=c*song.mood.rgb;
    let level=linearLight(c)/max(linearLight(tinted),.00001);
    return mix(c,tinted*level,amount);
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
    let flank=smoothstep(.14*song.walls.z,.57*song.walls.z,abs(x));
    let tall=mix(song.walls.y,song.walls.x,smoothstep(-.3,.3,x));
    let cue=song.cue*song.timing.y;
    let sky=vec3f(.003,.007,.032)+ice*.031;
    let dusk=mix(ice*.24+mint*.065,vec3f(.016,.068,.54),cue.y);
    let rim=mix(vec3f(.087,.164,.249)+ice*.22+mint*.32,vec3f(.92,.016,.34),cue.z);
    var c=sky+dusk*brush(y-.014,.19);
    // An evening glow along the horizon, warmest at its foot.
    if cue.z>0. {
        c+=cue.z*(vec3f(.62,.003,.31)*brush(x,.71)*brush(y,.33)
            +vec3f(1.1,.19,.07)*brush(x,.5)*brush(y+.02,.1));
    }
    // Leave the moon as a bearing on the open road. It gives the
    // horizon to the rims during their phrases.
    let pole=normalize(vec3f(song.moon.xy,1.));
    let radius=length(ray-pole);
    let disc=1.-smoothstep(song.moon.z-.0012,song.moon.z+.0011,radius);
    let maria=prismNoise(floor(ray.xy*81.));
    let frost=maria*.69+.31*prismNoise(floor(ray.xy*236.));
    let moon=1.-cue.y;
    c+=vec3f(.26,.54,.82)*(.47*brush(radius,.046+song.moon.z)+.17*brush(radius,.217))*moon;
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
    let sweep=percussion(.1+.73*abs(x)+.06*sin(x*22.+seed),.093);
    let spray=auroraInk(sweep)*(.43+.57*flank);
    // Let the upper partials catch a higher veil in the moonlit
    // phrases. The low curtain still owns its full section.
    let veil=cue.x+cue.z+cue.w;
    if cue.y+veil>0. {
        let height=.098+.085*song.balance.x;
        let light=2.2*cue.y+veil*(.53+.74*song.balance.z);
        c+=aurora(x,y-height*veil)*light;
    }
    // Three irregular saw-toothed cirques. The nearer walls travel past
    // faster, exposing the trough beneath the skier on a sideways look.
    for(var i=0u;i<3u;i++){
        let f=f32(i);
        let k=31.+f*5.+seed;
        let arch=1.+.29*sin(3.*x+k)+.14*cos(x*13.1-k*.32);
        let shift=max(0.,.3-y);
        let sway=.23*sin(x)*sin(travel*(.0004+f*.00021)+k);
        let parallax=sway+cos(x)*frame.eye.x*(.00036+.00029*f);
        let u=(x+parallax+shift*arch*.25)* (4.4+.8*f)*song.walls.w+seed*34.+f*17.;
        let a=strata(u,k);
        let b=strata(u*3.2,k+1.);
        let h=strata(u*10.2+shift*4.,k+2.);
        let lip=(.31*a.x+.098*b.x+.024*h.x)*(.49+.86*flank)*tall;
        let ridge=lip-.11-f*.105+.061*sin(x*3.7+k);
        let depth=ridge-y;
        let face=a.y+.69*b.y+.19*h.y;
        let snowline=.047+.045*sin(15.*u+3.*y)+.04*a.x;
        let slice=1.-smoothstep(.006,.016,abs(depth-snowline));
        let edge=smoothstep(-.004,.002,depth);
        // Both walls face the open road. Turn the light over gently between
        // them, or a hard edge stands in the middle of the view.
        let light=smoothstep(-.32,.52,face*clamp(x*7.,-1.,1.));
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
        c+=(.045*albedo+gleam*(.17+.73*light)+spray)*brush(depth,.024);
        c+=spray*edge*(.37*slice+.63*drift)*brush(depth,.16);
    }
    c=mix(c,vec3f(.005,.014,.079)+ice*.053,smoothstep(.31,.91,-y));
    c*=.184+.175*smoothstep(.27,1.01,linearLight(c));
    return moodLight(c,1.);
}

fn axisX(z:f32)->f32 {return song.bend.x*(1.-cos(z*song.bend.y));}

// The same valley lies side by side. From the middle of the nearest one.
fn across(offset:f32)->f32 {return offset-song.bend.z*round(offset/song.bend.z);}
// The middle of the valley the skier is in.
fn midX(z:f32)->f32 {
    let x=axisX(song.body.z);
    return axisX(z)+song.body.x-x-across(song.body.x-x);
}

// The snow goes on in every direction. Keep the rider's immediate
// surroundings solid even when the replay camera is far away.
fn snowDistance(w:vec3f)->f32 {
    return min(distance(w,frame.eye.xyz),distance(w,song.body.xyz)+42.);
}

fn snowCover(d:f32)->f32 {
    return 1.-smoothstep(96.,216.,d);
}

// Choose the nearest fixed copy of each formation. Fade it out before
// the next copy becomes closer. Stagger the spacing across the rows.
fn acrossRidge(home:f32, spacing:f32)->vec2f {
    let x=home+spacing*round((song.body.x-home)/spacing);
    return vec2f(x,1.-smoothstep(.36,.49,abs(x-song.body.x)/spacing));
}

fn glacier(source:vec3f,ray:vec3f,w:vec3f,foot:f32,n:vec3f,rider:f32) -> vec3f {
    let amt=song.prism.y;
    let wide=song.music.x;
    let ice=prismIce();
    let mint=prismMint();
    let sun=daylight();
    let drift=song.sky[0].w;
    let pulse=song.timing.w*song.timing.y;
    let z=w.z;
    let offset=across(w.x-axisX(z));
    let x=abs(offset);
    let fogDistance=snowDistance(w);
    let ridge=max(rider,snowCover(fogDistance));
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
        let blue=moodLight(mix(vec3f(.24,.44,.79),vec3f(.18,.53,.72),wide),.6);
        let snowLight=clamp(lum*.87+.22,.26,1.24);
        let reflected=mix(ice,mint,.47+.36*sin(z*.018+w.x*.091+drift*.21));
        let sastrugi=w.x+.38*sin(z*.097)+.17*sin(z*.167+w.x*.52);
        let folds=.51+.26*cos(z*.16+w.x*.22)+.21*cos(z*.085-w.x*.46);
        let grain=(.61*sin(sastrugi*9.)+.39*sin(sastrugi*3.9))*(1.-smoothstep(.03,.27,foot));
        // Reflect successive banks across the open face. Their crests
        // stay on the same snow even on a long traverse or a replay cut.
        // They run on over the ridges between the valleys.
        let across=52.*sin((w.x-axisX(z))/52.);
        let shelf=1.-smoothstep(32.,49.,abs(across));
        var snow=blue*(.27+.08*folds+.012*grain)*snowLight+vec3f(.018,.033,.079);
        snow+=reflected*(.031+.085*folds+.066*pulse)*(1.-shelf);
        // Raking light catches the actual upslopes and shoulders,
        // including lips reached far from the middle of the valley.
        let normal = n/max(length(n),.0000001);
        let slope = normal*sign(normal.y);
        let shoulder = smoothstep(.045,.37,abs(slope.x));
        let takeoff = smoothstep(-.07,.21,-slope.z);
        let facing = mix(ice,mint,.5+.45*slope.x);
        snow += flatness*(.042*shoulder*facing + .069*takeoff*vec3f(.52,.88,1.));
        let sign=jumpSigns(w.xz,foot);
        let calm=1.-.7*sign.w;
        if amt>.5 {
            snow*=mix(1.,.78,song.timing.y);
            snow+=tide(w,across,fogDistance,ray)*flatness*(.48+.51*snowLight)*calm;
            snow+=lightWings(offset,w.xz,foot)*flatness*calm;
            snow+=catchLight(w.xz,foot)*flatness*song.timing.y;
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
        // A narrow stripe connects only the two inside poles.
        for (var i=0u; i<GATE_PAIRS; i++) {
            let g=song.gates[i][0];
            let edge=abs(w.x-g.x)-g.z;
            if g.z>0. && abs(z-g.y)<1.7 && edge<1.5 {
                let stroke=brush(z-g.y,.12+foot*.30)*abs(g.w)*flatness;
                let base=brush(min(abs(edge),abs(edge-.9)),.14)*brush(z-g.y,.34);
                snow*=1.-.64*base*abs(g.w);
                // From the nearer pole in to the middle.
                let inward=g.z-abs(w.x-g.x);
                let tint=gateTube(g.w,inward,inward-16.*song.snare.x)+vec3f(.18,.46,.49);
                snow+=tint*stroke*(1.-smoothstep(-.15,.02,edge))*(.53+.45*song.gates[i][1].z);
            }
        }
        snow+=sign.rgb*flatness;
        if song.reward.w>0. {
            snow+=gateStrike(w.xz,foot,song.reward)*flatness;
        }
        if song.snare.y>0. {
            snow+=snareInk()*snareSnow(w.xz,foot)*flatness*calm;
        }
        if song.touchdown.w>0. {
            snow+=cutLight(w.xz,foot,song.touchdown,song.snow.w,vec3f(.35,.81,1.))*flatness;
        }
        let contact=brush(length(delta.xz),.87)*(1.-smoothstep(.19,.68,song.feet.y-floorHeight));
        snow*=1.-.26*contact;
        // Keep the contact shadow with the same patch of snow as the rider.
        if song.prism.y>.5 && fogDistance<95. {
            snow*=1.-skiShadow(delta.xz,flatness,song.feet.y-floorHeight);
        }
        snow=mix(snow,moodLight(ice*.18+mint*.1,.8),smoothstep(69.,190.,fogDistance));
        let suit=source/sun*1.09+ice*(.07+.16*pulse)*pow(saturate(1.-abs(dot(ray,n/max(length(n),1.e-7)))),3.);
        c=mix(c,mix(snow,suit,rider),ridge);
    }
    // Only ease the colour towards the middle. A bare strip there reads as
    // the one right line.
    let outside=mix(1.,mix(.62,1.,smoothstep(0.,17.,x)),ridge);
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
    // Gather in stands along the valley, and lean to one side of it.
    let stand=mix(1.,smoothstep(.32,.68,prismNoise(vec2f(floor(row.x/152.)*side,song.prism.z*91.))),song.crystals.w);
    let share=select(song.crystals.z,song.crystals.y,side>0.);
    let size=song.crystals.x*share*stand;
    let width=(8.1+v*12.)*(1.-.58*inner)*size;
    let column=acrossRidge(axisX(z)+side*(70.+34.*u+width-inner*21.),328.+64.*j);
    let x=column.x;
    // Keep the whole sightline clear, even with a long replay lens.
    // Fade the six faces together so the ice never slides or opens a
    // circular hole over the skier.
    let sight=frame.eye.xz-song.body.xz;
    let centre=vec2f(x,z)-song.body.xz;
    let along=saturate(dot(centre,sight)/max(.001,dot(sight,sight)));
    let room=length(centre-sight*along)-1.3*width;
    let cover=column.y*smoothstep(16.,56.,room);
    let span=z-song.body.z;
    let attack=song.timing.w*song.timing.y;
    let energy=clamp(.61*row.z+.25*song.music.x+.14*row.w,0.,1.);
    let lean=side*(v*16.-5.6);
    let skew=side*width*(.5+.64*u);
    let tilt=side*(2.1+2.8*inner);
    let a=1.-smoothstep(95.,303.,span);
    let near=1.-smoothstep(20.,126.,abs(span));
    let summit=row.y + ((u*u*46.+v*15.+(j*9.-5.))*(1.-inner*.82)
        + 2.+j*5.+(inner-1.)*v*6.)*size - 9.*(1.-min(1.,size));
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
    let color=moodLight(select(tint,tint+lit*.71+sunlight,n<3u),.7);
    let haze=mix(prismMint(),vec3f(.044,.11,.32),.58)*.135;
    let seam=select(0.,1.,n==1u|| n==0u || n==3u || n==4u || n==6u);
    return Glider(onScreen(p-frame.eye.xyz),vec4f(mix(haze,color,a),seam),4u,cover);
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
    let rise=max(0.,song.body.y-song.prism.w-1.);
    let h=row.y-.28*(z-row.x)+rise;
    let column=acrossRidge(axisX(z)+side*(9.55+26.8*c),144.);
    let wind=sin(.073*z+song.timing.x*1.42+8.*a);
    let y=h+1.81+14.*b+wind*.63;
    let p=vec3f(column.x,y,z)-frame.eye.xyz;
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
    // Streaks resolve into drifting ice high above the snow, then
    // lengthen again as the skier comes back to landing speed.
    let suspended=smoothstep(1.,3.8,rise)*song.music.w;
    let tail=mix((.31+1.24*c)*(.39+fast),halfWidth*1.4,suspended);
    let pos=onScreen(p+edge*across*halfWidth+t*toward*tail);
    let alpha=column.y*smoothstep(4.8,9.,dist)*(1.-smoothstep(31.,68.,dist))*
        smoothstep(-40.,-21.,span)*(.26+.46*fast)*(.5+.5*a);
    return Glider(pos,vec4f(edge,t,c,alpha),7u,1.);
}
