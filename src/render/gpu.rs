//! Device setup, asset textures and meshes, and small helpers around wgpu.
use crate::art;
use crate::mesh::{self, Vertex};
use crate::project::Files;
use anyhow::{anyhow, bail, Result};
use glam::Vec2;
use image::RgbaImage;
use std::collections::HashMap;
use wgpu::*;

#[derive(Clone)]
pub struct Gpu {
    pub instance: Instance,
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}
impl Gpu {
    pub fn instance() -> Instance {
        // WGPU_BACKEND can pick a backend by hand.
        Instance::new(&InstanceDescriptor::from_env_or_default())
    }
    pub fn headless() -> Result<Gpu> {
        Self::new(Self::instance(), None)
    }
    pub fn new(instance: Instance, surface: Option<&Surface<'_>>) -> Result<Gpu> {
        let ask = |fallback| {
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::HighPerformance,
                force_fallback_adapter: fallback,
                compatible_surface: surface,
            }))
        };
        // The system's preferred device first. Some drivers show up and then fail, so the others are tried too.
        let mut all: Vec<Adapter> = ask(false).into_iter().chain(ask(true)).collect();
        all.extend(instance.enumerate_adapters(Backends::all()).into_iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s))));
        let (mut tried, mut problems) = (vec![], String::new());
        for adapter in all {
            let info = adapter.get_info();
            if tried.contains(&info) {
                continue;
            }
            match Self::open(&adapter) {
                Ok((device, queue)) => return Ok(Gpu { instance, adapter, device, queue }),
                Err(e) => problems += &format!("\n{} ({:?}): {e}", info.name, info.backend),
            }
            tried.push(info);
        }
        bail!("no usable graphics device. ThreeLua needs Vulkan, DirectX 12 or Metal; updating the graphics driver often helps.{problems}")
    }
    fn open(adapter: &Adapter) -> Result<(Device, Queue)> {
        let have = adapter.limits();
        let limits = Limits {
            max_texture_dimension_2d: have.max_texture_dimension_2d.min(16384),
            max_storage_buffer_binding_size: have.max_storage_buffer_binding_size.min(1 << 30),
            max_buffer_size: have.max_buffer_size.min(1 << 30),
            ..Limits::default()
        };
        Ok(pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("ThreeLua"),
            required_features: Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))?)
    }
    pub fn name(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?})", i.name, i.backend)
    }
    pub fn target(&self, w: u32, h: u32, format: TextureFormat) -> Texture {
        self.device.create_texture(&TextureDescriptor {
            label: Some("target"),
            size: Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
    /// Copies an 8-bit texture back to the CPU.
    pub fn read(&self, t: &Texture) -> Result<RgbaImage> {
        let (w, h) = (t.width(), t.height());
        let stride = (w * 4).next_multiple_of(256);
        let buf = self.device.create_buffer(&BufferDescriptor {
            label: Some("readback"),
            size: stride as u64 * h as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut e = self.device.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(
            t.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buf,
                layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            t.size(),
        );
        self.queue.submit([e.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device.poll(PollType::wait_indefinitely())?;
        rx.recv()??;
        let data = buf.slice(..).get_mapped_range();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in data.chunks(stride as usize) {
            out.extend_from_slice(&row[..w as usize * 4]);
        }
        let bgra = matches!(t.format().remove_srgb_suffix(), TextureFormat::Bgra8Unorm);
        for p in out.chunks_mut(4) {
            if bgra {
                p.swap(0, 2);
            }
            p[3] = 255;
        }
        RgbaImage::from_raw(w, h, out).ok_or_else(|| anyhow!("readback size mismatch"))
    }
}

/// A buffer that is replaced by a larger one when needed.
pub struct Grow {
    pub buf: Buffer,
    usage: BufferUsages,
}
impl Grow {
    pub fn new(d: &Device, usage: BufferUsages) -> Self {
        Grow { buf: Self::make(d, 4096, usage), usage }
    }
    fn make(d: &Device, size: u64, usage: BufferUsages) -> Buffer {
        d.create_buffer(&BufferDescriptor {
            label: None,
            size,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    pub fn write(&mut self, g: &Gpu, data: &[u8]) {
        if data.len() as u64 > self.buf.size() {
            self.buf = Self::make(&g.device, (data.len() as u64).next_power_of_two(), self.usage);
        }
        if !data.is_empty() {
            g.queue.write_buffer(&self.buf, 0, data);
        }
    }
}

pub struct Tex {
    pub view: TextureView,
    pub size: Vec2,
    pub alpha: bool,
}
pub struct GpuMesh {
    pub verts: Buffer,
    pub indices: Buffer,
    pub subs: Vec<GpuSub>,
    /// Distance of the furthest vertex from the centre, for Size = 1.
    pub native: glam::Vec3,
}
pub struct GpuSub {
    pub start: u32,
    pub count: u32,
    pub set: u32,
    pub textured: bool,
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
}
pub struct TexSet {
    pub bind: BindGroup,
    pub alpha: bool,
}
type SetKey = [u32; 5];

/// Textures, texture sets and meshes, loaded the first time something uses them.
pub struct Assets {
    pub tex: Vec<Tex>,
    by_path: HashMap<(String, bool), u32>,
    pub sets: Vec<TexSet>,
    by_set: HashMap<SetKey, u32>,
    pub meshes: Vec<GpuMesh>,
    by_mesh: HashMap<String, u32>,
    pub layout: BindGroupLayout,
    sampler: Sampler,
    /// Problems to show once in the output.
    pub problems: Vec<String>,
}
pub const WHITE: u32 = 0;
const FLAT_NORMAL: u32 = 1;

fn upload(g: &Gpu, img: &RgbaImage, srgb: bool) -> Tex {
    let max = g.device.limits().max_texture_dimension_2d;
    let small;
    let img = if img.width() > max || img.height() > max {
        let k = max as f32 / img.width().max(img.height()) as f32;
        let f = |v: u32| ((v as f32 * k) as u32).max(1);
        small = image::imageops::resize(img, f(img.width()), f(img.height()), image::imageops::FilterType::Triangle);
        &small
    } else {
        img
    };
    let levels = 32 - img.width().max(img.height()).leading_zeros();
    let t = g.device.create_texture(&TextureDescriptor {
        label: Some("asset"),
        size: Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm },
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[TextureFormat::Rgba8Unorm, TextureFormat::Rgba8UnormSrgb],
    });
    let mut level = img.clone();
    for m in 0..levels {
        write_level(g, &t, m, 0, level.width(), level.height(), &level);
        if m + 1 < levels {
            level = art::half(&level, srgb);
        }
    }
    Tex {
        view: t.create_view(&Default::default()),
        size: Vec2::new(img.width() as f32, img.height() as f32),
        alpha: img.pixels().any(|p| p[3] < 250),
    }
}
pub fn write_level(g: &Gpu, t: &Texture, mip: u32, layer: u32, w: u32, h: u32, data: &[u8]) {
    g.queue.write_texture(
        TexelCopyTextureInfo { texture: t, mip_level: mip, origin: Origin3d { x: 0, y: 0, z: layer }, aspect: TextureAspect::All },
        data,
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
}

impl Assets {
    pub fn new(g: &Gpu) -> Self {
        let tex = |i| BindGroupLayoutEntry {
            binding: i,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = g.device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("textures"),
            entries: &[
                tex(0),
                tex(1),
                tex(2),
                tex(3),
                tex(4),
                BindGroupLayoutEntry {
                    binding: 5,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = g.device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let px = |c: [u8; 4]| RgbaImage::from_pixel(1, 1, image::Rgba(c));
        let mut a = Assets {
            tex: vec![upload(g, &px([255; 4]), true), upload(g, &px([128, 128, 255, 255]), false)],
            by_path: HashMap::new(),
            sets: vec![],
            by_set: HashMap::new(),
            meshes: vec![],
            by_mesh: HashMap::new(),
            layout,
            sampler,
            problems: vec![],
        };
        a.set(g, [WHITE, FLAT_NORMAL, WHITE, WHITE, WHITE]);
        for q in super::scene::DETAIL {
            for s in super::scene::SHAPES {
                a.add_mesh(g, mesh::primitive_detail(s, q));
            }
        }
        a
    }
    /// Empty paths give plain white.
    pub fn image(&mut self, g: &Gpu, files: &Files, path: &str, srgb: bool) -> u32 {
        if path.is_empty() {
            return WHITE;
        }
        let key = (path.to_string(), srgb);
        if let Some(i) = self.by_path.get(&key) {
            return *i;
        }
        let img = match path.strip_prefix("threelua://") {
            Some(n) => art::builtin(n).ok_or_else(|| anyhow!("there is no built-in image called {n}")),
            None => files.read(path).and_then(|b| Ok(image::load_from_memory(&b)?.to_rgba8())),
        };
        let id = match img {
            Ok(i) if i.width() > 0 && i.height() > 0 => {
                self.tex.push(upload(g, &i, srgb));
                self.tex.len() as u32 - 1
            }
            r => {
                let why = r.err().map(|e| e.to_string()).unwrap_or("the image is empty".into());
                self.problems.push(format!("Image {path} could not be loaded: {why}"));
                self.image(g, files, "threelua://checker", srgb)
            }
        };
        self.by_path.insert(key, id);
        id
    }
    /// Texture set of colour, normal, roughness, metalness and emission.
    pub fn set(&mut self, g: &Gpu, k: SetKey) -> u32 {
        if let Some(i) = self.by_set.get(&k) {
            return *i;
        }
        let e: Vec<_> = (0..5)
            .map(|i| BindGroupEntry { binding: i as u32, resource: BindingResource::TextureView(&self.tex[k[i] as usize].view) })
            .chain([BindGroupEntry { binding: 5, resource: BindingResource::Sampler(&self.sampler) }])
            .collect();
        let bind = g.device.create_bind_group(&BindGroupDescriptor { label: None, layout: &self.layout, entries: &e });
        self.sets.push(TexSet { bind, alpha: self.tex[k[0] as usize].alpha });
        self.by_set.insert(k, self.sets.len() as u32 - 1);
        self.sets.len() as u32 - 1
    }
    pub fn color_set(&mut self, g: &Gpu, tex: u32) -> u32 {
        self.set(g, [tex, FLAT_NORMAL, WHITE, WHITE, WHITE])
    }
    pub fn surface_set(&mut self, g: &Gpu, files: &Files, maps: [&str; 5]) -> u32 {
        let c = self.image(g, files, maps[0], true);
        let n = if maps[1].is_empty() { FLAT_NORMAL } else { self.image(g, files, maps[1], false) };
        let r = self.image(g, files, maps[2], false);
        let m = self.image(g, files, maps[3], false);
        let e = self.image(g, files, maps[4], true);
        self.set(g, [c, n, r, m, e])
    }
    fn add_mesh(&mut self, g: &Gpu, m: mesh::MeshData) -> u32 {
        // An image can be used as colour and as data, which need different formats.
        let mut made: HashMap<(usize, bool), u32> = HashMap::new();
        let mut tex = |a: &mut Assets, i: Option<usize>, srgb: bool, none: u32| match i {
            Some(i) if i < m.images.len() => *made.entry((i, srgb)).or_insert_with(|| {
                a.tex.push(upload(g, &m.images[i], srgb));
                a.tex.len() as u32 - 1
            }),
            _ => none,
        };
        let mut subs = vec![];
        for s in &m.subs {
            let mr = tex(self, s.mr_tex, false, WHITE);
            let k = [
                tex(self, s.color_tex, true, WHITE),
                tex(self, s.normal_tex, false, FLAT_NORMAL),
                mr,
                mr,
                tex(self, s.emissive_tex, true, WHITE),
            ];
            let set = self.set(g, k);
            subs.push(GpuSub {
                start: s.start,
                count: s.count,
                set,
                textured: k != [WHITE, FLAT_NORMAL, WHITE, WHITE, WHITE],
                roughness: s.roughness,
                metallic: s.metallic,
            });
        }
        let make = |data: &[u8], usage| {
            let b = g.device.create_buffer(&BufferDescriptor {
                label: Some("mesh"),
                size: data.len().next_multiple_of(4) as u64,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            g.queue.write_buffer(&b, 0, data);
            b
        };
        self.meshes.push(GpuMesh {
            verts: make(bytemuck::cast_slice::<Vertex, u8>(&m.verts), BufferUsages::VERTEX),
            indices: make(bytemuck::cast_slice(&m.indices), BufferUsages::INDEX),
            subs,
            native: m.native_size,
        });
        self.meshes.len() as u32 - 1
    }
    pub fn mesh(&mut self, g: &Gpu, files: &Files, path: &str) -> u32 {
        if path.is_empty() {
            return 0;
        }
        if let Some(i) = self.by_mesh.get(path) {
            return *i;
        }
        let id = match mesh::load(files, path) {
            Ok(m) => self.add_mesh(g, m),
            Err(e) => {
                self.problems.push(format!("Mesh could not be loaded: {e:#}"));
                0
            }
        };
        self.by_mesh.insert(path.to_string(), id);
        id
    }
    /// Loads files again the next time they are needed, after they changed on disk.
    pub fn forget(&mut self) {
        self.by_path.clear();
        self.by_mesh.clear();
    }
}
