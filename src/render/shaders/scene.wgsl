// Everything solid: parts, meshes, decals, plus the depth-only passes.
struct Pass { view_proj: mat4x4f };
struct Inst {
    m0: vec4f, m1: vec4f, m2: vec4f,   // rows of the 3x4 model matrix
    color: vec4f,
    mat: vec4f,      // roughness, metallic, emissive, material layer
    size: vec4f,     // xyz size, w 1 when a block (gets soft bevelled edges)
    extra: vec4f,    // studs per tile xy, kind (0 material, 1 textured, 2 decal), decal face
};
struct Light {
    pos: vec4f,      // xyz, range
    color: vec4f,    // rgb, kind (0 point, 1 spot)
    dir: vec4f,      // xyz, cos outer
    extra: vec4f,    // cos inner, first shadow layer or -1
};
@group(0) @binding(0) var<uniform> pass_u: Pass;
@group(0) @binding(1) var<storage, read> insts: array<Inst>;
@group(2) @binding(0) var<uniform> g: Globals;
@group(2) @binding(1) var<storage, read> lights: array<Light>;
@group(2) @binding(2) var<storage, read> clusters: array<u32>;
@group(2) @binding(3) var sun_map: texture_depth_2d_array;
@group(2) @binding(4) var local_map: texture_depth_2d_array;
@group(2) @binding(5) var cmp: sampler_comparison;
@group(2) @binding(6) var<storage, read> local_vp: array<mat4x4f>;
@group(2) @binding(7) var env: texture_cube<f32>;
@group(2) @binding(8) var samp: sampler;
@group(2) @binding(9) var ao_tex: texture_2d<f32>;
@group(2) @binding(10) var mat_a: texture_2d_array<f32>;
@group(2) @binding(11) var mat_n: texture_2d_array<f32>;
@group(1) @binding(0) var t_color: texture_2d<f32>;
@group(1) @binding(1) var t_normal: texture_2d<f32>;
@group(1) @binding(2) var t_rough: texture_2d<f32>;
@group(1) @binding(3) var t_metal: texture_2d<f32>;
@group(1) @binding(4) var t_emissive: texture_2d<f32>;
@group(1) @binding(5) var t_samp: sampler;

struct In {
    @location(0) pos: vec3f, @location(1) nrm: vec3f, @location(2) uv: vec2f, @location(3) color: vec4f,
    @location(4) inst: u32,
};
struct V {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) nrm: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) local: vec3f,     // object space, in studs
    @location(5) lnrm: vec3f,
    @location(6) @interpolate(flat) inst: u32,
};
fn transform(i: Inst, p: vec3f) -> vec3f {
    let q = vec4f(p, 1.0);
    return vec3f(dot(i.m0, q), dot(i.m1, q), dot(i.m2, q));
}
// Turns an object-space direction; the division cancels the scale inside the matrix.
fn rotate(i: Inst, n: vec3f) -> vec3f {
    let q = n / max(i.size.xyz, vec3f(1e-4));
    return vec3f(dot(i.m0.xyz, q), dot(i.m1.xyz, q), dot(i.m2.xyz, q));
}
@vertex fn vs_depth(v: In) -> @builtin(position) vec4f {
    return pass_u.view_proj * vec4f(transform(insts[v.inst], v.pos), 1.0);
}
@vertex fn vs(v: In) -> V {
    let i = insts[v.inst];
    var o: V;
    o.world = transform(i, v.pos);
    o.clip = pass_u.view_proj * vec4f(o.world, 1.0);
    o.lnrm = normalize(v.nrm / max(i.size.xyz, vec3f(1e-4)));
    o.nrm = rotate(i, o.lnrm);
    o.uv = v.uv;
    o.color = vec4f(pow(v.color.rgb, vec3f(2.2)), v.color.a);
    o.local = v.pos * i.size.xyz;
    o.inst = v.inst;
    return o;
}
struct Cut { @builtin(position) clip: vec4f, @location(0) uv: vec2f, @location(1) nrm: vec3f };
@vertex fn vs_cut(v: In) -> Cut {
    let i = insts[v.inst];
    var o: Cut;
    o.clip = pass_u.view_proj * vec4f(transform(i, v.pos), 1.0);
    o.uv = v.uv;
    o.nrm = rotate(i, normalize(v.nrm / max(i.size.xyz, vec3f(1e-4))));
    return o;
}
@fragment fn fs_cut_shadow(v: Cut) {
    if (textureSample(t_color, t_samp, v.uv).a < 0.4) { discard; }
}
@fragment fn fs_cut_prepass(v: Cut) -> @location(0) vec4f {
    if (textureSample(t_color, t_samp, v.uv).a < 0.4) { discard; }
    return vec4f(normalize(v.nrm) * 0.5 + 0.5, 1.0);
}
@fragment fn fs_prepass(v: V) -> @location(0) vec4f {
    return vec4f(normalize(v.nrm) * 0.5 + 0.5, 1.0);
}

