//! The renderer. One `draw` call turns the instance tree into an image on any texture:
//! a window, the editor's viewport or an offscreen picture.
//!
//! Order of work: sky cube maps, sun cascades, local shadow maps, depth and normals, ambient
//! occlusion, lit scene (MSAA, HDR), particles, bloom, sun rays, tone mapping, FXAA, UI.
pub mod gpu;
pub mod scene;
pub mod text;
pub mod ui;

use crate::art;
use crate::dom::{Dom, Id};
use crate::particles::Particles;
use crate::project::Files;
use crate::schema::P;
use crate::types::*;
use crate::ui::{canvas_size, Node, View};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4};
use gpu::{Assets, Gpu, Grow};
use scene::{Batch, Cull, Item};
use std::collections::HashMap;
use wgpu::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Quality {
    pub msaa: u32,
    pub cascades: u32,
    pub sun_map: u32,
    pub samples: u32,
    pub ao: bool,
    pub local_layers: u32,
    pub local_map: u32,
    pub material: u32,
    pub shadows: bool,
}
impl Quality {
    pub fn named(n: &str) -> Quality {
        match n {
            "Low" => Quality { msaa: 1, cascades: 3, sun_map: 1024, samples: 5, ao: false, local_layers: 6, local_map: 512, material: 256, shadows: true },
            "Medium" => Quality { msaa: 4, cascades: 3, sun_map: 2048, samples: 8, ao: true, local_layers: 12, local_map: 512, material: 512, shadows: true },
            "Ultra" => Quality { msaa: 4, cascades: 4, sun_map: 4096, samples: 24, ao: true, local_layers: 48, local_map: 1024, material: 1024, shadows: true },
            _ => Quality { msaa: 4, cascades: 4, sun_map: 2048, samples: 14, ao: true, local_layers: 24, local_map: 1024, material: 512, shadows: true },
        }
    }
    /// The preset a project asks for, minus whatever it switches off.
    pub fn of(s: &crate::project::Settings) -> Quality {
        let mut q = Quality::named(&s.quality);
        q.shadows = s.shadows;
        q.ao &= s.ambient_occlusion;
        if !s.antialiasing {
            q.msaa = 1;
        }
        q
    }
}

/// Everything needed to draw one image.
pub struct Frame<'a> {
    pub dom: &'a Dom,
    pub scene: Id,
    pub files: &'a Files,
    pub view: View,
    pub time: f64,
    pub particles: Option<&'a Particles>,
    pub nodes: &'a [Node],
    pub ui: ui::UiState,
    /// Subtree to leave out, such as the player's own body in first person.
    pub hide: Option<Id>,
    /// Editor ground grid.
    pub grid: bool,
    /// Resolution of the 3D image relative to the output. Above 1 supersamples.
    pub render_scale: f32,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub draws: u32,
    pub triangles: u64,
    pub instances: u32,
    pub lights: u32,
    pub shadow_maps: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: Mat4,
    inv_view_proj: Mat4,
    view: Mat4,
    cam: Vec4,
    light_dir: Vec4,
    light_color: Vec4,
    sun_dir: Vec4,
    moon_dir: Vec4,
    ambient: Vec4,
    fog: Vec4,
    fog2: Vec4,
    cascade_vp: [Mat4; 4],
    cascade_far: Vec4,
    cascade_texel: Vec4,
    shadow: Vec4,
    screen: Vec4,
    cluster: Vec4,
    sky_top: Vec4,
    sky_horizon: Vec4,
    sky_ground: Vec4,
    sky_a: Vec4,
    sky_b: Vec4,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Post {
    a: Vec4,
    b: Vec4,
    tint: Vec4,
    sun: Vec4,
    c: Vec4,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Face {
    right: Vec4,
    up: Vec4,
    fwd: Vec4,
    param: Vec4,
}

const HDR: TextureFormat = TextureFormat::Rgba16Float;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const NORMAL: TextureFormat = TextureFormat::Rgba8Unorm;
const ENV: u32 = 128;
const ENV_MIPS: u32 = 6;
const BLOOM: usize = 7;
const SLOT: u64 = 256;
const CLUSTERS: [u32; 3] = [16, 9, 24];
const MAX_LIGHTS: usize = 512;

struct Targets {
    size: (u32, u32),
    msaa: Option<TextureView>,
    msaa_depth: TextureView,
    hdr: TextureView,
    normal: TextureView,
    depth: TextureView,
    ao: [TextureView; 2],
    bloom: Vec<(TextureView, u32, u32)>,
    rays: TextureView,
    ldr: TextureView,
}
struct Pipes {
    depth: RenderPipeline,
    depth_cut: RenderPipeline,
    pre: RenderPipeline,
    pre_cut: RenderPipeline,
    opaque: RenderPipeline,
    decal: RenderPipeline,
    blend: RenderPipeline,
    grid: RenderPipeline,
    sky: RenderPipeline,
    sky_base: RenderPipeline,
    sky_env: RenderPipeline,
    sky_filter: RenderPipeline,
    particles: RenderPipeline,
    ao: RenderPipeline,
    ao_blur: RenderPipeline,
    bright: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    rays: RenderPipeline,
    compose: RenderPipeline,
    fxaa: RenderPipeline,
    ui: RenderPipeline,
}
struct Layouts {
    pass: BindGroupLayout,
    frame: BindGroupLayout,
    sky: BindGroupLayout,
    face: BindGroupLayout,
    part: BindGroupLayout,
    post: BindGroupLayout,
    src: BindGroupLayout,
    ui: BindGroupLayout,
}

pub struct Renderer {
    pub gpu: Gpu,
    pub quality: Quality,
    pub format: TextureFormat,
    /// The output is a linear HDR surface.
    pub hdr_out: bool,
    pub assets: Assets,
    pub stats: Stats,
    text: text::Text,
    glyphs: Texture,
    glyph_set: BindGroup,
    l: Layouts,
    p: Pipes,
    t: Option<Targets>,
    globals: Buffer,
    passes: Grow,
    posts: Grow,
    faces: Buffer,
    insts: Grow,
    list: Grow,
    lights: Grow,
    clusters: Grow,
    local_vp: Grow,
    sprites: Grow,
    quads: Grow,
    ui_u: Buffer,
    sun_map: TextureView,
    sun_layers: Vec<TextureView>,
    local_map: TextureView,
    local_layers: Vec<TextureView>,
    local_hash: Vec<u64>,
    mat: [TextureView; 2],
    cmp: Sampler,
    linear: Sampler,
    repeat: Sampler,
    sky_base: (TextureView, Vec<TextureView>),
    sky_src: (TextureView, Vec<TextureView>),
    env: (TextureView, Vec<Vec<TextureView>>),
    sky_key: Vec<i64>,
    sky_age: u32,
    white: TextureView,
    fallback: (Dom, Id, Id),
}

fn buf_entry(i: u32, vis: ShaderStages, ty: BufferBindingType, dynamic: bool) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: i,
        visibility: vis,
        ty: BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None },
        count: None,
    }
}
fn tex_entry(i: u32, depth: bool, dim: TextureViewDimension) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: i,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: if depth { TextureSampleType::Depth } else { TextureSampleType::Float { filterable: true } },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}
fn samp_entry(i: u32, ty: SamplerBindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry { binding: i, visibility: ShaderStages::FRAGMENT, ty: BindingType::Sampler(ty), count: None }
}
const UNI: BufferBindingType = BufferBindingType::Uniform;
const STO: BufferBindingType = BufferBindingType::Storage { read_only: true };

