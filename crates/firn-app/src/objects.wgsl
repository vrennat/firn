struct Rig{origin:vec4f,bones:array<mat4x4f,96>}
@group(2) @binding(0) var<uniform> rig:Rig;
struct Object{
 @invariant @builtin(position) pos:vec4f,
 @location(0) p:vec3f,@location(1) n:vec3f,@location(2) color:vec3f,
 @location(3) surface:vec4f,@location(4) fade:vec2f,
}
@vertex fn skin(@location(0) pos:vec3f,@location(1) n:vec3f,@location(2) color:vec4f,
 @location(3) mat:vec4f,@location(4) j:vec4u,@location(5) wt:vec4f)->Object{
 let bone=rig.bones[j.x]*wt.x+rig.bones[j.y]*wt.y+rig.bones[j.z]*wt.z+rig.bones[j.w]*wt.w;
 let p=rig.origin.xyz+(bone*vec4f(pos,1)).xyz;
 let normal=normalize((bone*vec4f(n,0)).xyz);
 return Object(frame.vp*vec4f(p,1),p,normal,color.rgb,vec4f(mat.xy,mat.z*rig.origin.w,mat.w),vec2f(0,1));
}
@vertex fn prop(@location(0) pos:vec3f,@location(1) n:vec3f,@location(2) color:vec4f,
 @location(3) origin:vec4f,@location(4) axis:vec4f)->Object{
 let rot=mat2x2f(axis.xy,vec2f(-axis.y,axis.x));
 let xz=rot*pos.xz;
 let p=origin.xyz+vec3f(xz.x,pos.y,xz.y)*origin.w;
 let normal=rot*n.xz;
 return Object(frame.vp*vec4f(p,1),p,vec3f(normal.x,n.y,normal.y),color.rgb,vec4f(.1,0,color.w,0),axis.zw);
}
fn fade(t:Object){
 let grain=hash(floor(t.pos.xy));
 if grain<t.fade.x||grain>=t.fade.y{discard;}
}
@fragment fn mask(t:Object){fade(t);}
@fragment fn painted(t:Object)->@location(0) vec4f{
 fade(t);
 let n=normalize(t.n);
 let v=normalize(-t.p);
 let sun=frame.sun.xyz;
 let light=sunlight(t.p,n);
 let diffuse=saturate(dot(n,sun)*.78+.32);
 let rim=pow(1.-abs(dot(n,v)),3.);
 let shine=pow(saturate(dot(n,normalize(sun+v))),38.)*t.surface.x;
 let stuck=saturate(t.surface.z*(.42+n.y+.4*noise((t.p+frame.eye.xyz).xz*22.)));
 let dye=mix(t.color,vec3f(.94,.98,1.),stuck);
 let col=dye*(vec3f(.135,.246,.57)+frame.direct.rgb*1.5*diffuse*light+t.surface.w)+
 vec3f(1.,.87,.66)*light*shine*(1.+t.surface.y)+vec3f(.3,.53,1.)*rim*(.18+t.surface.x);
 return vec4f(air(t.p,col),1);
}
