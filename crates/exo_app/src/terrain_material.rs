use crate::env::PlanetRes;
use crate::farmap::FarUniform;
use crate::origin::RenderOrigin;
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexFormat};
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension, TextureFormat};
use bevy::shader::ShaderRef;

/// Geomorphing: the delta to the vertex's position in the parent chunk's mesh, and the
/// parent's normal (see `terrain_vertex.wesl`).
pub const ATTRIBUTE_MORPH_DELTA: MeshVertexAttribute = MeshVertexAttribute::new("MorphDelta", 0x4c34_0a01, VertexFormat::Float32x3);
/// The surface data beside the colours (`planet_core::surface`), 16 bytes. The terrain look
/// reads its rock weights.
pub const ATTRIBUTE_SURFACE: MeshVertexAttribute = MeshVertexAttribute::new("Surface", 0x4c34_0a03, VertexFormat::Uint32x4);
/// Flow, depth and bank of the river and lake water (`docs/surface-data.md`), 8 bytes.
pub const ATTRIBUTE_RIVER: MeshVertexAttribute = MeshVertexAttribute::new("River", 0x4c34_0a04, VertexFormat::Uint32x2);
pub const ATTRIBUTE_MORPH_NORMAL: MeshVertexAttribute = MeshVertexAttribute::new("MorphNormal", 0x4c34_0a02, VertexFormat::Snorm8x4);

/// Per material: whether the vertex stage morphs (F4 in the window; x of the vec).
#[derive(Clone, Copy, Debug, ShaderType, Reflect)]
pub struct MorphUniform {
    pub on: Vec4,
    /// xyz the camera in render space, w 1 to use it instead of the view being drawn (the
    /// shadow passes draw from the light).
    pub eye: Vec4,
}

impl Default for MorphUniform {
    fn default() -> Self {
        // x: on (F4), y and z: the morph range in chunk edges (`terrain::MORPH_NEAR`, `MORPH_FAR`).
        MorphUniform { on: Vec4::new(f32::from(morph_default()), crate::terrain::MORPH_NEAR as f32, crate::terrain::MORPH_FAR as f32, 0.0), eye: Vec4::ZERO }
    }
}

/// Geomorphing starts on, off with `EXO_NO_MORPH` set.
pub fn morph_default() -> bool {
    std::env::var("EXO_NO_MORPH").is_err()
}

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExt>;

#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct TerrainLookUniform {
    pub centre: Vec4,
    pub shape: Vec4,
    pub strata0: Vec4,
    pub strata1: Vec4,
    pub strata2: Vec4,
    pub strata3: Vec4,
    pub cap: Vec4,
    pub misc: Vec4,
    pub counts: Vec4,
    pub water: Vec4,
    pub shore: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct TerrainExt {
    #[uniform(100)]
    pub look: TerrainLookUniform,
    #[uniform(101)]
    pub morph: MorphUniform,
    #[uniform(102)]
    pub far: FarUniform,
    #[texture(103, dimension = "cube")]
    #[sampler(104)]
    pub far_color: Option<Handle<Image>>,
    #[texture(105, dimension = "cube")]
    pub far_normal: Option<Handle<Image>>,
    /// w: how much the ambient light takes a sky tone from above and a ground tone from
    /// below (`look_light`).
    #[uniform(106)]
    pub sky: Vec4,
    #[uniform(107)]
    pub badlands: RockUniform,
    #[texture(108)]
    #[sampler(109)]
    pub basalt: Option<Handle<Image>>,
    #[texture(110)]
    pub earth: Option<Handle<Image>>,
    #[texture(111)]
    pub sand: Option<Handle<Image>>,
}

/// The badlands' talus colour and rock layers (`terrain.wesl`); zero layers without the piece.
#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct RockUniform {
    pub talus: Vec4,
    pub layers: [Vec4; 32],
    pub east: Vec4,
    pub north: Vec4,
    pub faults: [Vec4; 2],
    /// x badlands radius or Cinder datum in metres, y surface relief, z volcanic palette, w atmosphere height in metres.
    pub shape: Vec4,
    /// With the `regions` piece, the faces of granite, basalt and slate: light colour (w 1),
    /// dark colour.
    pub paint: [Vec4; 6],
    pub clouds: Vec4,
}

/// Loose rocks and formations (`rock.wesl`): the cliffs' relief on props. One material per tint
/// for the formations, one for all merged scatter cells.
pub type RockMaterial = ExtendedMaterial<StandardMaterial, RockExt>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct RockExt {
    #[uniform(100)]
    pub look: RockLookUniform,
    #[texture(101)]
    #[sampler(102)]
    pub map: Option<Handle<Image>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType, Reflect)]
pub struct RockLookUniform {
    pub centre: Vec4,
    pub sky: Vec4,
    /// x switch, y 1 = the whole mesh is rock (else vertex alpha tells: 0 rock, 0.3 to 0.8 leaf,
    /// 1 wood and the rest), z sea height (m), w atmosphere height (m).
    pub params: Vec4,
    pub clouds: Vec4,
}

