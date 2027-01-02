// A coarse reflection of the actual skyline and islands, mirrored about
// the level of this basin. Leave sky pixels transparent for the sky cube.
struct Ridge {
    @builtin(position) pos:vec4f,
    @location(0) tint:vec3f,
    @location(1) height:f32,
}
@vertex fn mirror(@location(0) w:vec3f, @location(1) slopes:vec3f, @location(2) level:vec4f)->Ridge {
    let h=w.y-level.y;
    let p=w-frame.eye.xyz-vec3f(0.,2.*h,0.);
    let n=normalize(vec3f(slopes.x,1.,slopes.z));
    let light=frame.ambient.rgb*(.49+.51*slopes.y)+frame.direct.rgb*saturate(dot(n,frame.sun.xyz));
    let snow=smoothstep(.48,.77,n.y)*smoothstep(2.,60.,h);
    let colour=mix(vec3f(.055,.110,.211),vec3f(.78,.87,.94),snow);
    return Ridge(onScreen(p),colour*light,h);
}
@fragment fn mountains(r:Ridge)->@location(0) vec4f {
    if r.height<0. {discard;}
    return vec4f(r.tint,1.);
}

struct Pool {
    @invariant @builtin(position) pos:vec4f,
    @location(0) p:vec3f,
    @location(1) depth:f32,
    @location(2) fetch:f32,
}
@vertex fn basin(@location(0) site:vec4f,@location(1) fetch:f32)->Pool {
    let p=site.xyz-frame.eye.xyz;
    // A tile is eight metres wide. Near the surface its corners can
    // be behind the lens, on opposite sides of the view. Different
    // amounts of bend then clip away even the point under the eye.
    let flat=(1.-smoothstep(.4,2.,abs(p.y)))*(1.-smoothstep(9.,24.,length(p.xz)));
    var clip=mix(onScreen(p),straight(p),flat);
    // Keep the plane beyond the near clip while the lens crosses it.
    // Reverse depth vanishes faster than the distance to the surface.
    clip.z*=mix(1.,smoothstep(0.,.24,abs(p.y)),flat);
    return Pool(clip,p,site.w,fetch);
}
// Resolve the last few metres of clear water on the same grid as the
// bank. Beyond it use the depths carried by the surface mesh.
@group(0) @binding(1) var bedMap: texture_2d_array<f32>;
fn shoreDepth(p:vec3f,d:f32)->f32 {
    let w=p.xz+frame.eye.xz;
    let gap=length(w-frame.clipCentre);
    if gap>74. || d>10. {return d;}
    let level=frame.levels[5];
    let cell=(w-.025)/level.z;
    let i=vec2i(floor(cell));
    let t=fract(cell);
    let a=mix(textureLoad(bedMap,i&vec2i(127),5,0).x,textureLoad(bedMap,(i+vec2i(1,0))&vec2i(127),5,0).x,t.x);
    let b=mix(textureLoad(bedMap,(i+vec2i(0,1))&vec2i(127),5,0).x,textureLoad(bedMap,(i+1)&vec2i(127),5,0).x,t.x);
    let bottom=level.w+mix(a,b,t.y);
    return mix(p.y-bottom,d,max(smoothstep(52.,74.,gap),smoothstep(6.,10.,d)));
}
@group(2) @binding(0) var peaks:texture_2d<f32>;
// Where somebody fell in, from the eye, and how long ago, then how fast.
struct Rings {
    at:vec4f,
    speed:vec4f,
}
@group(2) @binding(1) var<uniform> rings:Rings;

// Short waves lag the leading crest. Disturb the front with the same
// surface that carries the foam so the trailing ripples split into arcs.
fn ripples(p:vec3f, drift:vec2f, broken:vec4f, footprint:f32)->vec3f {
    let speed=rings.speed.x;
    let age=rings.at.w;
    let delta=p.xz-rings.at.xz;
    if speed<=0. || dot(delta,delta)>196. || abs(p.y-rings.at.y)>.5 {return vec3f(0.);}
    let strong=smoothstep(0.,22.,speed);
    let to=delta-drift*age;
    let far=length(to);
    let axis=to/max(.03,far);
    let variation=field(to*.86+axis*2.1+.37*broken.xy);
    let spread=far+(.24+.14*age)*(variation.x-.5)+.25*(broken.w-.5);
    let radius=.24+(1.36+.52*strong)*age;
    let trail=radius-spread;
    let envelope=smoothstep(-.45,.12,trail)*exp(-.87*max(0.,trail));
    let fade=exp(-.35*age)*(.52+.48*strong);
    let phase=trail*(6.1+.76*trail)+1.2*variation.z;
    let slope=sin(phase)*envelope*fade*(.19+.61*variation.y)
        *(1.-smoothstep(.06,.29,footprint));
    let churn=exp(-far*far/(.62+strong*1.7+age*.54)) * exp(-.40*age);
    let aerated=1.-smoothstep(1.,4.7,age);
    let foam=churn*(.78+strong)+aerated*envelope*fade*smoothstep(.3,.87,variation.z);
    return vec3f((axis+.28*(variation.xz-.5))*slope,foam);
}

