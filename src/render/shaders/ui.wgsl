struct U { canvas: vec4f };   // size in UI pixels, physical pixels per UI pixel, hdr output
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(5) var samp: sampler;
struct In {
    @location(0) rect: vec4f,     // min, size
    @location(1) xf: vec4f,       // 2x2 rotation
    @location(2) off: vec4f,      // translation, depth (or -1), kind (0 shape, 1 image, 2 glyph)
    @location(3) uv: vec4f,
    @location(4) c0: vec4f,
    @location(5) c1: vec4f,
    @location(6) shape: vec4f,    // radius, stroke width (0 fills), gradient angle
    @location(7) clip: vec4f,     // min, max
};
struct V {
    @builtin(position) pos: vec4f,
    @location(0) p: vec2f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) rect: vec4f,
    @location(3) @interpolate(flat) off: vec4f,
    @location(4) @interpolate(flat) c0: vec4f,
    @location(5) @interpolate(flat) c1: vec4f,
    @location(6) @interpolate(flat) shape: vec4f,
    @location(7) @interpolate(flat) clip: vec4f,
    @location(8) screen: vec2f,
};
@vertex fn vs(i: In, @builtin(vertex_index) n: u32) -> V {
    let q = vec2f(f32(n & 1u), f32((n >> 1u) & 1u));
    // Room for anti-aliased edges and outlines.
    let pad = select(i.shape.y + 1.0, 0.0, i.off.w > 0.5);
    let p = i.rect.xy - pad + q * (i.rect.zw + 2.0 * pad);
    let s = vec2f(i.xf.x * p.x + i.xf.z * p.y, i.xf.y * p.x + i.xf.w * p.y) + i.off.xy;
    var o: V;
    o.pos = vec4f(s / u.canvas.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    o.p = p;
    o.uv = mix(i.uv.xy, i.uv.zw, q);
    o.rect = i.rect;
    o.off = i.off;
    o.c0 = i.c0;
    o.c1 = i.c1;
    o.shape = i.shape;
    o.clip = i.clip;
    o.screen = s;
    return o;
}
fn rbox(p: vec2f, half: vec2f, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
@fragment fn fs(v: V) -> @location(0) vec4f {
    let t = textureSample(tex, samp, v.uv);
    if (any(v.screen < v.clip.xy) || any(v.screen > v.clip.zw)) { discard; }
    if (v.off.z >= 0.0) {
        let size = vec2f(textureDimensions(depth));
        let d = textureLoad(depth, vec2i(clamp(v.screen / u.canvas.xy * size, vec2f(0.0), size - 1.0)), 0);
        if (d > v.off.z * 1.002) { discard; }
    }
    let half = v.rect.zw * 0.5;
    let q = v.p - v.rect.xy - half;
    var c = v.c0;
    var cov = 1.0;
    if (v.off.w > 1.5) {
        cov = t.r;
    } else {
        let a = v.shape.z;
        let g = vec2f(cos(a), sin(a));
        let k = clamp(dot(q / max(half, vec2f(1.0)), g) * 0.5 + 0.5, 0.0, 1.0);
        c = mix(v.c0, v.c1, k);
        let d = rbox(q, half, min(v.shape.x, min(half.x, half.y)));
        let px = u.canvas.z;
        if (v.shape.y > 0.0) {
            cov = clamp(0.5 - (abs(d - v.shape.y * 0.5) - v.shape.y * 0.5) * px, 0.0, 1.0);
        } else {
            cov = clamp(0.5 - d * px, 0.0, 1.0);
        }
        if (v.off.w > 0.5) { c *= t; }
    }
    var rgb = c.rgb;
    if (u.canvas.w > 0.5) {
        rgb = select(pow((rgb + 0.055) / 1.055, vec3f(2.4)), rgb / 12.92, rgb <= vec3f(0.04045)) * 2.5;
    }
    let a = c.a * cov;
    return vec4f(rgb * a, a);
}
