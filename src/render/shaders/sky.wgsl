// Sky: the atmosphere is integrated into a cube map, then detail is added per pixel.
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var cube: texture_cube<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var pano: texture_2d<f32>;
struct Face { right: vec4f, up: vec4f, fwd: vec4f, param: vec4f };
@group(1) @binding(0) var<uniform> face: Face;

struct V { @builtin(position) pos: vec4f, @location(0) uv: vec2f };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    var o: V;
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    o.uv = p * 2.0 - 1.0;
    o.pos = vec4f(o.uv, 0.0, 1.0);
    return o;
}

const RE: f32 = 6371e3;
const RA: f32 = 6471e3;
fn sphere(o: vec3f, d: vec3f, r: f32) -> vec2f {
    let b = dot(o, d);
    let c = dot(o, o) - r * r;
    let h = b * b - c;
    if (h < 0.0) { return vec2f(1.0, -1.0); }
    return vec2f(-b - sqrt(h), -b + sqrt(h));
}
fn atmosphere(dir: vec3f, sun: vec3f) -> vec3f {
    let o = vec3f(0.0, RE + 400.0, 0.0);
    let d = normalize(vec3f(dir.x, max(dir.y, 0.002), dir.z));
    let far = sphere(o, d, RA).y;
    let n = 20;
    let bR = vec3f(5.802e-6, 13.558e-6, 33.1e-6);
    let bM = 4.5e-6;
    let bO = vec3f(0.65e-6, 1.881e-6, 0.085e-6);
    let mu = dot(d, sun);
    let pR = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let k = 0.78;
    let pM = 3.0 / (8.0 * PI) * ((1.0 - k * k) * (1.0 + mu * mu)) / ((2.0 + k * k) * pow(1.0 + k * k - 2.0 * k * mu, 1.5));
    var od = vec3f(0.0);
    var sR = vec3f(0.0);
    var sM = vec3f(0.0);
    var t0 = 0.0;
    for (var i = 1; i <= n; i++) {
        let f = f32(i) / f32(n);
        let t1 = far * f * f;
        let ds = t1 - t0;
        let p = o + d * (t0 + t1) * 0.5;
        t0 = t1;
        let h = length(p) - RE;
        let dr = exp(-h / 8000.0) * ds;
        let dm = exp(-h / 1200.0) * ds;
        let doz = max(0.0, 1.0 - abs(h - 25000.0) / 15000.0) * ds;
        od += vec3f(dr, dm, doz);
        let ground = sphere(p, sun, RE);
        if (ground.x > 0.0 && ground.y > ground.x) { continue; }
        let sf = sphere(p, sun, RA).y / 6.0;
        var ol = vec3f(0.0);
        for (var j = 0; j < 6; j++) {
            let q = p + sun * (f32(j) + 0.5) * sf;
            let hq = length(q) - RE;
            ol += vec3f(exp(-hq / 8000.0), exp(-hq / 1200.0), max(0.0, 1.0 - abs(hq - 25000.0) / 15000.0)) * sf;
        }
        let a = exp(-(bR * (od.x + ol.x) + bM * 1.1 * (od.y + ol.y) + bO * (od.z + ol.z)));
        sR += a * dr;
        sM += a * dm;
    }
    var c = (sR * bR * pR + sM * bM * pM) * 17.0;
    // Cheap stand-in for light scattered more than once, which lifts the horizon.
    c += (1.0 - exp(-bR * od.x)) * 0.10 * smoothstep(-0.12, 0.25, sun.y);
    return c;
}
fn base(dir: vec3f) -> vec3f {
    if (g.sky_a.x > 1.5) {
        let uv = vec2f(atan2(dir.x, -dir.z) / (2.0 * PI) + 0.5, acos(clamp(dir.y, -1.0, 1.0)) / PI);
        return textureSampleLevel(pano, samp, uv, 0.0).rgb;
    }
    var up: vec3f;
    if (g.sky_a.x > 0.5) {
        up = mix(g.sky_horizon.rgb, g.sky_top.rgb, pow(clamp(dir.y, 0.0, 1.0), 0.55)) * mix(0.03, 1.0, g.sun_dir.w);
    } else {
        up = atmosphere(dir, g.sun_dir.xyz);
        // Real night skies are nearly black; games need to be readable.
        let h = pow(1.0 - clamp(dir.y, 0.0, 1.0), 2.0);
        up += mix(vec3f(0.008, 0.016, 0.042), vec3f(0.030, 0.050, 0.082), h) * (1.0 - g.sun_dir.w);
    }
    return up;
}
fn face_dir(uv: vec2f) -> vec3f {
    return normalize(face.fwd.xyz + face.right.xyz * uv.x + face.up.xyz * uv.y);
}