impl Layouts {
    fn new(d: &Device) -> Self {
        let mk = |e: &[BindGroupLayoutEntry]| d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: e });
        let (vf, fr) = (ShaderStages::VERTEX_FRAGMENT, ShaderStages::FRAGMENT);
        use TextureViewDimension::{Cube, D2Array, D2};
        let filt = SamplerBindingType::Filtering;
        Layouts {
            pass: mk(&[buf_entry(0, vf, UNI, true), buf_entry(1, vf, STO, false)]),
            frame: mk(&[
                buf_entry(0, vf, UNI, false),
                buf_entry(1, fr, STO, false),
                buf_entry(2, fr, STO, false),
                tex_entry(3, true, D2Array),
                tex_entry(4, true, D2Array),
                samp_entry(5, SamplerBindingType::Comparison),
                buf_entry(6, fr, STO, false),
                tex_entry(7, false, Cube),
                samp_entry(8, filt),
                tex_entry(9, false, D2),
                tex_entry(10, false, D2Array),
                tex_entry(11, false, D2Array),
            ]),
            sky: mk(&[buf_entry(0, vf, UNI, false), tex_entry(1, false, Cube), samp_entry(2, filt), tex_entry(3, false, D2)]),
            face: mk(&[buf_entry(0, fr, UNI, true)]),
            part: mk(&[buf_entry(0, vf, UNI, false), tex_entry(1, true, D2)]),
            post: mk(&[buf_entry(0, fr, UNI, false), buf_entry(1, fr, UNI, true), samp_entry(2, filt)]),
            src: mk(&[tex_entry(0, false, D2), tex_entry(1, false, D2), tex_entry(2, false, D2), tex_entry(3, true, D2)]),
            ui: mk(&[buf_entry(0, vf, UNI, false), tex_entry(1, true, D2)]),
        }
    }
}

const VERT: VertexBufferLayout<'static> = VertexBufferLayout {
    array_stride: 36,
    step_mode: VertexStepMode::Vertex,
    attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Unorm8x4],
};
const INDEX: VertexBufferLayout<'static> =
    VertexBufferLayout { array_stride: 4, step_mode: VertexStepMode::Instance, attributes: &vertex_attr_array![4 => Uint32] };
const SPRITE: VertexBufferLayout<'static> = VertexBufferLayout {
    array_stride: 48,
    step_mode: VertexStepMode::Instance,
    attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
};
const QUAD: VertexBufferLayout<'static> = VertexBufferLayout {
    array_stride: 128,
    step_mode: VertexStepMode::Instance,
    attributes: &vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4],
};

struct Pipe<'a> {
    module: &'a ShaderModule,
    vs: &'a str,
    fs: Option<&'a str>,
    layouts: &'a [&'a BindGroupLayout],
    buffers: &'a [VertexBufferLayout<'a>],
    format: Option<TextureFormat>,
    blend: Option<BlendState>,
    depth: Option<(CompareFunction, bool)>,
    bias: (i32, f32),
    cull: Option<Face2>,
    msaa: u32,
    strip: bool,
}
type Face2 = wgpu::Face;
impl Pipe<'_> {
    fn build(self, d: &Device) -> RenderPipeline {
        let layout = d.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: self.layouts,
            push_constant_ranges: &[],
        });
        let targets = [self.format.map(|format| ColorTargetState { format, blend: self.blend, write_mask: ColorWrites::ALL })];
        d.create_render_pipeline(&RenderPipelineDescriptor {
            label: self.fs.or(Some(self.vs)),
            layout: Some(&layout),
            vertex: VertexState {
                module: self.module,
                entry_point: Some(self.vs),
                compilation_options: Default::default(),
                buffers: self.buffers,
            },
            fragment: self.fs.map(|f| FragmentState {
                module: self.module,
                entry_point: Some(f),
                compilation_options: Default::default(),
                targets: if self.format.is_some() { &targets } else { &[] },
            }),
            primitive: PrimitiveState {
                topology: if self.strip { PrimitiveTopology::TriangleStrip } else { PrimitiveTopology::TriangleList },
                cull_mode: self.cull,
                ..Default::default()
            },
            depth_stencil: self.depth.map(|(c, w)| DepthStencilState {
                format: DEPTH,
                depth_write_enabled: w,
                depth_compare: c,
                stencil: Default::default(),
                bias: DepthBiasState { constant: self.bias.0, slope_scale: self.bias.1, clamp: 0.0 },
            }),
            multisample: MultisampleState { count: self.msaa, ..Default::default() },
            multiview: None,
            cache: None,
        })
    }
}

