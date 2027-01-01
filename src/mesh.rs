//! CPU-side geometry: built-in primitives and .glb/.gltf/.obj loading.
//! Every mesh is normalised to a 1x1x1 box around the origin and scaled by the part's Size.
use crate::project::{clean_path, Files};
use anyhow::{bail, Context, Result};
use glam::{Mat3, Mat4, Vec2, Vec3};
use image::RgbaImage;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub nrm: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

#[derive(Clone, Debug)]
pub struct SubMesh {
    pub start: u32,
    pub count: u32,
    pub color_tex: Option<usize>,
    pub normal_tex: Option<usize>,
    /// glTF packing: roughness in green, metalness in blue.
    pub mr_tex: Option<usize>,
    pub emissive_tex: Option<usize>,
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
}
impl SubMesh {
    fn plain(start: u32, count: u32) -> Self {
        SubMesh {
            start,
            count,
            color_tex: None,
            normal_tex: None,
            mr_tex: None,
            emissive_tex: None,
            roughness: None,
            metallic: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct MeshData {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub subs: Vec<SubMesh>,
    pub images: Vec<RgbaImage>,
    /// Size of the file's contents before normalising.
    pub native_size: Vec3,
}

impl MeshData {
    fn v(&mut self, p: Vec3, n: Vec3, uv: Vec2) -> u32 {
        self.verts.push(Vertex { pos: p.into(), nrm: n.into(), uv: uv.into(), color: [255; 4] });
        self.verts.len() as u32 - 1
    }
    fn quad(&mut self, p: [Vec3; 4], n: Vec3) {
        let uv = [Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 0.0)];
        let b = self.verts.len() as u32;
        for i in 0..4 {
            self.v(p[i], n, uv[i]);
        }
        self.indices.extend([b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    fn done(mut self) -> Self {
        if self.subs.is_empty() {
            self.subs.push(SubMesh::plain(0, self.indices.len() as u32));
        }
        self
    }
    /// Revolves a profile of (radius, y, normal) points around Y.
    fn lathe(&mut self, profile: &[(f32, f32, Vec2)], segs: u32) {
        let b = self.verts.len() as u32;
        let n = profile.len() as u32;
        for i in 0..=segs {
            let a = i as f32 / segs as f32 * TAU;
            let (s, c) = a.sin_cos();
            for (j, (r, y, nr)) in profile.iter().enumerate() {
                self.v(
                    Vec3::new(r * s, *y, r * c),
                    Vec3::new(nr.x * s, nr.y, nr.x * c).normalize_or(Vec3::Y),
                    Vec2::new(i as f32 / segs as f32, j as f32 / (n - 1) as f32),
                );
            }
        }
        for i in 0..segs {
            for j in 0..n - 1 {
                let a = b + i * n + j;
                let (c, d, e) = (a + n, a + 1, a + n + 1);
                self.indices.extend([a, d, c, c, d, e]);
            }
        }
    }
}

pub fn block() -> MeshData {
    let mut m = MeshData::default();
    for (n, r) in [
        (Vec3::NEG_Z, Vec3::NEG_X),
        (Vec3::Z, Vec3::X),
        (Vec3::NEG_X, Vec3::Z),
        (Vec3::X, Vec3::NEG_Z),
        (Vec3::Y, Vec3::X),
        (Vec3::NEG_Y, Vec3::X),
    ] {
        let u = n.cross(r);
        let c = |a: f32, b: f32| (n + r * a + u * b) * 0.5;
        m.quad([c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)], n);
    }
    m.done()
}
fn ball(q: f32) -> MeshData {
    let mut m = MeshData::default();
    let n = |v: u32| ((v as f32 * q).round() as u32).max(3);
    let k = n(24);
    let p: Vec<_> = (0..=k)
        .map(|i| {
            let (s, c) = (i as f32 / k as f32 * PI).sin_cos();
            (s * 0.5, c * 0.5, Vec2::new(s, c))
        })
        .collect();
    m.lathe(&p, n(40));
    m.done()
}
fn cylinder(q: f32) -> MeshData {
    let mut m = MeshData::default();
    let n = |v: u32| ((v as f32 * q).round() as u32).max(3);
    let (o, up, dn) = (Vec2::X, Vec2::Y, Vec2::NEG_Y);
    m.lathe(&[(0.0, 0.5, up), (0.5, 0.5, up)], n(40));
    m.lathe(&[(0.5, 0.5, o), (0.5, -0.5, o)], n(40));
    m.lathe(&[(0.5, -0.5, dn), (0.0, -0.5, dn)], n(40));
    m.done()
}
fn cone(q: f32) -> MeshData {
    let mut m = MeshData::default();
    let n = |v: u32| ((v as f32 * q).round() as u32).max(3);
    let slope = Vec2::new(1.0, 0.5).normalize();
    let p: Vec<_> = (0..=6).map(|i| i as f32 / 6.0).map(|t| (t * 0.5, 0.5 - t, slope)).collect();
    m.lathe(&p, n(40));
    m.lathe(&[(0.5, -0.5, Vec2::NEG_Y), (0.0, -0.5, Vec2::NEG_Y)], n(40));
    m.done()
}
/// Radius 0.5 and height 2 before squashing, so Size (2, 4, 2) gives perfectly round ends.
fn capsule(q: f32) -> MeshData {
    let mut m = MeshData::default();
    let n = |v: u32| ((v as f32 * q).round() as u32).max(3);
    let mut p = vec![];
    let k = n(12);
    for i in 0..=k {
        let (s, c) = (i as f32 / k as f32 * PI * 0.5).sin_cos();
        p.push((s * 0.5, 0.25 + c * 0.25, Vec2::new(s, c)));
    }
    for i in 0..=k {
        let (s, c) = (PI * 0.5 + i as f32 / k as f32 * PI * 0.5).sin_cos();
        p.push((s * 0.5, -0.25 + c * 0.25, Vec2::new(s, c)));
    }
    m.lathe(&p, n(36));
    m.done()
}
/// Lies flat; the hole points up.
fn torus(q: f32) -> MeshData {
    let mut m = MeshData::default();
    let n = |v: u32| ((v as f32 * q).round() as u32).max(3);
    let k = n(20);
    let p: Vec<_> = (0..=k)
        .map(|i| {
            let (s, c) = (i as f32 / k as f32 * TAU).sin_cos();
            (0.36 + s * 0.14, c * 0.5, Vec2::new(s, c))
        })
        .collect();
    m.lathe(&p, n(48));
    m.done()
}
/// Slope rises from the front (-Z) to the back (+Z), like Roblox's WedgePart.
pub fn wedge() -> MeshData {
    let mut m = MeshData::default();
    let h = 0.5;
    let p = |x: f32, y: f32, z: f32| Vec3::new(x * h, y * h, z * h);
    m.quad([p(1., -1., -1.), p(-1., -1., -1.), p(-1., 1., 1.), p(1., 1., 1.)], Vec3::new(0.0, 1.0, -1.0).normalize());
    m.quad([p(-1., -1., 1.), p(1., -1., 1.), p(1., 1., 1.), p(-1., 1., 1.)], Vec3::Z);
    m.quad([p(-1., -1., -1.), p(1., -1., -1.), p(1., -1., 1.), p(-1., -1., 1.)], Vec3::NEG_Y);
    for s in [-1.0f32, 1.0] {
        let n = Vec3::X * s;
        let a = m.v(p(s, -1., -1.), n, Vec2::new(0.0, 1.0));
        let b = m.v(p(s, -1., 1.), n, Vec2::new(1.0, 1.0));
        let c = m.v(p(s, 1., 1.), n, Vec2::new(1.0, 0.0));
        m.indices.extend(if s < 0.0 { [a, b, c] } else { [a, c, b] });
    }
    m.done()
}
pub fn primitive(shape: &str) -> MeshData {
    primitive_detail(shape, 1.0)
}
/// `q` scales the number of segments of round shapes.
pub fn primitive_detail(shape: &str, q: f32) -> MeshData {
    match shape {
        "Ball" => ball(q),
        "Cylinder" => cylinder(q),
        "Wedge" => wedge(),
        "Cone" => cone(q),
        "Capsule" => capsule(q),
        "Torus" => torus(q),
        _ => block(),
    }
}

fn normalise(mut m: MeshData) -> Result<MeshData> {
    if m.verts.is_empty() || m.indices.is_empty() {
        bail!("the file holds no triangles");
    }
    let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for v in &m.verts {
        lo = lo.min(v.pos.into());
        hi = hi.max(v.pos.into());
    }
    if !lo.is_finite() || !hi.is_finite() {
        bail!("the file holds invalid coordinates");
    }
    let size = (hi - lo).max(Vec3::splat(1e-4));
    let mid = (lo + hi) * 0.5;
    for v in &mut m.verts {
        v.pos = ((Vec3::from(v.pos) - mid) / size).into();
        // The inverse of the later scaling by Size, so normals come out right in the shader.
        v.nrm = (Vec3::from(v.nrm) * size).normalize_or(Vec3::Y).into();
    }
    m.native_size = size;
    Ok(m.done())
}

pub fn load(files: &Files, path: &str) -> Result<MeshData> {
    let bytes = files.read(path)?;
    let low = path.to_lowercase();
    let m = if low.ends_with(".obj") {
        load_obj(&String::from_utf8_lossy(&bytes))?
    } else if low.ends_with(".glb") || low.ends_with(".gltf") {
        load_gltf(files, path, &bytes)?
    } else {
        bail!("{path}: only .glb, .gltf and .obj meshes are supported");
    };
    normalise(m).with_context(|| path.to_string())
}

fn load_obj(src: &str) -> Result<MeshData> {
    let (mut ps, mut ns, mut ts) = (vec![], vec![], vec![]);
    let mut m = MeshData::default();
    let mut cache: HashMap<(i64, i64, i64), u32> = HashMap::new();
    for l in src.lines() {
        let mut it = l.split_whitespace();
        let Some(tag) = it.next() else { continue };
        let fl: Vec<f32> = if matches!(tag, "v" | "vn" | "vt") { it.clone().filter_map(|s| s.parse().ok()).collect() } else { vec![] };
        match tag {
            "v" if fl.len() >= 3 => ps.push(Vec3::new(fl[0], fl[1], fl[2])),
            "vn" if fl.len() >= 3 => ns.push(Vec3::new(fl[0], fl[1], fl[2])),
            "vt" if fl.len() >= 2 => ts.push(Vec2::new(fl[0], 1.0 - fl[1])),
            "f" => {
                let mut face = vec![];
                for c in it {
                    let mut k = c.split('/').map(|s| s.parse::<i64>().unwrap_or(0));
                    let idx = |i: i64, n: usize| if i < 0 { n as i64 + i } else { i - 1 };
                    let a = idx(k.next().unwrap_or(0), ps.len());
                    let t = k.next().filter(|t| *t != 0).map(|t| idx(t, ts.len())).unwrap_or(-1);
                    let n = k.next().filter(|n| *n != 0).map(|n| idx(n, ns.len())).unwrap_or(-1);
                    let p = *ps.get(a as usize).context("face uses a vertex that does not exist")?;
                    face.push((a, t, n, p));
                }
                if face.len() < 3 {
                    continue;
                }
                let flat = (face[1].3 - face[0].3).cross(face[2].3 - face[0].3).normalize_or(Vec3::Y);
                let ids: Vec<u32> = face
                    .iter()
                    .map(|(a, t, n, p)| {
                        let nrm = ns.get(*n as usize).copied();
                        let uv = ts.get(*t as usize).copied().unwrap_or_default();
                        match nrm {
                            Some(nv) => *cache.entry((*a, *t, *n)).or_insert_with(|| m.v(*p, nv, uv)),
                            None => m.v(*p, flat, uv),
                        }
                    })
                    .collect();
                for i in 1..ids.len() - 1 {
                    m.indices.extend([ids[0], ids[i], ids[i + 1]]);
                }
            }
            _ => {}
        }
    }
    Ok(m)
}

fn load_gltf(files: &Files, path: &str, bytes: &[u8]) -> Result<MeshData> {
    let g = gltf::Gltf::from_slice(bytes).context("not a valid glTF file")?;
    let dir = path.replace('\\', "/").rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
    let fetch = |uri: &str| -> Result<Vec<u8>> {
        if let Some(d) = uri.strip_prefix("data:") {
            return base64(d.split_once(',').context("bad data uri")?.1);
        }
        files.read(&clean_path(&format!("{dir}{}", uri.replace("%20", " ")))?)
    };
    let mut buffers = vec![];
    for b in g.buffers() {
        buffers.push(match b.source() {
            gltf::buffer::Source::Bin => g.blob.clone().context("glb without binary data")?,
            gltf::buffer::Source::Uri(u) => fetch(u)?,
        });
    }
    let mut m = MeshData::default();
    let mut images: HashMap<usize, Option<usize>> = HashMap::new();
    for i in g.images() {
        let data = match i.source() {
            gltf::image::Source::View { view, .. } => buffers
                .get(view.buffer().index())
                .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                .map(|b| b.to_vec()),
            gltf::image::Source::Uri { uri, .. } => fetch(uri).ok(),
        };
        let slot = data.and_then(|d| image::load_from_memory(&d).ok()).map(|im| {
            m.images.push(im.to_rgba8());
            m.images.len() - 1
        });
        images.insert(i.index(), slot);
    }
    fn visit(n: gltf::Node, parent: Mat4, f: &mut dyn FnMut(gltf::Mesh, Mat4)) {
        let t = parent * Mat4::from_cols_array_2d(&n.transform().matrix());
        if let Some(me) = n.mesh() {
            f(me, t);
        }
        for c in n.children() {
            visit(c, t, f);
        }
    }
    let scene = g.default_scene().or_else(|| g.scenes().next()).context("glTF file without a scene")?;
    let mut add = |mesh: gltf::Mesh, t: Mat4| {
        let nm = Mat3::from_mat4(t).inverse().transpose();
        let flip = t.determinant() < 0.0;
        for p in mesh.primitives() {
            if p.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let r = p.reader(|b| buffers.get(b.index()).map(|v| &v[..]));
            let Some(pos) = r.read_positions() else { continue };
            let pos: Vec<Vec3> = pos.map(|p| t.transform_point3(p.into())).collect();
            let mut idx: Vec<u32> =
                r.read_indices().map(|i| i.into_u32().collect()).unwrap_or_else(|| (0..pos.len() as u32).collect());
            idx.truncate(idx.len() / 3 * 3);
            if idx.iter().any(|i| *i as usize >= pos.len()) {
                continue;
            }
            let nrm: Vec<Vec3> = match r.read_normals() {
                Some(n) => n.map(|n| (nm * Vec3::from(n)).normalize_or(Vec3::Y)).collect(),
                None => {
                    let mut ns = vec![Vec3::ZERO; pos.len()];
                    for c in idx.chunks_exact(3) {
                        let [a, b, d] = [c[0] as usize, c[1] as usize, c[2] as usize];
                        let n = (pos[b] - pos[a]).cross(pos[d] - pos[a]);
                        ns[a] += n;
                        ns[b] += n;
                        ns[d] += n;
                    }
                    ns.iter().map(|n| n.normalize_or(Vec3::Y)).collect()
                }
            };
            let uv: Vec<[f32; 2]> = r.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_default();
            let vc: Vec<[u8; 4]> = r.read_colors(0).map(|c| c.into_rgba_u8().collect()).unwrap_or_default();
            let mat = p.material();
            let pbr = mat.pbr_metallic_roughness();
            let base = pbr.base_color_factor();
            let tex = |i: usize| images.get(&i).copied().flatten();
            let b0 = m.verts.len() as u32;
            for i in 0..pos.len() {
                let c = vc.get(i).copied().unwrap_or([255; 4]);
                let ch = |k: usize| (base[k] * c[k] as f32).clamp(0.0, 255.0) as u8;
                m.verts.push(Vertex {
                    pos: pos[i].into(),
                    nrm: nrm.get(i).copied().unwrap_or(Vec3::Y).into(),
                    uv: uv.get(i).copied().unwrap_or_default(),
                    color: [ch(0), ch(1), ch(2), ch(3)],
                });
            }
            let start = m.indices.len() as u32;
            for c in idx.chunks_exact(3) {
                let (b, d) = if flip { (c[2], c[1]) } else { (c[1], c[2]) };
                m.indices.extend([b0 + c[0], b0 + b, b0 + d]);
            }
            m.subs.push(SubMesh {
                start,
                count: idx.len() as u32,
                color_tex: pbr.base_color_texture().and_then(|t| tex(t.texture().source().index())),
                normal_tex: mat.normal_texture().and_then(|t| tex(t.texture().source().index())),
                mr_tex: pbr.metallic_roughness_texture().and_then(|t| tex(t.texture().source().index())),
                emissive_tex: mat.emissive_texture().and_then(|t| tex(t.texture().source().index())),
                roughness: Some(pbr.roughness_factor()),
                metallic: Some(pbr.metallic_factor()),
            });
        }
    };
    for n in scene.nodes() {
        visit(n, Mat4::IDENTITY, &mut add);
    }
    Ok(m)
}

fn base64(s: &str) -> Result<Vec<u8>> {
    let mut out = vec![];
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => bail!("bad base64 data"),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle must wind counter-clockwise around its outward normal.
    #[test]
    fn primitives_face_outwards() {
        for s in ["Block", "Ball", "Cylinder", "Wedge", "Cone", "Capsule", "Torus"] {
            let m = primitive(s);
            for t in m.indices.chunks_exact(3) {
                let v = |i: usize| m.verts[t[i] as usize];
                let p = |i: usize| Vec3::from(v(i).pos);
                let n = (p(1) - p(0)).cross(p(2) - p(0));
                let avg = Vec3::from(v(0).nrm) + Vec3::from(v(1).nrm) + Vec3::from(v(2).nrm);
                assert!(n.length() < 1e-5 || n.dot(avg) > 0.0, "{s} has an inside-out triangle");
            }
            assert!(m.verts.iter().all(|v| Vec3::from(v.pos).abs().max_element() <= 0.5001), "{s} fits the unit box");
        }
    }
    #[test]
    fn obj_quads() {
        let m = normalise(load_obj("v 0 0 0\nv 4 0 0\nv 4 2 0\nv 0 2 0\nf 1 2 3 4\n").unwrap()).unwrap();
        assert_eq!(m.indices.len(), 6);
        assert_eq!(m.native_size.truncate(), Vec2::new(4.0, 2.0));
        assert!(load_obj("f 1 2 3").is_err());
    }
    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
    }
}
