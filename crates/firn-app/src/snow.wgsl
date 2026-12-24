@group(0) @binding(1) var base: texture_2d_array<f32>;
@group(0) @binding(2) var material: texture_2d_array<f32>;
@group(0) @binding(3) var tracks: texture_2d_array<f32>;
@group(0) @binding(4) var archive: texture_2d<f32>;
@group(0) @binding(5) var imprints: texture_2d<f32>;
@group(0) @binding(6) var bilinear: sampler;

@group(0) @binding(7) var grains: texture_2d<f32>;

fn field(p:vec2f)->vec4f{
    let f=fract(p);
    return textureSampleLevel(grains,bilinear,(floor(p)+.5+f*f*(3.-2.*f))/512.,0.);
}

fn detail(p: vec2f) -> vec4f {
    let d = textureSampleLevel(imprints, bilinear, p / frame.grooves.z, 0);
    let depth = d.x * d.x * .38;
    let rim = d.y * .027 * (1. - smoothstep(.0, .01, depth));
    let line = .76 * smoothstep(.79, .97, d.z);
    let polish = mix(line, d.z, smoothstep(.006,.020,depth));
    return vec4f(rim - depth, polish, rim, depth);
}

// Smooth grazing-angle taps so 12.5 mm carved edges do not shimmer when a pixel
// covers more than one imprint texel.
fn detail_filtered(p: vec2f, footprint: f32) -> vec4f {
    let c = detail(p);
    if footprint <= frame.grooves.w * 1.3 {
        return c;
    }
    let r = min(footprint * 0.42, 0.075);
    let t = vec2f(r * 0.866, r * 0.5);
    let s = detail(p + t) + detail(p - t) + detail(p + vec2f(-t.y, t.x)) + detail(p - vec2f(-t.y, t.x));
    let k = smoothstep(frame.grooves.w * 1.3, frame.grooves.w * 5.0, footprint) * 0.7;
    return mix(c, s * 0.25, k);
}

fn weight(p: vec2f) -> f32 {
    let r = abs(p - frame.grooves.xy);
    return (1. - smoothstep(15., 18.9, max(r.x, r.y))) * textureSampleLevel(imprints, bilinear, p / frame.grooves.z, 0).w;
}

struct Tile {
    @invariant @builtin(position) pos: vec4f,
    @location(0) p: vec3f,
    @location(1) normal: vec3f,
    @location(2) a: vec4f,
    @location(3) b: vec4f,
    @location(4) cut: vec4f,
    // Grain size, how much the cut here is a trench in soft snow and not a
    // mark on firm, and the slope before anyone skied it.
    @location(5) ground: vec4f,
}

fn mark(p: vec2i, l: i32) -> vec4f {
    return textureLoad(tracks, p&vec2i(127), l, 0);
}

struct Cut {
    at: vec4f,
    slope: vec2f,
    // How much this is a trench in soft snow and not a mark on firm, 0 to 1.
    deep: f32,
}

// A vertex only sees its own cell, so it finds a steep wall a whole step too
// early or too late, and the wall looks like a saw. Averaging the neighbours
// in puts it where it is. Shallow marks keep their own depth.
fn cutAt(cell: vec2i, l: i32) -> Cut {
    if l > 4 {return Cut();}
    let m = mark(cell, l);
    let east = mark(cell + vec2i(1, 0), l);
    let west = mark(cell - vec2i(1, 0), l);
    let north = mark(cell - vec2i(0, 1), l);
    let south = mark(cell + vec2i(0, 1), l);
    let ne = mark(cell + vec2i(1, 1), l);
    let nw = mark(cell + vec2i(-1, 1), l);
    let se = mark(cell + vec2i(1, -1), l);
    let sw = mark(cell - vec2i(1, 1), l);
    let average = (4. * m + 2. * (east + west + north + south) + ne + nw + se + sw) / 16.;
    let rim = max(0., average.w - m.w) * 0.43;
    let shallow = select(m, mix(m, average, 0.87) + vec4f(rim, 0., rim, 0.), l == 0);
    let depth = max(average.w, average.z);
    let deep = smoothstep(.02, .07, depth);
    let grad = vec2f(2. * (east.x - west.x) + ne.x + se.x - nw.x - sw.x, 2. * (south.x - north.x) + ne.x + nw.x - se.x - sw.x);
    return Cut(mix(shallow, average, smoothstep(.006, .02, depth)), grad * .125 / frame.levels[l].z, deep);
}

