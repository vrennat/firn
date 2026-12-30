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

// Each beat sprouts a pair of fans of 24 strands. Bass draws them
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
    let u=f32(band)/23.;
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
