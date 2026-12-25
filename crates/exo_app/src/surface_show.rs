//! `--show-surface=<channel>` (spike 15 Q): the terrain and the impostor drawn with one channel
//! of the surface data, flat (`shaders/surface_show.wesl`). A plain view of the data; without
//! the flag nothing here is added.

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

use crate::env::PlanetRes;
use crate::origin::RenderOrigin;
use crate::terrain_material::{TerrainMaterial, ATTRIBUTE_SURFACE};

/// The channels, in the shader's order.
pub const CHANNELS: [&str; 14] = ["rock", "biome", "moisture", "temperature", "wetness", "convexity", "height", "bed", "cover", "bare", "scree", "sand", "soil", "snow"];

#[derive(Resource, Clone, Copy, Debug)]
pub struct ShowSurface(pub u32);

impl ShowSurface {
    pub fn parse(name: &str) -> Result<ShowSurface, String> {
        CHANNELS.iter().position(|c| *c == name).map(|i| ShowSurface(i as u32)).ok_or_else(|| format!("--show-surface: one of {}, not '{name}'", CHANNELS.join(", ")))
    }
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct ShowUniform {
    centre: Vec4,
    fade: Vec4,
    mode: UVec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Default)]
pub struct ShowMaterial {
    #[uniform(0)]
    show: ShowUniform,
    #[texture(1, dimension = "cube_array")]
    #[sampler(2)]
    far_surface: Option<Handle<Image>>,
}

impl Material for ShowMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/surface_show.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/surface_show.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Chunks carry the data; the impostor sphere does not.
        let near = layout.0.contains(ATTRIBUTE_SURFACE);
        let mut attributes = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        if near {
            attributes.push(ATTRIBUTE_SURFACE.at_shader_location(1));
            descriptor.vertex.shader_defs.push("NEAR".into());
            if let Some(f) = &mut descriptor.fragment {
                f.shader_defs.push("NEAR".into());
            }
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attributes)?];
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn show(
    mut commands: Commands,
    mode: Res<ShowSurface>,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    far: Res<crate::farmap::FarMapState>,
    mut handle: Local<Option<Handle<ShowMaterial>>>,
    mut materials: ResMut<Assets<ShowMaterial>>,
    chunks: Query<Entity, With<MeshMaterial3d<TerrainMaterial>>>,
    shells: Query<Entity, (With<crate::view::Impostor>, With<MeshMaterial3d<crate::sky::ImpostorMaterial>>)>,
) {
    let handle = handle.get_or_insert_with(|| materials.add(ShowMaterial::default()));
    for e in &chunks {
        commands.entity(e).remove::<MeshMaterial3d<TerrainMaterial>>().insert(MeshMaterial3d(handle.clone()));
    }
    for e in &shells {
        commands.entity(e).remove::<MeshMaterial3d<crate::sky::ImpostorMaterial>>().insert(MeshMaterial3d(handle.clone()));
    }
    let Some(mut material) = materials.get_mut(&*handle) else { return };
    let fade = far.loaded.as_ref().map_or(Vec4::ZERO, |l| l.uniform.fade);
    material.show = ShowUniform { centre: (planet.centre - origin.origin).as_vec3().extend(planet.radius as f32), fade, mode: UVec4::new(mode.0, 0, 0, 0) };
    material.far_surface = far.loaded.as_ref().map(|l| l.surface.clone());
}

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<ShowMaterial>::default());
    app.add_systems(PostUpdate, show.after(TransformSystems::Propagate));
}