// How a trench slopes at any point between the cells. Slopes blended across
// the triangles instead would show the grid on every wall.
fn trenchSlope(p: vec2f, l: i32) -> vec2f {
    let size = frame.levels[l].z;
    let q = p / size - .025 / size;
    let cell = vec2i(floor(q + .5));
    let f = q - vec2f(cell);
    let wx = vec3f(.5 * (.5 - f.x) * (.5 - f.x), .75 - f.x * f.x, .5 * (.5 + f.x) * (.5 + f.x));
    let wz = vec3f(.5 * (.5 - f.y) * (.5 - f.y), .75 - f.y * f.y, .5 * (.5 + f.y) * (.5 + f.y));
    let dx = vec3f(f.x - .5, -2. * f.x, f.x + .5);
    let dz = vec3f(f.y - .5, -2. * f.y, f.y + .5);
    var slope = vec2f(0.);
    for (var j = 0; j < 3; j++) {
        let row = vec3f(mark(cell + vec2i(-1, j - 1), l).x, mark(cell + vec2i(0, j - 1), l).x, mark(cell + vec2i(1, j - 1), l).x);
        slope += vec2f(dot(row, dx) * wz[j], dot(row, wx) * dz[j]);
    }
    return slope / size;
}

// The filtered groove on its own can cover the binding and tail in
// deep powder. Part the top layer around the current ski, tapering
// into the undisturbed snow at the tip and the recorded cut behind.
fn partSnow(p:vec3f)->f32 {
    var y=p.y;
    for(var i=0;i<2;i++){
        let base=frame.skiContacts[i][0];
        let d=p.xz-base.xz;
        if base.w<=.009 || dot(d,d)>1.44 {continue;}
        let axis=frame.skiContacts[i][1];
        let along=dot(d,axis.xz);
        let lateral=abs(dot(d,vec2f(axis.z,-axis.x)));
        let s=along*axis.w;
        let end=smoothstep(-1.10,-.73,s)*(1.-smoothstep(.23,.82,s));
        let amount=end*(1.-smoothstep(.064,.147,lateral))*smoothstep(.009,.048,base.w);
        let surface=base.y+along*axis.y-.003;
        y=min(y,p.y-amount*clamp(p.y-surface,0.,base.w*1.45));
    }
    return y;
}

@vertex fn land(@builtin(vertex_index) i: u32, @builtin(instance_index) layer: u32) -> Tile {return terrainVertex(i,layer);}

