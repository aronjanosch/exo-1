//! A single slow tracer. Once released it never follows the target.
use glam::DVec3;

const RANGE: f64 = 1150.0;
const SPEED: f64 = 250.0;

#[derive(Default)]
pub struct Battery {
    pub offline: bool,
    pub locked: bool,
    pub bolt: Option<Bolt>,
    scan: f64,
    delay: f64,
}

pub struct Bolt {
    pub pos: DVec3,
    pub dir: DVec3,
    left: f64,
}

#[derive(Default)]
pub struct Events {
    pub warning: bool,
    pub fired: bool,
    pub hit: bool,
}

impl Battery {
    pub fn cut_power(&mut self) {
        self.offline = true;
        self.locked = false;
    }

    pub fn step(&mut self, dt: f64, muzzle: DVec3, target: DVec3, velocity: DVec3, flying: bool, clear: impl Fn(DVec3) -> bool) -> Events {
        let mut events = Events::default();
        if let Some(b) = &mut self.bolt {
            let travel = SPEED * dt;
            b.left -= travel;
            b.pos += b.dir * travel;
            if b.left <= 0.0 || !clear(b.pos) {
                self.bolt = None;
            } else if flying && b.pos.distance(target) < 10.0 {
                events.hit = true;
                self.bolt = None;
                // Let the pilot recover before the next volley.
                self.delay = 6.0;
            }
        }

        let distance = muzzle.distance(target);
        self.scan -= dt;
        if self.offline || !flying || distance > RANGE {
            self.locked = false;
            self.scan = 0.0;
            return events;
        }
        self.delay -= dt;
        if self.scan <= 0.0 || self.locked && self.delay <= 0.0 {
            self.scan = 0.15;
            let steps = (distance / 18.0).ceil() as usize;
            let visible = (1..steps).all(|i| clear(muzzle.lerp(target, i as f64 / steps as f64)));
            if visible && !self.locked {
                events.warning = true;
                self.delay = self.delay.max(3.0);
            }
            self.locked = visible;
        }
        if self.locked && self.delay <= 0.0 && self.bolt.is_none() {
            let mut aim = target - muzzle;
            for _ in 0..4 {
                aim = target - muzzle + velocity * (aim.length() / SPEED).min(5.0);
            }
            self.bolt = Some(Bolt { pos: muzzle, dir: aim.normalize_or_zero(), left: RANGE * 1.2 });
            events.fired = true;
            self.delay = 4.0;
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ridge_cover_evasion_and_cut_power() {
        for (cover, dodge, cut) in [(false, false, false), (true, false, false), (false, true, false), (false, false, true)] {
            let mut gun = Battery::default();
            let (mut warned, mut hits) = (false, 0);
            for tick in 0..400 {
                if cut && tick == 90 {
                    gun.cut_power();
                }
                let x = if dodge { (tick - 190).max(0) as f64 } else { 0.0 };
                let e = gun.step(1.0 / 60.0, DVec3::ZERO, DVec3::new(x, 0.0, 500.0), DVec3::ZERO, true, |p| !cover || !(200.0..300.0).contains(&p.z));
                assert!(!e.fired || warned);
                warned |= e.warning;
                hits += usize::from(e.hit);
            }
            assert_eq!(warned, !cover);
            assert_eq!(hits, usize::from(!cover && !dodge && !cut));
        }
    }
}
