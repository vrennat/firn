struct Options { bloom:vec4f, film:vec4f, output:vec4f }
@group(0) @binding(0) var<uniform> cfg:Options;
@group(0) @binding(1) var linear:sampler;
@group(0) @binding(2) var source:texture_2d<f32>;
@group(0) @binding(3) var glow:texture_2d<f32>;
struct Quad{@builtin(position) p:vec4f,@location(0) uv:vec2f}
@vertex fn screen(@builtin(vertex_index) i:u32)->Quad{
 let st=vec2f(f32(i&1u),f32(i>>1u))*2.;
 return Quad(vec4f(st*vec2f(2.,-2.)+vec2f(-1,1),0.,1.),st);
}
fn sampleColor(p:vec2f)->vec3f{return textureSampleLevel(source,linear,p,0).rgb;}
fn blur(p:vec2f,r:f32)->vec3f{
 let t=r/vec2f(textureDimensions(source));
 let u=t*vec2f(1,-1);
 return .25*(sampleColor(p+t)+sampleColor(p-t)+sampleColor(p+u)+sampleColor(p-u));
}
@fragment fn bright(q:Quad)->@location(0) vec4f{
 let c=sampleColor(q.uv);
 let m=max(max(c.x,c.y),c.z);
 return vec4f(c*saturate((m-cfg.bloom.x)/max(.001,m)),1);
}
@fragment fn down(q:Quad)->@location(0) vec4f{return vec4f(blur(q.uv,.6*cfg.bloom.w),1);}
@fragment fn up(q:Quad)->@location(0) vec4f{return vec4f(blur(q.uv,.66*cfg.bloom.w)*.79,1);}
@fragment fn grade(q:Quad)->@location(0) vec4f{
 var c=sampleColor(q.uv);
 let b=textureSample(glow,linear,q.uv).rgb;
 var rays=vec3f(0);
 for(var i=1;i<=5;i++){
 let t=f32(i)/vec2f(textureDimensions(glow));
 let dx=t*vec2f(1.,.1);
 let dy=t*vec2f(-.1,1.);
 rays+=(textureSampleLevel(glow,linear,q.uv+dx,0).rgb+textureSampleLevel(glow,linear,q.uv-dx,0).rgb+
 textureSampleLevel(glow,linear,q.uv+dy,0).rgb+textureSampleLevel(glow,linear,q.uv-dy,0).rgb)*(.2/f32(i));
 }
 c+=cfg.bloom.y*b+rays*cfg.bloom.z;
 let d=q.uv-.5;
 c*=cfg.film.x*(1.-cfg.film.w*dot(d,d));
 c=mix(vec3f(dot(c,vec3f(.23,.68,.09))),c,cfg.film.y);
 c=pow(max(c,vec3f(0)),vec3f(cfg.film.z));
 c=c*(1.+.29*c)/(.94+.71*c+.29*c*c);
 if cfg.output.x<.5{c=pow(c,vec3f(.45455));}
 return vec4f(c,1);
}
