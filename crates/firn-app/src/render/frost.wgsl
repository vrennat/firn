// Fold a point on the snow into a 30 degree sector. One arm and
// its two branches then describe all six faces of an ice crystal.
fn sector(p:vec2f) -> vec2f {
    let a=abs(p);
    let b=vec2f(dot(a,vec2f(.5,.8660254)),abs(dot(a,vec2f(.8660254,-.5))));
    return select(a,b,b.x>a.x);
}

// Return the spine and an inset branch layer separately. The edges
// are filtered in metres using the ground footprint of a screen pixel.
fn frostArms(p:vec2f, pixel:f32) -> vec2f {
    let q=sector(p);
    let along=q.x-.57735*q.y;
    let end=1.-smoothstep(.85,1.,q.x+q.y*.36);
    let spur=min(abs(along-.40),abs(along-.66));
    let branch=brush(spur,.018+pixel)*(1.-smoothstep(.19,.29,q.y));
    let stem=brush(q.y,.021+pixel)+.29*brush(q.y,.074+pixel);
    let cap=brush(abs(along-.81),.014+pixel)*(1.-smoothstep(.06,.12,q.y));
    let flake=stem+.84*branch+.62*cap;
    let inset=brush(q.x-.22,.019+pixel)+brush(q.x-.277,.008+pixel);
    let barb=brush(along-.54,.012+pixel)*(1.-smoothstep(.10,.19,q.y));
    return vec2f(flake,barb+inset)*end;
}

// Carve branching crystals into the banks in world space. An attack
// travels along each branch, with earlier bands farther from the run.
fn frostField(w:vec3f, x:f32, foot:f32, band:vec2f, front:vec2f) -> vec3f {
    let open=smoothstep(1.7,4.3,x)*(1.-smoothstep(30.,43.,x));
    if open<.001 || foot>.58 {return vec3f(0.);}
    let side=sign(w.x-axisX(w.z));
    let bank=floor(x/15.);
    let grid=vec2f(x/15.,w.z/22.+bank*.42+side*.09);
    let row=floor(grid);
    let seed=prismNoise(row+song.prism.z*37.);
    let centre=vec2f(.51+(seed-.5)*.089,.50);
    let offset=(fract(grid)-centre)*2.17;
    let theta=(seed-.5)*1.05;
    let rot=vec2f(cos(theta),sin(theta));
    let p=vec2f(dot(offset,rot),dot(offset,vec2f(-rot.y,rot.x)));
    let r=length(p);
    if r>1.07 {return vec3f(0.);}
    let pulse=song.timing.w;
    let level=song.music.x;
    let shape=frostArms(p,foot*.067);
    let grow=smoothstep(.03,.8,band.x+.33*level);
    let sweep=brush(r-(.14+.92*song.sky[1].w+.24*band.y),.126+foot*.19);
    let lit=shape.x*(.29+.39*level+.36*grow+.82*sweep+.41*front.x);
    let trim=shape.y*(.34+.57*band.x+.79*band.y+.56*pulse);
    let dye=polarDye(.22+.67*seed+.17*(r-.5));
    let ice=mix(dye,vec3f(.53,.89,1.12),.11+.48*sweep);
    let fade=(1.-smoothstep(.092,.58,foot))*(1.-smoothstep(.88,1.04,r));
    return (lit*ice+trim*polarDye(1.-seed))*fade*open;
}

// The small attacks between turns travel over the surface, then up the
// ribs of the fans. Light only a narrow slice at a time. Bass travels
// outwards from the boots. Treble travels down from the far rim.
fn percussion(u:f32, width:f32) -> vec2f {
    var lines=vec2f(0.);
    for(var i=0u;i<4u;i++) {
        let hit=song.strokes[i];
        if hit.y==0. {break;}
        let t=hit.x/.60;
        let strength=smoothstep(.0,.095,t)*(1.-smoothstep(.73,1.,t))*hit.y;
        let outwards=smoothstep(-.17,.14,hit.z-hit.w);
        let head=select(1.-t,t,outwards>.5);
        let gap=u-head;
        let spark=brush(gap,width)+.41*brush(gap-.085,width*.48);
        lines+=strength*spark*vec2f(outwards,1.-outwards);
    }
    return min(lines,vec2f(1.));
}

