@group(2) @binding(0) var<storage,read> ringIds:array<u32>;
@group(2) @binding(1) var<storage,read> peaks:array<f32>;
@group(2) @binding(2) var<storage,read> peakIds:array<u32>;

struct Face {
    @invariant @builtin(position) pos:vec4f,
    @location(0) @interpolate(flat) ids:vec4u
}

fn ringId(i:u32)->u32{
    return (ringIds[i/2u]>>((i%2u)*16u))&65535u;
}
@vertex fn landFace(@builtin(vertex_index) i:u32,@builtin(instance_index) layer:u32)->Face{
    let j=i-i%3u;
    let ids=vec4u(ringId(j),ringId(j+1u),ringId(j+2u),layer);
    return Face(terrainVertex(ids[i%3u],layer).pos,ids);
}
fn peak(i:u32)->Summit{
    let k=6u*i;
    let horizon=arrayLength(&peaks)/7u*6u+i;
    return rangeVertex(vec3f(peaks[k],peaks[k+1u],peaks[k+2u]),vec3f(peaks[k+3u],peaks[k+4u],peaks[k+5u]),peaks[horizon]);
}
@vertex fn peakFace(@builtin(vertex_index) i:u32)->Face{
    let j=i-i%3u;
    let ids=vec4u(peakIds[j],peakIds[j+1u],peakIds[j+2u],0);
    return Face(peak(ids[i%3u]).pos,ids);
}

// Intersection of the pixel ray with a camera-relative triangle. Clamp
// to its boundary for partly covered pixels whose centres miss the face.
fn weights(pixel:vec2f,a:vec3f,b:vec3f,c:vec3f)->vec3f{
    // A banked camera mixes the projection's X and Y basis lengths.
    // Reconstruct the same ray used for rasterization, even at roll.
    let uv=pixel*frame.viewport.zw;
    let ray=lookAlong(uv*vec2f(2,-2)+vec2f(-1,1));
    let u=b-a;
    let v=c-a;
    let q=cross(ray,v);
    let det=dot(q,u);
    if abs(det)<1e-9 {return vec3f(1,0,0);}
    let yz=vec2f(dot(q,-a),dot(cross(-a,u),ray))/det;
    // Preserve derivatives across helper lanes on well resolved snow.
    // Clamping each lane to a different triangle edge breaks rib filtering.
    let bary = vec3f(1.-yz.x-yz.y,yz);
    if all(bary >= vec3f(-.65)) && length(a)<24. {return bary;}
    let k=saturate(bary);
    return k/(k.x+k.y+k.z);
}
@fragment fn stillLand(f:Face)->@location(0) vec4f{
    let a=terrainVertex(f.ids.x,f.ids.w);
    let b=terrainVertex(f.ids.y,f.ids.w);
    let c=terrainVertex(f.ids.z,f.ids.w);
    let k=weights(f.pos.xy,a.p,b.p,c.p);
    return surfaceColor(Tile(f.pos,
        a.p*k.x+b.p*k.y+c.p*k.z,a.normal*k.x+b.normal*k.y+c.normal*k.z,
        a.a*k.x+b.a*k.y+c.a*k.z,a.b*k.x+b.b*k.y+c.b*k.z,
        a.ground*k.x+b.ground*k.y+c.ground*k.z,
        a.combing*k.x+b.combing*k.y+c.combing*k.z,
        saturate(dot(k,vec3f(a.blockedSky,b.blockedSky,c.blockedSky)))));
}
@fragment fn stillPeaks(f:Face)->@location(0) vec4f{
    let a=peak(f.ids.x);
    let b=peak(f.ids.y);
    let c=peak(f.ids.z);
    let k=weights(f.pos.xy,a.p,b.p,c.p);
    return rangeColor(Summit(f.pos,a.p*k.x+b.p*k.y+c.p*k.z,
        a.n*k.x+b.n*k.y+c.n*k.z,dot(k,vec3f(a.horizon,b.horizon,c.horizon))),
        normalize(cross(b.p-a.p,c.p-a.p)));
}
