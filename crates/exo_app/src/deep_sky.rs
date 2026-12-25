//! Cinematic star field behind the atmosphere (#404). In astra a black hole with a glowing disc takes
//! the sun's place, so the one shadow-casting light, the haze and the water agree with it.
use crate::look_light::LookLight;
use crate::view::MainCamera;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

/// Beyond everything the game draws (m); only the direction matters.
const SHELL_M: f32 = 5.0e6;
/// The hole's distance and the disc's outer radius, in Schwarzschild radii: together they set the
/// size on the sky (the disc spans about 60 degrees). TODO(initiator): values.
const HOLE_FAR: f32 = 21.0;
const DISC_OUTER: f32 = 11.0;

#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct DeepSkyUniform {
    hole: Vec4,
    axis: Vec4,
    light: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct DeepSkyMaterial {
    #[uniform(0)]
    look: DeepSkyUniform,
}

impl Material for DeepSkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/deep_sky.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(_: &MaterialPipeline, descriptor: &mut RenderPipelineDescriptor, _: &MeshVertexBufferLayoutRef, _: MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        // The atmosphere pass takes pixels without depth as sky.
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

#[derive(Component)]
struct DeepSky;

fn uniform(sun: Vec3, up: Vec3) -> DeepSkyUniform {
    // The disc lies across the horizon, rolled and seen a little from above.
    let side = up.cross(sun).try_normalize().unwrap_or(sun.any_orthonormal_vector());
    let over = sun.cross(side);
    let axis = (over * 0.90 + side * 0.40 - sun * 0.21).normalize();
    DeepSkyUniform { hole: sun.extend(HOLE_FAR), axis: axis.extend(DISC_OUTER), light: Vec4::new(1.0, 1.0, 0.012, 0.0) }
}

fn update(
    mut commands: Commands,
    look: Res<LookLight>,
    sun: Res<crate::daynight::Sun>,
    planet: Res<crate::env::PlanetRes>,
    origin: Res<crate::origin::RenderOrigin>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<DeepSkyMaterial>>,
    shells: Query<(Entity, &MeshMaterial3d<DeepSkyMaterial>), With<DeepSky>>,
) {
    let eye = origin.view - planet.centre;
    let up = eye.normalize_or(bevy::math::DVec3::Y).as_vec3();
    let enabled = look.astra() || look.cinematic();
    let want = if look.astra() {
        uniform(sun.dir.as_vec3(), up)
    } else {
        // In ordinary skies the disc slots carry the planet-relative eye and
        // the atmosphere. Keep the star directions fixed in world space.
        DeepSkyUniform {
            hole: sun.dir.as_vec3().extend(0.0),
            axis: up.extend(eye.length() as f32),
            light: Vec4::new(0.0, crate::sky::warmth(&planet), planet.field.atmosphere_height as f32, (planet.radius + planet.sea) as f32),
        }
    };
    let Ok((e, mat)) = shells.single() else {
        if enabled {
            let mat = mats.add(DeepSkyMaterial { look: want });
            commands.spawn((DeepSky, Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(4).expect("ico sphere"))), MeshMaterial3d(mat), Transform::from_scale(Vec3::splat(SHELL_M)), NoFrustumCulling, NotShadowCaster, NotShadowReceiver));
        }
        return;
    };
    if !enabled {
        commands.entity(e).despawn();
        return;
    }
    if mats.get(&mat.0).is_some_and(|m| (m.look.hole - want.hole).abs().max_element() > 1e-4 || (m.look.axis - want.axis).abs().max_element() > 1e-4 || m.look.light != want.light)
        && let Some(mut m) = mats.get_mut(&mat.0)
    {
        m.look = want;
    }
}

fn follow(cams: Query<&Transform, (With<MainCamera>, Without<DeepSky>)>, mut shells: Query<&mut Transform, With<DeepSky>>) {
    let (Ok(cam), Ok(mut t)) = (cams.single(), shells.single_mut()) else { return };
    t.translation = cam.translation;
}

pub fn plugin(app: &mut App) {
    app.add_plugins(MaterialPlugin::<DeepSkyMaterial>::default());
    app.add_systems(Update, update.in_set(crate::phases::Frame::World));
    app.add_systems(PostUpdate, follow.before(TransformSystems::Propagate));
}