// The feet move about 36 metres in a second. Let the forward lobes
// reach past the bindings before the contact leaves the chase view.
// Keep the centre behind the skier and the original mark in the snow.
fn frostHit(w:vec2f, foot:f32, hit:vec4f, force:f32, pickup:bool) -> vec3f {
    let clock=hit.z;
    let travel=song.along.xy;
    let across=vec2f(travel.y,-travel.x);
    let delta=w-hit.xy;
    let at=vec2f(dot(delta,across),dot(delta,travel));
    let radius=select(.53+clock*(11.+17.*force),.6+16.*clock,pickup);
    let lead=clock*song.feet.w;
    let local=vec2f(at.x,(at.y-.86*lead)*.67);
    let dist=length(local);
    let outer=1.-smoothstep(.89,1.31,dist/radius);
    let width=.04+.065*force+foot*.3+clock*.17;
    let echo=brush(length(at)-radius,.7*width);
    let wall=brush(dist-.82*radius,width);
    let glow=brush(dist-.81*radius,width*3.9);
    let angle=sector(local);
    let crest=brush(angle.x-radius*.57,.73*width);
    let area=outer*frostArms(local/radius,foot*.37/radius);
    let relief=smoothstep(.52,1.3,dist);
    let shade=select(polarDye(.71+.23*sign(at.x)),vec3f(1.32,.54,.055),pickup);
    let rim=select(vec3f(.42,.86,1.),vec3f(1.13,.96,.49),pickup);
    let core=area.x*.79+area.y*.56+crest*.54;
    let trace=wall*.54+glow*.22+echo*.34;
    return hit.w*(.25+.75*force)*(shade*trace+rim*core)*relief;
}

// The quick stroke is shorter than the bright trace travelling up
// the ice. A low hit folds the inner strands in first. A sharp hit
// flicks the outer tips apart. Stagger the response across the bank,
// keeping the bases planted and the light level independent of bend.
fn fanStrike(u:f32) -> vec2f {
    var strike=vec2f(0.);
    for(var i=0u;i<2u;i++) {
        let hit=song.strokes[i];
        let low=smoothstep(-.13,.19,hit.z-hit.w);
        let t=hit.x-.062*mix(1.-u,u,low);
        let body=smoothstep(.0,.067,t)*(1.-smoothstep(.071,.234,t));
        strike=max(strike,hit.y*body*vec2f(low,1.-low));
    }
    return strike;
}

// Eight cut-glass spires under each fan. Heights follow the local
// bands. In flight the skyline steadies to give the rider a height reference.
// They're on the outer bank, beyond both the fork and the gate line.
fn bankSpire(index:u32, local:u32, side:f32, beat:vec4f, base:vec4f) -> Glider {
    let u=f32(local)/7.;
    let energy=radianceAt(u,.0);
    let history=radianceAt(u,.105);
    let low=bandLevel(0u)+bandLevel(1u);
    let level=saturate(energy.x+.37*history.x+.18*low);
    let gain=percussion(.83*u,.12);
    let strike=min(1.,gain.x+gain.y);
    let x=13.9+u*17.4;
    let z=base.x-1.3+2.1*u;
    let y=mix(base.z,base.w,saturate((x-17.3)/10.5));
    let seed=.5+.5*sin(29.5*u+base.x*.16+song.prism.z);
    let advance=.5+.5*cos(3.6*u+song.sky[0].w);
    let fold=mix(.65+13.*level+3.5*strike+advance,7.6+1.2*level,song.music.w);
    let tilt=1.1+5.7*u+2.7*seed+mix(3.*level,1.,song.music.w);
    let load=song.touchdown;
    let at=vec2f(axisX(z)+side*x,z);
    // The crest nearest the impact folds first. Keep the light travelling
    // outward on the rims as it reaches the higher notes.
    let age=load.z-distance(at,load.xy)/135.;
    let pressure=song.snow.w*smoothstep(.0,.045,age)*(1.-smoothstep(.086,.34,age));
    let height=(1.4+2.4*u+fold+6.9*seed)*(1.-.57*pressure);
    // Four faces plus a bevel. Opposite sides share exactly the same
    // cap and base, including in an orbit looking back up the course.
    let face=(index/6u)%5u;
    let j=index%6u;
    let far=j==1u || j==3u || j==5u;
    let upper=j==2u || j>=4u;
    let corners=array<vec2f,4>(vec2f(-1.,-.52),vec2f(.31,-1.),vec2f(1.,.43),vec2f(-.48,1.));
    let capCorner=select(select(0u,1u,far),select(3u,2u,far),upper);
    let edge=select((face+select(0u,1u,far))%4u,capCorner,face==4u);
    let corner=corners[edge];
    let top=select(0.,1.,upper || face==4u);
    let r=corner.x*(1.45-1.21*top)+top*tilt;
    let dz=corner.y*(1.86-1.5*top)+top*(1.+3.5*seed);
    let cap=y+height+1.8*corner.x+.85*corner.y;
    let p=vec3f(at.x+side*r,mix(y-5.,cap,top),z+dz);
    let live=beat.x;
    let visibility=smoothstep(.04,.39,live)*(1.-smoothstep(1.39,2.3,live))*song.timing.y;
    let tint=.02+.86*u+.26*(gain.y-gain.x)+.13*side;
    let light=.11+.52*level+.48*energy.y+.61*strike+1.1*pressure;
    let facet=array<f32,5>(.13,.42,.078,.30,.96)[face];
    let edgeX=select(-1.,1.,far);
    let uv=vec4f(edgeX,top,tint,visibility);
    return Glider(onScreen(p-frame.eye.xyz),uv,14u,light*facet);
}

