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
    let r=max(abs(p.x),abs(p.z));
    p.y-=mix(180.,4.,smoothstep(830.,1320.,r));
    return Summit(onScreen(p),p,n,slope);
}

@fragment fn alpine(s:Summit)->@location(0) vec4f{
    return rangeColor(s,normalize(cross(dpdy(s.p),dpdx(s.p))));
}
fn rangeColor(s:Summit,geom:vec3f)->vec4f{
    let w=s.p+frame.eye.xyz;
    let half=.5*frame.baked.y;
    let edge=abs(w.xz-half)-half;
    // Follow the same skylight and shadows as the snow on the clipmap.
    // Ease into the higher light of the surrounding ranges at the boundary.
    let inside=select(0.,smoothstep(0.,150.,-max(edge.x,edge.y)),frame.baked.z>0.);
    // The otherwise constant up component holds the grade change. A
    // narrow gully sees less of the sky and keeps snow on steeper rock.
    let sheltered=s.n.y;
    let grade=vec3f(s.n.x,1.,s.n.z);
    let n=normalize(mix(normalize(grade),geom*sign(geom.y),.29*(1.-inside)));
    let land=terrainMap4(s.p);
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
        let bounce=select(vec3f(.104,.226,.448),frame.ambient.rgb,frame.head.w>0.)*(.70+.49*n.y-.30*max(0.,sheltered));
        snow=bounce+vec3f(1.03,1.,.97)*sun*(.09+.91*diffuse)*frame.direct.rgb;
    }
    if inside>0. {
        let ray=mix((1.-land.x)*cloud,1.,veiled());
        let sky=frame.ambient.rgb*skyPast(land)*(.10+1.05*skyOn(n));
        let light=frame.direct.rgb*ray*sunOn(dot(n,frame.sun.xyz));
        sun=mix(sun,ray,inside);
        snow=mix(snow,(sky+light)*vec3f(.89,.972,1.),inside);
    }
    let c=alpineFace(w,n,sun,snow,1.,.045-.18*sheltered,dpdx(s.p),dpdy(s.p));
    return vec4f(rangeAir(s.p,c,n,land.xyz),1.);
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
    if near>=.999 || far<=0. {return Crown(vec4f(2.,2.,2.,1.),vec3f(0.),vec3f(0.),vec3f(0.));}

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
    let uv=saturate(tree.xz*frame.baked.zw);
    let cell=vec2i(round(uv*vec2f(textureDimensions(horizon)-1u)));
    let land=textureLoad(horizon,cell,0);
    let sky=frame.ambient.rgb*skyPast(land)*(.72+.42*y);
    let direct=frame.direct.rgb*(1.-land.x);
    // Needles wrap around the trunk. Snow sits on top of the boughs,
    // catching light from higher up than the needles underneath.
    let sun=frame.sun.xyz;
    let rim=side*dot(across,sun);
    let facing=saturate(.24+.59*rim-.36*dot(p/d,sun)+.35*y*sun.y);
    let needles=mix(vec3f(.019,.045,.044),vec3f(.048,.104,.075),seed);
    let snow=(.045+.18*seed)*(.4+.59*y);
    let col=needles*(1.42*sky+direct*facing)+snow*(sky+direct*saturate(sun.y+.31*rim));
    return Crown(onScreen(pt),farAir(p,col),vec3f(side,y,seed),vec3f(near,far,smoothstep(7.,24.,pixels)));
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
    return Needles(vec4f(v.shade*(1.+(.16*tuft+.31*(sprays.y-.5))*detail),1.),mask);
}
