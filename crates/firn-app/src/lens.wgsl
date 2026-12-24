// A wide lens bends straight lines near the edge of the picture. Every point is
// moved to its place on the bent picture while it is drawn, so the middle stays
// as sharp as without a lens and no pixel is drawn that is not seen.
//
// lens: how much it bends (0 none, 1 a fisheye that keeps small shapes), the
// width and height of the picture's half at 1 m before bending, and the least
// it may shrink a point far outside the picture or behind the camera.
fn bend(clip: vec4f, lens: vec4f) -> vec4f {
    if lens.x <= 0. {return clip;}
    var k = lens.w;
    if clip.w > 0. {
        let ray = length(vec3f(clip.xy * lens.yz, clip.w));
        k = max(k, (1. + lens.x) * clip.w / (lens.x * ray + clip.w));
    }
    return vec4f(clip.xy * k, clip.zw);
}

// Where a point of the bent picture, -1 to 1, would be without the lens.
fn unbend(at: vec2f, lens: vec4f) -> vec2f {
    if lens.x <= 0. {return at;}
    let a = at * lens.yz / (1. + lens.x);
    let q = dot(a, a);
    let far = 1. + lens.x * sqrt(1. + q * (1. - lens.x * lens.x));
    return at * far / ((1. + lens.x) * max(.02, 1. - q * lens.x * lens.x));
}