// A thin seam up each facet catches the treble. The darker bodies
// preserve the silhouette of the bank when several beats overlap.
fn spireFacet(uv:vec4f, light:f32, pixel:f32) -> vec4f {
    let h=uv.y;
    let corner=brush(uv.x+.82,.064+pixel);
    let echo=brush(uv.x-.72,.099+pixel);
    let wave=brush(h-.13-.78*song.sky[1].w,.031+pixel);
    let top=smoothstep(.56,1.,h);
    let dye=polarDye(uv.z);
    let ink=mix(vec3f(.009,.009,.069),dye,.045+.23*top);
    let rim=vec3f(.49,.81,1.14);
    let flash=light*(.35+1.4*top+.72*wave);
    let shine=(corner+.53*echo)*(.18+1.12*top+light*1.6)+.38*wave;
    let color=ink+dye*flash+mix(dye,rim,.38)*shine;
    return vec4f(color,uv.w*(.61+.16*top+.10*corner));
}

// Each beat sprouts a pair of fans of 16 strands. Bass draws them
// into a canopy, mids spread them low across the bank, and treble
// lifts individual tips. Stay well clear of the flight line.
fn iceFan(index:u32) -> Glider {
    let strand=index/30u;
    let slot=strand/48u;
    let beat=song.waves[slot];
    let root=song.fans[slot];
    let phase=song.sky[0].w;
    if beat.z<.01 || beat.x<.02 || beat.x>2.36 {
        return Glider(vec4f(0.,0.,0.,1.),vec4f(0.),13u,1.);
    }
    let j=index%6u;
    let right=select(-1.,1.,j==1u || j==3u || j==5u);
    let top=.2*f32((index/6u)%5u+select(0u,1u,j==2u || j>=4u));
    let side=select(-1.,1.,strand%48u>=24u);
    let band=strand%24u;
    if band>=16u {return bankSpire(index,band-16u,side,beat,root);}
    let u=f32(band)/15.;
    let body=radianceAt(u,0.);
    let past=radianceAt(u,.17+.16*u);
    let section=smoothstep(.14,.91,song.music.x);
    let bass=smoothstep(.17,.39,song.balance.x);
    let high=smoothstep(.19,.40,song.balance.z);
    let silk=smoothstep(.04,.22,song.balance.y-song.balance.x);
    let snap=smoothstep(.08,.52,song.balance.w);
    let low=.67*bandLevel(0u)+.33*bandLevel(1u);
    let a=root.x*.092+song.prism.z*11.;
    let crest=.5+.5*cos(6.7*u+.91*phase+a);
    let tip=.5+.5*sin(u*19.1+a-.81*phase);
    let live=.62*body.x+1.12*body.y;
    let reach=smoothstep(.06,.78,live+.19*past.x+.16*low);
    let rise=brush(beat.x-.62-.27*u,.33);
    let drive=.58*section+.22*snap+.20*high;
    let span=(.26+.91*drive)*(.69+.31*rise);
    let wave=(1.-silk*.59)*(3.1*tip+7.*reach+6.2*live);
    let rhythm=percussion(.22*u+.70*top,.083);
    let kick=rhythm.x+rhythm.y;
    let strike=fanStrike(u);
    let flex=.92+.37*strike.x+.32*strike.y;
    let h=flex*span*(3.1+4.*crest+wave+6.4*low+7.5*bass+4.9*high*reach);
    let gap=12.4+16.5*u;
    let bend=sin(top*3.14159);
    let curl=bass*(.54+.42*high+.16*song.sky[1].w)+.31*strike.x;
    let spread=.85*u-.19+.17*sin(a+phase+u*3.7)+.41*silk+.23*strike.y;
    let width=mix(.42,.145,top)*(.61+.76*reach+.43*silk+1.29*kick);
    let bow=sin(6.28*u+.62*phase+a)*bend*2.9;
    let snapBack=2.78*strike.y-2.15*strike.x;
    let x=gap+h*(spread*top+.25*bend-curl*top*top*.63)+bow+bend*span*(1.27*kick+snapBack);
    let r=max(6.1+2.6*u,x)+width*right;
    let z=root.x+u*8.5-2.5*top+3.8*bend-2.4*crest*top;
    let terrain=mix(root.z,root.w,saturate((gap-17.3)/10.5));
    let y=terrain-.58+top*h+bend*silk*(3.6+5.*crest)*span;
    let p=vec3f(axisX(z)+side*r,y,z);
    let show=smoothstep(.05,.48,beat.x)*(1.-smoothstep(1.59,2.35,beat.x));
    // The narrow travelling stripe changes colour faster than the
    // section palette. Open a little dark space behind each stroke.
    let tint=.51+.46*sin(5.1*u+a+.94*phase+1.5*top)+.58*(rhythm.y-rhythm.x)+.13*snapBack;
    let power=show*(.20+.82*drive)*(.43+.26*rise+.49*reach+1.05*kick)*song.timing.y;
    return Glider(onScreen(p-frame.eye.xyz),vec4f(right,top,tint,power),13u,reach);
}

