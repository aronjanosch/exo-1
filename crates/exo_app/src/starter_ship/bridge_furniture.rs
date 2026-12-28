//! Port command station, in the playable hull's body frame.
use bevy::math::{DQuat, DVec2, DVec3};

pub const CHAIR: DVec3 = DVec3::new(-1.85, 4.1, -9.75);
pub const EYE: DVec3 = DVec3::new(-1.85, 5.88, -9.83);
pub const EXIT: DVec3 = DVec3::new(-0.8, 4.1, -9.63);

/// Face centre, outward frame and active area for chart, port, starboard and status.
pub fn mounts() -> [(DVec3, DQuat, DVec2); 4] {
    [
        (0., 1.34, -0.96, 0., -0.44, 0.88, 0.55),
        (-0.68, 1.4, -0.76, 0.64, -0.38, 0.46, 0.345),
        (0.68, 1.4, -0.76, -0.64, -0.38, 0.46, 0.345),
        (0., 1.69, -1.06, 0., -0.12, 0.79, 0.105),
    ]
    .map(|(x, y, z, yaw, pitch, w, h)| {
        (
            CHAIR + DVec3::new(x, y, z),
            DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch),
            DVec2::new(w, h),
        )
    })
}