// Trapped air veils the water beneath the raft, even in its holes.
// Foam and crest lighting adapted from dxu, wobble-fx pond.mjs, MIT.
// See packaging/licenses/wobble-fx.txt.
fn froth(col:vec3f, day:vec3f, at:vec2f, bubbles:f32, tilt:f32, age:f32, pixel:f32)->vec3f {
    let swirls=field(at*1.9+vec2f(.17,-.24)*age);
    let x=at+(.26+.055*age)*(swirls.yz-.5);
    let detail=field(x*vec2f(3.4,7.1)-.14*age);
    let grain=field(x*vec2f(12.,23.)+detail.xy*1.6);
    let fleck=field(x*58.+grain.yz*1.8);
    let speck=mix(fleck.x,.52,smoothstep(.006,.032,pixel));
    let wake=smoothstep(.035,.39,bubbles);
    let steep=smoothstep(.05,.34,tilt);
    let crest=steep*wake;
    let air=saturate(bubbles*(1.36+.36*steep)+.11*crest);
    let density=.30*grain.x+.26*speck+.37*swirls.x+.57*detail.x+.15*steep+.16*wake;
    let islands=smoothstep(.91,1.20,density+.23*air-.055*age);
    let foam=clamp((air+.18*wake)*islands,0.,.91);
    let milk=mix(col,day*vec3f(.225,.391,.356),min(.69,.65*air+.14*crest));
    return mix(milk,day*vec3f(.87,1.02,1.)*(.81+.26*grain.y),foam);
}

// See relief::gravel. The base noise only uses level zero, leaving
// 256 square texels for the gravel and moving net of light.
fn gravel(q:vec2f)->vec4f {
    return textureSampleLevel(grains,bilinear,q,0,1.);
}

fn stones(p:vec2f, sun:vec2f)->vec3f {
    let ground=field(p*1.85);
    let turn=mat2x2f(.8,.6,-.6,.8);
    let stone=gravel((turn*p*vec2f(4.0,4.3)+.54*ground.xy)/14.);
    let light=1.+.66*dot(stone.xy-.5,turn*sun);
    let tone=mix(vec3f(.96,.91,.82),vec3f(1.12,.96,.77),ground.w);
    return tone*stone.z*light*(.88+.24*ground.z);
}

// Clamp inside each viewport. A bilinear footprint must never straddle both.
fn lakeView(uv:vec2f, lower:f32)->vec4f {
    let halfTexel=vec2f(.5,1.)/vec2f(textureDimensions(peaks));
    let at=clamp(uv,halfTexel,1.-halfTexel);
    return textureSampleLevel(peaks,bilinear,vec2f(at.x,(at.y+lower)*.5),0.);
}

