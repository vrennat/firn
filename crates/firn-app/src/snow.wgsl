struct Frame {
 vp: mat4x4f, inverse: mat4x4f, eye: vec4f, sun: vec4f, levels: array<vec4f,10>
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var base: texture_2d_array<f32>;
@group(0) @binding(2) var material: texture_2d_array<f32>;
@group(0) @binding(3) var tracks: texture_2d_array<f32>;
@group(0) @binding(4) var archive: texture_2d<f32>;

struct Tile {
 @builtin(position) pos:vec4f,
 @location(0) p:vec3f,
 @location(1) normal:vec3f,
 @location(2) a:vec4f,
 @location(3) b:vec4f,
 @location(4) cut:vec4f,
}
fn mark(p:vec2i,l:i32)->vec4f{return textureLoad(tracks,p&vec2i(127),l,0);}
@vertex fn land(@builtin(vertex_index) i:u32,@builtin(instance_index) layer:u32)->Tile{
 let l=i32(layer);
 let origin=frame.levels[l];
 let local=vec2i(vec2u(i%128u,i/128u))-60;
 let edge=max(abs(local.x),abs(local.y));
 let morph=select(smoothstep(45.,59.,f32(edge)),0.,l==9);
 let cell=vec2i(origin.xy)+local;
 let parent=cell>>vec2u(1);
 let uv=cell&vec2i(127);
 let here=textureLoad(base,uv,l,0);
 let coarse=min(9,l+1);
 let next=textureLoad(base,parent&vec2i(127),coarse,0);
 let data=mix(here,next,morph);
 let cut=mix(mark(cell,l),mark(parent,coarse),morph);
 let grad=vec2f(mark(cell+vec2i(1,0),l).x-mark(cell-vec2i(1,0),l).x,mark(cell+vec2i(0,1),l).x-mark(cell-vec2i(0,1),l).x);
 let slope=data.yz+grad*(0.5/origin.z)*(1.-morph);
 let xz=mix(vec2f(cell),vec2f(parent*2),morph)*origin.z+0.025;
 let p=vec3f(xz.x,data.x+cut.x,xz.y)-frame.eye.xyz;
 return Tile(frame.vp*vec4f(p,1),p,normalize(vec3f(-slope.x,1,-slope.y)),textureLoad(material,uv,l*2,0),textureLoad(material,uv,l*2+1,0),cut);
}
@fragment fn snow(t:Tile)->@location(0) vec4f{
 let w=t.p+frame.eye.xyz;
 let path=textureLoad(archive,vec2i(floor(w.xz/0.8))&vec2i(4095),0).r;
 let a=mix(t.cut.y,path,smoothstep(12.,32.,length(t.p)));
 return vec4f(vec3f(0.2,0.5,0.9)+dot(t.normal,frame.sun.xyz)*0.7-0.35*a-0.2*t.a.w-0.1*t.b.x,1);
}