// Depth and shadow passes. The visible pass only draws where it meets this
// depth, so both must land on the very same points: any difference between them
// shows as black holes on steep walls. The compiler drops the unused shading.
@vertex fn land_depth(@builtin(vertex_index) i: u32, @builtin(instance_index) layer: u32) -> @invariant @builtin(position) vec4f {
    return terrainVertex(i, layer).pos;
}
fn terrainVertex(i:u32,layer:u32)->Tile{
    let l = i32(layer);
    let origin = frame.levels[l];
    let local = vec2i(vec2u(i%128u, i / 128u)) - 60;
    let edge = max(abs(local.x), abs(local.y));
    let morph = select(smoothstep(45., 59., f32(edge)), 0., l == 9);
    let cell = vec2i(origin.xy) + local;
    let parent = cell>>vec2u(1);
    let uv = cell&vec2i(127);
    let here = textureLoad(base, uv, l, 0);
    let coarse = min(9, l + 1);
    let next = textureLoad(base, parent&vec2i(127), coarse, 0);
    let data = mix(here, next, morph);
    var cells = cutAt(cell, l);
    if morph > 0. {
        // Exactly what the next ring draws, or the seam between them opens.
        let next = cutAt(parent, coarse);
        cells = Cut(mix(cells.at, next.at, morph), mix(cells.slope, next.slope, morph), mix(cells.deep, next.deep, morph));
    }
    let cut = cells.at;
    let deep = cells.deep;
    var slope = data.yz + cells.slope;
    if l == 1 && frame.effects.w > .5 && edge < 28 {
        let c = cell * 2;
        let near = data.yz + 10. * vec2f(mark(c + vec2i(1, 0), 0).x - mark(c - vec2i(1, 0), 0).x, mark(c + vec2i(0, 1), 0).x - mark(c - vec2i(0, 1), 0).x);
        slope = mix(near, slope, deep);
    }
    let xz = mix(vec2f(cell), vec2f(parent * 2), morph) * origin.z + 0.025;
    let localCut = detail(xz);
    // The imprint is a hand wide and knows nothing of the walls, so in a deep
    // trench the cells give the shape and the imprint only its finer lines.
    let blend = weight(xz) * (1. - deep);
    // A two-centimetre carve aliases badly on a 5–20 cm vertex grid.
    // Band-limit displacement alone. The fragment normal, gloss and
    // cavity keep the entire 12.5 mm profile, including on Medium.
    var displacement=0.;
    if blend>0. {
        // Match the parent footprint exactly on the outer seam.
        let spacing=origin.z*(1.+morph);
        let u=vec2f(spacing*.52,0.);
        let crossCut=detail(xz+u)+detail(xz-u)+detail(xz+u.yx)+detail(xz-u.yx);
        let corners=detail(xz+u+u.yx)+detail(xz+u-u.yx)+detail(xz-u+u.yx)+detail(xz-u-u.yx);
        let avg=(localCut*4.+crossCut*2.+corners)/16.;
        let broad=smoothstep(.010,.037,avg.w);
        displacement=mix(.07,.52,broad)*avg.x*min(1.,.060/spacing);
    }
    let height = mix(cut.x, displacement, blend);
    let altitude = mix(here.x + origin.w, next.x + frame.levels[coarse].w, morph);
    let skirt=select(0.,150.*smoothstep(49.,59.,f32(edge)),l==9);
    var p = vec3f(xz.x - frame.eye.x, altitude + height-skirt, xz.y - frame.eye.z);
    if l<=2 && (frame.skiContacts[0][0].w>0. || frame.skiContacts[1][0].w>0.) {
        p.y=mix(partSnow(p),p.y,smoothstep(.20,.40,origin.z*(1.+morph)));
    }
    slope = mix(slope, data.yz, blend);
    return Tile(frame.vp * vec4f(p, 1), p, normalize(vec3f(-slope.x, 1, -slope.y)), textureLoad(material, uv, l * 2, 0), textureLoad(material, uv, l * 2 + 1, 0), cut, vec4f(data.w, deep, data.yz));
}

// One world-anchored facet per cell. Project its offset on the local
// tangent plane. Differentiating the interpolated XZ instead gives a
// singular Jacobian along partially covered triangles and lights whole cells.
// On steep slopes (n.y < 0.72), blend XY/ZY coordinates to prevent stretching.
fn crystals(w: vec3f, n: vec3f, v: vec3f, sun: vec3f, pixel: f32, scale: f32, density: f32, radius: f32) -> f32 {
    let footprint = pixel * scale / max(.08, dot(n,v));
    if footprint >= .19 || density <= 0. {return 0.;}
    let plane = select(
        select(w.zy, w.xy, abs(n.z) >= abs(n.x)),
        w.xz,
        abs(n.y) >= 0.72
    );
    let q = plane * scale;
    let cell = floor(q);
    let h = hash(cell);
    if h < 1.-density {return 0.;}
    let halfVec = normalize(v + sun);
    let angle = dot(halfVec, vec3f(h - .5, .42, hash(cell - 35.) - .5));
    let glow = smoothstep(.78, 1., cos(angle * 26. + h * 96.));
    if glow == 0. {return 0.;}
    let uv = fract(q);
    let dxz = (uv - .22 - .56 * vec2f(hash(cell + 31.), hash(cell - 58.))) / scale;
    let delta = select(
        select(vec3f(0., dxz.y, dxz.x), vec3f(dxz.x, dxz.y, 0.), abs(n.z) >= abs(n.x)),
        vec3f(dxz.x, -dot(n.xz, dxz) / max(.25, n.y), dxz.y),
        abs(n.y) >= 0.72
    );
    let screen = delta - dot(delta,v)*v;
    let r = abs(vec2f(dot(screen, normalize(frame.inverse[0].xyz)), dot(screen, normalize(frame.inverse[1].xyz)))) / max(.00001, pixel);
    let core = exp(-dot(r,r) * 1.65 / (radius * radius));
    let rays = .23 * smoothstep(.976,1.,h) * exp(-min(r.x,r.y)*2.5-max(r.x,r.y)*.42);
    let edge = max(abs(uv.x-.5),abs(uv.y-.5));
    return (core+rays) * glow * (1.-smoothstep(.34,.50,edge)) * (1.-smoothstep(.06,.19,footprint));
}