fn vogel(i: f32, n: f32, rot: f32) -> vec2f {
    let a = i * 2.39996 + rot;
    return vec2f(cos(a), sin(a)) * sqrt((i + 0.5) / n);
}
fn sun_shadow(world: vec3f, n: vec3f, frag: vec2f) -> f32 {
    if (g.light_dir.w < 0.5) { return 1.0; }
    let dist = length(world - g.cam.xyz);
    let count = i32(g.shadow.z);
    var c = count;
    for (var i = count - 1; i >= 0; i--) {
        if (dist < g.cascade_far[i]) { c = i; }
    }
    if (c >= count) { return 1.0; }
    let texel = g.cascade_texel[c];
    let slope = 1.0 - clamp(dot(n, g.light_dir.xyz), 0.0, 1.0);
    let p = world + n * texel * (1.2 + 2.4 * slope) + g.light_dir.xyz * texel * 0.6;
    let s = g.cascade_vp[c] * vec4f(p, 1.0);
    let uv = s.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    let samples = g.cluster.w;
    let rot = ign(frag) * 6.2831853;
    // Same blur in studs for every cascade, so the change of resolution is hard to notice.
    let rad = clamp(0.11 * g.shadow.x / (texel * g.shadow.y), 1.1 / g.shadow.y, 8.0 / g.shadow.y);
    var sum = 0.0;
    for (var i = 0.0; i < samples; i += 1.0) {
        sum += textureSampleCompareLevel(sun_map, cmp, uv + vogel(i, samples, rot) * rad, c, s.z);
    }
    let fade = smoothstep(g.cascade_far[count - 1] * 0.85, g.cascade_far[count - 1], dist);
    return mix(sum / samples, 1.0, fade);
}
fn local_shadow(layer0: i32, kind: f32, lp: vec3f, world: vec3f, n: vec3f, frag: vec2f) -> f32 {
    var layer = layer0;
    let d = world - lp;
    if (kind < 0.5) {
        let a = abs(d);
        if (a.x >= a.y && a.x >= a.z) { layer += select(1, 0, d.x > 0.0); }
        else if (a.y >= a.z) { layer += select(3, 2, d.y > 0.0); }
        else { layer += select(5, 4, d.z > 0.0); }
    }
    let p = world + n * (0.02 + length(d) * 0.008);
    let s = local_vp[layer] * vec4f(p, 1.0);
    if (s.w <= 0.0) { return 1.0; }
    let q = s.xyz / s.w;
    let uv = q.xy * vec2f(0.5, -0.5) + 0.5;
    let rot = ign(frag) * 6.2831853;
    var sum = 0.0;
    for (var i = 0.0; i < 8.0; i += 1.0) {
        sum += textureSampleCompareLevel(local_map, cmp, uv + vogel(i, 8.0, rot) * 2.2 / g.shadow.w, layer, q.z);
    }
    return sum / 8.0;
}

