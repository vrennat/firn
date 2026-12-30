// One reading from the actual viewfinder, before a high-resolution exposure
// can replace its depth and projection. Use the same MSAA sample as grade.
@group(0) @binding(1) var focusDepth: texture_depth_multisampled_2d;
@group(0) @binding(2) var<storage, read_write> focusResult: vec4f;

@compute @workgroup_size(1) fn focusPoint() {
    let size = vec2i(textureDimensions(focusDepth));
    let pixel = clamp(vec2i(focusResult.xy * vec2f(size)), vec2i(0), size - 1);
    let z = textureLoad(focusDepth, pixel, 0);
    focusResult = vec4f(0.);
    if z > 0. {
        let uv = (vec2f(pixel) + .5) / vec2f(size);
        let ray = lookAlong(uv * vec2f(2., -2.) + vec2f(-1., 1.));
        let metres = .06 / z;
        focusResult = vec4f(ray * metres, metres);
    }
}
