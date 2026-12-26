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
    let n=normalize(mix(normalize(s.n),geom*sign(geom.y),.29));
    // Far ranges are lit from higher up than the mountain. Around a bare one, where
    // no forest hides the change, it comes slowly.
    let half=.5*frame.baked.y;
    let off=length(max(abs(w.xz-half)-half,vec2f(0)));
    let high=max(mix(0.,.49,max(1.-bareLand(),smoothstep(0.,1800.,off))),frame.sun.y);
    let key=normalize(vec3f(frame.sun.x,high,frame.sun.z));
    // The stored horizon is a rise per metre. Follow the light as it
    // moves instead of leaving the same faces in midday shadow.
    let elevation=key.y/max(.05,length(key.xz));
    let sun=(1.-smoothstep(elevation-.12,elevation+.13,s.horizon))*cloudShade(s.p);
    let diffuse=saturate(dot(n,key)*1.13);
    let bounce=select(vec3f(.104,.226,.448),frame.ambient.rgb,frame.head.w>0.)*(.70+.49*n.y);
    let snow=bounce+vec3f(1.03,1.,.97)*sun*(.09+.91*diffuse)*frame.direct.rgb;
    let c=alpineFace(w,n,sun,snow,1.,.045,dpdx(s.p),dpdy(s.p));
    return vec4f(rangeAir(s.p,c,n),1.);
}
