const PI: f32 = 3.14159265;

struct Globals {
    view_proj: mat4x4f,
    inv_view_proj: mat4x4f,
    view: mat4x4f,
    cam: vec4f,          // xyz position, w time
    light_dir: vec4f,    // towards the sun or moon, w 1 when it casts shadows
    light_color: vec4f,
    sun_dir: vec4f,      // towards the real sun, w daylight 0..1
    moon_dir: vec4f,
    ambient: vec4f,      // rgb multiplier, w AO strength
    fog: vec4f,          // rgb, w density
    fog2: vec4f,         // height, falloff
    cascade_vp: array<mat4x4f, 4>,
    cascade_far: vec4f,
    cascade_texel: vec4f,
    shadow: vec4f,       // softness, map size, cascade count, local map size
    screen: vec4f,       // width, height, 1/width, 1/height
    cluster: vec4f,      // z scale, z bias, light count, shadow samples
    sky_top: vec4f,
    sky_horizon: vec4f,
    sky_ground: vec4f,
    sky_a: vec4f,        // mode (0 atmosphere, 1 gradient, 2 image), cloud cover, cloud speed, stars
    sky_b: vec4f,        // sun size, moon size
};

fn hash12(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn hash33(p: vec3f) -> vec3f {
    var q = fract(p * vec3f(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yxx) * q.zyx);
}
fn vnoise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash12(i), hash12(i + vec2f(1.0, 0.0)), u.x),
               mix(hash12(i + vec2f(0.0, 1.0)), hash12(i + vec2f(1.0, 1.0)), u.x), u.y);
}
fn fbm(p0: vec2f) -> f32 {
    var p = p0;
    var a = 0.5;
    var s = 0.0;
    for (var i = 0; i < 5; i++) {
        s += a * vnoise(p);
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + 17.3;
        a *= 0.5;
    }
    return s;
}
fn ign(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}
fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}
// Colour and coverage of the cloud layer in a direction.
fn clouds(g: Globals, d: vec3f) -> vec4f {
    let cover = g.sky_a.y;
    if (cover <= 0.001 || d.y <= 0.01) {
        return vec4f(0.0);
    }
    let wind = g.cam.w * g.sky_a.z * vec2f(0.006, 0.0025);
    let uv = d.xz / (d.y + 0.12) * 1.15 + wind;
    let n = fbm(uv * 1.3) * 0.72 + fbm(uv * 4.1 + 7.0) * 0.28;
    let edge = 1.0 - cover;
    let dens = smoothstep(edge * 0.72 + 0.08, edge * 0.72 + 0.42, n);
    // Denser towards the light means darker on this side.
    let toward = fbm((uv + g.light_dir.xz * 0.16) * 1.3);
    let lit = clamp(0.75 + (n - toward) * 2.2, 0.25, 1.25);
    let day = g.sun_dir.w;
    let warm = max(dot(d, g.sun_dir.xyz), 0.0);
    let col = mix(vec3f(0.012, 0.015, 0.024), g.light_color.rgb * 0.36 * lit + vec3f(0.30, 0.36, 0.46) * 0.55 * day, day)
        + g.light_color.rgb * pow(warm, 12.0) * 0.25 * (1.0 - dens * 0.7) * day;
    return vec4f(col, dens * smoothstep(0.01, 0.16, d.y));
}
