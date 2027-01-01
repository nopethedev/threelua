//! Every class and property in the engine, in one table. Lua, the editor's property panel,
//! save files and the generated API docs all read from here.
use crate::types::{Value as Val, *};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

macro_rules! props {
    ($($n:ident),* $(,)?) => {
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum P { $($n),* }
        pub const PROP_NAMES: &[&str] = &[$(stringify!($n)),*];
        const ALL_PROPS: &[P] = &[$(P::$n),*];
    };
}
props! {
    Name, Parent, Position, Rotation, Size, CFrame, Anchored, CanCollide, CanTouch, CanQuery, CastShadow, Color,
    Material, Transparency, Roughness, Metallic, Emissive, Velocity, AngularVelocity, Friction, Elasticity, Density,
    Locked, Shape, MeshId, TextureId, CollisionFidelity, PrimaryPart, FieldOfView, CameraType, CameraSubject,
    CameraDistance, Brightness, Enabled, Shadows, Range, Angle, Face, ClockTime, SunAngle, Ambient, AmbientBrightness,
    Exposure, GlobalShadows, ShadowDistance, ShadowSoftness, FogColor, FogDensity, FogHeight, FogHeightFalloff,
    BloomIntensity, BloomThreshold, BloomSize, AmbientOcclusion, Tonemap, Saturation, Contrast, Tint, Vignette,
    SunRays, SkyTopColor, SkyHorizonColor, GroundColor, CloudCover, CloudSpeed, StarBrightness, SunSize, MoonSize,
    Image, UseAtmosphere, StudsPerTile, ColorMap, NormalMap, RoughnessMap, MetalnessMap, EmissiveMap, Rate, Lifetime,
    Speed, SpreadAngle, Acceleration, Drag, RotSpeed, LightEmission, EmissionDirection, LockedToPart, ParticleSize,
    ParticleColor, ParticleTransparency, SoundId, Volume, Looped, Playing, PlaybackSpeed, TimePosition,
    RollOffMinDistance, RollOffMaxDistance, MaxActivationDistance, ActionText, ObjectText, KeyCode, HoldDuration,
    Part0, Part1, Axis, MotorEnabled, MotorSpeed, MotorMaxTorque, LimitsEnabled, LowerAngle, UpperAngle, Length,
    Stiffness, Damping, WalkSpeed, JumpPower, Health, MaxHealth, AutoRotate, DisplayName, Source, Value, DisplayOrder,
    StudsOffset, AlwaysOnTop, MaxDistance, AnchorPoint, BackgroundColor3, BackgroundTransparency, ZIndex, Visible,
    LayoutOrder, ClipsDescendants, Active, Text, TextColor3, TextTransparency, TextSize, TextScaled, TextWrapped,
    Font, TextXAlignment, TextYAlignment, TextStrokeColor3, TextStrokeTransparency, AutoButtonColor, PlaceholderText,
    PlaceholderColor3, ClearTextOnFocus, ImageColor3, ImageTransparency, ScaleType, TileSize, CanvasSize,
    CanvasPosition, ScrollBarThickness, CornerRadius, Thickness, ColorSequence, TransparencySequence, PaddingTop,
    PaddingBottom, PaddingLeft, PaddingRight, FillDirection, HorizontalAlignment, VerticalAlignment, SortOrder,
    Padding, CellSize, CellPadding, Scale, AspectRatio, DominantAxis, Gravity, ActiveScene, LocalPlayer, Character,
    CharacterAutoLoads, RespawnTime, RespawnLocation, CameraMinZoom, CameraMaxZoom, FallHeight, TextLineHeight,
    BorderRadius, Duration, CanvasGroupTransparency, Tracks, PivotOffset,
}
impl P {
    pub fn name(self) -> &'static str {
        PROP_NAMES[self as usize]
    }
    pub fn from_name(s: &str) -> Option<P> {
        static M: OnceLock<HashMap<&'static str, P>> = OnceLock::new();
        let m = M.get_or_init(|| {
            let mut m: HashMap<_, _> = ALL_PROPS.iter().map(|p| (p.name(), *p)).collect();
            // Roblox spellings that map onto a ThreeLua property.
            m.insert("Color3", P::Color);
            m.insert("Orientation", P::Rotation);
            m.insert("AssemblyLinearVelocity", P::Velocity);
            m.insert("AssemblyAngularVelocity", P::AngularVelocity);
            m.insert("PlaceholderTextColor3", P::PlaceholderColor3);
            m.insert("Texture", P::Image);
            m
        });
        m.get(s).copied()
    }
}

pub struct PropDef {
    pub id: P,
    pub ty: PType,
    pub default: Val,
    pub category: &'static str,
    pub doc: &'static str,
}
impl PropDef {
    /// Suggested slider range for numeric editors.
    pub fn range(&self) -> Option<(f64, f64)> {
        use P::*;
        Some(match self.id {
            Transparency | Roughness | Metallic | BackgroundTransparency | TextTransparency | ImageTransparency
            | TextStrokeTransparency | CloudCover | LightEmission | AmbientOcclusion | Vignette | SunRays | Volume
            | Elasticity => (0.0, 1.0),
            ClockTime => (0.0, 24.0),
            FieldOfView => (10.0, 120.0),
            Angle => (1.0, 170.0),
            Saturation | Contrast => (-1.0, 1.0),
            Exposure => (-4.0, 4.0),
            _ => return None,
        })
    }
}