struct Surf { albedo: vec3f, rough: f32, metal: f32, n: vec3f, v: vec3f, f0: vec3f };
struct Lit { diff: vec3f, spec: vec3f };
fn shade(s: Surf, l: vec3f, radiance: vec3f) -> Lit {
    var o: Lit;
    let nl = dot(s.n, l);
    if (nl <= 0.0) { return o; }
    let h = normalize(l + s.v);
    let nv = max(dot(s.n, s.v), 1e-3);
    let nh = max(dot(s.n, h), 0.0);
    let vh = max(dot(s.v, h), 0.0);
    let a = s.rough * s.rough;
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    let D = a2 / (PI * d * d);
    let vis = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2) + 1e-5);
    let F = s.f0 + (1.0 - s.f0) * pow(1.0 - vh, 5.0);
    o.diff = (1.0 - F) * (1.0 - s.metal) * s.albedo * radiance * nl;
    o.spec = min(D * vis * F * PI, vec3f(24.0)) * radiance * nl;
    return o;
}
fn env_brdf(f0: vec3f, rough: f32, nv: f32) -> vec3f {
    let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * a + r.zw;
    return f0 * ab.x + ab.y;
}
fn lighting(s0: Surf, world: vec3f, gn: vec3f, frag: vec4f, ao: f32) -> Lit {
    var s = s0;
    s.rough = clamp(s.rough, 0.045, 1.0);
    s.f0 = mix(vec3f(0.04), s.albedo, s.metal);
    let sh = sun_shadow(world, gn, frag.xy);
    var o = shade(s, g.light_dir.xyz, g.light_color.rgb * sh);
    // Lights of this screen cluster.
    let z = 1.0 / frag.w;
    let zi = u32(clamp(log2(max(z, 0.1)) * g.cluster.x + g.cluster.y, 0.0, 23.0));
    let xy = vec2u(clamp(frag.xy * g.screen.zw * vec2f(16.0, 9.0), vec2f(0.0), vec2f(15.0, 8.0)));
    let head = clusters[zi * 144u + xy.y * 16u + xy.x];
    let first = head >> 8u;
    for (var i = 0u; i < (head & 255u); i++) {
        let L = lights[clusters[first + i]];
        let d = L.pos.xyz - world;
        let dist = length(d);
        if (dist >= L.pos.w) { continue; }
        let l = d / max(dist, 1e-4);
        let w = 1.0 - pow(dist / L.pos.w, 4.0);
        var at = w * w * 30.0 / (dist * dist + 16.0);
        if (L.color.w > 0.5) {
            at *= smoothstep(L.dir.w, L.extra.x, dot(-l, L.dir.xyz));
        }
        if (at <= 0.0005 || dot(s.n, l) <= 0.0) { continue; }
        if (L.extra.y >= 0.0) {
            at *= local_shadow(i32(L.extra.y), L.color.w, L.pos.xyz, world, gn, frag.xy);
        }
        let r = shade(s, l, L.color.rgb * at);
        o.diff += r.diff;
        o.spec += r.spec;
    }
    // Light from the sky.
    let nv = max(dot(s.n, s.v), 1e-3);
    let irr = textureSampleLevel(env, samp, s.n, 5.0).rgb;
    let r = reflect(-s.v, s.n);
    let refl = textureSampleLevel(env, samp, r, s.rough * 4.0).rgb;
    let f = env_brdf(s.f0, s.rough, nv);
    let so = clamp(pow(nv + ao, exp2(-16.0 * s.rough - 1.0)) - 1.0 + ao, 0.0, 1.0);
    // Reflections of sky make no sense for surfaces that face the ground indoors.
    let hor = clamp(1.0 + dot(r, gn), 0.0, 1.0);
    o.diff += irr * s.albedo * (1.0 - s.metal) * (1.0 - f) * ao * g.ambient.rgb;
    o.spec += refl * f * so * hor * hor * g.ambient.rgb;
    return o;
}
fn fog_amount(world: vec3f) -> f32 {
    if (g.fog.w <= 0.0) { return 0.0; }
    let d = world - g.cam.xyz;
    let dist = length(d);
    let k = max(g.fog2.y, 1e-5);
    let h0 = exp(-k * max(g.cam.y - g.fog2.x, 0.0));
    let dy = d.y;
    var integral = dist * h0;
    if (abs(dy * k) > 1e-3) {
        integral = dist * h0 * clamp((1.0 - exp(-k * dy)) / (k * dy), 0.0, 40.0);
    }
    return 1.0 - exp(-g.fog.w * integral);
}
fn fog_color(dir: vec3f) -> vec3f {
    let sky = textureSampleLevel(env, samp, normalize(vec3f(dir.x, max(dir.y, 0.04), dir.z)), 2.5).rgb;
    let sun = pow(max(dot(dir, g.light_dir.xyz), 0.0), 10.0);
    return g.fog.rgb * (sky * 0.75 + luma(sky) * 0.25) * 1.15 + g.light_color.rgb * sun * 0.12;
}
fn apply_fog(c: vec3f, world: vec3f, a: f32) -> vec3f {
    let f = fog_amount(world);
    return mix(c, fog_color(normalize(world - g.cam.xyz)) * a, f);
}

