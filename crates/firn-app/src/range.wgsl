struct Summit {
 @invariant @builtin(position) pos:vec4f,
 @location(0) p:vec3f,
 @location(1) n:vec3f,
 @location(2) horizon:f32,
}

@vertex fn massif(@location(0) world:vec3f,@location(1) n:vec3f,@location(2) slope:f32)->Summit{return rangeVertex(world,n,slope);}
@vertex fn massif_depth(@location(0) world:vec3f,@location(1) n:vec3f,@location(2) slope:f32)->@invariant @builtin(position) vec4f{
    return rangeVertex(world,n,slope).pos;
}
fn rangeVertex(world:vec3f,n:vec3f,slope:f32)->Summit{
    var p=world-frame.eye.xyz;
    // Overlapping skirts enclose the valley even when the clipmap scrolls.
    let r=rangeRadius(world.xz);
    p.y-=mix(180.,4.,smoothstep(830.,1320.,r));
    return Summit(onScreen(p),p,n,slope);
}

@fragment fn alpine(s:Summit)->@location(0) vec4f{
    return rangeColor(s,normalize(cross(dpdy(s.p),dpdx(s.p))));
}

// Integral of a cloud whose last 320 m thin out toward the top.
fn bankColumn(h:f32)->f32{
    let brim=clamp(h,0.,320.);
    return min(h,0.)+brim*(1.-brim/640.);
}

// Use the sky's broad colour and cloud cover at this elevation. Leave the
// silver linings in the sky so a ridge in fog fades into the deck below them.
fn bankLight(dir:vec3f)->vec3f{
    let up=saturate(dir.y);
    var night = vec3f(0.);
    if frame.head.w>0. {
        let haze=exp(-6.*up);
        let clear=mix(vec3f(.0009,.0028,.011),vec3f(.031,.061,.123),haze);
        let cloud=vec3f(.010,.018,.036)*(.60+.40*haze);
        night = mix(clear,cloud,frame.sun.w);
    }
    let mu=saturate(dot(dir,frame.sun.xyz));
    let horizon=mix(vec3f(.58,.81,1.06),vec3f(1.18,.66,.17),rakingLight()*(.27+.73*mu*mu));
    let clear=mix(vec3f(.022,.087,.219),horizon,exp(-8.4*up));
    let cloud=overcastDeck(dir)*(1.-.13*smoothstep(.02,.26,up));
    return mix(mix(.84*clear,cloud,frame.sun.w),night,frame.head.w);
}

fn stormBank(p:vec3f,c:vec3f,d:f32)->vec3f{
    let wind=frame.look.yz;
    let axis=normalize(select(vec2f(.8,-.6),wind,dot(wind,wind)>.01));
    // Sample the broad bank halfway along the light path. The smaller field
    // only ruffles its top. Both move in metres with the wind.
    let at=frame.eye.xz+.5*p.xz-.65*cloudDrift();
    let q=vec2f(dot(at,axis),dot(at,vec2f(-axis.y,axis.x)));
    let roll=field(q*vec2f(.00053,.00104));
    let wisps=field(q*vec2f(.00132,.00311)+roll.yz*1.6).x;
    let squall=smoothstep(.0004,.0055,frame.weather.y);
    let base=2050.+350.*squall+470.*(roll.x-.5)+85.*(wisps-.5);
    // In driving snow the deck and a fully obscured ridge have one colour.
    // Only the shoulders above gaps in the bank still show through.
    let storm=smoothstep(.002,.005,frame.weather.y)*smoothstep(.55,.8,frame.sun.w);
    var glimpse=c;
    if storm>0. {
        let deck=mix(overcastDeck(p/d),vec3f(.011,.019,.036),frame.head.w);
        let height=frame.eye.y+p.y-frame.baked.x;
        let high=smoothstep(-230.,430.,height-base+400.*(wisps-.5));
        let gap=smoothstep(.08,.82,roll.w+.54*(wisps-.5));
        let exposed=smoothstep(2490.,2950.,height);
        let reach=1.-smoothstep(5400.,10200.,d);
        glimpse=mix(deck,min(c,deck),.41*high*gap*reach*exposed);
        if storm>=1. {return glimpse;}
    }
    let low=frame.eye.y+min(0.,p.y)-frame.baked.x-base;
    let rise=max(abs(p.y),1.);
    let bank=saturate((bankColumn(low+rise)-bankColumn(low))/rise);
    let extinction=.00010+.00020*squall+bank*(.00024+.00036*squall)*(.55+.72*roll.x);
    let mist=bankLight(p/d)*(.90+.09*roll.x);
    // Falling snow hides the far peaks as it hides the slope in front of them.
    return mix(mix(mist,c,exp(-d*(extinction+curtain(p)))),glimpse,storm);
}