@fragment fn fs_base(v: V) -> @location(0) vec4f {
    return vec4f(base(face_dir(v.uv)), 1.0);
}
// What surfaces reflect: sky, clouds and a lit ground.
@fragment fn fs_env(v: V) -> @location(0) vec4f {
    let d = face_dir(v.uv);
    var c = textureSampleLevel(cube, samp, d, 0.0).rgb;
    if (g.sky_a.x < 1.5) {
        let cl = clouds(g, d);
        c = mix(c, cl.rgb, cl.a);
        let hz = textureSampleLevel(cube, samp, normalize(vec3f(d.x, 0.06, d.z)), 0.0).rgb;
        let ground = g.sky_ground.rgb * (g.light_color.rgb * max(g.light_dir.y, 0.0) * 0.55 + hz * 0.8);
        c = mix(c, ground, smoothstep(0.02, -0.12, d.y));
    }
    return vec4f(min(c, vec3f(40.0)), 1.0);
}
fn hammersley(i: u32, n: u32) -> vec2f {
    return vec2f(f32(i) / f32(n), f32(reverseBits(i)) * 2.3283064365386963e-10);
}
fn frame(n: vec3f) -> mat3x3f {
    let up = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(n.y) < 0.99);
    let t = normalize(cross(up, n));
    return mat3x3f(t, cross(n, t), n);
}
// Roughness-blurred reflections; param.x is the roughness, param.y > 0 asks for diffuse light.
@fragment fn fs_filter(v: V) -> @location(0) vec4f {
    let n = face_dir(v.uv);
    let m = frame(n);
    var sum = vec3f(0.0);
    var w = 0.0;
    let diffuse = face.param.y > 0.5;
    let count = select(40u, 96u, diffuse);
    let a = face.param.x * face.param.x;
    for (var i = 0u; i < count; i++) {
        let x = hammersley(i, count);
        let phi = 2.0 * PI * x.x;
        var l: vec3f;
        var weight = 1.0;
        if (diffuse) {
            let r = sqrt(x.y);
            l = m * vec3f(r * cos(phi), r * sin(phi), sqrt(1.0 - x.y));
        } else {
            let ct = sqrt((1.0 - x.y) / (1.0 + (a * a - 1.0) * x.y));
            let st = sqrt(1.0 - ct * ct);
            let h = m * vec3f(st * cos(phi), st * sin(phi), ct);
            l = reflect(-n, h);
            weight = dot(n, l);
        }
        if (weight > 0.0) {
            sum += min(textureSampleLevel(cube, samp, l, 0.0).rgb, vec3f(12.0)) * weight;
            w += weight;
        }
    }
    return vec4f(sum / max(w, 1e-4), 1.0);
}

fn stars(d: vec3f) -> vec3f {
    let p = d * 190.0;
    let c = floor(p);
    let h = hash33(c);
    if (h.x < 0.985) { return vec3f(0.0); }
    let q = fract(p) - 0.5 - (h.yzx - 0.5) * 0.6;
    let s = exp(-dot(q, q) * 42.0) * (0.3 + 2.2 * pow(h.y, 6.0));
    let tw = 0.8 + 0.2 * sin(g.cam.w * (1.5 + h.z * 3.0) + h.y * 40.0);
    return mix(vec3f(0.75, 0.85, 1.0), vec3f(1.0, 0.87, 0.72), h.z) * s * tw;
}
fn moon(d: vec3f) -> vec4f {
    let m = g.moon_dir.xyz;
    let r = 0.034 * g.sky_b.y;
    let f = frame(m);
    let q = vec2f(dot(d, f[0]), dot(d, f[1])) / r;
    let rr = dot(q, q);
    if (dot(d, m) < 0.0 || rr > 1.3) { return vec4f(0.0); }
    let z = sqrt(max(0.0, 1.0 - rr));
    let maria = fbm(q * 1.9 + 4.0) * 0.6 + fbm(q * 6.0) * 0.25;
    let lit = clamp(dot(normalize(vec3f(q, z)), normalize(vec3f(0.5, 0.3, 0.75))), 0.0, 1.0);
    return vec4f(vec3f(1.0, 0.97, 0.9) * (1.15 - maria) * (0.15 + lit) * 1.5, smoothstep(1.03, 0.97, sqrt(rr)));
}
@fragment fn fs_sky(v: V) -> @location(0) vec4f {
    let far = g.inv_view_proj * vec4f(v.uv, 0.5, 1.0);
    let d = normalize(far.xyz / far.w - g.cam.xyz);
    if (g.sky_a.x > 1.5) {
        return vec4f(base(d), 1.0);
    }
    var c = textureSampleLevel(cube, samp, normalize(vec3f(d.x, max(d.y, 0.0), d.z)), 0.0).rgb;
    let night = 1.0 - g.sun_dir.w;
    if (night > 0.01 && d.y > -0.02) {
        c += stars(d) * night * g.sky_a.w * smoothstep(-0.02, 0.15, d.y) * 0.9;
        let halo = pow(max(dot(d, g.moon_dir.xyz), 0.0), 60.0) * 0.05;
        c += vec3f(0.6, 0.7, 1.0) * halo * night;
        let m = moon(d);
        c = mix(c, m.rgb, m.a * night);
    }
    let mu = dot(d, g.sun_dir.xyz);
    let r = 0.9999 - 0.00022 * g.sky_b.x * g.sky_b.x;
    if (g.sun_dir.w > 0.0 && g.sky_b.x > 0.0) {
        c += g.light_color.rgb * smoothstep(r, r + 0.00006, mu) * 14.0 * g.sun_dir.w * smoothstep(-0.02, 0.01, d.y);
    }
    let cl = clouds(g, d);
    c = mix(c, cl.rgb, cl.a);
    // Below the horizon, fade into fog so there is no hard line behind the world.
    let hz = textureSampleLevel(cube, samp, normalize(vec3f(d.x, 0.015, d.z)), 0.0).rgb;
    let gr = mix(hz * 0.95, mix(hz, vec3f(luma(hz)), 0.5) * (0.35 + 0.65 * g.sky_ground.rgb), smoothstep(0.0, -0.9, d.y));
    c = mix(c, gr, smoothstep(0.004, -0.02, d.y));
    return vec4f(c, 1.0);
}