// Studs covered by one repeat of each material texture.
const TILE = array<f32, 22>(6.0, 8.0, 6.0, 4.0, 9.0, 9.0, 10.0, 12.0, 8.0, 8.0, 9.0, 16.0, 8.0, 9.0, 11.0, 8.0, 10.0, 14.0, 3.0, 8.0, 8.0, 14.0);

struct Tri { a: vec4f, n: vec4f, nl: vec3f };
fn triplanar(layer: i32, p: vec3f, n: vec3f) -> Tri {
    var w = pow(abs(n), vec3f(6.0));
    w /= w.x + w.y + w.z;
    let q = p / TILE[layer];
    let dx = dpdx(q);
    let dy = dpdy(q);
    var o: Tri;
    var nl = vec3f(0.0);
    if (w.x > 0.01) {
        let uv = vec2f(q.z, -q.y);
        let a = textureSampleGrad(mat_a, samp, uv, layer, vec2f(dx.z, -dx.y), vec2f(dy.z, -dy.y));
        let t = textureSampleGrad(mat_n, samp, uv, layer, vec2f(dx.z, -dx.y), vec2f(dy.z, -dy.y));
        let m = t.xy * 2.0 - 1.0;
        o.a += a * w.x; o.n += t * w.x;
        nl += vec3f(0.0, -m.y, m.x) * w.x;
    }
    if (w.y > 0.01) {
        let uv = vec2f(q.x, q.z);
        let a = textureSampleGrad(mat_a, samp, uv, layer, dx.xz, dy.xz);
        let t = textureSampleGrad(mat_n, samp, uv, layer, dx.xz, dy.xz);
        let m = t.xy * 2.0 - 1.0;
        o.a += a * w.y; o.n += t * w.y;
        nl += vec3f(m.x, 0.0, m.y) * w.y;
    }
    if (w.z > 0.01) {
        let uv = vec2f(q.x, -q.y);
        let a = textureSampleGrad(mat_a, samp, uv, layer, vec2f(dx.x, -dx.y), vec2f(dy.x, -dy.y));
        let t = textureSampleGrad(mat_n, samp, uv, layer, vec2f(dx.x, -dx.y), vec2f(dy.x, -dy.y));
        let m = t.xy * 2.0 - 1.0;
        o.a += a * w.z; o.n += t * w.z;
        nl += vec3f(m.x, -m.y, 0.0) * w.z;
    }
    o.nl = nl;
    return o;
}
fn bevel(i: Inst, p: vec3f, n: vec3f) -> vec3f {
    if (i.size.w < 0.5) { return n; }
    let half = i.size.xyz * 0.5;
    let w = min(0.09, min(half.x, min(half.y, half.z)) * 0.3);
    // Fade out once the edge is thinner than a pixel.
    let px = length(fwidth(p));
    let k = clamp(w / max(px, 1e-5) * 0.7 - 0.3, 0.0, 1.0);
    let t = clamp(1.0 - (half - abs(p)) / w, vec3f(0.0), vec3f(1.0)) * (1.0 - abs(n));
    return normalize(n + sign(p) * t * t * 0.9 * k);
}
fn tangent_normal(v: V, n: vec3f, uv: vec2f) -> vec3f {
    let m = textureSample(t_normal, t_samp, uv).xyz * 2.0 - 1.0;
    let dp1 = dpdx(v.world);
    let dp2 = dpdy(v.world);
    let du1 = dpdx(uv);
    let du2 = dpdy(uv);
    let a = cross(dp2, n);
    let b = cross(n, dp1);
    let t = a * du1.x + b * du2.x;
    let bt = a * du1.y + b * du2.y;
    let k = max(dot(t, t), dot(bt, bt));
    if (k < 1e-12 || abs(m.x) + abs(m.y) < 0.012) { return n; }
    let inv = inverseSqrt(k);
    return normalize(t * inv * m.x - bt * inv * m.y + n * m.z);
}
fn waves(p: vec2f, t: f32) -> vec2f {
    var d = vec2f(0.0);
    var a = 0.09;
    var f = 0.35;
    var dir = vec2f(0.8, 0.6);
    for (var i = 0; i < 5; i++) {
        let x = dot(dir, p) * f + t * (0.9 + 0.35 * f32(i));
        d += dir * cos(x + sin(dot(p, dir.yx) * f * 0.6)) * a;
        dir = normalize(vec2f(dir.x * 0.36 - dir.y * 0.93, dir.x * 0.93 + dir.y * 0.36));
        f *= 1.75;
        a *= 0.72;
    }
    return d;
}

