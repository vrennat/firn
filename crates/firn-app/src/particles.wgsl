struct Dust{p:vec4f,info:vec4f,velocity:vec4f}
@group(2) @binding(0) var<storage,read> dust:array<Dust>;
@group(2) @binding(1) var depth:texture_depth_multisampled_2d;
struct Sprite{
 @builtin(position) pos:vec4f,@location(0) uv:vec2f,@location(1) info:vec4f,@location(2) light:vec3f,
}
@vertex fn billboard(@builtin(vertex_index) i:u32,@builtin(instance_index) instance:u32)->Sprite{
 let d=dust[instance];
 if d.velocity.w>.5||d.p.w<.00001{return Sprite(vec4f(-3,-3,0,1),vec2f(0),vec4f(0),vec3f(0));}
 let uv=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),vec2f(-1,1),vec2f(1,-1),vec2f(1,1))[i];
 let right=normalize(frame.inverse[0].xyz);
 let up=normalize(frame.inverse[1].xyz);
 let flow=vec2f(dot(d.velocity.xyz,right),dot(d.velocity.xyz,up));
 let dir=normalize(flow+vec2f(.00001,0));
 let axis=dir.x*right+dir.y*up;
 let across=dir.y*right-dir.x*up;
 let stretch=min(.026,length(flow)*.0022)*(1.-d.info.y);
 let p=d.p.xyz+(d.p.w+stretch)*axis*uv.x+d.p.w*across*uv.y;
 let lit=sunlight(d.p.xyz,vec3f(0,1,0));
 let back=pow(saturate(dot(normalize(d.p.xyz),frame.sun.xyz)),5.);
 let color=frame.ambient.xyz*1.38+(lit*.69+back*mix(1.48,.48,d.info.y))*frame.direct.xyz;
 return Sprite(frame.vp*vec4f(p,1.),uv,vec4f(d.info.xyz,d.p.w),color);
}
@fragment fn mist(t:Sprite)->@location(0) vec4f{
 let z=textureLoad(depth,vec2i(t.pos.xy),0);
 let soft=saturate((.06/max(z,1e-6)-1./t.pos.w)/(.035+t.info.w*.86));
 let p=t.uv*2.8+t.info.z*50.+frame.eye.w*.29;
 let billow=noise(p)+.54*noise(p*3.1);
 let shape=saturate(1.-dot(t.uv,t.uv));
 let alpha=mix(smoothstep(.15,.88,shape),shape*shape*(.19+billow),t.info.y);
 return vec4f(t.light,t.info.x*alpha*soft);
}