@fragment fn water(s:Pool)->@location(0) vec4f {
    let w=s.p.xz+frame.eye.xz;
    let t=frame.eye.w;
    let v=normalize(-s.p);
    let footprint=max(length(dpdx(s.p)),length(dpdy(s.p)));
    let wind=frame.look.yz;
    let axis=normalize(select(vec2f(.8,-.6),wind,dot(wind,wind)>.01));
    let side=vec2f(-axis.y,axis.x);
    let speed=length(wind)*gust(s.p.xz);
    let open=.38+.62*smoothstep(0.,1.,s.fetch);
    let rough=smoothstep(.1,7.,speed);
    let gale=smoothstep(4.,16.,speed)*open;
    let falling=frame.look.x;
    // Advect patches at a fraction of the mean wind. Lulls and gusts
    // change the surface slope locally without moving the entire field.
    let q=vec2f(dot(w,axis),dot(w,side));
    let travel=wind*(.31*t);
    let turn=field((w-travel)*.0055);
    let squall=field((w-travel)*vec2f(.012,.015)+turn.yz*1.85);
    let sweep=field((q-vec2f(.31*length(wind),0.)*t)*vec2f(.032,.077)+squall.yz*2.4+turn.xy);
    let patches=turn.z*.32+squall.x*.38+sweep.y*.30;
    let gusting=mix(.45,patches,open*rough);
    let chop=field(q*vec2f(2.34,.53)-vec2f(.93,.1)*t)-.5;
    let lick=field(q*vec2f(7.1,2.1)-vec2f(2.17,-.62)*t+chop.xy)-.5;
    let fine=1.-smoothstep(.04,.45,footprint);
    let rippled=1.-smoothstep(.2,1.5,footprint);
    let roll=sin(vec2f(3.1,5.4)*q.x+vec2f(.9,-1.4)*q.y-vec2f(5.4,7.2)*t+2.6*sweep.xy);
    let waves=(chop.xy*.053*rippled+lick.zw*.048*fine+(sweep.zw-.5)*.021)
        *(.055+rough*1.16+gale)*(.45+gusting)*open
        +gale*rippled*(.029*roll+.015*roll.yx)+falling*.029*lick.xy*fine;
    let breeze=axis*waves.x+side*waves.y;
    let drift=wind*.024+side*.038;
    let ring=ripples(s.p,drift,sweep,footprint);
    let r=reflect(-v,normalize(vec3f(breeze.x+ring.x,1.,breeze.y+ring.y)));
    var reflection=envReflect(r,.06+.18*rough+.10*falling);
    let day=frame.ambient.rgb+frame.direct.rgb*saturate(frame.sun.y);
    let cloud=frame.sun.w;
    reflection=mix(reflection,overcastDeck(r)*(1.-.95*frame.head.w),cloud*.7);
    if frame.baked.w>0. {
        let offset=(breeze+ring.xy*.35)*vec2f(.54,.92);
        let uv=clamp(s.pos.xy*frame.viewport.zw+offset,vec2f(.003),vec2f(.997));
        // A steep look down loses the distant mirror. Let the filtered sky
        // take over before a ridge can cross the clipped edge of the image.
        let weight=(1.-smoothstep(.26,.51,r.y))*smoothstep(.0,.20,uv.y);
        let haze=1.-weight*(1.-.72*cloud-.17*gale);
        // Rotate four taps across both axes of the small mirror. A single
        // diagonal pair leaves steps along ridges parallel to that diagonal.
        let stepUV=vec2f(1.,2.)/vec2f(textureDimensions(peaks));
        let dx=vec2f(.97,.37)*stepUV;
        let dy=vec2f(-.37,.97)*stepUV;
        var ridge=vec4f(0.);
        if weight>0. {
            ridge=.25*(lakeView(uv+dx,0.)+lakeView(uv-dx,0.)
                      +lakeView(uv+dy,0.)+lakeView(uv-dy,0.));
        }
        reflection=ridge.rgb*(1.-haze)+(1.-ridge.a*(1.-haze))*reflection;
    }
    let bedDepth=shoreDepth(s.p,s.depth);
    let near=length(s.p)<58. && bedDepth<1.;
    var depth=max(0.,bedDepth);
    if near {depth=max(0.,bedDepth+washHeight(w,speed));}
    let shoal=exp(-.068*depth);
    let blue=mix(vec3f(.003,.048,.134),vec3f(.008,.19,.24),shoal);
    let dark=1.-.4*gale*smoothstep(.42,.81,patches);
    var colour=blue*(.64+.88*gusting)*day*dark;
    if depth<12. {
        var bed=vec3f(.26,.24,.19);
        let visible=(1.-smoothstep(.78,1.85,depth))*(1.-smoothstep(.005,.019,footprint))
            *(1.-smoothstep(5.,12.,length(s.p)));
        if visible>.0 {
            // Refraction and per-channel extinction adapted from wobble-fx
            // pond.mjs (MIT, see packaging/licenses/wobble-fx.txt).
            let gradient=breeze+ring.xy;
            let flatRay=-.752*v.xz;
            let flat=flatRay*inverseSqrt(1.-dot(flatRay,flatRay));
            let bottom=w+flat*depth-clamp(gradient,vec2f(-.12),vec2f(.12))*min(.7,depth)*.36;
            let pebbles=stones(bottom,frame.sun.xz);
            var lit=pebbles;
            if frame.baked.w>0. && frame.sun.y>.12 && cloud<.91 {
                let knots=bottom*2.86+vec2f(.052,-.067)*t+frame.sun.xz*depth;
                let current=chop.xy;
                let net=.68*gravel((knots+.76*current)/14.).w;
                lit+=pebbles*net*vec3f(.72,1.52,1.42)*(.26+.74*rough)
                    *smoothstep(.04,.50,depth)*saturate(frame.sun.y*1.8)*(1.-cloud);
            }
            bed=mix(bed,lit,visible*(1.-smoothstep(.035,.13,length(gradient))));
        }
        let trans=exp(-depth*vec3f(1.52,.76,.56));
        colour=colour*(1.-.86*trans)+day*bed*trans;
    }
    if rings.speed.y>0. && abs(s.p.y-frame.shot.y)<.01 {
        let uv=s.pos.xy*frame.viewport.zw;
        // Keep the contact fixed. Alpha falls with depth, so an
        // opaque sleeve touching the water has no refraction offset.
        let at=lakeView(uv,1.);
        if at.a>0. {
            let amount=smoothstep(.25,1.25,length(s.p))*(1.-smoothstep(.45,.92,at.a));
            let pixels=clamp((breeze+.12*ring.xy)*55.,vec2f(-3.),vec2f(3.));
            let here=uv+amount*pixels*frame.viewport.zw;
            // A pole viewed edge-on can hit just one sample every few
            // texels. Keep only silhouettes supported by their neighbours.
            let step=vec2f(1.,2.)/vec2f(textureDimensions(peaks));
            let x=vec2f(step.x,0.);
            let y=vec2f(0.,step.y);
            let support=.25*(lakeView(here+x,1.)+lakeView(here-x,1.)
                            +lakeView(here+y,1.)+lakeView(here-y,1.));
            let body=mix(lakeView(here,1.),support,.38)*smoothstep(.18,.53,support.a);
            colour=colour*(1.-body.a)+body.rgb;
        }
    }
    let wet=.088+.11*(1.-shoal)+.60*pow(1.-saturate(v.y),4.);
    let light=saturate(dot(r,frame.sun.xyz));
    let sparkle=pow(light,750.-390.*rough)+pow(light,34.)*.11*gusting;
    colour=mix(colour,reflection*vec3f(.76,.88,1.),wet)+sparkle*frame.direct.rgb;
    // Scattered light from the underwater side of moving crests.
    let slope=breeze+ring.xy;
    colour*=1.+clamp(2.7*dot(slope,frame.sun.xz)+.13*roll.x*gale*rippled,-.32,.54);
    if ring.z>.012 {
        let local=w-drift*rings.at.w+.064*chop.xy+.017*lick.zw;
        let at=vec2f(dot(local,axis),dot(local,side)) + .23 * field(local*1.3).xy;
        colour=froth(colour,day,at,ring.z,length(slope),rings.at.w,footprint);
    }
    if near && depth<.48 && length(s.p)<42. {
        let ice=field(w*2.73);
        let bits=gravel((w*8.+ice.xy*.64)/14.);
        let broken=depth+.19*(ice.z-.5)+.066*(ice.x-.5);
        let lip=.062+.053*ice.x+.032*falling;
        let glass=1.-smoothstep(lip-.008,lip+.012,broken);
        let rim=1.-smoothstep(.001,.015,abs(broken-lip));
        // Broad plates drift apart and a few smaller chips ride over
        // them. Fresh snow closes the seams between the fragments.
        let turned=mat2x2f(.6,-.8,.8,.6)*w;
        let plate=gravel((turned*vec2f(3.1,4.8)+ice.zw*.37)/14.);
        let split=smoothstep(.22,.63,ice.w+.42*(bits.z-.25));
        let openWater=1.-smoothstep(.05,.72,falling);
        let joint=mix(.055,mix(.005,.48,ice.y*ice.y),openWater);
        let chip=1.-smoothstep(joint,joint+.19,bits.w);
        let broad=(1.-smoothstep(.012,.17,plate.w))*split*openWater;
        let overlap=chip*broad;
        let inlay=max(broad,chip);
        let edge=1.-smoothstep(lip,lip+.145,broken);
        let loose=smoothstep(.32,.63,ice.y+.12*falling-1.1*(bits.z-.22));
        let rafts=edge*max(loose,broad);
        let clumps=inlay*rafts;
        let cut=dot(mix(bits.xy,plate.xy,broad*(1.-chip))-.5,frame.sun.xz);
        let glaze=mix(colour*.38,reflection,.40)+day*(vec3f(.042,.073,.083)+.21*rim);
        let shadow=1.-.18*rafts*(1.-inlay);
        let milk=.28*(1.-inlay)+.14*overlap;
        let flake=vec3f(.30,.37,.41)*(.65+1.6*bits.z+cut+.19*falling+milk);
        let crust=mix(mix(colour,glaze,glass)*shadow,day*flake,.92*clumps);
        colour=mix(colour,crust,1.-smoothstep(23.,42.,length(s.p)));
    }
    let clear=(1.-cloud)*smoothstep(320.,1120.,length(s.p));
    // Meet the scattered light used by air() below the surface before
    // the lake becomes edge-on. Keep the distant horizon in view.
    let lens=(1.-smoothstep(.012,.13,abs(s.p.y)))*(1.-smoothstep(.8,3.,length(s.p)));
    colour=mix(colour,lakeLight(),lens);
    return vec4f(mix(air(s.p,colour),colour,.50*clear),1.);
}