fn surface(v: V, i: Inst, front: bool, alpha: ptr<function, f32>, emit: ptr<function, vec3f>, gn: ptr<function, vec3f>) -> Surf {
    var s: Surf;
    var n = normalize(v.nrm);
    if (!front) { n = -n; }
    *gn = n;
    let ln = normalize(v.lnrm);
    let layer = i32(i.mat.w + 0.5);
    s.v = normalize(g.cam.xyz - v.world);
    s.rough = i.mat.x;
    s.metal = i.mat.y;
    s.albedo = i.color.rgb * v.color.rgb;
    *alpha = i.color.a * v.color.a;
    *emit = vec3f(0.0);
    if (i.extra.z > 0.5) {
        var uv = v.uv;
        if (i.extra.x > 0.0) {
            let a = abs(ln);
            uv = select(select(v.local.xy * vec2f(1.0, -1.0), v.local.xz, a.y > a.x && a.y > a.z), v.local.zy * vec2f(1.0, -1.0), a.x > a.y && a.x > a.z) / i.extra.xy;
        }
        let c = textureSample(t_color, t_samp, uv);
        s.albedo *= c.rgb;
        *alpha *= c.a;
        s.rough *= textureSample(t_rough, t_samp, uv).g;
        s.metal *= textureSample(t_metal, t_samp, uv).b;
        *emit = textureSample(t_emissive, t_samp, uv).rgb * max(i.mat.z, 0.0);
        n = tangent_normal(v, n, uv);
    } else {
        let lb = bevel(i, v.local, ln);
        if (layer == 21) {
            let w = waves(v.world.xz, g.cam.w);
            let flat = clamp(n.y, 0.0, 1.0);
            n = normalize(n + vec3f(-w.x, 0.0, -w.y) * flat);
            *emit = s.albedo * 0.05;
        } else {
            let t = triplanar(layer, v.local, lb);
            s.albedo *= t.a.rgb;
            s.rough = clamp(s.rough * (0.4 + t.n.z * 1.2), 0.0, 1.0);
            s.metal *= t.n.w;
            let q = normalize(lb + t.nl);
            n = normalize(rotate(i, q));
            if (!front) { n = -n; }
            *emit = i.color.rgb * i.mat.z;
        }
    }
    s.n = n;
    return s;
}
fn read_ao(frag: vec4f) -> f32 {
    let uv = clamp(frag.xy * g.screen.zw, g.screen.zw, 1.0 - g.screen.zw);
    let a = textureSampleLevel(ao_tex, samp, uv, 0.0).r;
    return mix(1.0, a, g.ambient.w);
}
@fragment fn fs_opaque(v: V, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let i = insts[v.inst];
    var alpha = 1.0;
    var emit = vec3f(0.0);
    var gn = vec3f(0.0);
    let s = surface(v, i, front, &alpha, &emit, &gn);
    if (alpha < 0.4) { discard; }
    let l = lighting(s, v.world, gn, v.clip, read_ao(v.clip));
    return vec4f(apply_fog(l.diff + l.spec + emit, v.world, 1.0), 1.0);
}
@fragment fn fs_blend(v: V, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let i = insts[v.inst];
    var alpha = 1.0;
    var emit = vec3f(0.0);
    var gn = vec3f(0.0);
    let s = surface(v, i, front, &alpha, &emit, &gn);
    let l = lighting(s, v.world, gn, v.clip, 1.0);
    // Highlights and reflections stay strong however clear the surface is.
    let fres = pow(1.0 - max(dot(s.n, s.v), 0.0), 5.0) * (1.0 - s.rough);
    let a = clamp(alpha + fres * 0.6 * step(0.001, alpha), 0.0, 1.0);
    let keep = smoothstep(0.0, 0.08, alpha);
    let c = (l.diff + emit) * alpha + l.spec * keep;
    return vec4f(apply_fog(c, v.world, a), a);
}
@fragment fn fs_decal(v: V) -> @location(0) vec4f {
    let i = insts[v.inst];
    let n = normalize(v.lnrm);
    let face = i32(i.extra.w + 0.5);
    let p = v.local;
    let h = i.size.xyz;
    var uv = vec2f(0.0);
    var span = vec2f(1.0);
    var facing = 0.0;
    switch (face) {
        case 0: { uv = vec2f(0.5 - p.x / h.x, 0.5 - p.y / h.y); span = h.xy; facing = -n.z; }
        case 1: { uv = vec2f(0.5 + p.x / h.x, 0.5 - p.y / h.y); span = h.xy; facing = n.z; }
        case 2: { uv = vec2f(0.5 + p.z / h.z, 0.5 - p.y / h.y); span = h.zy; facing = -n.x; }
        case 3: { uv = vec2f(0.5 - p.z / h.z, 0.5 - p.y / h.y); span = h.zy; facing = n.x; }
        case 4: { uv = vec2f(0.5 + p.x / h.x, 0.5 + p.z / h.z); span = h.xz; facing = n.y; }
        default: { uv = vec2f(0.5 + p.x / h.x, 0.5 - p.z / h.z); span = h.xz; facing = -n.y; }
    }
    if (i.extra.x > 0.0) { uv = uv * span / i.extra.xy; }
    let c = textureSample(t_color, t_samp, uv);
    if (facing < 0.25) { discard; }
    let a = c.a * i.color.a * smoothstep(0.25, 0.4, facing);
    if (a < 0.004) { discard; }
    var s: Surf;
    s.albedo = c.rgb * i.color.rgb;
    s.rough = i.mat.x;
    s.metal = 0.0;
    s.n = normalize(v.nrm);
    s.v = normalize(g.cam.xyz - v.world);
    let l = lighting(s, v.world, s.n, v.clip, read_ao(v.clip));
    return vec4f(apply_fog(l.diff + l.spec + s.albedo * i.mat.z, v.world, 1.0) * a, a);
}