pub struct ClassDef {
    pub name: &'static str,
    pub base: &'static str,
    pub doc: &'static str,
    pub creatable: bool,
    /// Inherited properties first, then own.
    pub props: Vec<Arc<PropDef>>,
    pub own: usize,
    /// Every ancestor class including itself.
    pub lineage: Vec<&'static str>,
    slots: Vec<u8>,
}
impl ClassDef {
    pub fn slot(&self, p: P) -> Option<usize> {
        match self.slots.get(p as usize) {
            Some(&s) if s != 255 => Some(s as usize),
            _ => None,
        }
    }
    pub fn prop(&self, p: P) -> Option<&PropDef> {
        self.slot(p).map(|s| &*self.props[s])
    }
    pub fn is_a(&self, c: &str) -> bool {
        self.lineage.iter().any(|l| *l == c)
    }
}

pub struct Schema {
    pub classes: Vec<ClassDef>,
    index: HashMap<&'static str, usize>,
}
impl Schema {
    pub fn get(&self, n: &str) -> Option<&ClassDef> {
        self.index.get(n).map(|i| &self.classes[*i])
    }
}
pub fn schema() -> &'static Schema {
    static S: OnceLock<Schema> = OnceLock::new();
    S.get_or_init(build)
}
pub fn class(n: &str) -> Option<&'static ClassDef> {
    schema().get(n)
}

type Def = (P, PType, Val, &'static str, &'static str);

struct B(Schema);
impl B {
    fn class(&mut self, name: &'static str, base: &'static str, creatable: bool, doc: &'static str, own: Vec<Def>) {
        let (mut props, mut lineage) = match self.0.get(base) {
            Some(b) => (b.props.clone(), b.lineage.clone()),
            None => (vec![], vec![]),
        };
        lineage.push(name);
        let n = own.len();
        for (id, ty, default, category, doc) in own {
            let d = Arc::new(PropDef { id, ty, default, category, doc });
            // A class may redeclare an inherited property to change its default.
            if let Some(e) = props.iter_mut().find(|p: &&mut Arc<PropDef>| p.id == id) {
                *e = d;
            } else {
                props.push(d);
            }
        }
        let mut slots = vec![255u8; PROP_NAMES.len()];
        for (i, p) in props.iter().enumerate() {
            slots[p.id as usize] = i as u8;
        }
        self.0.index.insert(name, self.0.classes.len());
        self.0.classes.push(ClassDef { name, base, doc, creatable, props, own: n, lineage, slots });
    }
}