// Broken snow lies in soft crumbs a few centimetres across. Include elevation
// in the projection so steep trench and crater walls do not stretch them.
fn crumbs(w:vec3f)->vec3f{
    let q=w.xz+w.y*vec2f(.71,-.88);
    return (field(q*17.).xyz-.5)+.7*(field(q*43.+9.).xyz-.5);
}

// A trail is soft up close, where its shape shows, and bolder far away, where
// only its colour does: looking back, the whole line has to read on the face.
fn trailTint(track: f32, dist: f32) -> vec3f {
    let depth = mix(vec3f(.14, .087, .023), vec3f(.52, .34, .13), smoothstep(60., 320., dist));
    return 1. - smoothstep(.05, .62, track) * depth;
}
fn history(p: vec2f, footprint: f32) -> f32 {
    let lod = clamp(log2(max(footprint / 0.8, 1.0)), 0.0, 7.0);
    return textureSampleLevel(archive, bilinear, p / 3276.8, lod).x;
}

@fragment fn snow(t: Tile) -> @location(0) vec4f {return surfaceColor(t);}
fn surfaceColor(t:Tile)->vec4f{
    let w = t.p + frame.eye.xyz;
    let p = w.xz;
    let dist = length(t.p);
    let v = -t.p / dist;
    let sun = frame.sun.xyz;
    let footprint=length(fwidth(p));
    // Project last frame's pixel travel onto the local rib phase. The
    // rib footprint is the sum of spatial and shutter-time footprints.
    let lines = dot(p, frame.groom.xy) * (6.2831853 / frame.groom.z);
    let clip = frame.vp * vec4f(t.p, 1.);
    let old = frame.previous * clip;
    let viewport = frame.viewport.xy;
    let travel = (old.xy / max(.001, old.w) - clip.xy / clip.w) * viewport * vec2f(.5, -.5);
    let shutter = abs(dot(travel, vec2f(dpdx(lines), dpdy(lines)))) * frame.groom.w;
    let ribFilter=1. - smoothstep(.65, 3.12, fwidth(lines) + shutter);
    // Filter out the metre-scale material classification before it
    // turns into isolated flecks. The archive still records long tracks.
    let far=smoothstep(70.,175.,dist);
    var landscape=vec3f(0.);
    if far>0. {
        let n=normalize(t.normal);
        let lit=terrainLight(t.p)*pastWalls;
        let bounce=frame.ambient.rgb*(.71+.34*n.y+.15*n.x);
        let key=frame.direct.rgb*lit*smoothstep(-.15,.76,dot(n,sun));
        let snow=(bounce+key)*(vec3f(.89,.972,1.)-t.a.w*vec3f(.61,.37,.09));
        // A built wall is snow however steep it is.
        landscape=snow;
        if t.b.w>=0. {landscape=mix(alpineFace(w,n,lit,snow),snow,t.a.y);}
        let arch=history(p,footprint);
        landscape*=trailTint(arch,dist)*dyed(p,footprint);
        if far>=1. {
            var haze=rangeAir(t.p,landscape,n);
            if dist<510. {haze=mix(air(t.p,landscape),haze,smoothstep(180.,510.,dist));}
            return vec4f(haze,1.);
        }
    }
    var cut=t.cut;
    var shade=1.;
    var slope=vec2f(0.);
    let deep=t.ground.y;
    var ground=t.normal;
    if deep>.01 {
        // The finest ring that reaches this far, short of where it hands over.
        for(var l=0;l<2;l++) {
            let r=abs(p/frame.levels[l].z-frame.levels[l].xy);
            let inside=1.-smoothstep(40.,56.,max(r.x,r.y));
            if inside>0. {
                let dug=t.ground.zw+trenchSlope(p,l);
                ground=mix(t.normal,normalize(vec3f(-dug.x,1.,-dug.y)),deep*inside);
                break;
            }
        }
    }
    // Marks are kept on a map, which cannot show them on a built wall.
    let printed=weight(p)*select(1.,smoothstep(.5,.8,t.normal.y),t.b.w<0.);
    let blend=printed*(1.-deep);
    if printed>0. {
        let fine=detail_filtered(p,footprint);
        // On the floor of a trench each ski still leaves its own ribbon.
        let hill=normalize(vec3f(-t.ground.z,1.,-t.ground.w));
        let bed=printed*deep*smoothstep(.72,.95,dot(ground,hill));
        cut=mix(cut,fine,blend);
        cut.y=max(cut.y*(1.-.5*deep),bed*smoothstep(.02,.09,fine.w));
        let dx=vec2f(max(frame.grooves.w,footprint*.22),0);
        let dz=dx.yx;
        slope=vec2f(detail_filtered(p+dx,footprint).x-detail_filtered(p-dx,footprint).x,detail_filtered(p+dz,footprint).x-detail_filtered(p-dz,footprint).x)*(blend+.30*bed)/(2.*dx.x);
        let wall=detail_filtered(p+normalize(sun.xz)*.033,footprint).x-fine.x;
        shade=1.-(blend+.25*bed)*smoothstep(.003,.023,wall-.033*sun.y);
    }
    var track=cut.y;
    if dist>16. {track=mix(track,history(p,footprint),smoothstep(16.,34.,dist)*(1.-blend));}
    let trackVis=1.-smoothstep(1.2,5.5,footprint)*.65;
    track*=trackVis;
    let powder = t.a.x;
    let cord = t.a.y;
    let wind = t.a.z;
    let ice = t.a.w;
    let crust = t.b.x;
    let wet = t.b.y;
    let hoar = t.b.z;
    let big=field(p*.57);
    let small=field(p*1.41+17.);
    let broken=(1.-blend*.85)*smoothstep(.045,.14,t.cut.w+t.cut.z*1.4);
    // Bare rock shows where the hill is steep. The wall of a trench is snow, and
    // so is a groomed one.
    let rock=max(t.b.w,(1.-broken)*(1.-cord)*(1.-smoothstep(.58,.79,inverseSqrt(1.+dot(t.ground.zw,t.ground.zw))+.105*(small.y-.5))));
    let rubble=broken*(1.-smoothstep(4.,14.,dist));
    var crumb=vec3f(0.);
    if rubble>.001 {crumb=crumbs(w)*rubble;}
    let drift=big.r+.45*small.r;
    let grain=field(p*vec2f(68.-wind*36.,76.+24.*wind)+drift).xy-.5;
    let fine = 1. - smoothstep(.005, .025, footprint);
    let ribs = sin(lines) * cord * ribFilter * (1. - track);
    // Wind scour leaves long asymmetric flutes and short crossing
    // capillaries. Both disappear before their wavelength is subpixel.
    let fetch=vec2f(.94*p.x+.34*p.y,.94*p.y-.34*p.x);
    let scour=field(fetch*vec2f(.83,4.7)+big.gb*1.6);
    let ripple=sin(fetch.y*18.+drift*7.+scour.z*2.)*(.38+.62*small.z);
    let flute=pow(scour.x,3.)-.22;
    let relief=(1.-smoothstep(.026,.12,footprint))*(1.-cord);
    let dune=relief*vec2f(-.34,.94)*((.19*wind+.031*powder)*ripple+(.27*wind+.067*powder+.065*crust)*flute);
    let bump = dune+(grain * (.051+.024*powder+.094*crust+.12*rock) + frame.groom.xy * (.093 * ribs)) * fine
    + (small.zw-.5) * (.038 + .024 * powder + .072 * ice) * (1.-smoothstep(6.,36.,dist));
    let crumble = smoothstep(.001,.01,cut.z)*(grain*.19+vec2f(drift-.68)*.13);
    let n = normalize(ground + crumb*.30 - vec3f(slope.x+crumble.x, 0., slope.y+crumble.y) + vec3f(bump.x, 0, bump.y) * (1. - track * .8));
    let wrapped = saturate((dot(n, sun) + .16) / 1.16);
    let cavity = saturate(track * .96 + cut.w * 4.) * (1.-.58*broken);
    let lit = softSunlight(t.p, n, deep) * shade;
    let glow = lit * smoothstep(.03, .66, wrapped) * (1. - mix(.88, .30, deep) * cavity);
    let bounce = dot(n, normalize(vec3f(-sun.x, 0.85, -sun.z)));
    let sky = frame.ambient.rgb * (.49 + .28 * n.y + .34*bounce + .10*(drift-.7)) + vec3f(.072,.071,.063)*(1.-lit)*(.58+.42*n.y);
    let light = frame.direct.rgb * glow;
    let tint = vec3f(.89, .972, 1.) - ice * vec3f(.61, .37, .09) - wet * vec3f(.19, .18, .14) - rock * vec3f(.81, .90, .93);
    let fresnel = pow(1. - saturate(dot(n, v)), 4.);
    let gloss = ice + (.36+.65*scour.z) * crust + track * .58 + .12 * cord;
    let shine = pow(saturate(dot(n, normalize(v + sun))), mix(24., 155., saturate(gloss)));
    let crystal = saturate(.10 + .045 * cord + .16 * powder + .36 * hoar + .08 * crust + .04 * ice) * (1. - wet) * (1. - rock);
    let radius = clamp(.86 + .23 * t.ground.x + hoar * .26, .75, 1.6);
    let pixel = 2. * clip.w * length(frame.inverse[1].xyz) * frame.viewport.w;
    let sparkle = max(crystals(w, t.normal, v, sun, pixel, 10., crystal, radius),
        max(crystals(w, t.normal, v, sun, pixel, 2.9, crystal, radius),
            crystals(w, t.normal, v, sun, pixel, .8, crystal, radius)));
    var color = tint * (sky + light) * (1. + .105 * (drift - .7) + .038 * grain.x * fine + .035 * ribs + relief*flute*(.13*wind+.067*powder)) * (1. - cavity * mix(vec3f(.34), vec3f(.30, .16, .04), deep));
    color += vec3f(.38, .77, 1.) * fresnel * (.1 + gloss * .6) + lit * shine * (.14 + gloss * 2.);
    color += vec3f(1.0, 0.93, 0.82) * pow(saturate(dot(v, -sun)), 3.0) * lit * (0.06 + 0.14 * powder) * (1. - rock);
    color += vec3f(.7, .91, 1.) * min(.28, cut.z * 13.);
    color *= 1.+.10*crumb.y;
    color += vec3f(1., .96, .83) * sparkle * frame.direct.w * glow * (.13+.87*smoothstep(.59,.97,dot(v,reflect(-sun,n))));
    color *= mix(vec3f(1.), trailTint(track, dist), smoothstep(16., 60., dist)) * dyed(p, footprint);
    // Dipping beds intersect subvertical joints. Project independently
    // of the horizontal snow UV so vertical walls retain their detail.
    if rock>.01 {
        let q=vec2f(w.x+.64*w.z,w.y+.12*w.x-.19*w.z);
        let fault=field(w.xz*.16);
        let seam=field(q*vec2f(.39,.13)+fault.xy);
        let grit=field(q*vec2f(2.3,3.8)+seam.zw);
        let tilt=q.y+fault.x*2.8+.57*seam.y+.15*grit.x;
        let bed=field(vec2f(q.x*.21,tilt*.76)+seam.yz);
        let split=field(vec2f((q.x-w.y*.24)*1.2,tilt*.26)+grit.xy*.13);
        let blur=clamp(footprint*.36,.026,.23);
        let joint=mix(1.,smoothstep(0.,blur,abs(split.x-.43)),.72*seam.x)
            *smoothstep(.0,blur*.72,abs(bed.y-.38));
        let shelf=1.-smoothstep(.052,.11+blur,abs(bed.y-.51));
        let flake=.27*seam.z+.17*grit.z+.18*step(.5,bed.y)+.25*bed.w+.13*step(.5,split.x);
        let stone=mix(vec3f(.026,.037,.059),vec3f(.281,.209,.164),flake)*(.56+.44*joint);
        let ledge=shelf*smoothstep(.51,.71,t.normal.y*.57+seam.x*.36+grit.y*.23);
        let cover=smoothstep(.36,.68,rock+.25*(grit.x-.5)+.24*(seam.z-.5));
        let face=mix(stone*(sky*1.6+light),sky+frame.direct.rgb*(.42*lit),ledge);
        color=mix(color,face,cover);
    }
    let haze=air(t.p,mix(color,landscape,far));
    return vec4f(haze, 1);
}