// Editor ground grid.
struct G { @builtin(position) clip: vec4f, @location(0) world: vec3f };
@vertex fn vs_grid(@builtin(vertex_index) i: u32) -> G {
    let q = vec2f(f32(i & 1u), f32((i >> 1u) & 1u)) * 2.0 - 1.0;
    var o: G;
    o.world = vec3f(g.cam.x + q.x * 600.0, 0.0, g.cam.z + q.y * 600.0);
    o.clip = pass_u.view_proj * vec4f(o.world, 1.0);
    return o;
}
fn grid_line(p: vec2f, step: f32, w: f32) -> f32 {
    let q = p / step;
    let f = fwidth(q);
    let d = abs(fract(q - 0.5) - 0.5) / max(f, vec2f(1e-6));
    return (1.0 - min(min(d.x, d.y) / w, 1.0)) * clamp(1.0 - max(f.x, f.y) * 2.5, 0.0, 1.0);
}
@fragment fn fs_grid(v: G) -> @location(0) vec4f {
    let fade = smoothstep(420.0, 30.0, length(v.world - g.cam.xyz));
    let a = max(grid_line(v.world.xz, 4.0, 1.2) * 0.22, grid_line(v.world.xz, 20.0, 1.4) * 0.5) * fade;
    return vec4f(vec3f(0.75) * a, a);
}
