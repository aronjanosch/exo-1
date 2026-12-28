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
        module(0., 5.45, 0., DVec3::new(14.6, 0.35, 9.6), Iron);
        for x in [-6.3, 6.3] {
            for z in [-3.8, 3.8] {
                module(x, 1.2, z, DVec3::new(1., 3., 1.), Paint);
            }
        }
        for x in [-5., -2.5, 0., 2.5, 5.] {
            module(x, 4., 4.5, DVec3::new(2.25, 1.05, 0.18), Light);
        }
        // The shutter is sealed. Its hood and the cable housings share the mast's orange.
        module(0., 1.35, 4.6, DVec3::new(3.6, 2.8, 1.6), Paint);
        module(0., 1.15, 5.4, DVec3::new(2.6, 2.3, 0.2), Iron);
        module(0., 2.55, 5.4, DVec3::new(2.1, 0.13, 0.15), Light);
        module(0., 2.95, 5., DVec3::new(4.5, 0.35, 2.6), Iron);
        module(3.7, 6.3, -1., DVec3::new(3.4, 1.4, 4.), Paint);
        module(3.7, 7.2, -1., DVec3::new(2.8, 0.4, 3.4), Shell);
        module(-2.8, 6., 1., DVec3::new(3., 0.8, 2.5), Shell);
        module(-2.8, 9.4, 1., DVec3::new(0.5, 6., 0.5), Iron);
        module(-2.8, 12.5, 1., DVec3::new(4., 1., 2.), Paint);
        module(-2.8, 13.35, 1., DVec3::splat(0.7), Light);
    }
    if let Some(rock) = sites::anomaly(p) {
        // Lean away from the common root in both axes so a cluster reads from orbit and on foot.
        for (x, z, height, width) in [
            (0.2, -0.15, 10., 1.9), (-1.6, 1.5, 7.2, 1.55), (1.7, -1.8, 6.8, 1.25),
            (-1.8, -1.5, 4., 1.2), (2.3, 1.4, 4.8, 1.), (0.1, 3., 3.6, 0.75), (-0.7, -3.4, 2.9, 0.85),
        ] {
            let base = rock.pos + rock.rot * DVec3::new(x, -0.45, z);
            let dir = DVec3::new(x, 3.8, z).normalize();
            let rot = rock.rot * DQuat::from_rotation_arc(DVec3::Y, dir) * DQuat::from_rotation_y(x + z);
            block(base, rot, DVec3::new(3.5, 2.9, 3.3), Iron);
            block(base + rot * DVec3::Y * (height / 2.), rot, DVec3::new(width, height, width), Crystal);
            let tip = rot * DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4);
            block(base + rot * DVec3::Y * height, tip, DVec3::splat(width * 0.83), Light);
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