fn pipes(d: &Device, l: &Layouts, tex: &BindGroupLayout, q: &Quality, out: TextureFormat, hdr_out: bool) -> Pipes {
    let module = |name: &str, src: &str| {
        let common = include_str!("shaders/common.wgsl");
        d.create_shader_module(ShaderModuleDescriptor { label: Some(name), source: ShaderSource::Wgsl(format!("{common}\n{src}").into()) })
    };
    let scene_m = module("scene", include_str!("shaders/scene.wgsl"));
    let sky_m = module("sky", include_str!("shaders/sky.wgsl"));
    let post_m = module("post", include_str!("shaders/post.wgsl"));
    let part_m = module("particles", include_str!("shaders/particles.wgsl"));
    let ui_m = module("ui", include_str!("shaders/ui.wgsl"));
    let geo = [VERT, INDEX];
    let main = [&l.pass, tex, &l.frame];
    let depth_only = [&l.pass, tex];
    use CompareFunction::{GreaterEqual, LessEqual};
    let base = |vs, fs| Pipe {
        module: &scene_m,
        vs,
        fs,
        layouts: &main,
        buffers: &geo,
        format: Some(HDR),
        blend: None,
        depth: Some((GreaterEqual, true)),
        bias: (0, 0.0),
        cull: Some(Face2::Back),
        msaa: q.msaa,
        strip: false,
    };
    let full = |module, layouts, fs, format, blend| Pipe {
        module,
        vs: "vs",
        fs: Some(fs),
        layouts,
        buffers: &[],
        format: Some(format),
        blend,
        depth: None,
        bias: (0, 0.0),
        cull: None,
        msaa: 1,
        strip: false,
    };
    let premul = BlendState::PREMULTIPLIED_ALPHA_BLENDING;
    let skyl = [&l.sky, &l.face];
    let postl = [&l.post, &l.src];
    let partl = [&l.part, tex];
    let uil = [&l.ui, tex];
    let ldr = if hdr_out { HDR } else { TextureFormat::Rgba8Unorm };
    // Shadow bias pushes depth away from the light; the shader adds a normal offset.
    let shadow = Pipe { layouts: &depth_only, format: None, depth: Some((LessEqual, true)), bias: (2, 1.6), msaa: 1, ..base("vs_depth", None) };
    let up = BlendState {
        color: BlendComponent { src_factor: BlendFactor::SrcAlpha, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
        alpha: BlendComponent::REPLACE,
    };
    std::thread::scope(|s| {
        // Compiling is the slow part of start-up and the driver can do several at once.
        macro_rules! go {
            ($($n:ident: $e:expr),* $(,)?) => {{
                $(let $n = s.spawn(move || $e.build(d));)*
                Pipes { $($n: $n.join().expect("pipeline")),* }
            }};
        }
        let (base, full) = (&base, &full);
        let (sky_m, post_m, part_m, ui_m) = (&sky_m, &post_m, &part_m, &ui_m);
        let (depth_only, skyl, postl, partl, uil) = (&depth_only, &skyl, &postl, &partl, &uil);
        go! {
            depth: shadow,
            depth_cut: Pipe { layouts: depth_only, format: None, depth: Some((LessEqual, true)), bias: (2, 1.6), msaa: 1, cull: None, ..base("vs_cut", Some("fs_cut_shadow")) },
            pre: Pipe { layouts: depth_only, format: Some(NORMAL), msaa: 1, ..base("vs", Some("fs_prepass")) },
            pre_cut: Pipe { layouts: depth_only, format: Some(NORMAL), msaa: 1, cull: None, ..base("vs_cut", Some("fs_cut_prepass")) },
            opaque: base("vs", Some("fs_opaque")),
            decal: Pipe { blend: Some(premul), depth: Some((GreaterEqual, false)), bias: (16, 1.5), ..base("vs", Some("fs_decal")) },
            blend: Pipe { blend: Some(premul), depth: Some((GreaterEqual, false)), ..base("vs", Some("fs_blend")) },
            grid: Pipe { buffers: &[], blend: Some(premul), depth: Some((GreaterEqual, false)), cull: None, strip: true, ..base("vs_grid", Some("fs_grid")) },
            sky: Pipe { depth: Some((GreaterEqual, false)), msaa: q.msaa, ..full(sky_m, skyl, "fs_sky", HDR, None) },
            sky_base: full(sky_m, skyl, "fs_base", HDR, None),
            sky_env: full(sky_m, skyl, "fs_env", HDR, None),
            sky_filter: full(sky_m, skyl, "fs_filter", HDR, None),
            particles: Pipe { buffers: &[SPRITE], strip: true, ..full(part_m, partl, "fs", HDR, Some(premul)) },
            ao: full(post_m, postl, "fs_ao", HDR, None),
            ao_blur: full(post_m, postl, "fs_ao_blur", HDR, None),
            bright: full(post_m, postl, "fs_bright", HDR, None),
            down: full(post_m, postl, "fs_down", HDR, None),
            up: full(post_m, postl, "fs_up", HDR, Some(up)),
            rays: full(post_m, postl, "fs_rays", HDR, None),
            compose: full(post_m, postl, "fs_compose", ldr, None),
            fxaa: full(post_m, postl, "fs_fxaa", out, None),
            ui: Pipe { buffers: &[QUAD], strip: true, ..full(ui_m, uil, "fs", out, Some(premul)) },
        }
    })
}

fn cube(d: &Device, size: u32, mips: u32) -> (TextureView, Vec<Vec<TextureView>>) {
    let t = d.create_texture(&TextureDescriptor {
        label: Some("sky"),
        size: Extent3d { width: size, height: size, depth_or_array_layers: 6 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: HDR,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let faces = (0..mips)
        .map(|m| {
            (0..6)
                .map(|f| {
                    t.create_view(&TextureViewDescriptor {
                        dimension: Some(TextureViewDimension::D2),
                        base_mip_level: m,
                        mip_level_count: Some(1),
                        base_array_layer: f,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect()
        })
        .collect();
    (t.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..Default::default() }), faces)
}
fn shadow_array(d: &Device, size: u32, layers: u32) -> (TextureView, Vec<TextureView>) {
    let t = d.create_texture(&TextureDescriptor {
        label: Some("shadows"),
        size: Extent3d { width: size, height: size, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: DEPTH,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let v = (0..layers)
        .map(|i| {
            t.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: i,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    (t.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() }), v)
}
fn faces_buffer(g: &Gpu) -> Buffer {
    // Cube face orientation as defined by WebGPU, with v pointing down in the texture.
    let dirs = [
        (Vec3::NEG_Z, Vec3::Y, Vec3::X),
        (Vec3::Z, Vec3::Y, Vec3::NEG_X),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        (Vec3::X, Vec3::Z, Vec3::NEG_Y),
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z),
    ];
    let b = g.device.create_buffer(&BufferDescriptor {
        label: Some("faces"),
        size: SLOT * 6 * ENV_MIPS as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for m in 0..ENV_MIPS {
        for (i, (r, u, f)) in dirs.iter().enumerate() {
            let diffuse = m + 1 == ENV_MIPS;
            let face = Face {
                right: r.extend(0.0),
                up: u.extend(0.0),
                fwd: f.extend(0.0),
                param: Vec4::new(m as f32 / 4.0, if diffuse { 1.0 } else { 0.0 }, 0.0, 0.0),
            };
            g.queue.write_buffer(&b, SLOT * (m as u64 * 6 + i as u64), bytes_of(&face));
        }
    }
    b
}
fn material_arrays(g: &Gpu, size: u32) -> [TextureView; 2] {
    let m = art::material_textures(size);
    let mips = m[0].color.len() as u32;
    let make = |srgb: bool| {
        let t = g.device.create_texture(&TextureDescriptor {
            label: Some("materials"),
            size: Extent3d { width: size, height: size, depth_or_array_layers: m.len() as u32 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm },
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (layer, x) in m.iter().enumerate() {
            for (mip, data) in if srgb { &x.color } else { &x.normal }.iter().enumerate() {
                let s = (size >> mip).max(1);
                gpu::write_level(g, &t, mip as u32, layer as u32, s, s, data);
            }
        }
        t.create_view(&TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() })
    };
    [make(true), make(false)]
}

impl Renderer {
    /// `format` is the output's. Use a non-sRGB 8-bit format, or Rgba16Float for an HDR display.
    pub fn new(g: &Gpu, quality: Quality, format: TextureFormat) -> Renderer {
        let d = &g.device;
        let hdr_out = format == HDR;
        let assets = Assets::new(g);
        let l = Layouts::new(d);
        let (p, mat) = std::thread::scope(|s| {
            let mat = s.spawn(|| material_arrays(g, quality.material));
            let p = pipes(d, &l, &assets.layout, &quality, format, hdr_out);
            (p, mat.join().expect("materials"))
        });
        let (sun_map, sun_layers) = shadow_array(d, quality.sun_map, quality.cascades);
        let (local_map, local_layers) = shadow_array(d, quality.local_map, quality.local_layers);
        let uni = |size| {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let samp = |mode, compare, aniso| {
            d.create_sampler(&SamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                mipmap_filter: FilterMode::Linear,
                compare,
                anisotropy_clamp: aniso,
                ..Default::default()
            })
        };
        let linear = samp(AddressMode::ClampToEdge, None, 1);
        let glyphs = d.create_texture(&TextureDescriptor {
            label: Some("glyphs"),
            size: Extent3d { width: text::ATLAS, height: text::ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let gv = glyphs.create_view(&Default::default());
        let white = assets.tex[0].view.clone();
        let e: Vec<_> = (0..5)
            .map(|i| BindGroupEntry { binding: i, resource: BindingResource::TextureView(if i == 0 { &gv } else { &white }) })
            .chain([BindGroupEntry { binding: 5, resource: BindingResource::Sampler(&linear) }])
            .collect();
        let glyph_set = d.create_bind_group(&BindGroupDescriptor { label: None, layout: &assets.layout, entries: &e });
        let base = cube(d, 64, 1);
        let src = cube(d, ENV, 1);
        let sto = |_: ()| Grow::new(d, BufferUsages::STORAGE);
        let mut dom = Dom::new();
        let fallback = (scene::default_of(&mut dom, "Lighting"), scene::default_of(&mut dom, "Sky"));
        Renderer {
            quality,
            format,
            hdr_out,
            stats: Stats::default(),
            text: text::Text::default(),
            glyphs,
            glyph_set,
            l,
            p,
            t: None,
            globals: uni(size_of::<Globals>() as u64),
            passes: Grow::new(d, BufferUsages::UNIFORM),
            posts: Grow::new(d, BufferUsages::UNIFORM),
            faces: faces_buffer(g),
            insts: sto(()),
            list: Grow::new(d, BufferUsages::VERTEX),
            lights: sto(()),
            clusters: sto(()),
            local_vp: sto(()),
            sprites: Grow::new(d, BufferUsages::VERTEX),
            quads: Grow::new(d, BufferUsages::VERTEX),
            ui_u: uni(16),
            sun_map,
            sun_layers,
            local_map,
            local_layers,
            local_hash: vec![0; quality.local_layers as usize],
            mat,
            cmp: samp(AddressMode::ClampToEdge, Some(CompareFunction::LessEqual), 1),
            linear,
            repeat: samp(AddressMode::Repeat, None, 8),
            sky_base: (base.0, base.1.into_iter().next().unwrap()),
            sky_src: (src.0, src.1.into_iter().next().unwrap()),
            env: cube(d, ENV, ENV_MIPS),
            sky_key: vec![],
            sky_age: 0,
            white,
            fallback: (dom, fallback.0, fallback.1),
            assets,
            gpu: g.clone(),
        }
    }

    fn targets(&mut self, w: u32, h: u32) {
        if self.t.as_ref().is_some_and(|t| t.size == (w, h)) {
            return;
        }
        let d = &self.gpu.device;
        let tex = |w: u32, h: u32, format, samples| {
            d.create_texture(&TextureDescriptor {
                label: Some("frame"),
                size: Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::RENDER_ATTACHMENT | if samples == 1 { TextureUsages::TEXTURE_BINDING } else { TextureUsages::empty() },
                view_formats: &[],
            })
            .create_view(&Default::default())
        };
        let m = self.quality.msaa;
        let (aw, ah) = if self.quality.ao { (w.div_ceil(2), h.div_ceil(2)) } else { (1, 1) };
        let mut bloom = vec![];
        let (mut bw, mut bh) = (w / 2, h / 2);
        for _ in 0..BLOOM {
            if bw < 2 || bh < 2 {
                break;
            }
            bloom.push((tex(bw, bh, HDR, 1), bw, bh));
            bw /= 2;
            bh /= 2;
        }
        if bloom.is_empty() {
            bloom.push((tex(1, 1, HDR, 1), 1, 1));
        }
        self.t = Some(Targets {
            size: (w, h),
            msaa: (m > 1).then(|| tex(w, h, HDR, m)),
            msaa_depth: tex(w, h, DEPTH, m),
            hdr: tex(w, h, HDR, 1),
            normal: tex(w, h, NORMAL, 1),
            depth: tex(w, h, DEPTH, 1),
            ao: [tex(aw, ah, HDR, 1), tex(aw, ah, HDR, 1)],
            bloom,
            rays: tex(w.div_ceil(4), h.div_ceil(4), HDR, 1),
            ldr: tex(w, h, if self.hdr_out { HDR } else { TextureFormat::Rgba8Unorm }, 1),
        });
    }

    /// Draws the frame onto `out`, which is `w` by `h` pixels.
    pub fn draw(&mut self, f: &Frame, out: &TextureView, w: u32, h: u32) {
        let g = self.gpu.clone();
        let (w, h) = (w.max(1), h.max(1));
        let max = g.device.limits().max_texture_dimension_2d as f32;
        let k = f.render_scale.clamp(0.25, 2.0).min(max / w.max(h) as f32);
        let (rw, rh) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        self.targets(rw, rh);
        self.stats = Stats::default();

        let mut sc = scene::gather(&g, &mut self.assets, f.files, f.dom, f.scene, f.view.pos, f.hide, f.particles);
        self.stats.instances = sc.insts.len() as u32;
        let (li, sky) = {
            let kids = |id: Id, class: &str| f.dom.find_class(id, class);
            let l = kids(f.scene, "Lighting");
            let s = kids(f.scene, "Sky").or(l.and_then(|l| kids(l, "Sky")));
            (
                l.and_then(|l| f.dom.get(l)).unwrap_or(self.fallback.0.get(self.fallback.1).unwrap()),
                s.and_then(|s| f.dom.get(s)).unwrap_or(self.fallback.0.get(self.fallback.2).unwrap()),
            )
        };
        let sun = scene::sun(li);
        let view_proj = f.view.view_proj;
        let inv = view_proj.inverse();
        let cam = Cull::new(&view_proj, true);

        // ---- sun cascades ----
        let shadows = self.quality.shadows && li.bool(P::GlobalShadows) && sun.light.max_element() > 0.001;
        let q = self.quality;
        let n = q.cascades as usize;
        let far = li.num(P::ShadowDistance).clamp(10.0, 2000.0);
        let mut cascade_vp = [Mat4::IDENTITY; 4];
        let (mut cascade_far, mut cascade_texel) = (Vec4::ZERO, Vec4::ONE);
        let half_v = (f.view.fov_y * 0.5).tan();
        let diag = (half_v * half_v + (half_v * rw as f32 / rh as f32).powi(2)).sqrt();
        let (sin_a, cos_a) = diag.atan().sin_cos();
        for c in 0..n {
            let t = (c + 1) as f32 / n as f32;
            // Between logarithmic and even splits.
            let d = 0.75 * (4.0 * (far / 4.0).powf(t)) + 0.25 * (far * t);
            cascade_far[c] = d;
            // Smallest sphere around the visible wedge; its size never changes, so edges do not shimmer.
            let (dist, r) = if sin_a < cos_a { (d / (2.0 * cos_a), d / (2.0 * cos_a)) } else { (d * cos_a, d * sin_a) };
            let r = r * 1.02;
            let center = f.view.pos + f.view.look * dist;
            let up = if sun.light_dir.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
            let rot = Mat4::look_to_rh(Vec3::ZERO, -sun.light_dir, up);
            let texel = 2.0 * r / q.sun_map as f32;
            let mut lc = rot.transform_point3(center);
            lc.x = (lc.x / texel).floor() * texel;
            lc.y = (lc.y / texel).floor() * texel;
            let depth = r + 600.0;
            let proj = Mat4::orthographic_rh(lc.x - r, lc.x + r, lc.y - r, lc.y + r, -lc.z - depth, -lc.z + r);
            cascade_vp[c] = proj * rot;
            cascade_texel[c] = texel;
        }

        // ---- local lights ----
        let view = {
            let up = (inv.project_point3(Vec3::new(0.0, 1.0, 0.5)) - inv.project_point3(Vec3::new(0.0, -1.0, 0.5))).normalize_or(Vec3::Y);
            Mat4::look_to_rh(f.view.pos, f.view.look, up)
        };
        sc.lamps.retain(|l| cam.sees(l.gpu.pos.truncate(), l.gpu.pos.w));
        let score = |l: &scene::Lamp| (l.gpu.pos.truncate() - f.view.pos).length() / l.gpu.pos.w;
        sc.lamps.sort_by(|a, b| score(a).total_cmp(&score(b)));
        sc.lamps.truncate(MAX_LIGHTS);
        let mut local_vp: Vec<Mat4> = vec![];
        for l in &mut sc.lamps {
            let need = if l.gpu.color.w > 0.5 { 1 } else { 6 };
            if !l.shadows || !q.shadows || local_vp.len() + need > q.local_layers as usize {
                continue;
            }
            l.gpu.extra.y = local_vp.len() as f32;
            let p = l.gpu.pos.truncate();
            let (near, far) = (0.15, l.gpu.pos.w.max(0.3));
            if need == 1 {
                let d = l.gpu.dir.truncate();
                let up = if d.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
                let fov = 2.0 * l.gpu.dir.w.acos() + 0.04;
                local_vp.push(Mat4::perspective_rh(fov, 1.0, near, far) * Mat4::look_to_rh(p, d, up));
            } else {
                // A little over 90 degrees so blurring across face borders finds data.
                let pr = Mat4::perspective_rh(91.5f32.to_radians(), 1.0, near, far);
                for (d, u) in [
                    (Vec3::X, Vec3::Y),
                    (Vec3::NEG_X, Vec3::Y),
                    (Vec3::Y, Vec3::X),
                    (Vec3::NEG_Y, Vec3::X),
                    (Vec3::Z, Vec3::Y),
                    (Vec3::NEG_Z, Vec3::Y),
                ] {
                    local_vp.push(pr * Mat4::look_to_rh(p, d, u));
                }
            }
        }
        self.stats.lights = sc.lamps.len() as u32;
        let (zs, zb) = {
            let s = CLUSTERS[2] as f32 / (600.0f32 / 0.5).log2();
            (s, -(0.5f32.log2()) * s)
        };
        let clusters = cluster(&sc.lamps, &view, half_v * rw as f32 / rh as f32, half_v, zs, zb);

        // ---- uniforms ----
        let pano = self.assets.image(&g, f.files, &sky.str(P::Image), true);
        let mode = if pano != gpu::WHITE { 2.0 } else if sky.bool(P::UseAtmosphere) { 0.0 } else { 1.0 };
        let lin = |v: Vec3| to_linear(v).extend(1.0);
        let globals = Globals {
            view_proj,
            inv_view_proj: inv,
            view,
            cam: f.view.pos.extend((f.time % 7200.0) as f32),
            light_dir: sun.light_dir.extend(if shadows { 1.0 } else { 0.0 }),
            light_color: sun.light.extend(0.0),
            sun_dir: sun.sun.extend(sun.day),
            moon_dir: sun.moon.extend(0.0),
            ambient: (to_linear(li.vec3(P::Ambient)) * li.num(P::AmbientBrightness).max(0.0) * 1.05)
                .extend(if q.ao { li.num(P::AmbientOcclusion).clamp(0.0, 1.0) } else { 0.0 }),
            fog: to_linear(li.vec3(P::FogColor)).extend(li.num(P::FogDensity).max(0.0)),
            fog2: Vec4::new(li.num(P::FogHeight), li.num(P::FogHeightFalloff).max(0.0), 0.0, 0.0),
            cascade_vp,
            cascade_far,
            cascade_texel,
            shadow: Vec4::new(li.num(P::ShadowSoftness).clamp(0.0, 10.0), q.sun_map as f32, n as f32, q.local_map as f32),
            screen: Vec4::new(rw as f32, rh as f32, 1.0 / rw as f32, 1.0 / rh as f32),
            cluster: Vec4::new(zs, zb, sc.lamps.len() as f32, q.samples as f32),
            sky_top: lin(sky.vec3(P::SkyTopColor)),
            sky_horizon: lin(sky.vec3(P::SkyHorizonColor)),
            sky_ground: lin(sky.vec3(P::GroundColor)),
            sky_a: Vec4::new(mode, sky.num(P::CloudCover).clamp(0.0, 1.0), sky.num(P::CloudSpeed), sky.num(P::StarBrightness)),
            sky_b: Vec4::new(sky.num(P::SunSize).max(0.0), sky.num(P::MoonSize).max(0.01), 0.0, 0.0),
        };
        g.queue.write_buffer(&self.globals, 0, bytes_of(&globals));
        self.insts.write(&g, cast_slice(&sc.insts));
        let lamps: Vec<_> = sc.lamps.iter().map(|l| l.gpu).collect();
        self.lights.write(&g, cast_slice(&lamps));
        self.clusters.write(&g, cast_slice(&clusters));
        self.local_vp.write(&g, cast_slice(&local_vp));
        self.sprites.write(&g, cast_slice(&sc.sprites));

        // ---- draw lists ----
        let mut list: Vec<u32> = vec![];
        let mut pass_vp: Vec<Mat4> = vec![view_proj];
        let solid = scene::batch(&sc.opaque, &mut list, |i| cam.sees(i.center, i.radius));
        let decals = scene::batch(&sc.decals, &mut list, |i| cam.sees(i.center, i.radius));
        let blend = scene::batch(&sc.blend, &mut list, |i| cam.sees(i.center, i.radius));
        let casters: Vec<Item> = sc.opaque.iter().chain(&sc.blend).filter(|i| i.cast).copied().collect();
        struct Shadow {
            pass: usize,
            batches: Vec<Batch>,
            sun: bool,
            layer: usize,
        }
        let mut maps: Vec<Shadow> = vec![];
        if shadows {
            for (c, vp) in cascade_vp.iter().enumerate().take(n) {
                let cull = Cull::new(vp, false);
                // Things smaller than a shadow texel cannot leave a mark.
                let min = cascade_texel[c] * 0.7;
                let b = scene::batch(&casters, &mut list, |i| i.radius > min && cull.sees(i.center, i.radius));
                pass_vp.push(*vp);
                maps.push(Shadow { pass: pass_vp.len() - 1, batches: b, sun: true, layer: c });
            }
        }
        for (layer, vp) in local_vp.iter().enumerate() {
            let cull = Cull::new(vp, false);
            let start = list.len();
            let b = scene::batch(&casters, &mut list, |i| cull.sees(i.center, i.radius));
            // A shadow map whose light and casters have not moved is still valid.
            let mut hash = 0xcbf29ce484222325u64;
            let mut eat = |b: &[u8]| {
                for c in b.chunks(8) {
                    let mut v = [0u8; 8];
                    v[..c.len()].copy_from_slice(c);
                    hash = (hash ^ u64::from_le_bytes(v)).wrapping_mul(0x100000001b3).rotate_left(23);
                }
            };
            eat(bytes_of(vp));
            for i in &list[start..] {
                eat(cast_slice(&sc.insts[*i as usize].rows));
            }
            for x in &b {
                eat(&(((x.mesh as u64) << 40) | ((x.set as u64) << 20) | x.count as u64).to_le_bytes());
            }
            if self.local_hash[layer] == hash {
                list.truncate(start);
                continue;
            }
            self.local_hash[layer] = hash;
            pass_vp.push(*vp);
            maps.push(Shadow { pass: pass_vp.len() - 1, batches: b, sun: false, layer });
        }
        self.stats.shadow_maps = maps.len() as u32;
        self.list.write(&g, cast_slice(&list));
        let mut slots = vec![0u8; pass_vp.len() * SLOT as usize];
        for (i, m) in pass_vp.iter().enumerate() {
            slots[i * SLOT as usize..][..64].copy_from_slice(bytes_of(m));
        }
        self.passes.write(&g, &slots);

        // ---- post settings ----
        let t = self.t.as_ref().unwrap();
        let sun_clip = view_proj * (f.view.pos + sun.sun * 1000.0).extend(1.0);
        let sun_uv = Vec2::new(sun_clip.x / sun_clip.w * 0.5 + 0.5, 0.5 - sun_clip.y / sun_clip.w * 0.5);
        let rays = li.num(P::SunRays).clamp(0.0, 1.0);
        let edge = ((sun_uv - 0.5).abs().max_element() - 0.5).max(0.0);
        let sun_vis = if sun_clip.w > 0.0 && rays > 0.0 && mode < 1.5 { (1.0 - edge * 2.5).clamp(0.0, 1.0) * sun.day } else { 0.0 };
        let tone = ["ACES", "AgX", "Reinhard", "None"].iter().position(|t| *t == li.en(P::Tonemap)).unwrap_or(0);
        let size = li.num(P::BloomSize).clamp(0.0, 1.0);
        let base = Post {
            a: Vec4::new(li.num(P::Exposure).exp2(), tone as f32, li.num(P::BloomIntensity).max(0.0) * 0.55, li.num(P::BloomThreshold).max(0.0)),
            b: Vec4::new(li.num(P::Saturation), li.num(P::Contrast), li.num(P::Vignette).clamp(0.0, 1.0), rays),
            tint: to_linear(li.vec3(P::Tint)).extend(1.0),
            sun: Vec4::new(sun_uv.x, sun_uv.y, sun_vis, if self.hdr_out { 1.0 } else { 0.0 }),
            c: Vec4::ZERO,
        };
        let mut posts: Vec<Post> = vec![];
        let mut post = |w: u32, h: u32, z: f32| {
            posts.push(Post { c: Vec4::new(1.0 / w as f32, 1.0 / h as f32, z, 0.0), ..base });
            (posts.len() as u32 - 1) * SLOT as u32
        };
        let (aw, ah) = (rw.div_ceil(2), rh.div_ceil(2));
        let po_ao = post(aw, ah, 0.0);
        let po_bright = post(rw, rh, 0.0);
        let po_down: Vec<u32> = t.bloom.iter().map(|b| post(b.1, b.2, 0.0)).collect();
        let po_up: Vec<u32> = t.bloom.iter().map(|b| post(b.1, b.2, 0.25 + 0.6 * size)).collect();
        let po_final = post(rw, rh, 0.0);
        let mut slots = vec![0u8; posts.len() * SLOT as usize];
        for (i, p) in posts.iter().enumerate() {
            slots[i * SLOT as usize..][..size_of::<Post>()].copy_from_slice(bytes_of(p));
        }
        self.posts.write(&g, &slots);

        // ---- bind groups ----
        use BindingResource::{Sampler as S, TextureView as V};
        let pass_g = group(&g.device, &self.l.pass,
            vec![
                BindingResource::Buffer(BufferBinding { buffer: &self.passes.buf, offset: 0, size: BufferSize::new(64) }),
                self.insts.buf.as_entire_binding(),
            ],
        );
        let t = self.t.as_ref().unwrap();
        let ao_view = if q.ao { &t.ao[1] } else { &self.white };
        let frame_g = group(&g.device, &self.l.frame,
            vec![
                self.globals.as_entire_binding(),
                self.lights.buf.as_entire_binding(),
                self.clusters.buf.as_entire_binding(),
                V(&self.sun_map),
                V(&self.local_map),
                S(&self.cmp),
                self.local_vp.buf.as_entire_binding(),
                V(&self.env.0),
                S(&self.repeat),
                V(ao_view),
                V(&self.mat[0]),
                V(&self.mat[1]),
            ],
        );
        let pano_v = &self.assets.tex[pano as usize].view;
        let sky_group = |c: &TextureView| group(&g.device, &self.l.sky, vec![self.globals.as_entire_binding(), V(c), S(&self.repeat), V(pano_v)]);
        let face_g = group(&g.device, &self.l.face,
            vec![BindingResource::Buffer(BufferBinding { buffer: &self.faces, offset: 0, size: BufferSize::new(64) })],
        );
        let post_g = group(&g.device, &self.l.post,
            vec![
                self.globals.as_entire_binding(),
                BindingResource::Buffer(BufferBinding { buffer: &self.posts.buf, offset: 0, size: BufferSize::new(size_of::<Post>() as u64) }),
                S(&self.linear),
            ],
        );
        let src = |a: &TextureView, b: &TextureView, c: &TextureView| group(&g.device, &self.l.src, vec![V(a), V(b), V(c), V(&t.depth)]);

        let mut enc = g.device.create_command_encoder(&CommandEncoderDescriptor { label: Some("frame") });

        // ---- sky ----
        let quant = |v: f32, s: f32| (v * s).round() as i64;
        let mut key = vec![pano as i64, quant(mode, 1.0)];
        for v in [sun.sun, sun.light] {
            key.extend(v.to_array().map(|x| quant(x, 250.0)));
        }
        for v in [globals.sky_top, globals.sky_horizon, globals.sky_ground, globals.sky_a] {
            key.extend(v.to_array().map(|x| quant(x, 500.0)));
        }
        self.sky_age += 1;
        let clouds_moved = globals.sky_a.y > 0.0 && globals.sky_a.z != 0.0 && self.sky_age > 240;
        if key != self.sky_key || clouds_moved {
            self.sky_key = key;
            self.sky_age = 0;
            let mut cube_pass = |views: &[TextureView], pipe: &RenderPipeline, bind: &BindGroup, mip: u32| {
                for (i, v) in views.iter().enumerate() {
                    let mut p = color_pass(&mut enc, v, None, LoadOp::Clear(Color::BLACK));
                    p.set_pipeline(pipe);
                    p.set_bind_group(0, bind, &[]);
                    p.set_bind_group(1, &face_g, &[(mip * 6 + i as u32) * SLOT as u32]);
                    p.draw(0..3, 0..1);
                }
            };
            cube_pass(&self.sky_base.1, &self.p.sky_base, &sky_group(&self.sky_src.0), 0);
            let bg = sky_group(&self.sky_base.0);
            cube_pass(&self.sky_src.1, &self.p.sky_env, &bg, 0);
            cube_pass(&self.env.1[0], &self.p.sky_env, &bg, 0);
            let bg = sky_group(&self.sky_src.0);
            for m in 1..ENV_MIPS {
                cube_pass(&self.env.1[m as usize], &self.p.sky_filter, &bg, m);
            }
        }

        let mut draws = 0u32;
        let mut tris = 0u64;
        let assets = &self.assets;
        let list_buf = &self.list.buf;
        let mut run = |p: &mut RenderPass, bs: &[Batch], pipes: [&RenderPipeline; 2], pick: fn(&Batch) -> bool, always_tex: bool| {
            p.set_vertex_buffer(1, list_buf.slice(..));
            let (mut mesh, mut set, mut last): (u32, u32, Option<*const RenderPipeline>) = (u32::MAX, u32::MAX, None);
            for b in bs {
                let pl = pipes[pick(b) as usize];
                if last != Some(pl as *const _) {
                    p.set_pipeline(pl);
                    last = Some(pl);
                }
                if b.mesh != mesh {
                    mesh = b.mesh;
                    let m = &assets.meshes[mesh as usize];
                    p.set_vertex_buffer(0, m.verts.slice(..));
                    p.set_index_buffer(m.indices.slice(..), IndexFormat::Uint32);
                }
                let want = if always_tex || b.cut { b.set } else { 0 };
                if want != set {
                    set = want;
                    p.set_bind_group(1, &assets.sets[set as usize].bind, &[]);
                }
                let s = &assets.meshes[mesh as usize].subs[b.sub as usize];
                p.draw_indexed(s.start..s.start + s.count, 0, b.first..b.first + b.count);
                draws += 1;
                tris += s.count as u64 / 3 * b.count as u64;
            }
        };

        // ---- shadows ----
        for m in &maps {
            let v = if m.sun { &self.sun_layers[m.layer] } else { &self.local_layers[m.layer] };
            let mut p = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(depth_att(v, 1.0, StoreOp::Store)),
                ..Default::default()
            });
            p.set_bind_group(0, &pass_g, &[m.pass as u32 * SLOT as u32]);
            run(&mut p, &m.batches, [&self.p.depth, &self.p.depth_cut], |b| b.cut, false);
        }

        // ---- depth and normals, then ambient occlusion ----
        {
            let mut p = color_pass(&mut enc, &t.normal, Some(depth_att(&t.depth, 0.0, StoreOp::Store)), LoadOp::Clear(Color::BLACK));
            p.set_bind_group(0, &pass_g, &[0]);
            run(&mut p, &solid, [&self.p.pre, &self.p.pre_cut], |b| b.cut, false);
        }
        let full = |enc: &mut CommandEncoder, out: &TextureView, pipe: &RenderPipeline, off: u32, src: &BindGroup, load: LoadOp<Color>| {
            let mut p = color_pass(enc, out, None, load);
            p.set_pipeline(pipe);
            p.set_bind_group(0, &post_g, &[off]);
            p.set_bind_group(1, src, &[]);
            p.draw(0..3, 0..1);
        };
        let clear = LoadOp::Clear(Color::BLACK);
        let w1 = &self.white;
        if q.ao {
            full(&mut enc, &t.ao[0], &self.p.ao, po_ao, &src(&t.normal, w1, w1), clear);
            full(&mut enc, &t.ao[1], &self.p.ao_blur, po_ao, &src(&t.ao[0], w1, w1), clear);
        }

        // ---- lit scene ----
        {
            let (target, resolve) = match &t.msaa {
                Some(m) => (m, Some(&t.hdr)),
                None => (&t.hdr, None),
            };
            let mut p = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: Operations { load: clear, store: if resolve.is_some() { StoreOp::Discard } else { StoreOp::Store } },
                })],
                depth_stencil_attachment: Some(depth_att(&t.msaa_depth, 0.0, StoreOp::Discard)),
                ..Default::default()
            });
            p.set_bind_group(0, &pass_g, &[0]);
            p.set_bind_group(2, &frame_g, &[]);
            run(&mut p, &solid, [&self.p.opaque; 2], |_| false, true);
            run(&mut p, &decals, [&self.p.decal; 2], |_| false, true);
            p.set_pipeline(&self.p.sky);
            p.set_bind_group(0, &sky_group(&self.sky_base.0), &[]);
            p.set_bind_group(1, &face_g, &[0]);
            p.draw(0..3, 0..1);
            p.set_bind_group(0, &pass_g, &[0]);
            p.set_bind_group(2, &frame_g, &[]);
            if f.grid {
                p.set_pipeline(&self.p.grid);
                p.set_bind_group(1, &assets.sets[0].bind, &[]);
                p.draw(0..4, 0..1);
            }
            run(&mut p, &blend, [&self.p.blend, &self.p.decal], |b| b.decal, true);
        }
        if !sc.sprite_runs.is_empty() {
            let bg = group(&g.device, &self.l.part, vec![self.globals.as_entire_binding(), V(&t.depth)]);
            let mut p = color_pass(&mut enc, &t.hdr, None, LoadOp::Load);
            p.set_pipeline(&self.p.particles);
            p.set_bind_group(0, &bg, &[]);
            p.set_vertex_buffer(0, self.sprites.buf.slice(..));
            let mut at = 0;
            for (set, n) in &sc.sprite_runs {
                p.set_bind_group(1, &assets.sets[*set as usize].bind, &[]);
                p.draw(0..4, at..at + n);
                at += n;
            }
        }

        // ---- bloom ----
        full(&mut enc, &t.bloom[0].0, &self.p.bright, po_bright, &src(&t.hdr, w1, w1), clear);
        for i in 1..t.bloom.len() {
            full(&mut enc, &t.bloom[i].0, &self.p.down, po_down[i - 1], &src(&t.bloom[i - 1].0, w1, w1), clear);
        }
        for i in (1..t.bloom.len()).rev() {
            full(&mut enc, &t.bloom[i - 1].0, &self.p.up, po_up[i], &src(&t.bloom[i].0, w1, w1), LoadOp::Load);
        }
        full(&mut enc, &t.rays, &self.p.rays, po_final, &src(&t.hdr, w1, w1), clear);
        full(&mut enc, &t.ldr, &self.p.compose, po_final, &src(&t.hdr, &t.bloom[0].0, &t.rays), clear);
        full(&mut enc, out, &self.p.fxaa, po_final, &src(&t.ldr, w1, w1), clear);
        self.stats.draws = draws;
        self.stats.triangles = tris;

        self.draw_ui(&mut enc, f, out, w, h);
        g.queue.submit([enc.finish()]);
    }

    fn draw_ui(&mut self, enc: &mut CommandEncoder, f: &Frame, out: &TextureView, w: u32, h: u32) {
        let g = self.gpu.clone();
        let canvas = canvas_size(Vec2::new(w as f32, h as f32));
        let k = h as f32 / 1080.0;
        // Load every image first: building quads needs their sizes.
        let mut sizes: HashMap<String, Vec2> = HashMap::new();
        for n in f.nodes {
            if let Some(i) = f.dom.get(n.id).filter(|i| i.try_get(P::ImageColor3).is_some()) {
                let p = i.str(P::Image);
                if !p.is_empty() && !sizes.contains_key(&*p) {
                    let t = self.assets.image(&g, f.files, &p, false);
                    sizes.insert(p.to_string(), self.assets.tex[t as usize].size);
                }
            }
        }
        let (mut quads, mut runs) = (vec![], vec![]);
        for _ in 0..2 {
            self.text.reset = false;
            let mut b = ui::Builder { text: &mut self.text, quads: vec![], runs: vec![], k };
            b.nodes(f.dom, f.nodes, &f.ui, &mut |p| sizes.get(p).copied().unwrap_or(Vec2::ONE));
            b.prompt(&f.ui, canvas);
            b.fps(&f.ui, canvas);
            (quads, runs) = (b.quads, b.runs);
            if !self.text.reset {
                break;
            }
        }
        if quads.is_empty() {
            return;
        }
        for (at, size, bits) in self.text.uploads.drain(..) {
            g.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &self.glyphs,
                    mip_level: 0,
                    origin: Origin3d { x: at[0], y: at[1], z: 0 },
                    aspect: TextureAspect::All,
                },
                &bits,
                TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0]), rows_per_image: None },
                Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            );
        }
        self.quads.write(&g, cast_slice(&quads));
        g.queue.write_buffer(&self.ui_u, 0, bytes_of(&Vec4::new(canvas.x, canvas.y, k, if self.hdr_out { 1.0 } else { 0.0 })));
        let sets: Vec<Option<u32>> = runs
            .iter()
            .map(|(t, _)| match t {
                Some(ui::Tex::Image(p)) => {
                    let t = self.assets.image(&g, f.files, p, false);
                    Some(self.assets.color_set(&g, t))
                }
                _ => None,
            })
            .collect();
        let t = self.t.as_ref().unwrap();
        let bg = group(&g.device, &self.l.ui, vec![self.ui_u.as_entire_binding(), BindingResource::TextureView(&t.depth)]);
        let mut p = color_pass(enc, out, None, LoadOp::Load);
        p.set_pipeline(&self.p.ui);
        p.set_bind_group(0, &bg, &[]);
        p.set_vertex_buffer(0, self.quads.buf.slice(..));
        let mut at = 0;
        for ((_, n), set) in runs.iter().zip(sets) {
            p.set_bind_group(1, set.map(|s| &self.assets.sets[s as usize].bind).unwrap_or(&self.glyph_set), &[]);
            p.draw(0..4, at..at + n);
            at += n;
        }
    }

    /// Renders to a new picture, for screenshots and tests.
    pub fn picture(&mut self, f: &Frame, w: u32, h: u32) -> anyhow::Result<image::RgbaImage> {
        let t = self.gpu.target(w, h, self.format);
        self.draw(f, &t.create_view(&Default::default()), w, h);
        self.gpu.read(&t)
    }
}

fn group(d: &Device, layout: &BindGroupLayout, r: Vec<BindingResource>) -> BindGroup {
    let entries: Vec<_> = r.into_iter().enumerate().map(|(i, resource)| BindGroupEntry { binding: i as u32, resource }).collect();
    d.create_bind_group(&BindGroupDescriptor { label: None, layout, entries: &entries })
}
fn color_pass<'a>(
    enc: &'a mut CommandEncoder,
    view: &TextureView,
    depth: Option<RenderPassDepthStencilAttachment>,
    load: LoadOp<Color>,
) -> RenderPass<'a> {
    enc.begin_render_pass(&RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations { load, store: StoreOp::Store },
        })],
        depth_stencil_attachment: depth,
        ..Default::default()
    })
}
fn depth_att(view: &TextureView, clear: f32, store: StoreOp) -> RenderPassDepthStencilAttachment<'_> {
    RenderPassDepthStencilAttachment { view, depth_ops: Some(Operations { load: LoadOp::Clear(clear), store }), stencil_ops: None }
}