impl MaterialExtension for RockExt {
    fn vertex_shader() -> ShaderRef {
        "shaders/canopy_vertex.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/canopy_vertex.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/rock.wesl".into()
    }
}

/// `whole`: every vertex is rock. The rest of the uniform follows the terrain's (`follow_rocks`).
pub fn new_rock(color: Color, roughness: f32, whole: bool) -> RockMaterial {
    ExtendedMaterial {
        // Leaves are single sheets, seen from both sides with one normal. The tiny transmission
        // compiles the lobe in; the shader sets it per leaf and to zero elsewhere.
        base: StandardMaterial { base_color: color, perceptual_roughness: roughness, cull_mode: None, diffuse_transmission: 0.01, ..default() },
        extension: RockExt { look: RockLookUniform { params: Vec4::new(0.0, f32::from(whole), 0.0, 0.0), ..default() }, map: None },
    }
}

pub fn is_rock(prop: &str) -> bool {
    prop.starts_with("rock_") || prop == "arch_giant"
}

pub(crate) fn basalt_enabled() -> bool {
    std::env::var("EXO_BASALT").as_deref() == Ok("1")
}

// Linear RGBA8 mip chains from scripts/bake_basalt.rs share one repeat sampler.
fn surface_image(data: &[u8; 1_398_100]) -> Image {
    let mut image = Image::new_uninit(
        Extent3d { width: 512, height: 512, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = 10;
    image.data = Some(data.to_vec());
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mipmap_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

// art/props/props.py stops at 4x4 so the leaf and bark tiles remain separate.
pub fn canopy_image() -> Image {
    const DATA: &[u8; 349_504] = include_bytes!("../../../content/props/canopy.rgba");
    let mut image = Image::new_uninit(
        Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = 7;
    image.data = Some(DATA.to_vec());
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    image
}

fn rock_uniform(planet: &PlanetRes) -> RockUniform {
    let mut out = RockUniform::default();
    out.shape.y = f32::from(basalt_enabled());
    out.shape.w = planet.field.atmosphere_height as f32;
    if let Some(g) = planet.pgen.recipe.piece_data.regions.as_ref().filter(|_| planet.pgen.recipe.pieces.regions) {
        for (i, rock) in [&g.needles.rock, &g.basalt.rock, &g.mountains.rock].into_iter().enumerate() {
            out.paint[i * 2] = lin(rock.color);
            out.paint[i * 2 + 1] = lin(rock.dark);
        }
        // Tells the shader about `borders`: gullies and ledges for slate, bands on sediment only.
        out.paint[1].w = f32::from(planet.pgen.recipe.pieces.borders);
    }
    // Cinder's beds take the layers' place, two entries each: colour, and bottom then top.
    if let Some(c) = &planet.pgen.cinder {
        let l = c.look();
        for (to, b) in out.layers.chunks_exact_mut(2).zip(&l.beds) {
            let colour = lin(l.rock.map(|v| (v * b.tone).min(1.0)));
            to[0] = colour.truncate().extend((b.top_m - b.thick_m) as f32);
            to[1] = colour.truncate().extend(b.top_m as f32);
        }
        out.talus.w = l.beds.len().min(16) as f32;
        // The beds are counted from the true datum: `PlanetRes::sea` lies under all ground here.
        out.shape.x = planet.pgen.sea as f32;
        return out;
    }
    let region = &planet.pgen.badlands;
    let Some(spec) = planet.pgen.recipe.piece_data.badlands.as_ref().filter(|_| !region.is_empty()) else { return out };
    for (to, l) in out.layers.iter_mut().zip(&region.layers) {
        *to = lin(l.color).truncate().extend(l.top as f32);
    }
    out.talus = lin(spec.talus_color).truncate().extend(region.layers.len().min(32) as f32);
    let (east, north) = region.axes();
    out.east = crate::env::from_v3(east).as_vec3().extend(region.tilt[0] as f32);
    out.north = crate::env::from_v3(north).as_vec3().extend(region.tilt[1] as f32);
    out.faults = region.faults.map(|f| Vec4::new(f[0] as f32, f[1] as f32, f[2] as f32, f[3] as f32));
    out.shape.x = planet.radius as f32;
    out
}

impl MaterialExtension for TerrainExt {
    fn fragment_shader() -> ShaderRef {
        "shaders/terrain.wesl".into()
    }
    fn deferred_fragment_shader() -> ShaderRef {
        "shaders/terrain.wesl".into()
    }
    fn vertex_shader() -> ShaderRef {
        "shaders/terrain_vertex.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "shaders/terrain_vertex.wesl".into()
    }
    fn deferred_vertex_shader() -> ShaderRef {
        "shaders/terrain_vertex.wesl".into()
    }
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // The morph attributes join the layout the base material built (one interleaved buffer).
        let extra = layout.0.get_layout(&[ATTRIBUTE_MORPH_DELTA.at_shader_location(10), ATTRIBUTE_MORPH_NORMAL.at_shader_location(11)])?;
        descriptor.vertex.buffers[0].attributes.extend(extra.attributes);
        let rocks = layout.0.get_layout(&[ATTRIBUTE_SURFACE.at_shader_location(12)])?;
        descriptor.vertex.buffers[0].attributes.extend(rocks.attributes);
        Ok(())
    }
}

pub fn lin_pub(c: [f32; 3]) -> Vec4 {
    lin(c)
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn lin(c: [f32; 3]) -> Vec4 {
    Vec4::new(srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), 1.0)
}

pub fn look_uniform(planet: &PlanetRes, centre_render: Vec3) -> TerrainLookUniform {
    let m = &planet.pgen.recipe.material;
    let s = |i: usize| lin(m.strata_colors[i.min(m.strata_colors.len() - 1)]);
    // The recipe's metres are for the radius it was tuned on; a taller relief stretches them.
    let k = planet.pgen.look_scale() as f32;
    let rock_slope = planet.pgen.cinder.as_ref().map_or(m.rock_slope_deg, |c| c.look().rock_slope_deg);
    TerrainLookUniform {
        centre: centre_render.extend(planet.radius as f32),
        shape: Vec4::new(planet.sea as f32, rock_slope[0], rock_slope[1], m.strata_band_m * k),
        strata0: s(0),
        strata1: s(1),
        strata2: s(2),
        strata3: s(3),
        cap: lin(m.cap_color).truncate().extend(m.cap_height_m * k),
        misc: Vec4::new(m.cap_fade_m * k, m.strata_jitter_m * k, m.detail_strength, m.detail_far_m),
        counts: Vec4::new(m.strata_colors.len() as f32, m.strata_irregular, m.strata_strength, m.cap_steep_cut),
        water: lin(planet.pgen.recipe.water.deep).truncate().extend(planet.pgen.recipe.water.depth_m),
        shore: lin(planet.pgen.recipe.water.shore).truncate().extend(planet.pgen.recipe.water.shore_width_m),
    }
}

pub fn new_material(planet: &PlanetRes, origin: &RenderOrigin) -> TerrainMaterial {
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() },
        extension: TerrainExt { look: look_uniform(planet, (planet.centre - origin.origin).as_vec3()), morph: MorphUniform::default(), badlands: rock_uniform(planet), ..default() },
    }
}

pub fn follow_origin(
    origin: Res<RenderOrigin>,
    planet: Res<PlanetRes>,
    terrain: Option<Res<crate::terrain::Terrain>>,
    mut mats: ResMut<Assets<TerrainMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut tiles: Local<Option<[Handle<Image>; 3]>>,
) {
    let Some(t) = terrain else { return };
    let c = (planet.centre - origin.origin).as_vec3();
    let Some(m) = mats.get(&t.material) else { return };
    let needs_texture = m.extension.badlands.shape.y > 0.5 && m.extension.basalt.is_none();
    if needs_texture || m.extension.look.centre.truncate() != c || m.extension.look.centre.w != planet.radius as f32 {
        if let Some(mut m) = mats.get_mut(&t.material) {
            m.extension.look = look_uniform(&planet, c);
            if needs_texture {
                let [rock, earth, sand] = tiles.get_or_insert_with(|| {
                    [
                        include_bytes!("../../../content/planet/basalt.rgba"),
                        include_bytes!("../../../content/planet/earth.rgba"),
                        include_bytes!("../../../content/planet/sand.rgba"),
                    ].map(|data| images.add(surface_image(data)))
                });
                m.extension.basalt = Some(rock.clone());
                m.extension.earth = Some(earth.clone());
                m.extension.sand = Some(sand.clone());
            }
        }
    }
}

/// Planet centre, sun and relief of the rocks from the terrain's material; only stale ones are
/// touched, since a write uploads the material again.
fn follow_rocks(terrain: Option<Res<crate::terrain::Terrain>>, grounds: Res<Assets<TerrainMaterial>>, mut rocks: ResMut<Assets<RockMaterial>>) {
    let Some(ground) = terrain.and_then(|t| grounds.get(&t.material)) else { return };
    let g = &ground.extension;
    let on = f32::from(g.badlands.shape.y > 0.5 && g.basalt.is_some());
    let want = |old: &RockLookUniform| RockLookUniform { centre: g.look.centre, sky: g.sky, clouds: g.badlands.clouds, params: Vec4::new(on, old.params.y, g.look.shape.x, g.badlands.shape.w) };
    let stale: Vec<_> = rocks.iter().filter(|(_, m)| m.extension.look != want(&m.extension.look) || m.extension.map != g.basalt).map(|(id, _)| id).collect();
    for id in stale {
        if let Some(mut m) = rocks.get_mut(id) {
            m.extension.look = want(&m.extension.look);
            m.extension.map = g.basalt.clone();
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_plugins((MaterialPlugin::<TerrainMaterial>::default(), MaterialPlugin::<RockMaterial>::default()));
    app.add_systems(PostUpdate, (follow_origin, follow_rocks).chain().after(TransformSystems::Propagate));
}
