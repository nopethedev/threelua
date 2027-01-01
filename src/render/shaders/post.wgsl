struct Post {
    a: vec4f,   // exposure multiplier, tonemap id, bloom intensity, bloom threshold
    b: vec4f,   // saturation, contrast, vignette, sun rays
    tint: vec4f,
    sun: vec4f, // sun on screen uv, visible 0..1, hdr output
    c: vec4f,   // texel size xy, bloom size, time
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<uniform> post: Post;
@group(0) @binding(2) var samp: sampler;
@group(1) @binding(0) var src: texture_2d<f32>;
@group(1) @binding(1) var src2: texture_2d<f32>;
@group(1) @binding(2) var src3: texture_2d<f32>;
@group(1) @binding(3) var depth: texture_depth_2d;

struct V { @builtin(position) pos: vec4f, @location(0) uv: vec2f };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    var o: V;
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    o.uv = vec2f(p.x, 1.0 - p.y);
    o.pos = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

// ---- ambient occlusion: src holds world normals ----
fn world_at(uv: vec2f, d: f32) -> vec3f {
    let p = g.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, max(d, 1e-6), 1.0);
    return p.xyz / p.w;
}
fn depth_at(uv: vec2f) -> f32 {
    let s = vec2f(textureDimensions(depth));
    return textureLoad(depth, vec2i(clamp(uv * s, vec2f(0.0), s - 1.0)), 0);
}
@fragment fn fs_ao(v: V) -> @location(0) vec4f {
    let d = depth_at(v.uv);
    if (d <= 0.00002) { return vec4f(1.0); }
    let p = world_at(v.uv, d);
    let sz = vec2f(textureDimensions(src));
    let n = normalize(textureLoad(src, vec2i(v.uv * sz), 0).xyz * 2.0 - 1.0);
    let z = 0.1 / d;
    let radius = 1.9;
    let scale = radius / z * 0.5 * length(vec3f(g.view_proj[0].y, g.view_proj[1].y, g.view_proj[2].y));
    let rot = ign(v.pos.xy) * 6.2831853;
    var occ = 0.0;
    let count = 14.0;
    for (var i = 0.0; i < count; i += 1.0) {
        let a = i * 2.39996 + rot;
        let r = (i + 0.5) / count;
        let o = vec2f(cos(a), sin(a)) * r * min(scale, 0.22);
        let uv = v.uv + o * vec2f(g.screen.y * g.screen.z, 1.0);
        if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { continue; }
        let q = world_at(uv, depth_at(uv)) - p;
        let l2 = dot(q, q);
        let h = max(dot(q, n) - 0.02 - z * 0.0012, 0.0);
        occ += h / (l2 + 0.06) * max(0.0, 1.0 - l2 / (radius * radius)) * 1.1;
    }
    let ao = clamp(1.0 - occ / count * 2.4, 0.0, 1.0);
    return vec4f(ao, z, 0.0, 1.0);
}
@fragment fn fs_ao_blur(v: V) -> @location(0) vec4f {
    let t = post.c.xy;
    let c = textureSampleLevel(src, samp, v.uv, 0.0);
    var sum = 0.0;
    var w = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let s = textureSampleLevel(src, samp, v.uv + vec2f(f32(x), f32(y)) * t, 0.0);
            let k = exp(-abs(s.y - c.y) / (c.y * 0.02 + 0.05));
            sum += s.x * k;
            w += k;
        }
    }
    return vec4f(sum / max(w, 1e-3), c.y, 0.0, 1.0);
}

