//! Bearing-only search. Crossing two rays reduces range uncertainty. Flying straight
//! at the source cannot provide the same baseline, even after a long flight.
use glam::DVec3;

#[derive(Clone, Copy, Debug)]
pub struct Bearing {
    origin: DVec3,
    ray: DVec3,
}

impl Bearing {
    pub fn new(origin: DVec3, target: DVec3, up: DVec3, bias: f64) -> Self {
        let ray = (target - origin).normalize_or_zero();
        Self { origin, ray: (ray + up.cross(ray) * bias).normalize_or_zero() }
    }

    pub fn estimate(self, range: f64) -> DVec3 {
        self.origin + self.ray * range
    }

    pub fn cross(self, second: Self) -> Option<DVec3> {
        let baseline = second.origin - self.origin;
        let normal = self.ray.cross(second.ray);
        let sin2 = normal.length_squared();
        if baseline.length() < 120.0 || sin2 < 0.01 {
            return None;
        }
        let a = baseline.cross(second.ray).dot(normal) / sin2;
        let b = baseline.cross(self.ray).dot(normal) / sin2;
        let left = self.estimate(a);
        let right = second.estimate(b);
        (a > 0.0 && b > 0.0 && left.distance(right) < 120.0).then(|| left.midpoint(right))
    }
}

pub fn in_beam(forward: DVec3, offset: DVec3) -> bool {
    offset.length() <= 4000.0 && forward.dot(offset.normalize_or_zero()) >= 30_f64.to_radians().cos()
}
