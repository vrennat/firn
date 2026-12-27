// Dye on the snow of a terrain park: how far inside the paint each cell is, for
// lips in x and for cliffs in y. One cell means no park.
@group(2) @binding(0) var paint: texture_2d<f32>;
@group(2) @binding(1) var smooth_paint: sampler;

// What share of the light snow with dye on it gives back, against clean snow.
fn dyed(p: vec2f, footprint: f32) -> vec3f {
    let side = f32(textureDimensions(paint).x);
    if side < 2. {return vec3f(1.);}
    // Cells are 25 cm apart and hold distances up to 80 cm.
    let depth = (textureSampleLevel(paint, smooth_paint, (p * 4. + .5) / side, 0.).xy * 255. - 128.) / 127. * .8;
    if max(depth.x, depth.y) < -.7 {return vec3f(1.);}
    // Sprayed by hand: the edge is soft and the colour uneven. Further off the edge
    // runs straight, or its rags would turn into stairs.
    let ragged = 1. - smoothstep(vec2f(.05, .016), vec2f(.16, .05), vec2f(footprint));
    let rag = .10 * dot(ragged, vec2f(field(p * 3.1).x, field(p * 9.7).y) - .5);
    let soft = max(.07, footprint * .8);
    let cover = smoothstep(vec2f(-soft), vec2f(soft), depth + rag) * (.80 + .35 * field(p * 1.3).z);
    return mix(vec3f(1.), vec3f(.045, .30, .86), saturate(cover.x) * .86)
        * mix(vec3f(1.), vec3f(.80, .05, .33), saturate(cover.y) * .80);
}