// ---- bloom ----
fn tap(uv: vec2f) -> vec3f {
    return textureSampleLevel(src, samp, uv, 0.0).rgb;
}
fn down(uv: vec2f) -> vec3f {
    let t = post.c.xy;
    let a = tap(uv + t * vec2f(-1.0, -1.0)) + tap(uv + t * vec2f(1.0, -1.0)) + tap(uv + t * vec2f(-1.0, 1.0)) + tap(uv + t * vec2f(1.0, 1.0));
    let b = tap(uv + t * vec2f(-2.0, -2.0)) + tap(uv + t * vec2f(2.0, -2.0)) + tap(uv + t * vec2f(-2.0, 2.0)) + tap(uv + t * vec2f(2.0, 2.0));
    let c = tap(uv + t * vec2f(0.0, -2.0)) + tap(uv + t * vec2f(-2.0, 0.0)) + tap(uv + t * vec2f(2.0, 0.0)) + tap(uv + t * vec2f(0.0, 2.0));
    return a * 0.125 + b * 0.03125 + c * 0.0625 + tap(uv) * 0.125;
}
@fragment fn fs_bright(v: V) -> @location(0) vec4f {
    let c = max(down(v.uv), vec3f(0.0)) * post.a.x;
    let m = max(c.r, max(c.g, c.b));
    let knee = post.a.w * 0.5 + 1e-4;
    let soft = clamp(m - post.a.w + knee, 0.0, 2.0 * knee);
    let k = max(soft * soft / (4.0 * knee), m - post.a.w) / max(m, 1e-4);
    // One tiny very bright pixel must not flicker across the whole screen.
    return vec4f(min(c * k, vec3f(30.0)), 1.0);
}
@fragment fn fs_down(v: V) -> @location(0) vec4f {
    return vec4f(down(v.uv), 1.0);
}
@fragment fn fs_up(v: V) -> @location(0) vec4f {
    let t = post.c.xy;
    var s = tap(v.uv) * 4.0;
    s += (tap(v.uv + vec2f(t.x, 0.0)) + tap(v.uv - vec2f(t.x, 0.0)) + tap(v.uv + vec2f(0.0, t.y)) + tap(v.uv - vec2f(0.0, t.y))) * 2.0;
    s += tap(v.uv + t) + tap(v.uv - t) + tap(v.uv + vec2f(t.x, -t.y)) + tap(v.uv + vec2f(-t.x, t.y));
    return vec4f(s / 16.0, post.c.z);
}
@fragment fn fs_rays(v: V) -> @location(0) vec4f {
    if (post.sun.z <= 0.0) { return vec4f(0.0); }
    let dir = (post.sun.xy - v.uv) / 28.0 * 0.85;
    var uv = v.uv + dir * ign(v.pos.xy);
    var s = vec3f(0.0);
    var w = 1.0;
    for (var i = 0; i < 28; i++) {
        let open = step(depth_at(uv), 0.00002) * step(abs(uv.x - 0.5), 0.5) * step(abs(uv.y - 0.5), 0.5);
        let d = length((uv - post.sun.xy) * vec2f(g.screen.x * g.screen.w, 1.0));
        s += min(tap(uv), vec3f(6.0)) * open * w * exp(-d * 5.0);
        w *= 0.955;
        uv += dir;
    }
    return vec4f(s / 28.0 * post.sun.z, 1.0);
}