/// Which lights reach which box of the view: a header per box (first index and count), then the indices.
fn cluster(lamps: &[scene::Lamp], view: &Mat4, tan_x: f32, tan_y: f32, zs: f32, zb: f32) -> Vec<u32> {
    let [cx, cy, cz] = CLUSTERS;
    let total = (cx * cy * cz) as usize;
    let mut cells: Vec<Vec<u32>> = vec![vec![]; total];
    let slice = |z: f32| ((z.max(0.1).log2() * zs + zb).clamp(0.0, cz as f32 - 1.0)) as u32;
    for (i, l) in lamps.iter().enumerate() {
        let p = view.transform_point3(l.gpu.pos.truncate());
        let (r, z) = (l.gpu.pos.w, -p.z);
        if z + r < 0.0 {
            continue;
        }
        let near = z - r;
        // Screen box around the sphere; the whole screen once the camera is inside it.
        let range = |v: f32, tan: f32, n: u32| -> (u32, u32) {
            if near <= 0.05 {
                return (0, n - 1);
            }
            let a = [(v - r) / near, (v - r) / (z + r), (v + r) / near, (v + r) / (z + r)];
            let lo = a[0].min(a[1]) / tan * 0.5 + 0.5;
            let hi = a[2].max(a[3]) / tan * 0.5 + 0.5;
            let c = |v: f32| ((v * n as f32).floor()).clamp(0.0, n as f32 - 1.0) as u32;
            (c(lo), c(hi))
        };
        let (x0, x1) = range(p.x, tan_x, cx);
        let (y0, y1) = range(-p.y, tan_y, cy);
        for zi in slice(near)..=slice(z + r) {
            for yi in y0..=y1 {
                for xi in x0..=x1 {
                    let c = &mut cells[((zi * cy + yi) * cx + xi) as usize];
                    if c.len() < 64 {
                        c.push(i as u32);
                    }
                }
            }
        }
    }
    let mut out = vec![0u32; total];
    for (i, c) in cells.iter().enumerate() {
        out[i] = ((out.len() as u32) << 8) | c.len() as u32;
        out.extend(c);
    }
    out
}