fn fanFacet(uv:vec4f, reach:f32) -> vec4f {
    let edge=abs(uv.x);
    let face=1.-smoothstep(.60,.98,edge);
    let end=1.-smoothstep(.91,.995,uv.y+.072*edge);
    let growth=smoothstep(.0,.27,uv.y);
    let split=brush(uv.x-.09,.15);
    let hem=brush(uv.y-.92+.063*edge,.037);
    let climb=brush(uv.y-.05-.84*song.sky[1].w,.11);
    let ray=polarDye(uv.z);
    let frost=mix(ray,vec3f(.66,.88,1.),.08*reach+.39*hem);
    let color=frost*(.32+.64*uv.y+.23*split+.5*hem+.33*climb);
    let flare=face*(.24+.21*uv.y+.26*reach+.36*climb+.26*split+.51*hem);
    return vec4f(color,min(.87,uv.w*flare*end*growth));
}

// Always project onto the snow. In flight the patch widens and softens.
// Keep an elongated impression just inside the bright rim on touchdown.
fn skiShadow(offset:vec2f, slope:f32, height:f32) -> f32 {
    let travel=song.along.xy;
    if dot(travel,travel)<.5 { return 0.; }
    let across=vec2f(travel.y,-travel.x);
    let along=dot(offset,travel);
    let local=vec2f(dot(offset,across),along*.64);
    let rise=smoothstep(.0,21.,song.feet.y-song.snow.z);
    let radius=.76+2.4*rise;
    let umbra=brush(length(local),radius)*mix(.38,.19,rise);
    let shade=umbra*smoothstep(.0,.73,max(0.,height)+.14);
    let hit=song.touchdown;
    let load=song.snow.w*hit.w;
    let press=brush(length(local),1.2+load*1.4)*load;
    return slope*song.timing.y*min(.62,shade+.69*press);
}