fn rangeColor(s:Summit,geom:vec3f)->vec4f{
    let dx=dpdx(s.p);
    let dy=dpdy(s.p);
    let w=s.p+frame.eye.xyz;
    let half=.5*frame.baked.y;
    let edge=abs(w.xz-half)-half;
    let outside=max(edge.x,edge.y);
    // At 1400 m even the thinnest sheet of heavy snow transmits
    // less than .001. Only high shoulders beyond the apron can emerge.
    let whiteout=frame.weather.y>=.005 && frame.sun.w>=.8 && frame.sea.y==0. && dot(s.p,s.p)>=1400.*1400.;
    var deck=vec3f(0.);
    if whiteout {
        deck=mix(overcastDeck(normalize(s.p)),vec3f(.011,.019,.036),frame.head.w);
        if dot(s.p,s.p)<=2300.*2300. || outside<=1400. || w.y-frame.baked.x<=2490. || frame.baked.z<=0. {return vec4f(deck,1.);}
    }
    // Follow the same skylight and shadows as the snow on the clipmap.
    // As the dense grid grows past its original half-width (Grid in
    // range.rs), move the lighting transition out onto the apron too.
    let apron=clamp(half-2300.,0.,150.);
    let inside=select(0.,smoothstep(0.,150.,apron-outside),frame.baked.z>0.);
    // The otherwise constant up component holds the grade change. A
    // narrow gully sees less of the sky and keeps snow on steeper rock.
    let sheltered=s.n.y;
    let grade=vec3f(s.n.x,1.,s.n.z);
    let n=normalize(mix(normalize(grade),geom*sign(geom.y),.29*(1.-inside)));
    var land=terrainMap4(s.p);
    if outside>0. && inside>0. {land=rimLand(w);}
    let cloud=cloudShade(s.p);
    var sun=0.;
    var snow=vec3f(0.);
    if inside<1. {
        let off=length(max(edge,vec2f(0)));
        let high=max(mix(0.,.49,max(1.-bareLand(),smoothstep(0.,1800.,off))),frame.sun.y);
        let key=normalize(vec3f(frame.sun.x,high,frame.sun.z));
        // The stored horizon is a rise per metre.
        let elevation=key.y/max(.05,length(key.xz));
        sun=(1.-smoothstep(elevation-.12,elevation+.13,s.horizon))*cloud;
        let diffuse=saturate(dot(n,key)*1.13);
        let bounce=mix(vec3f(.104,.226,.448),frame.ambient.rgb,frame.head.w)*(.70+.49*n.y-.30*max(0.,sheltered));
        snow=bounce+vec3f(1.03,1.,.97)*sun*(.09+.91*diffuse)*frame.direct.rgb;
    }
    if inside>0. {
        let ray=mix((1.-land.x)*cloud,1.,veiled());
        let sky=frame.ambient.rgb*skyPast(land)*(.10+1.05*skyOn(n));
        let light=frame.direct.rgb*ray*sunOn(dot(n,frame.sun.xyz));
        sun=mix(sun,ray,inside);
        snow=mix(snow,(sky+light)*vec3f(.89,.972,1.),inside);
    }
    // Where the ground near the skier takes over, both have to agree on what is
    // rock, or snow appears there at once. Further off more and more rock shows.
    let afar=smoothstep(1400.,2700.,rangeRadius(w.xz));
    let rock=mix(steep(n.y),1.,afar);
    let c=alpineFace(w,n,sun,snow,rock,afar*(.045-.18*sheltered),dx,dy);
    // Fog and snow form banks over the outer divide. Blend out the
    // skier's local visibility as the ray enters that part of the range.
    var bank=0.;
    var veiledRange=c;
    if outside>1400. && frame.sun.w>.32 && frame.baked.z>0. && frame.sea.y==0. {
        let d=length(s.p);
        let murk=max(smoothstep(.00025,.0013,frame.weather.y),smoothstep(.55,.88,frame.sun.w));
        bank=smoothstep(1400.,3000.,outside)*smoothstep(2300.,4200.,d)
            *murk*smoothstep(.32,.62,frame.sun.w);
        if bank>0. {
            veiledRange=stormBank(s.p,c,d);
            if bank>=1. {return vec4f(veiledRange,1.);}
        }
    }
    if whiteout {return vec4f(mix(deck,veiledRange,bank),1.);}
    return vec4f(mix(rangeAir(s.p,c,n,land.xyz),veiledRange,bank),1.);
}

