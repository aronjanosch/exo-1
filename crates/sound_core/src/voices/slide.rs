//! A crate scraping over a deck plate: grainy stick-slip friction, the crate's own resonances, the
//! deck's body and now and then something loose inside.
use crate::Slide;
use crate::dsp::{Stereo, Band, Bank, Lp, Mode, Rng, SR, Smooth, Strike, decay, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

pub const VOICES: usize = 4;
const LEVEL: f32 = 0.185;
/// The crate's resonances: ratio to the lowest, decay time in s, gain.
const CRATE: [(f32, f32, f32); 4] = [(1.0, 0.012, 0.75), (1.73, 0.009, 0.6), (2.61, 0.007, 0.45), (4.17, 0.005, 0.3)];
/// How long a stopped voice rings on.
const TAIL_S: f32 = 0.45;

struct Voice {
    case: u32,
    rng: Rng,
    speed: Smooth,
    /// Friction on (1) or off (0).
    hold: Smooth,
    path: Path,
    mass: f32,
    /// 0 for the lightest crate, 1 for the heaviest.
    heft: f32,
    age: u32,
    tail: Option<u32>,
    grain: f32,
    grain_decay: f32,
    grain_in: u32,
    friction: Band,
    /// Takes the hiss off the friction noise.
    soften: Lp,
    body: [Lp; 2],
    /// The crate's resonances. They wander as it catches and lets go, or they would sing.
    crate_modes: [Mode; 4],
    /// The lowest of them.
    pitch: f32,
    /// Frequency and level factors: where they are and where they are heading.
    tune: [(f32, f32); 4],
    tune_to: [(f32, f32); 4],
    grains_left: u32,
    deck: Bank<2>,
    loose: Bank<3>,
    knock: Strike,
    rattle: Strike,
    rattle_in: u32,
    rattles_left: u32,
}

fn heft(mass: f32) -> f32 {
    (mass / 15.0).ln() / 16.0f32.ln()
}

impl Voice {
    fn new(s: &Slide, mut rng: Rng) -> Voice {
        let mass = sane(s.mass_kg, 1.0, 2000.0);
        // Heavier crates ring lower.
        let f = 270.0 * (15.0 / mass).powf(0.36) * rng.range(0.96, 1.04);
        let mut speed = Smooth::new(sane(s.speed_mps, 0.0, 8.0), 0.05, 0.08);
        speed.snap(speed.y);
        let mut hold = Smooth::new(0.0, 0.012, 0.035);
        hold.target = 1.0;
        Voice {
            case: s.case,
            speed,
            hold,
            path: Path::new(s.hear, Carry::Deck).with_wet(0.6),
            mass,
            heft: heft(mass).clamp(0.0, 1.0),
            age: 0,
            tail: None,
            grain: 0.0,
            grain_decay: decay(0.005),
            grain_in: 0,
            friction: Band::default(),
            soften: Lp::new(5000.0),
            body: [Lp::new(75.0); 2],
            crate_modes: CRATE.map(|(ratio, tau, gain)| Mode::driven(f * ratio, tau, gain)),
            pitch: f,
            tune: [(1.0, 1.0); 4],
            tune_to: [(1.0, 1.0); 4],
            grains_left: 0,
            deck: Bank::struck([(f * 0.47, 0.09, 1.0), (f * 1.21, 0.06, 0.5)]),
            loose: Bank::struck([(930.0, 0.018, 0.5), (1570.0, 0.014, 0.35), (2410.0, 0.009, 0.25)]),
            knock: Strike::default(),
            rattle: Strike::default(),
            rattle_in: samples(rng.range(0.1, 0.5)),
            rattles_left: 0,
            rng,
        }
    }

    fn follow(&mut self, s: &Slide) {
        self.speed.target = sane(s.speed_mps, 0.0, 8.0);
        self.path.set(s.hear);
    }

    /// Back before it rang out: it never stopped.
    fn resume(&mut self) {
        self.hold.target = 1.0;
        self.tail = None;
        self.knock = Strike::default();
    }

    /// The friction ends; `settle` when the case came to rest.
    fn stop(&mut self, settle: bool) {
        self.hold.target = 0.0;
        self.tail = Some(samples(TAIL_S));
        if settle {
            // Late enough that a case which only flickers out of the list never lands.
            self.knock = Strike::new(0.15, 0.009, 0.6);
        }
    }

    /// One small step toward the current tuning; a jump would click.
    fn wander(&mut self) {
        for (i, (ratio, tau, gain)) in CRATE.into_iter().enumerate() {
            let (f, g) = &mut self.tune[i];
            *f += (self.tune_to[i].0 - *f) * 0.12;
            *g += (self.tune_to[i].1 - *g) * 0.12;
            self.crate_modes[i].retune(Mode::driven(self.pitch * ratio * *f, tau, gain * *g));
        }
    }

    fn next(&mut self) -> Stereo {
        let speed = self.speed.next();
        let fast = speed / 8.0;
        if self.age.is_multiple_of(32) {
            self.wander();
            self.friction.set(220.0 - 120.0 * self.heft, (900.0 + 5200.0 * fast.sqrt()) * (1.0 - 0.35 * self.heft));
        }
        self.age = self.age.wrapping_add(1);

        // Stick-slip: the plate catches and lets go, faster the faster the crate moves.
        if self.grain_in == 0 {
            let rate = 11.0 + 17.0 * speed;
            self.grain_in = (SR / rate * self.rng.range(0.5, 1.6)) as u32;
            self.grain = self.rng.range(0.35, 1.0);
            if self.grains_left == 0 {
                self.grains_left = 2 + self.rng.u32() % 4;
                self.tune_to = std::array::from_fn(|_| (self.rng.range(0.8, 1.25), self.rng.range(0.25, 1.4)));
            }
            self.grains_left -= 1;
        }
        self.grain_in -= 1;
        self.grain *= self.grain_decay;

        if self.rattles_left == 0 && self.rattle_in == 0 {
            self.rattles_left = 2 + self.rng.u32() % 4;
        }
        if self.rattle_in == 0 {
            let amp = self.rng.range(0.3, 1.0) * fast.sqrt();
            self.rattle = Strike::new(0.0, 0.0008, amp);
            self.rattles_left -= 1;
            let gap = if self.rattles_left > 0 { self.rng.range(0.018, 0.05) } else { self.rng.range(0.25, 1.1) / (0.5 + fast) };
            self.rattle_in = samples(gap);
        }
        self.rattle_in -= 1;

        let drive = self.hold.next() * ((speed / 0.3).min(1.0)) * (0.72 + 0.28 * fast) * (0.95 + 0.1 * self.heft);
        let white = self.rng.noise();
        let grit = white * (0.1 + 1.9 * self.grain);
        let scrape = self.soften.process(self.friction.process(grit));
        let ring: f32 = self.crate_modes.iter_mut().map(|m| m.process(grit)).sum();
        let low = self.body[0].process(white);
        let low = self.body[1].process(low);
        let moving = drive * (scrape * (1.2 - 0.3 * self.heft) + ring * 0.65 + low * (1.2 + 2.6 * self.heft));

        let knock = self.knock.next(&mut self.rng);
        let hit = self.deck.process(knock) + 0.6 * knock * white;
        let loose = if self.tail.is_none() { self.rattle.next(&mut self.rng) } else { 0.0 };
        let loose = self.loose.process(loose + 0.15 * knock);

        // The ceiling keeps the grain spikes well under any slam.
        let x = LEVEL * (moving + (0.35 + 0.45 * self.heft) * hit + 0.9 * loose);
        self.path.process(soft_limit(x, 0.13, 0.25))
    }
}

/// Cases remembered, to tell a new one from one that was just there.
const KNOWN: usize = 64;
/// A case gone for less than this did not come to rest.
const BACK_S: f32 = 0.6;

pub struct Slides {
    voices: [Option<Voice>; VOICES],
    /// Case ids, and the samples each is remembered for once it has left the list.
    known: [Option<(u32, u32)>; KNOWN],
}

/// Which cases get a voice when there are more than voices.
fn weight(s: &Slide, voiced: bool) -> f32 {
    let speed = sane(s.speed_mps, 0.0, 8.0);
    let near = 1.0 / (1.0 + sane(s.hear.distance_m, 0.0, 10_000.0) / 20.0);
    // A voiced case keeps its place against an equal one.
    (0.2 + speed) * (1.0 + heft(sane(s.mass_kg, 1.0, 2000.0)).max(0.0)) * near * if voiced { 1.25 } else { 1.0 }
}

impl Slides {
    pub fn new() -> Slides {
        Slides { voices: std::array::from_fn(|_| None), known: [None; KNOWN] }
    }

    fn voiced(&self, case: u32) -> bool {
        self.voices.iter().flatten().any(|v| v.case == case && v.tail.is_none())
    }

    /// Notes what is in the list and returns those that have just broken loose.
    fn newcomers(&mut self, list: &[Slide]) -> [Option<Slide>; 2] {
        let mut new = [None; 2];
        for k in self.known.iter_mut().flatten() {
            if list.iter().any(|s| s.case == k.0) {
                k.1 = samples(BACK_S);
            }
        }
        for s in list.iter().take(KNOWN) {
            if self.known.iter().flatten().any(|k| k.0 == s.case) {
                continue;
            }
            if let Some(slot) = self.known.iter_mut().find(|k| k.is_none()) {
                *slot = Some((s.case, samples(BACK_S)));
                // Two are a clatter; more would only be louder.
                if let Some(n) = new.iter_mut().find(|n| n.is_none()) {
                    *n = Some(*s);
                }
            }
        }
        new
    }

    pub fn set(&mut self, list: &[Slide], edges: bool, rng: &mut Rng) -> [Option<Slide>; 2] {
        let new = self.newcomers(list);
        let mut chosen: [Option<(f32, Slide)>; VOICES] = [None; VOICES];
        for s in list {
            if chosen.iter().flatten().any(|(_, c)| c.case == s.case) {
                continue;
            }
            let w = weight(s, self.voiced(s.case));
            let rank = |c: &Option<(f32, Slide)>| c.map_or(-1.0, |c| c.0);
            if let Some(slot) = chosen.iter_mut().min_by(|a, b| rank(a).total_cmp(&rank(b)))
                && w > rank(slot)
            {
                *slot = Some((w, *s));
            }
        }
        for v in self.voices.iter_mut().flatten().filter(|v| v.tail.is_none()) {
            match chosen.iter().flatten().find(|(_, s)| s.case == v.case) {
                // A changed mass is another crate under a reused id.
                Some((_, s)) if sane(s.mass_kg, 1.0, 2000.0) == v.mass => v.follow(s),
                _ => v.stop(!list.iter().any(|s| s.case == v.case)),
            }
        }
        for (_, s) in chosen.iter().flatten() {
            if self.voiced(s.case) {
                continue;
            }
            // With every slot still ringing out, the case waits for a later frame.
            let back = self.voices.iter_mut().flatten().find(|v| v.case == s.case && v.mass == sane(s.mass_kg, 1.0, 2000.0));
            if let Some(v) = back {
                v.resume();
                v.follow(s);
            } else if let Some(slot) = self.voices.iter_mut().find(|v| v.is_none()) {
                *slot = Some(Voice::new(s, Rng::new(rng.u32().into())));
            }
        }
        // Cases found already sliding made their noise before the listener came.
        if edges { new } else { [None; 2] }
    }

    pub fn next(&mut self) -> Stereo {
        let mut sum = Stereo::default();
        // Forget the cases that have been gone for a while; `set` renews those still listed.
        for k in &mut self.known {
            if let Some((case, left)) = k
                && !self.voices.iter().flatten().any(|v| v.case == *case && v.tail.is_none())
            {
                *left -= 1;
                if *left == 0 {
                    *k = None;
                }
            }
        }
        for slot in &mut self.voices {
            let Some(v) = slot else { continue };
            sum += v.next();
            if let Some(tail) = &mut v.tail {
                *tail = tail.saturating_sub(1);
                if *tail == 0 {
                    *slot = None;
                }
            }
        }
        sum
    }

    pub fn active(&self) -> usize {
        self.voices.iter().flatten().count()
    }
}
