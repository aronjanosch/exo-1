//! Use the same oriented boxes for the collision world and both crews' views.
use super::{beacon, sites, tower};
use crate::{env::PlanetRes, origin::WorldPos, terrain::PlanetScene};
use bevy::{math::{DQuat, DVec3}, prelude::*};

#[derive(Clone, Copy)]
pub(super) enum Finish { Iron, Paint, Shell, Light, Crystal }

pub(super) fn parts(p: &PlanetRes, multiplayer: bool, mut block: impl FnMut(DVec3, DQuat, DVec3, Finish)) {
    use Finish::*;
    // The open side of the antenna faces the recoverable case, 2.5 m east.
    if let Some(b) = beacon(p) {
        let mut mast = |y, size, finish| block(b.pos + b.rot * DVec3::Y * y, b.rot, size, finish);
        mast(0.3, DVec3::new(1.7, 0.9, 1.7), Iron);
        mast(2., DVec3::new(0.35, 3., 0.35), Paint);
        mast(3.4, DVec3::new(2.4, 0.25, 0.25), Shell);
        mast(4., DVec3::new(0.6, 1., 0.6), Light);
    }
    // Solo already has a powered sentry here. In crew play only the radar mast remains.
    if multiplayer && let Some(t) = tower(p) {
        let mut mast = |y, size, finish| block(t.pos + t.rot * DVec3::Y * y, t.rot, size, finish);
        mast(1., DVec3::new(10., 2.5, 10.), Iron);
        mast(13., DVec3::new(5., 24., 5.), Paint);
        mast(24., DVec3::new(12., 2., 12.), Iron);
        mast(29., DVec3::new(1., 8., 1.), Iron);
        mast(34., DVec3::new(15., 4., 1.5), Shell);
    }
    if let Some(lab) = sites::research(p) {
        let mut module = |x, y, z, size, finish| block(lab.pos + lab.rot * DVec3::new(x, y, z), lab.rot, size, finish);
        module(0., 1., 0., DVec3::new(12., 2.5, 8.), Iron);
        module(0., 3.8, 0., DVec3::new(14., 3.1, 9.), Shell);
        module(0., 4., 4.5, DVec3::new(12., 1.1, 0.2), Light);
        module(0., 9., 0., DVec3::new(0.5, 8., 0.5), Iron);
        module(0., 13., 0., DVec3::new(4., 1., 2.), Paint);
    }
    if let Some(rock) = sites::anomaly(p) {
        for (x, z, height, tilt) in [(-4., 2., 6., 0.42), (0., 0., 10., 0.), (3., -1., 7., -0.35)] {
            let rot = rock.rot * DQuat::from_rotation_z(tilt) * DQuat::from_rotation_y(0.7);
            let base = rock.pos + rock.rot * DVec3::new(x, -0.5, z);
            block(base + rot * DVec3::Y * (height / 2.), rot, DVec3::new(2., height, 2.), Crystal);
            block(base + rot * DVec3::Y * height, rot, DVec3::new(2.05, 0.45, 2.05), Light);
        }
    }
}

pub(super) fn draw(commands: &mut Commands, p: &PlanetRes, multiplayer: bool, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>) {
    let finishes = [
        mats.add(Color::srgb(0.13, 0.16, 0.21)),
        mats.add(Color::srgb(0.96, 0.31, 0.04)),
        mats.add(Color::srgb(0.86, 0.86, 0.75)),
        mats.add(StandardMaterial { emissive: LinearRgba::rgb(0.3, 4., 5.), ..default() }),
        mats.add(Color::srgb(0.43, 0.15, 0.65)),
    ];
    let cube = meshes.add(Cuboid::from_size(Vec3::ONE));
    parts(p, multiplayer, |pos, rot, size, finish| {
        commands.spawn((Mesh3d(cube.clone()), MeshMaterial3d(finishes[finish as usize].clone()),
            Transform::from_rotation(rot.as_quat()).with_scale(size.as_vec3()), WorldPos(pos), PlanetScene(p.id)));
    });
}
