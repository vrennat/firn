struct Summit {
 @builtin(position) pos:vec4f,
 @location(0) p:vec3f,
 @location(1) n:vec3f,
 @location(2) horizon:f32,
}

@vertex fn massif(@location(0) world:vec3f,@location(1) n:vec3f,@location(2) slope:f32)->Summit{return rangeVertex(world,n,slope);}
fn rangeVertex(world:vec3f,n:vec3f,slope:f32)->Summit{
    var p=world-frame.eye.xyz;
    // Overlapping skirts enclose the valley even when the clipmap scrolls.
    let r=max(abs(p.x),abs(p.z));
    p.y-=mix(180.,4.,smoothstep(830.,1320.,r));
    return Summit(frame.vp*vec4f(p,1),p,n,slope);
}

@fragment fn alpine(s:Summit)->@location(0) vec4f{
    return rangeColor(s,normalize(cross(dpdy(s.p),dpdx(s.p))));
}
fn rangeColor(s:Summit,geom:vec3f)->vec4f{
    let w=s.p+frame.eye.xyz;
    let n=normalize(mix(normalize(s.n),geom*sign(geom.y),.29));
    let key=normalize(vec3f(frame.sun.x,max(.49,frame.sun.y),frame.sun.z));
    let sun=1.-smoothstep(.34,.63,s.horizon);
    let diffuse=saturate(dot(n,key)*1.24);
    let rock=noise(w.xz*.013+w.y*.004)+noise(w.xz*.043)*.38;
    let cover=smoothstep(.61,.76,n.y + .15*(rock-.65));
    let shadow=mix(vec3f(.045,.077,.171),vec3f(.148,.29,.59),cover);
    let face=mix(vec3f(.22,.19,.205),vec3f(1.03,1.,.97),cover);
    let c=shadow+face*sun*diffuse*frame.direct.rgb;
    return vec4f(rangeAir(s.p,c,n),1.);
}
