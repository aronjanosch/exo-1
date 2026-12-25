//! Far relief maps (spike 15, piece `farmap`): bakes the planet's two cube maps on the task pool
//! and hands them to the terrain, water and impostor materials. Until they are there, and without
//! the piece, all three draw as before.
use crate::env::PlanetRes;
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};
use bevy::tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task};
use planet_core::farmap::{with_mips, FarMaps};

/// Threads of the bake, beside the chunk jobs.
const BAKE_THREADS: usize = 2;

/// What the three shaders need beside the maps. All zero = no far maps.
#[derive(Clone, Copy, Debug, Default, ShaderType, Reflect)]
pub struct FarUniform {
    /// x and y: the camera distance where the maps start to show and where they are all (m),
    /// z the far normal's exaggeration, w how much the occlusion darkens.
    pub fade: Vec4,
    /// Linear water colours; surface.w the water sheet's opacity.
    pub surface: Vec4,
    pub deep: Vec4,
}

#[derive(Clone)]
pub struct Loaded {
    pub color: Handle<Image>,
    pub normal: Handle<Image>,
    pub uniform: FarUniform,
    /// The surface data (`planet_core::surface`): a cube array, one cube per word. For the
    /// renderer to come; the look does not bind it.
    pub surface: Handle<Image>,
}

#[derive(Resource, Default)]
pub struct FarMapState {
    for_planet: Option<warp_core::PlanetId>,
    task: Option<Task<(FarMaps, bool, f64)>>,
    pub loaded: Option<Loaded>,
}

impl FarMapState {
    pub fn pending(&self) -> bool {
        self.task.is_some()
    }
}

fn cube_image(level0: &[u8], n: usize, format: TextureFormat) -> Image {
    let (data, levels) = with_mips(level0, n);
    let mut img = Image::new_uninit(Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 6 }, TextureDimension::D2, format, RenderAssetUsages::RENDER_WORLD);
    img.texture_descriptor.mip_level_count = levels;
    img.data = Some(data);
    img.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { mipmap_filter: ImageFilterMode::Linear, ..ImageSamplerDescriptor::linear() });
    img
}

/// Four cubes of packed words. The first three hold weights and filter; the last holds ids and
/// takes every second texel per mip.
fn surface_image(planes: &[u8], n: usize) -> Image {
    let ids = planes.len() / 4 * 3;
    let (mut data, levels) = with_mips(&planes[..ids], n);
    data.extend(planet_core::farmap::with_mips_picked(&planes[ids..], n));
    let mut img = Image::new_uninit(Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 24 }, TextureDimension::D2, TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD);
    img.texture_descriptor.mip_level_count = levels;
    img.data = Some(data);
    img.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::CubeArray), ..default() });
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { mipmap_filter: ImageFilterMode::Linear, ..ImageSamplerDescriptor::linear() });
    img
}

#[allow(clippy::too_many_arguments)]
fn update_farmap(
    planet: Res<PlanetRes>,
    mut state: ResMut<FarMapState>,
    terrain: Option<Res<crate::terrain::Terrain>>,
    mut images: ResMut<Assets<Image>>,
    mut terrain_mats: ResMut<Assets<crate::terrain_material::TerrainMaterial>>,
    mut waters: ResMut<Assets<crate::sky::WaterMaterial>>,
    mut impostors: ResMut<Assets<crate::sky::ImpostorMaterial>>,
    shells: Query<(&crate::view::Impostor, &MeshMaterial3d<crate::sky::ImpostorMaterial>)>,
) {
    if state.for_planet != Some(planet.id) {
        state.for_planet = Some(planet.id);
        state.loaded = None;
        state.task = planet.pgen.recipe.pieces.farmap.then(|| {
            let pgen = planet.pgen.clone();
            let n = pgen.recipe.piece_data.farmap.clone().unwrap_or_default().resolution;
            AsyncComputeTaskPool::get().spawn(async move {
                let t = std::time::Instant::now();
                let (maps, cached) = pgen.far_maps_cached(n, Some(&crate::env::cache_dir()), BAKE_THREADS);
                (maps, cached, t.elapsed().as_secs_f64() * 1e3)
            })
        });
    }
    if let Some((maps, cached, ms)) = state.task.as_mut().and_then(|t| block_on(future::poll_once(t))) {
        state.task = None;
        let spec = planet.pgen.recipe.piece_data.farmap.clone().unwrap_or_default();
        let texel = std::f64::consts::FRAC_PI_2 / maps.n as f64 * planet.radius;
        let water = &planet.pgen.recipe.water;
        let color = cube_image(&maps.color, maps.n, TextureFormat::Rgba8UnormSrgb);
        let normal = cube_image(&maps.normal, maps.n, TextureFormat::Rgba8Unorm);
        let surface = surface_image(&maps.surface, maps.n);
        let gpu = color.data.as_ref().map_or(0, Vec::len) + normal.data.as_ref().map_or(0, Vec::len);
        let surface_gpu = surface.data.as_ref().map_or(0, Vec::len);
        println!(
            "farmap: {} x {} per face, {} in {ms:.0} ms, {gpu} bytes of textures, {} bytes on disk, fade {:.0}..{:.0} m",
            maps.n,
            maps.n,
            if cached { "loaded" } else { "baked" },
            maps.color.len() + maps.normal.len() + maps.surface.len(),
            spec.fade_texels[0] * texel,
            spec.fade_texels[1] * texel,
        );
        let uniform = FarUniform {
            fade: Vec4::new((spec.fade_texels[0] * texel) as f32, (spec.fade_texels[1] * texel) as f32, spec.normal_strength, spec.occlusion),
            surface: crate::terrain_material::lin_pub(water.surface).truncate().extend(water.alpha),
            deep: crate::terrain_material::lin_pub(water.deep),
        };
        println!("farmap: {surface_gpu} bytes of surface data textures");
        state.loaded = Some(Loaded { color: images.add(color), normal: images.add(normal), surface: images.add(surface), uniform });
    }
    let Some(far) = state.loaded.clone() else { return };
    // The materials are made anew on a planet swap and the impostor's when its own map is ready:
    // fill whichever has none yet.
    if let Some(t) = &terrain
        && terrain_mats.get(&t.material).is_some_and(|m| m.extension.far_color.is_none())
        && let Some(mut m) = terrain_mats.get_mut(&t.material)
    {
        m.extension.far = far.uniform;
        m.extension.far_color = Some(far.color.clone());
        m.extension.far_normal = Some(far.normal.clone());
    }
    // Only the planet in play's: another planet's impostor keeps its own look.
    if let Some(t) = &terrain
        && waters.get(&t.water).is_some_and(|m| m.extension.far.fade.y == 0.0)
        && let Some(mut m) = waters.get_mut(&t.water)
    {
        m.extension.far = far.uniform;
    }
    for (i, material) in &shells {
        if i.0 == planet.id
            && impostors.get(&material.0).is_some_and(|m| m.extension.far_color.is_none())
            && let Some(mut m) = impostors.get_mut(&material.0)
        {
            m.extension.far = far.uniform;
            m.extension.far_color = Some(far.color.clone());
            m.extension.far_normal = Some(far.normal.clone());
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FarMapState>();
    app.add_systems(Update, update_farmap.in_set(crate::phases::Frame::World).after(crate::terrain::update_terrain));
}