// ---- final image ----
fn aces(c0: vec3f) -> vec3f {
    let a = mat3x3f(0.59719, 0.07600, 0.02840, 0.35458, 0.90834, 0.13383, 0.04823, 0.01566, 0.83777);
    let b = mat3x3f(1.60475, -0.10208, -0.00327, -0.53108, 1.10813, -0.07276, -0.07367, -0.00605, 1.07602);
    let c = a * (c0 * 1.15);
    return b * ((c * (c + 0.0245786) - 0.000090537) / (c * (0.983729 * c + 0.4329510) + 0.238081));
}
fn agx(c0: vec3f) -> vec3f {
    let m = mat3x3f(0.842479, 0.0423282, 0.0423756, 0.0784336, 0.878469, 0.0784336, 0.0792237, 0.0791661, 0.879143);
    let i = mat3x3f(1.19688, -0.0528969, -0.0529716, -0.0980209, 1.15190, -0.0980435, -0.0990297, -0.0989612, 1.15107);
    let x = clamp((log2(max(m * c0, vec3f(1e-10))) + 12.47393) / 16.5, vec3f(0.0), vec3f(1.0));
    let x2 = x * x;
    let x4 = x2 * x2;
    let y = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
    return pow(max(i * y, vec3f(0.0)), vec3f(2.2));
}
fn encode(c: vec3f) -> vec3f {
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}
fn decode(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
@fragment fn fs_compose(v: V) -> @location(0) vec4f {
    var c = max(textureSampleLevel(src, samp, v.uv, 0.0).rgb, vec3f(0.0)) * post.a.x;
    c += textureSampleLevel(src2, samp, v.uv, 0.0).rgb * post.a.z;
    c += textureSampleLevel(src3, samp, v.uv, 0.0).rgb * post.b.w * post.a.x;
    let q = (v.uv - 0.5) * vec2f(1.0, 0.85);
    c *= 1.0 - post.b.z * smoothstep(0.12, 0.62, dot(q, q) * 1.6);
    let hdr = post.sun.w > 0.5;
    // On an HDR display keep highlights up to five times paper white.
    let peak = select(1.0, 5.0, hdr);
    var o: vec3f;
    switch (i32(post.a.y + 0.5)) {
        case 0: { o = aces(c / peak) * peak; }
        case 1: { o = agx(c / peak) * peak; }
        case 2: { o = c * (1.0 + c / (16.0 * peak)) / (1.0 + c / peak); }
        default: { o = c; }
    }
    o = max(o, vec3f(0.0)) * post.tint.rgb;
    o = max(mix(vec3f(luma(o)), o, 1.0 + post.b.x), vec3f(0.0));
    var e = encode(min(o, vec3f(peak)));
    e = max(mix(vec3f(0.45), e, 1.0 + post.b.y), vec3f(0.0));
    e += (ign(v.pos.xy) - 0.5) / 255.0;
    return vec4f(e, luma(e));
}
@fragment fn fs_fxaa(v: V) -> @location(0) vec4f {
    let t = post.c.xy;
    let m = textureSampleLevel(src, samp, v.uv, 0.0);
    var o = m.rgb;
    let nw = textureSampleLevel(src, samp, v.uv + t * vec2f(-0.75, -0.75), 0.0).a;
    let ne = textureSampleLevel(src, samp, v.uv + t * vec2f(0.75, -0.75), 0.0).a;
    let sw = textureSampleLevel(src, samp, v.uv + t * vec2f(-0.75, 0.75), 0.0).a;
    let se = textureSampleLevel(src, samp, v.uv + t * vec2f(0.75, 0.75), 0.0).a;
    let lo = min(m.a, min(min(nw, ne), min(sw, se)));
    let hi = max(m.a, max(max(nw, ne), max(sw, se)));
    if (hi - lo > max(0.045, hi * 0.11)) {
        var d = vec2f(-((nw + ne) - (sw + se)), (nw + sw) - (ne + se));
        let red = max((nw + ne + sw + se) * 0.03125, 0.0078);
        d = clamp(d / (min(abs(d.x), abs(d.y)) + red), vec2f(-8.0), vec2f(8.0)) * t;
        let a = 0.5 * (textureSampleLevel(src, samp, v.uv + d * (1.0 / 3.0 - 0.5), 0.0) + textureSampleLevel(src, samp, v.uv + d * (2.0 / 3.0 - 0.5), 0.0));
        let b = a * 0.5 + 0.25 * (textureSampleLevel(src, samp, v.uv - d * 0.5, 0.0) + textureSampleLevel(src, samp, v.uv + d * 0.5, 0.0));
        o = select(b.rgb, a.rgb, b.a < lo || b.a > hi);
    }
    if (post.sun.w > 0.5) {
        // scRGB: 1.0 is 80 nits, paper white is set to about 200.
        o = decode(o) * 2.5;
    }
    return vec4f(o, 1.0);
}
