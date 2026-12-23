//! The border between Avian and the cores. Since 0.8 Avian keeps only world positions in `f64`;
//! velocities, rotations and shapes are `f32`. The cores compute in `f64`: what is read from
//! Avian goes through `wide()`, what is written back is narrowed at the assignment.

use bevy::math::{DQuat, DVec3, Quat, Vec3};

pub trait Wide {
    type Out;
    fn wide(self) -> Self::Out;
}

impl Wide for f32 {
    type Out = f64;
    fn wide(self) -> f64 {
        self.into()
    }
}

impl Wide for Vec3 {
    type Out = DVec3;
    fn wide(self) -> DVec3 {
        self.as_dvec3()
    }
}

impl Wide for Quat {
    type Out = DQuat;
    /// A unit `f32` quaternion is off by 1e-7 in `f64` and would scale what it turns, so it is
    /// normalised again.
    fn wide(self) -> DQuat {
        self.as_dquat().normalize()
    }
}
