@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(5) var samp: sampler;
struct In {
    @location(0) pos: vec4f,    // xyz, size
    @location(1) color: vec4f,
    @location(2) misc: vec4f,   // rotation, light emission
};
struct V { @builtin(position) clip: vec4f, @location(0) uv: vec2f, @location(1) color: vec4f, @location(2) emit: f32, @location(3) z: f32 };
@vertex fn vs(v: In, @builtin(vertex_index) i: u32) -> V {
    let q = vec2f(f32(i & 1u), f32((i >> 1u) & 1u));
    let c = (q - 0.5) * v.pos.w;
    let s = sin(v.misc.x);
    let k = cos(v.misc.x);
    let r = vec2f(c.x * k - c.y * s, c.x * s + c.y * k);
    let right = vec3f(g.view[0].x, g.view[1].x, g.view[2].x);
    let up = vec3f(g.view[0].y, g.view[1].y, g.view[2].y);
    var o: V;
    o.clip = g.view_proj * vec4f(v.pos.xyz + right * r.x + up * r.y, 1.0);
    o.uv = vec2f(q.x, 1.0 - q.y);
    o.color = v.color;
    o.emit = v.misc.y;
    o.z = o.clip.w;
    return o;
}
@fragment fn fs(v: V) -> @location(0) vec4f {
    let c = textureSample(tex, samp, v.uv) * v.color;
    // Fade where the particle meets solid things instead of cutting a hard line.
    let d = textureLoad(depth, vec2i(v.clip.xy), 0);
    let scene = 0.1 / max(d, 1e-7);
    let soft = clamp((scene - v.z) / 1.2, 0.0, 1.0);
    let a = c.a * soft * clamp((v.z - 0.3) * 1.5, 0.0, 1.0);
    return vec4f(c.rgb * a, a * (1.0 - v.emit));
}