fn build() -> Schema {
    use PType::{Bool, ColorSeq, NumSeq, OptNum, Range as RangeT, Ref, Str, UDim2 as UD2};
    use P::*;
    let b = Val::Bool;
    let n = Val::Num;
    let s = Val::str;
    let v3 = |x: f32, y: f32, z: f32| Val::Vec3(Vec3::new(x, y, z));
    let v2 = |x: f32, y: f32| Val::Vec2(Vec2::new(x, y));
    let c = |r: u8, g: u8, bl: u8| Val::Color(rgb(r, g, bl));
    let e = |t: &str, i: &str| Val::Enum(EnumVal::of(t, i));
    let et = |t: &str| PType::Enum(enum_type(t).unwrap());
    let u2 = |a, b, c, d| Val::UDim2(crate::types::UDim2::new(a, b, c, d));
    let ud = |a, b| Val::UDim(crate::types::UDim::new(a, b));
    let none = || Val::Ref(None);
    let (num, v3t, v2t, col, udt) = (PType::Num, PType::Vec3, PType::Vec2, PType::Color, PType::UDim);

    let mut x = B(Schema { classes: vec![], index: HashMap::new() });
    x.class("Instance", "", false, "Base of everything in the tree. `Name`, `Parent` and `ClassName` exist on every object.", vec![]);
    x.class("DataModel", "Instance", false, "The root of the running game, available in Lua as `game`.", vec![]);
    x.class("Scenes", "Instance", false, "Holds every scene of the project. Reach objects by path: `Scenes.Scene1.Lamp.Light.Brightness = 3`.", vec![
        (ActiveScene, Ref, none(), "Behavior", "The scene that is running right now (read only; use `Scenes:Load`)."),
    ]);
    x.class("Scene", "Instance", true, "One level, menu or world. Only the active scene is simulated and drawn. Also available to its scripts as `workspace`.", vec![
        (Gravity, num, n(196.2), "Physics", "Downward acceleration in studs per second squared."),
        (FallHeight, num, n(-200.0), "Physics", "Unanchored parts below this height are destroyed and characters die."),
    ]);
    x.class("Storage", "Instance", false, "Holds prefabs and modules. Nothing in here is drawn, simulated or run until you `:Clone()` it into a scene.", vec![]);
    x.class("Global", "Instance", false, "Scripts in here run once when the game starts and keep running while scenes change.", vec![]);
    x.class("Players", "Instance", false, "Player service. ThreeLua is single-player for now, so there is one `LocalPlayer`.", vec![
        (LocalPlayer, Ref, none(), "Behavior", "The player on this machine."),
        (CharacterAutoLoads, Bool, b(true), "Behavior", "Spawn a character automatically in scenes that contain a SpawnLocation."),
        (RespawnTime, num, n(3.0), "Behavior", "Seconds between a character dying and respawning."),
    ]);
    x.class("Player", "Instance", false, "The local player.", vec![
        (DisplayName, Str, s("Player"), "Data", "Name shown to other systems."),
        (Character, Ref, none(), "Behavior", "The player's character model, or nil."),
        (CameraMinZoom, num, n(0.5), "Camera", "Closest the Custom camera can zoom."),
        (CameraMaxZoom, num, n(60.0), "Camera", "Furthest the Custom camera can zoom."),
    ]);
    x.class("Folder", "Instance", true, "Groups objects to keep the tree tidy.", vec![]);
    x.class("Model", "Instance", true, "A group of parts that can be moved together with `:PivotTo` and `:MoveTo`.", vec![
        (PrimaryPart, Ref, none(), "Data", "Part that acts as the model's pivot."),
    ]);
    x.class("BasePart", "Instance", false, "Shared behaviour of every 3D object with physics.", vec![
        (Position, v3t, v3(0.0, 0.0, 0.0), "Transform", "World position of the centre, in studs."),
        (Rotation, v3t, v3(0.0, 0.0, 0.0), "Transform", "Rotation in degrees (`Orientation` is an alias)."),
        (Size, v3t, v3(4.0, 1.0, 2.0), "Transform", "Size in studs."),
        (PivotOffset, v3t, v3(0.0, 0.0, 0.0), "Transform", "Point it turns around in the editor and in animations, measured from its centre. Put it on the hinge of a door."),
        (Color, col, c(163, 162, 165), "Appearance", "Base colour (`Color3` is an alias)."),
        (Material, et("Material"), e("Material", "Plastic"), "Appearance", "Surface material. Sets the texture and the automatic roughness and metallic values."),
        (Transparency, num, n(0.0), "Appearance", "0 is solid, 1 is invisible."),
        (Roughness, OptNum, Val::Nil, "Appearance", "0 is mirror smooth, 1 is fully rough. nil uses the material's own value."),
        (Metallic, OptNum, Val::Nil, "Appearance", "0 is non-metal, 1 is metal. nil uses the material's own value."),
        (Emissive, num, n(0.0), "Appearance", "Light given off by the surface in its own colour. Values above 1 bloom."),
        (CastShadow, Bool, b(true), "Appearance", "Whether the part casts shadows."),
        (Anchored, Bool, b(false), "Physics", "Anchored parts never move on their own."),
        (CanCollide, Bool, b(true), "Physics", "Whether other objects bump into it."),
        (CanTouch, Bool, b(true), "Physics", "Whether it fires `Touched` and `TouchEnded`."),
        (CanQuery, Bool, b(true), "Physics", "Whether raycasts can hit it."),
        (Velocity, v3t, v3(0.0, 0.0, 0.0), "Physics", "Linear velocity (`AssemblyLinearVelocity` is an alias)."),
        (AngularVelocity, v3t, v3(0.0, 0.0, 0.0), "Physics", "Angular velocity in radians per second."),
        (Friction, num, n(0.5), "Physics", "Surface friction."),
        (Elasticity, num, n(0.2), "Physics", "Bounciness, 0 to 1."),
        (Density, num, n(0.7), "Physics", "Mass per cubic stud."),
        (Locked, Bool, b(false), "Behavior", "Locked parts cannot be clicked in the editor viewport."),
    ]);
    x.class("Part", "BasePart", true, "A primitive 3D shape.", vec![
        (Shape, et("PartType"), e("PartType", "Block"), "Appearance", "Block, Ball, Cylinder, Wedge, Cone, Capsule or Torus."),
    ]);
    x.class("SpawnLocation", "BasePart", true, "Where the player's character appears. A scene without one spawns no character.", vec![
        (Size, v3t, v3(8.0, 0.5, 8.0), "Transform", "Size in studs."),
        (Anchored, Bool, b(true), "Physics", "Anchored parts never move on their own."),
    ]);
    x.class("MeshPart", "BasePart", true, "A 3D model loaded from a .glb, .gltf or .obj file in the project's assets folder.", vec![
        (MeshId, Str, s(""), "Appearance", "Path such as `assets/tree.glb`. The mesh is fitted to `Size`."),
        (TextureId, Str, s(""), "Appearance", "Optional image that replaces the mesh's own texture."),
        (CollisionFidelity, et("CollisionFidelity"), e("CollisionFidelity", "Hull"), "Physics", "Hull is fast, Box is fastest, Precise follows the triangles (anchored only)."),
    ]);
    x.class("Attachment", "Instance", true, "A point on a part. Lights, sounds and particle emitters can live in it.", vec![
        (Position, v3t, v3(0.0, 0.0, 0.0), "Transform", "Offset from the parent part."),
        (Rotation, v3t, v3(0.0, 0.0, 0.0), "Transform", "Rotation relative to the parent part, in degrees."),
    ]);
    x.class("Camera", "Instance", true, "The point of view. Each scene uses its first Camera; `workspace.CurrentCamera` returns it.", vec![
        (Position, v3t, v3(0.0, 12.0, 28.0), "Transform", "World position."),
        (Rotation, v3t, v3(-18.0, 0.0, 0.0), "Transform", "Rotation in degrees. The camera looks along its -Z axis."),
        (FieldOfView, num, n(70.0), "Camera", "Vertical field of view in degrees."),
        (CameraType, et("CameraType"), e("CameraType", "Custom"), "Camera", "Custom orbits the character, Follow trails it, Fixed and Scriptable leave the camera to you."),
        (CameraSubject, Ref, none(), "Camera", "Part, Model or Humanoid the Custom camera follows."),
        (CameraDistance, num, n(16.0), "Camera", "Distance kept by Custom and Follow cameras."),
    ]);
    x.class("Light", "Instance", false, "Shared by all local lights.", vec![
        (Brightness, num, n(2.0), "Light", "Strength of the light."),
        (Color, col, c(255, 244, 229), "Light", "Light colour."),
        (Range, num, n(20.0), "Light", "Distance in studs at which the light reaches zero."),
        (Enabled, Bool, b(true), "Light", "Turns the light on or off."),
        (Shadows, Bool, b(false), "Light", "Real-time shadows. Point lights cost six shadow maps each."),
    ]);
    x.class("PointLight", "Light", true, "Shines in every direction from its parent part.", vec![]);
    x.class("SpotLight", "Light", true, "Shines in a cone from one face of its parent part.", vec![
        (Angle, num, n(60.0), "Light", "Full cone angle in degrees."),
        (Face, et("NormalId"), e("NormalId", "Bottom"), "Light", "The face it points out of."),
    ]);
    x.class("Lighting", "Instance", true, "Sun, fog, ambient light and post-processing of one scene. Inside scripts `Lighting` is the active scene's.", vec![
        (ClockTime, num, n(14.0), "Sun", "Hour of the day, 0 to 24. Night shows the moon and stars."),
        (SunAngle, num, n(35.0), "Sun", "Compass direction of the sun's path, in degrees."),
        (Brightness, num, n(3.0), "Sun", "Strength of sunlight."),
        (Color, col, c(255, 255, 255), "Sun", "Tint multiplied onto sun and moon light."),
        (GlobalShadows, Bool, b(true), "Sun", "Cascaded shadows from the sun or moon."),
        (ShadowDistance, num, n(220.0), "Sun", "How far from the camera sun shadows reach."),
        (ShadowSoftness, num, n(1.0), "Sun", "Blur radius of shadow edges."),
        (Ambient, col, c(255, 255, 255), "Ambient", "Tint of light coming from the sky."),
        (AmbientBrightness, num, n(1.0), "Ambient", "Strength of light coming from the sky."),
        (AmbientOcclusion, num, n(0.8), "Ambient", "Darkening in corners and creases, 0 to 1."),
        (FogColor, col, c(190, 208, 228), "Fog", "Fog colour, blended with the sky."),
        (FogDensity, num, n(0.0015), "Fog", "Fog thickness per stud. 0 turns fog off."),
        (FogHeight, num, n(0.0), "Fog", "Height at which fog starts to thin out."),
        (FogHeightFalloff, num, n(0.01), "Fog", "How quickly fog thins with height."),
        (Exposure, num, n(0.0), "Post", "Exposure in stops. +1 is twice as bright."),
        (Tonemap, et("Tonemap"), e("Tonemap", "ACES"), "Post", "Curve that maps HDR light to the screen."),
        (BloomIntensity, num, n(0.5), "Post", "Glow around bright things."),
        (BloomThreshold, num, n(1.2), "Post", "HDR brightness at which bloom starts."),
        (BloomSize, num, n(0.7), "Post", "Spread of the glow, 0 to 1."),
        (SunRays, num, n(0.25), "Post", "Light shafts around the sun, 0 to 1."),
        (Saturation, num, n(0.05), "Post", "-1 is greyscale, 0 is neutral."),
        (Contrast, num, n(0.05), "Post", "0 is neutral."),
        (Tint, col, c(255, 255, 255), "Post", "Colour multiplied over the final image."),
        (Vignette, num, n(0.15), "Post", "Darkening at the screen edges."),
    ]);
    x.class("Sky", "Instance", true, "Customises the sky of its scene. Put it in the scene or in its Lighting object.", vec![
        (UseAtmosphere, Bool, b(true), "Sky", "Simulated atmosphere. When off, the two sky colours are used as a gradient."),
        (Image, Str, s(""), "Sky", "Optional equirectangular panorama that replaces the sky."),
        (SkyTopColor, col, c(64, 120, 200), "Sky", "Gradient colour overhead."),
        (SkyHorizonColor, col, c(200, 220, 240), "Sky", "Gradient colour at the horizon."),
        (GroundColor, col, c(90, 88, 84), "Sky", "Colour below the horizon."),
        (CloudCover, num, n(0.45), "Sky", "Amount of cloud, 0 to 1."),
        (CloudSpeed, num, n(1.0), "Sky", "Speed of cloud movement."),
        (StarBrightness, num, n(1.0), "Sky", "Brightness of the stars at night."),
        (SunSize, num, n(1.0), "Sky", "Size of the sun disc."),
        (MoonSize, num, n(1.0), "Sky", "Size of the moon."),
    ]);
    x.class("Decal", "Instance", true, "An image on one face of its parent part. Works on every shape.", vec![
        (Image, Str, s("threelua://logo"), "Appearance", "Image path such as `assets/poster.png`."),
        (Face, et("NormalId"), e("NormalId", "Front"), "Appearance", "Which face shows the image."),
        (Color, col, c(255, 255, 255), "Appearance", "Tint multiplied onto the image."),
        (Transparency, num, n(0.0), "Appearance", "0 is solid, 1 is invisible."),
        (Emissive, num, n(0.0), "Appearance", "Makes the image glow."),
        (ZIndex, num, n(0.0), "Appearance", "Higher decals draw on top."),
    ]);
    x.class("Texture", "Decal", true, "A Decal that repeats across the face.", vec![
        (StudsPerTile, v2t, v2(4.0, 4.0), "Appearance", "Size of one repeat, in studs."),
    ]);
    x.class("SurfaceAppearance", "Instance", true, "PBR texture maps for the parent part or mesh.", vec![
        (ColorMap, Str, s(""), "Appearance", "Albedo image."),
        (NormalMap, Str, s(""), "Appearance", "Tangent-space normal map (OpenGL style, green up)."),
        (RoughnessMap, Str, s(""), "Appearance", "Greyscale roughness image."),
        (MetalnessMap, Str, s(""), "Appearance", "Greyscale metalness image."),
        (EmissiveMap, Str, s(""), "Appearance", "Image of glowing areas, scaled by the part's Emissive."),
        (StudsPerTile, v2t, v2(0.0, 0.0), "Appearance", "Repeat size in studs. 0 stretches the maps once over each face."),
    ]);
    let seq = |v: &[(f32, f32)]| Val::NumSeq(Arc::new(v.to_vec()));
    x.class("ParticleEmitter", "Instance", true, "Spawns camera-facing particles from its parent part or attachment.", vec![
        (Image, Str, s(""), "Appearance", "Particle image. Empty uses a soft round dot."),
        (ParticleColor, ColorSeq, Val::ColorSeq(Arc::new(vec![(0.0, Vec3::ONE), (1.0, Vec3::ONE)])), "Appearance", "Colour over the particle's life."),
        (ParticleSize, NumSeq, seq(&[(0.0, 0.6), (1.0, 0.0)]), "Appearance", "Size in studs over the particle's life."),
        (ParticleTransparency, NumSeq, seq(&[(0.0, 0.0), (1.0, 1.0)]), "Appearance", "Transparency over the particle's life."),
        (LightEmission, num, n(0.0), "Appearance", "0 blends normally, 1 adds light."),
        (Brightness, num, n(1.0), "Appearance", "Multiplies colour; above 1 it blooms."),
        (Enabled, Bool, b(true), "Emission", "Whether new particles spawn."),
        (Rate, num, n(20.0), "Emission", "Particles per second."),
        (Lifetime, RangeT, Val::Range(1.0, 2.0), "Emission", "Seconds each particle lives."),
        (Speed, RangeT, Val::Range(3.0, 5.0), "Emission", "Starting speed in studs per second."),
        (SpreadAngle, num, n(15.0), "Emission", "Random spread in degrees. 180 is every direction."),
        (EmissionDirection, et("NormalId"), e("NormalId", "Top"), "Emission", "Face the particles leave from."),
        (Acceleration, v3t, v3(0.0, 0.0, 0.0), "Motion", "Constant acceleration, such as gravity or wind."),
        (Drag, num, n(0.0), "Motion", "How quickly particles slow down."),
        (RotSpeed, RangeT, Val::Range(0.0, 0.0), "Motion", "Spin in degrees per second."),
        (LockedToPart, Bool, b(false), "Motion", "Particles move along with the part."),
    ]);
    x.class("Sound", "Instance", true, "Plays audio. In a part it is positional, elsewhere it plays everywhere.", vec![
        (SoundId, Str, s(""), "Sound", "Path to a .wav, .ogg or .mp3, or a built-in such as `threelua://coin`."),
        (Volume, num, n(0.5), "Sound", "Loudness, 0 to 1 (higher amplifies)."),
        (Looped, Bool, b(false), "Sound", "Repeat until stopped."),
        (Playing, Bool, b(false), "Sound", "Whether it is playing. Set true to autoplay when the scene loads."),
        (PlaybackSpeed, num, n(1.0), "Sound", "Speed and pitch."),
        (RollOffMinDistance, num, n(10.0), "Sound", "Distance at which a positional sound starts to fade."),
        (RollOffMaxDistance, num, n(120.0), "Sound", "Distance at which it is silent."),
    ]);
    x.class("Animation", "Instance", true, "Moves and changes its parent, and anything inside that parent, along keyframes. Made in the Animation tab of the editor.", vec![
        (Length, num, n(2.0), "Animation", "Seconds from start to end."),
        (Playing, Bool, b(false), "Animation", "Whether it is playing. Set true to start with the scene."),
        (Looped, Bool, b(false), "Animation", "Start over at the end."),
        (PlaybackSpeed, num, n(1.0), "Animation", "1 is normal, 2 twice as fast, -1 backwards."),
        (TimePosition, num, n(0.0), "Animation", "Current moment in seconds. Setting it shows that moment, also while it is not playing."),
        (Tracks, Str, s(""), "Animation", "The keyframes as JSON text. Edited in the Animation tab."),
    ]);
    x.class("ClickDetector", "Instance", true, "Makes its parent part clickable with the mouse.", vec![
        (MaxActivationDistance, num, n(64.0), "Behavior", "Furthest distance from the character (or camera) that still counts."),
        (Enabled, Bool, b(true), "Behavior", "Turns the detector on or off."),
    ]);
    x.class("ProximityPrompt", "Instance", true, "Shows a `press E` prompt when the character is near its parent part.", vec![
        (ActionText, Str, s("Interact"), "Behavior", "What pressing the key does."),
        (ObjectText, Str, s(""), "Behavior", "Name of the object."),
        (KeyCode, et("KeyCode"), e("KeyCode", "E"), "Behavior", "Key to press."),
        (HoldDuration, num, n(0.0), "Behavior", "Seconds the key must be held."),
        (MaxActivationDistance, num, n(10.0), "Behavior", "Distance at which the prompt appears."),
        (Enabled, Bool, b(true), "Behavior", "Turns the prompt on or off."),
    ]);
    x.class("Constraint", "Instance", false, "Connects two parts physically.", vec![
        (Part0, Ref, none(), "Behavior", "First part."),
        (Part1, Ref, none(), "Behavior", "Second part."),
        (Enabled, Bool, b(true), "Behavior", "Whether the connection is active."),
    ]);
    x.class("WeldConstraint", "Constraint", true, "Keeps two parts rigidly together at their current offset.", vec![]);
    x.class("HingeConstraint", "Constraint", true, "Lets Part1 rotate around an axis of Part0.", vec![
        (Position, v3t, v3(0.0, 0.0, 0.0), "Hinge", "Pivot point, relative to Part0."),
        (Axis, v3t, v3(0.0, 1.0, 0.0), "Hinge", "Rotation axis, relative to Part0."),
        (MotorEnabled, Bool, b(false), "Hinge", "Drive the hinge with a motor."),
        (MotorSpeed, num, n(2.0), "Hinge", "Motor speed in radians per second."),
        (MotorMaxTorque, num, n(1.0e6), "Hinge", "Strongest torque the motor may use."),
        (LimitsEnabled, Bool, b(false), "Hinge", "Restrict the angle."),
        (LowerAngle, num, n(-45.0), "Hinge", "Smallest angle in degrees."),
        (UpperAngle, num, n(45.0), "Hinge", "Largest angle in degrees."),
    ]);
    x.class("RopeConstraint", "Constraint", true, "Stops two parts getting further apart than Length.", vec![
        (Length, num, n(10.0), "Rope", "Longest allowed distance in studs."),
    ]);
    x.class("SpringConstraint", "Constraint", true, "Pulls two parts towards a rest distance.", vec![
        (Length, num, n(5.0), "Spring", "Rest distance in studs."),
        (Stiffness, num, n(200.0), "Spring", "Spring force per stud."),
        (Damping, num, n(10.0), "Spring", "Resistance to movement."),
    ]);
    x.class("Humanoid", "Instance", true, "Health and movement of a character model.", vec![
        (Health, num, n(100.0), "Health", "Current health. At 0 the character dies."),
        (MaxHealth, num, n(100.0), "Health", "Highest health."),
        (WalkSpeed, num, n(16.0), "Movement", "Studs per second."),
        (JumpPower, num, n(50.0), "Movement", "Upward speed of a jump."),
        (AutoRotate, Bool, b(true), "Movement", "Turn to face the movement direction."),
    ]);
    x.class("LuaSourceContainer", "Instance", false, "Shared by the script classes.", vec![
        (Source, Str, s(""), "Script", "The Lua source code. It belongs to this object and is saved with the scene."),
    ]);
    x.class("Script", "LuaSourceContainer", true, "Lua code that lives inside an object. It runs when its scene is active; `script.Parent` is the object it lives in.", vec![
        (Enabled, Bool, b(true), "Script", "Disabled scripts do not run. Setting it while playing stops or starts the script."),
    ]);
    x.class("LocalScript", "Script", true, "Same as Script. Provided so Roblox habits carry over.", vec![]);
    x.class("ModuleScript", "LuaSourceContainer", true, "Code that returns one value, loaded with `require(module)`.", vec![]);
    x.class("NumberValue", "Instance", true, "Stores a number in the tree.", vec![(P::Value, num, n(0.0), "Data", "Stored value.")]);
    x.class("IntValue", "NumberValue", true, "Same as NumberValue.", vec![]);
    x.class("StringValue", "Instance", true, "Stores text in the tree.", vec![(P::Value, Str, s(""), "Data", "Stored value.")]);
    x.class("BoolValue", "Instance", true, "Stores true or false in the tree.", vec![(P::Value, Bool, b(false), "Data", "Stored value.")]);
    x.class("ObjectValue", "Instance", true, "Stores a reference to another object.", vec![(P::Value, Ref, none(), "Data", "Stored value.")]);
    x.class("BindableEvent", "Instance", true, "A custom event. `:Fire(...)` triggers everything connected to `.Event`.", vec![]);

    // ---- UI ----
    x.class("LayerCollector", "Instance", false, "Shared by UI containers.", vec![
        (Enabled, Bool, b(true), "Behavior", "Whether the UI is shown."),
        (DisplayOrder, num, n(0.0), "Behavior", "Higher values draw on top."),
    ]);
    x.class("ScreenGui", "LayerCollector", true, "UI drawn over the whole screen.", vec![]);
    x.class("BillboardGui", "LayerCollector", true, "UI that floats in the world above its parent part.", vec![
        (Size, UD2, u2(6.0, 0.0, 1.5, 0.0), "Transform", "Scale is in studs, offset is in pixels."),
        (StudsOffset, v3t, v3(0.0, 3.0, 0.0), "Transform", "Offset from the part, in studs."),
        (AlwaysOnTop, Bool, b(false), "Behavior", "Draw through walls."),
        (MaxDistance, num, n(150.0), "Behavior", "Hidden beyond this distance."),
    ]);
    x.class("GuiObject", "Instance", false, "Shared by every visible UI element. UI may sit in a ScreenGui, a BillboardGui or directly in a Scene.", vec![
        (Position, UD2, u2(0.0, 0.0, 0.0, 0.0), "Transform", "Position relative to the parent: {scale, offset}, {scale, offset}."),
        (Size, UD2, u2(0.0, 200.0, 0.0, 50.0), "Transform", "Size relative to the parent. Scale adapts to every screen, offset is pixels."),
        (AnchorPoint, v2t, v2(0.0, 0.0), "Transform", "Which point of the element sits at Position. (0.5, 0.5) is its centre."),
        (Rotation, num, n(0.0), "Transform", "Rotation in degrees."),
        (Visible, Bool, b(true), "Appearance", "Hides the element and everything in it."),
        (BackgroundColor3, col, c(245, 245, 242), "Appearance", "Background colour."),
        (BackgroundTransparency, num, n(0.0), "Appearance", "0 is solid, 1 is invisible."),
        (ZIndex, num, n(1.0), "Appearance", "Higher siblings draw on top."),
        (LayoutOrder, num, n(0.0), "Behavior", "Order inside a UIListLayout or UIGridLayout."),
        (ClipsDescendants, Bool, b(false), "Behavior", "Cut off children that stick out."),
        (Active, Bool, b(false), "Behavior", "Whether it blocks clicks to the 3D world. Buttons always do."),
    ]);
    x.class("Frame", "GuiObject", true, "A plain rectangle that holds other UI.", vec![
        (Size, UD2, u2(0.0, 200.0, 0.0, 200.0), "Transform", "Size relative to the parent."),
    ]);
    x.class("ScrollingFrame", "GuiObject", true, "A frame whose content scrolls with the mouse wheel.", vec![
        (Size, UD2, u2(0.0, 240.0, 0.0, 240.0), "Transform", "Size relative to the parent."),
        (CanvasSize, UD2, u2(0.0, 0.0, 2.0, 0.0), "Scrolling", "Size of the scrollable content."),
        (CanvasPosition, v2t, v2(0.0, 0.0), "Scrolling", "Scroll offset in pixels."),
        (ScrollBarThickness, num, n(6.0), "Scrolling", "Scroll bar width in pixels."),
        (ClipsDescendants, Bool, b(true), "Behavior", "Cut off children that stick out."),
        (Active, Bool, b(true), "Behavior", "Whether it blocks clicks to the 3D world."),
    ]);
    let text = |t: &str| -> Vec<Def> {
        vec![
            (Text, Str, s(t), "Text", "The text. Line breaks are allowed."),
            (TextColor3, col, c(28, 30, 33), "Text", "Text colour."),
            (TextSize, num, n(20.0), "Text", "Height of the text in pixels (at the 1080p reference size)."),
            (TextScaled, Bool, b(false), "Text", "Grow or shrink the text to fill the element."),
            (TextWrapped, Bool, b(true), "Text", "Wrap long lines."),
            (TextTransparency, num, n(0.0), "Text", "0 is solid, 1 is invisible."),
            (P::Font, et("Font"), e("Font", "Montserrat"), "Text", "Typeface."),
            (TextXAlignment, et("TextXAlignment"), e("TextXAlignment", "Center"), "Text", "Horizontal alignment."),
            (TextYAlignment, et("TextYAlignment"), e("TextYAlignment", "Center"), "Text", "Vertical alignment."),
            (TextStrokeColor3, col, c(0, 0, 0), "Text", "Outline colour."),
            (TextStrokeTransparency, num, n(1.0), "Text", "1 hides the outline."),
        ]
    };
    x.class("TextLabel", "GuiObject", true, "Shows text. Directly inside a part it becomes a floating billboard.", text("Label"));
    let mut t = text("Button");
    t.push((AutoButtonColor, Bool, b(true), "Behavior", "Darken when hovered and pressed."));
    x.class("TextButton", "GuiObject", true, "A clickable button with text. Connect to `Activated`.", t);
    let mut t = text("");
    t.push((PlaceholderText, Str, s("Type here"), "Text", "Shown while empty."));
    t.push((PlaceholderColor3, col, c(140, 142, 146), "Text", "Colour of the placeholder."));
    t.push((ClearTextOnFocus, Bool, b(false), "Behavior", "Empty the box when it is clicked."));
    x.class("TextBox", "GuiObject", true, "Lets the player type. Connect to `FocusLost(enterPressed)`.", t);
    let img = || -> Vec<Def> {
        vec![
            (Image, Str, s("threelua://logo"), "Image", "Image path such as `assets/icon.png`."),
            (ImageColor3, col, c(255, 255, 255), "Image", "Tint multiplied onto the image."),
            (ImageTransparency, num, n(0.0), "Image", "0 is solid, 1 is invisible."),
            (ScaleType, et("ScaleType"), e("ScaleType", "Fit"), "Image", "Stretch, Fit, Crop or Tile."),
            (TileSize, UD2, u2(0.0, 64.0, 0.0, 64.0), "Image", "Size of one tile when ScaleType is Tile."),
            (BackgroundTransparency, num, n(1.0), "Appearance", "0 is solid, 1 is invisible."),
            (Size, UD2, u2(0.0, 100.0, 0.0, 100.0), "Transform", "Size relative to the parent."),
        ]
    };
    x.class("ImageLabel", "GuiObject", true, "Shows an image.", img());
    let mut t = img();
    t.push((AutoButtonColor, Bool, b(true), "Behavior", "Darken when hovered and pressed."));
    x.class("ImageButton", "GuiObject", true, "A clickable image.", t);
    x.class("UICorner", "Instance", true, "Rounds the corners of its parent.", vec![
        (CornerRadius, udt, ud(0.0, 10.0), "Appearance", "Radius. A scale of 0.5 makes a pill or circle."),
    ]);
    x.class("UIStroke", "Instance", true, "Draws an outline around its parent.", vec![
        (Color, col, c(28, 30, 33), "Appearance", "Outline colour."),
        (Thickness, num, n(2.0), "Appearance", "Width in pixels."),
        (Transparency, num, n(0.0), "Appearance", "0 is solid, 1 is invisible."),
    ]);
    x.class("UIGradient", "Instance", true, "Colours its parent's background with a gradient.", vec![
        (ColorSequence, ColorSeq, Val::ColorSeq(Arc::new(vec![(0.0, Vec3::ONE), (1.0, Vec3::splat(0.75))])), "Appearance", "Multiplied with the background colour. The first and last keys are used."),
        (Rotation, num, n(90.0), "Appearance", "Direction in degrees. 90 runs top to bottom."),
    ]);
    x.class("UIPadding", "Instance", true, "Adds space inside its parent.", vec![
        (PaddingTop, udt, ud(0.0, 8.0), "Layout", "Space at the top."),
        (PaddingBottom, udt, ud(0.0, 8.0), "Layout", "Space at the bottom."),
        (PaddingLeft, udt, ud(0.0, 8.0), "Layout", "Space at the left."),
        (PaddingRight, udt, ud(0.0, 8.0), "Layout", "Space at the right."),
    ]);
    let layout = || -> Vec<Def> {
        vec![
            (FillDirection, et("FillDirection"), e("FillDirection", "Vertical"), "Layout", "Direction items are placed in."),
            (HorizontalAlignment, et("HorizontalAlignment"), e("HorizontalAlignment", "Left"), "Layout", "Horizontal alignment of the items."),
            (VerticalAlignment, et("VerticalAlignment"), e("VerticalAlignment", "Top"), "Layout", "Vertical alignment of the items."),
            (SortOrder, et("SortOrder"), e("SortOrder", "LayoutOrder"), "Layout", "Sort by LayoutOrder or Name."),
        ]
    };
    let mut t = layout();
    t.push((Padding, udt, ud(0.0, 8.0), "Layout", "Gap between items."));
    x.class("UIListLayout", "Instance", true, "Places siblings in a row or column.", t);
    let mut t = layout();
    t[0].2 = e("FillDirection", "Horizontal");
    t.push((CellSize, UD2, u2(0.0, 100.0, 0.0, 100.0), "Layout", "Size of each cell."));
    t.push((CellPadding, UD2, u2(0.0, 8.0, 0.0, 8.0), "Layout", "Gap between cells."));
    x.class("UIGridLayout", "Instance", true, "Places siblings in a grid.", t);
    x.class("UIScale", "Instance", true, "Scales its parent. Good for pop animations.", vec![(Scale, num, n(1.0), "Appearance", "1 is normal size.")]);
    x.class("UIAspectRatioConstraint", "Instance", true, "Keeps its parent's width to height ratio on every screen.", vec![
        (AspectRatio, num, n(1.0), "Layout", "Width divided by height."),
        (DominantAxis, et("DominantAxis"), e("DominantAxis", "Width"), "Layout", "The axis that is kept when shrinking is not needed."),
    ]);
    x.0
}

/// (roughness, metallic) used when a part leaves them on automatic.
pub fn material_defaults(name: &str) -> (f32, f32) {
    match name {
        "Plastic" => (0.55, 0.0),
        "SmoothPlastic" => (0.28, 0.0),
        "Metal" => (0.32, 1.0),
        "DiamondPlate" => (0.35, 1.0),
        "CorrodedMetal" => (0.75, 0.7),
        "Wood" => (0.62, 0.0),
        "WoodPlanks" => (0.65, 0.0),
        "Marble" => (0.15, 0.0),
        "Granite" => (0.35, 0.0),
        "Ice" => (0.12, 0.0),
        "Glass" => (0.05, 0.0),
        "Water" => (0.06, 0.0),
        "Neon" => (0.5, 0.0),
        "Snow" => (0.8, 0.0),
        _ => (0.9, 0.0),
    }
}
