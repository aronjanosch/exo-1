use crate::env::PlanetRes;
use crate::farmap::FarUniform;
use crate::origin::RenderOrigin;
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexFormat};
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

/// Geomorphing: the delta to the vertex's position in the parent chunk's mesh, and the
/// parent's normal (see `terrain_vertex.wesl`).
pub const ATTRIBUTE_MORPH_DELTA: MeshVertexAttribute = MeshVertexAttribute::new("MorphDelta", 0x4c34_0a01, VertexFormat::Float32x3);
/// The surface data beside the colours (`planet_core::surface`), 16 bytes. The look does not
/// read it.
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
}

/// The badlands' talus colour and rock layers (`terrain.wesl`); zero layers without the piece.
#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct RockUniform {
    pub talus: Vec4,
    pub layers: [Vec4; 32],
    pub east: Vec4,
    pub north: Vec4,
    pub faults: [Vec4; 2],
    pub shape: Vec4,
    /// Per region of the `regions` piece: its middle and the cosine of its radius; the rock's
    /// colour and kind; the rock's dark colour and the cosine inside which it is all rock.
    pub discs: [Vec4; 9],
}

fn rock_uniform(planet: &PlanetRes) -> RockUniform {
    let mut out = RockUniform::default();
    if let Some(g) = planet.pgen.recipe.piece_data.regions.as_ref() {
        for (i, r) in planet.pgen.regions.list.iter().take(3).enumerate() {
            let spec = match r.kind {
                planet_core::regions::Kind::Needles => &g.needles.rock,
                planet_core::regions::Kind::Basalt => &g.basalt.rock,
                planet_core::regions::Kind::Mountains => &g.mountains.rock,
            };
            let cos = |m: f64| (m / planet.radius).cos() as f32;
            out.discs[i * 3] = crate::env::from_v3(r.centre).as_vec3().extend(cos(r.radius_m));
            out.discs[i * 3 + 1] = lin(spec.color).truncate().extend(r.kind as u8 as f32);
            out.discs[i * 3 + 2] = lin(spec.dark).truncate().extend(cos(r.radius_m - 900.0));
        }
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
    out.shape = Vec4::new(planet.radius as f32, 0.0, 0.0, 0.0);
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
    TerrainLookUniform {
        centre: centre_render.extend(planet.radius as f32),
        shape: Vec4::new(planet.sea as f32, m.rock_slope_deg[0], m.rock_slope_deg[1], m.strata_band_m * k),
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
) {
    let Some(t) = terrain else { return };
    let c = (planet.centre - origin.origin).as_vec3();
    let Some(m) = mats.get(&t.material) else { return };
    if m.extension.look.centre.truncate() != c || m.extension.look.centre.w != planet.radius as f32 {
        if let Some(mut m) = mats.get_mut(&t.material) {
            m.extension.look = look_uniform(&planet, c);
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<TerrainMaterial>::default());
    app.add_systems(PostUpdate, follow_origin.after(TransformSystems::Propagate));
}