// The last model fades from 750 to 850 m. Keep its position and height
// beyond that, then lose the crown in the forest painted on the ground.
struct Crown {
    @builtin(position) pos:vec4f,
    @location(0) shade:vec3f,
    // Measure the twig width between pixel centres. A centroid can move
    // between covered samples at a silhouette, changing fwidth and the
    // coverage mask even when the camera and the tree are still.
    @location(1) branch:vec3f,
    @location(2) fades:vec3f,
    // The light of the air in front of it, which its needles do not break up.
    @location(3) air:vec3f,
}
@vertex fn crown(@location(0) tree:vec4f,@builtin(vertex_index) vertex:u32)->Crown {
    let i=vertex%3u;
    let p=tree.xyz-frame.eye.xyz;
    let d=length(p);
    let h=tree.w;
    let scale=length(vec3f(frame.vp[0].y,frame.vp[1].y,frame.vp[2].y));
    let pixels=h*scale*.5*frame.viewport.y/max(d,1.);
    let near=saturate((850.-d)/100.);
    let far=(1.-smoothstep(2650.,3650.,d))*smoothstep(1.4,5.,pixels);
    if near>=.999 || far<=0. {return Crown(vec4f(2.,2.,2.,1.),vec3f(0.),vec3f(0.),vec3f(0.),vec3f(0.));}

    // Upright even on a steep slope. Sink the foot into the coarse ground
    // and follow the 4 m drop to rangeVertex at the outer clip ring.
    let across=vec3f(p.z,0.,-p.x)/max(length(p.xz),1.);
    let seed=fract(h*3.71);
    let side=f32(i)-1.;
    let y=select(-.26,1.,i==1u);
    let wide=.213+.087*seed;
    let r=max(abs(p.x),abs(p.z));
    let pt=p+h*(across*side*wide+vec3f(0.,y,0.))-vec3f(0.,4.*smoothstep(1270.,1660.,r),0.);
    // One fixed lighting sample at the root. Even a two-pixel crown
    // follows the hill into shade and takes the colour of the time of day.
    let uv=saturate(tree.xz*frame.baked.zz);
    let cell=vec2i(round(uv*vec2f(textureDimensions(horizon)-1u)));
    let land=textureLoad(horizon,cell,0);
    let sky=frame.ambient.rgb*skyPast(land)*(.72+.42*y);
    let direct=frame.direct.rgb*(1.-land.x);
    // Needles wrap around the trunk. Snow sits on top of the boughs,
    // catching light from higher up than the needles underneath.
    let sun=frame.sun.xyz;
    let rim=side*dot(across,sun);
    let facing=saturate(.24+.59*rim-.36*dot(p/d,sun)+.35*y*sun.y);
    let needles=mix(vec3f(.017,.043,.038),vec3f(.037,.083,.057),seed);
    // At a few pixels across only the windward edge of the crown reads.
    let wind=dot(-frame.look.yz,side*across.xz-.54*p.xz/d);
    let snow=(.094+.115*seed)*(.54+.46*y)+(.12+.13*seed)*smoothstep(3.,10.,wind);
    let col=needles*(1.42*sky+direct*facing)+snow*(sky+direct*saturate(sun.y+.31*rim));
    return Crown(onScreen(pt),farAir(p,col),vec3f(side,y,seed),vec3f(near,far,smoothstep(7.,24.,pixels)),farAir(p,vec3f(0.)));
}
struct Needles {
    @location(0) colour:vec4f,
    @builtin(sample_mask) samples:u32,
}
@fragment fn foliage(v:Crown)->Needles {
    // Keep the gaps on the branches and soften them as the tree gets smaller.
    let detail=v.fades.z;
    let branch=v.branch.xy;
    // Drooping tips and uneven breaks in the snow between layers.
    let sprays=field(branch*vec2f(3.,13.)+vec2f(0.,1.6*abs(branch.x))+v.branch.z*142.);
    let tuft=sprays.x-.5;
    let stem=max(.05,1.-branch.y);
    let width=max(.31*stem,.43*fwidth(branch.x));
    let twig=stem*(.62-tuft*.68*detail);
    let limbs=1.-smoothstep(twig-width,twig+width,abs(branch.x));
    let foot=smoothstep(-.15,.17,branch.y+tuft*.27);
    let opacity=limbs*(.11+.89*foot);
    // Use the samples the nearer tree gives up in objects.wgsl's coverage.
    let prefix=array<u32,5>(0u,4u,5u,13u,15u);
    let ends=vec2u(floor(4.*vec2f(v.fades.x,mix(v.fades.x,1.,opacity*v.fades.y))+ign(floor(v.pos.xy))));
    let mask=prefix[min(ends.x,4u)]^prefix[min(ends.y,4u)];
    let uneven=(.16*tuft+.31*(sprays.y-.5))*detail;
    return Needles(vec4f(v.shade+(v.shade-v.air)*uneven,1.),mask);
}
