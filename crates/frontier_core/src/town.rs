//! The people of the port and the one thing that is going on there.
//!
//! The fog catcher feeds fizz down a pipe to the dock. The lamplighter has tapped the pipe at the
//! shed, for a foundling that floats, eats fizz and grows: a lump. Nothing here is a quest
//! stage. The tank, the price, the lump's size and who stands where follow from the same few
//! daily rules, whatever the crew does or leaves alone.
//!
//! The state moves once a day, at midnight; where somebody is at a given moment is worked out
//! from the state and the clock alone. So a crew that comes back after 40 days costs 40 small
//! steps, and gets the same town as one that stayed and watched.
use crate::Rng;
use std::collections::BTreeMap;

pub type Day = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Job {
    Dockkeeper,
    Cook,
    Storekeeper,
    Mechanic,
    /// Has the lump.
    Lamplighter,
    /// Helps out and stands about: everybody else.
    Hand,
}

/// Where people can be. `Home` carries the house's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Spot {
    Dock,
    Canteen,
    Store,
    Workshop,
    Catcher,
    Shed,
    Plaza,
    Lookout,
    Home(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doing {
    Sleeping,
    Working,
    Eating,
    Strolling,
    Queueing,
    LightingLamps,
    /// To the shed with a bucket, a blanket under the arm.
    CarryingBucket,
    /// Sits and looks at the sky.
    Moping,
    /// Head back, mouth open.
    Gaping,
    MindingLump,
}

/// What someone can know and pass on. In rising order of how much it is worth telling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fact {
    /// The dock is short of fizz.
    DockShort,
    /// The lamplighter buys every blanket and is never at supper.
    Blankets,
    /// The lamps stay dark.
    LampsDark,
    /// The crew opened the catcher wide.
    CatcherWide,
    /// The crew shut the tap at the shed.
    TapShut,
    /// There is a lump.
    Lump,
    /// The lump went through the shed's roof.
    RoofGone,
    /// The lump was let go from the lookout.
    LetGo,
}

/// How someone came to know a thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub day: Day,
    /// None: saw it.
    pub from: Option<u16>,
    pub hops: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub name: String,
    pub job: Job,
    pub home: u16,
    pub knows: BTreeMap<Fact, Heard>,
}

/// What the lump is up to: follows from its size, the tap and who knows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LumpAt {
    /// In the shed, humming.
    InShed,
    /// Tied to what is left of the shed, over the roofs.
    OverShed,
    /// Tied over the plaza with the port's lamp hung under it.
    Lantern,
    /// Too light on fizz to float: lies before the shed.
    Grounded,
    /// Let go.
    Gone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Town {
    pub seed: u64,
    pub day: Day,
    pub people: Vec<Person>,
    /// Fizz in the dock's tank and what a top-up costs against the usual 1.
    pub tank: f64,
    pub price: f64,
    pub tap_open: bool,
    pub catcher_wide: bool,
    /// The lamplighter has told somebody, or was asked: no more hiding.
    pub in_the_open: bool,
    /// Size: 1 when the crew first lands.
    pub lump: f64,
    pub lump_at: LumpAt,
    /// How the last day went (fizz caught, taken at the tap, into the tank, sold).
    pub flow: Flow,
    /// Days in a row the dock ran short.
    pub short_days: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    pub caught: f64,
    pub tapped: f64,
    pub sold: f64,
}

/// What a crew can do. All of it can be done by anyone, at any time, in any order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Turn the tap at the shed. It says nothing about what hangs on it.
    ShutTap,
    OpenTap,
    /// Crank the catcher's sails wide: one holds the crank, one calls the gauge at the dock, or
    /// one runs back and forth.
    WidenCatcher,
    /// Knock at the shed and ask the lamplighter.
    AskLamplighter,
}

pub const TANK_MAX: f64 = 300.0;
/// Under this the dock turns people away.
pub const TANK_SHORT: f64 = 45.0;
/// The lump fits the shed up to here, floats from here.
pub const SHED_FITS: f64 = 1.5;
pub const FLOATS_FROM: f64 = 0.45;

const NAMES: [&str; 24] = [
    "Bruk", "Pemmel", "Sisk", "Dorrin", "Ottla", "Wim", "Quill", "Tave", "Hobbe", "Lunt", "Marrow", "Fenk", "Jorpe", "Nib", "Ruddle", "Skaa", "Tolly", "Umber", "Vesk", "Yarrow", "Zill", "Crumb", "Eddle", "Gosk",
];

impl Town {
    /// The port on the day the crew first lands.
    pub fn new(seed: u64, people: usize, homes: usize) -> Town {
        let jobs = [Job::Dockkeeper, Job::Cook, Job::Storekeeper, Job::Mechanic, Job::Lamplighter];
        let people = (0..people.max(jobs.len()))
            .map(|i| Person {
                name: if i < NAMES.len() { NAMES[i].to_string() } else { format!("{} {}", NAMES[i % NAMES.len()], i / NAMES.len() + 1) },
                job: jobs.get(i).copied().unwrap_or(Job::Hand),
                home: (i % homes.max(1)) as u16,
                knows: BTreeMap::new(),
            })
            .collect();
        let mut t = Town {
            seed,
            day: 0,
            people,
            tank: 95.0,
            price: 1.35,
            tap_open: true,
            catcher_wide: false,
            in_the_open: false,
            lump: 1.0,
            lump_at: LumpAt::InShed,
            flow: Flow { caught: 100.0, tapped: 42.0, sold: 58.0 },
            short_days: 0,
        };
        // What is already talked about.
        t.saw(Job::Dockkeeper, Fact::DockShort);
        t.saw(Job::Storekeeper, Fact::Blankets);
        t.saw(Job::Cook, Fact::Blankets);
        t.saw(Job::Lamplighter, Fact::Lump);
        t
    }

    fn saw(&mut self, job: Job, f: Fact) {
        let day = self.day;
        for p in self.people.iter_mut().filter(|p| p.job == job) {
            p.knows.entry(f).or_insert(Heard { day, from: None, hops: 0 });
        }
    }

    fn all_saw(&mut self, f: Fact) {
        let day = self.day;
        for p in &mut self.people {
            p.knows.entry(f).or_insert(Heard { day, from: None, hops: 0 });
        }
    }

    pub fn act(&mut self, a: Act) {
        match a {
            Act::ShutTap if self.tap_open => {
                self.tap_open = false;
                self.saw(Job::Lamplighter, Fact::TapShut);
                // The lamplighter keeps quiet; without a second pair of eyes nobody could ever
                // name the crew's doing.
                self.saw(Job::Mechanic, Fact::TapShut);
            }
            Act::OpenTap => self.tap_open = true,
            Act::WidenCatcher if !self.catcher_wide => {
                self.catcher_wide = true;
                self.saw(Job::Dockkeeper, Fact::CatcherWide);
                self.saw(Job::Mechanic, Fact::CatcherWide);
            }
            Act::AskLamplighter => self.in_the_open = true,
            _ => {}
        }
    }

    pub fn advance(&mut self, days: u32) {
        for _ in 0..days {
            self.night();
        }
    }

    /// One day's end: fizz, lump, price, talk.
    fn night(&mut self) {
        self.day += 1;
        let mut rng = Rng::derive(self.seed, 0xda7_0000 + self.day as u64);
        let caught = 100.0 * rng.range(0.85, 1.15) * if self.catcher_wide { 1.75 } else { 1.0 };
        let here = !matches!(self.lump_at, LumpAt::Gone);
        let hungry = if here { 42.0 * self.lump.powf(0.75) } else { 0.0 };
        let tapped = if self.tap_open { hungry.min(caught * 0.9) } else { 0.0 };
        if here {
            let fed = if hungry > 0.0 { tapped / hungry } else { 0.0 };
            // Grows fed, dwindles hungry; full grown at 3.
            self.lump *= if fed > 0.8 { 1.0 + 0.07 * (1.0 - self.lump / 3.0) } else { 0.92 + 0.08 * fed };
        }
        // Passing ships and the port itself buy less when it is dear.
        let wanted = 72.0 / self.price * rng.range(0.9, 1.1);
        let sold = wanted.min(self.tank + caught - tapped);
        self.tank = (self.tank + caught - tapped - sold).clamp(0.0, TANK_MAX);
        let goal = (1.9 - 1.4 * self.tank / 180.0).clamp(0.6, 3.0) * if self.tank < TANK_SHORT { 1.5 } else { 1.0 };
        self.price += (goal - self.price) * 0.35;
        self.short_days = if self.tank < TANK_SHORT { self.short_days + 1 } else { 0 };
        self.flow = Flow { caught, tapped, sold };
        self.move_lump();
        self.look_around();
        self.gossip(&mut rng);
    }

    fn move_lump(&mut self) {
        let was = self.lump_at;
        self.lump_at = match was {
            LumpAt::Gone => LumpAt::Gone,
            // Asked and then cut off, the lamplighter lets it go while it still floats.
            _ if !self.tap_open && self.in_the_open && self.lump >= FLOATS_FROM => LumpAt::Gone,
            _ if self.lump < FLOATS_FROM => LumpAt::Grounded,
            _ if self.lump > SHED_FITS || was == LumpAt::OverShed || was == LumpAt::Lantern => {
                // No secret and fizz enough for both: the port makes it its lamp.
                if self.in_the_open && self.catcher_wide { LumpAt::Lantern } else { LumpAt::OverShed }
            }
            _ => LumpAt::InShed,
        };
        if self.lump_at != was {
            match self.lump_at {
                LumpAt::OverShed => { self.all_saw(Fact::Lump); self.all_saw(Fact::RoofGone); }
                LumpAt::Lantern => self.all_saw(Fact::Lump),
                LumpAt::Gone => self.saw(Job::Lamplighter, Fact::LetGo),
                LumpAt::Grounded => self.saw(Job::Lamplighter, Fact::LampsDark),
                LumpAt::InShed => {}
            }
        }
    }

    /// People notice what is in front of them.
    fn look_around(&mut self) {
        if self.tank < TANK_SHORT {
            self.saw(Job::Dockkeeper, Fact::DockShort);
        } else if self.short_days == 0 && self.tank > 120.0 {
            // Old news is no news.
            for p in &mut self.people {
                p.knows.remove(&Fact::DockShort);
            }
        }
        if !self.lamps_lit() {
            self.saw(Job::Cook, Fact::LampsDark);
        }
        if self.in_the_open {
            self.saw(Job::Cook, Fact::Lump);
        }
    }

    /// At table: everyone hears from two others the best thing they have not heard.
    fn gossip(&mut self, rng: &mut Rng) {
        let n = self.people.len() as u32;
        for _ in 0..2 * n {
            let (a, b) = (rng.count(0, n - 1) as usize, rng.count(0, n - 1) as usize);
            // The lamplighter keeps quiet and is not told.
            if a == b || self.people[a].job == Job::Lamplighter && !self.in_the_open || rng.unit() > 0.6 {
                continue;
            }
            let news = self.people[a].knows.iter().rev().find(|(f, h)| h.hops < 6 && !self.people[b].knows.contains_key(f)).map(|(f, h)| (*f, h.hops));
            if let Some((f, hops)) = news {
                self.people[b].knows.insert(f, Heard { day: self.day, from: Some(a as u16), hops: hops + 1 });
            }
        }
    }

    /// The lamplighter lights them unless there is something worse to do.
    pub fn lamps_lit(&self) -> bool {
        !matches!(self.lump_at, LumpAt::Grounded)
    }

    pub fn dock_open(&self, hour: f64) -> bool {
        if self.tank < TANK_SHORT { (8.0..12.0).contains(&hour) } else { (7.0..20.0).contains(&hour) }
    }

    /// How high the lump's middle floats over the ground, and how big it is across (m).
    pub fn lump_shape(&self) -> (f64, f64) {
        let across = 2.6 * self.lump.cbrt() * if self.lump > SHED_FITS { 1.6 } else { 1.0 };
        match self.lump_at {
            LumpAt::OverShed | LumpAt::Lantern => (9.0 + 4.0 * self.lump, across),
            LumpAt::Gone => (0.0, 0.0),
            _ => (across / 2.0, across),
        }
    }

    /// Someone's day: from which hour they are where, doing what. Sorted, the first at 0.
    pub fn plan(&self, who: usize) -> Vec<(f64, Spot, Doing)> {
        use Doing::*;
        let p = &self.people[who];
        let mut rng = Rng::derive(self.seed ^ (who as u64) << 32, 0x9_1a0 + self.day as u64);
        let home = Spot::Home(p.home);
        let short = self.tank < TANK_SHORT;
        let first_days = |f: Fact| p.knows.get(&f).is_some_and(|h| self.day < h.day + 4);
        let evening = match rng.count(0, 3) {
            _ if first_days(Fact::RoofGone) => (Spot::Shed, Gaping),
            _ if self.lump_at == LumpAt::Lantern => (Spot::Plaza, Gaping),
            0 => (Spot::Lookout, Strolling),
            1 => (Spot::Canteen, Eating),
            _ => (Spot::Plaza, Strolling),
        };
        let mut v = match p.job {
            Job::Dockkeeper if short => vec![(6.5, Spot::Dock, Working), (12.0, Spot::Catcher, Working), (15.0, Spot::Canteen, Eating), (16.5, Spot::Dock, Working), (20.0, home, Sleeping)],
            Job::Dockkeeper => vec![(6.5, Spot::Dock, Working), (12.0, Spot::Canteen, Eating), (13.0, Spot::Dock, Working), (20.0, evening.0, evening.1), (22.0, home, Sleeping)],
            Job::Cook => vec![(6.0, Spot::Canteen, Working), (21.5, home, Sleeping)],
            Job::Storekeeper => vec![(8.0, Spot::Store, Working), (12.5, Spot::Canteen, Eating), (13.5, Spot::Store, Working), (18.0, evening.0, evening.1), (22.0, home, Sleeping)],
            Job::Mechanic => vec![(8.0, Spot::Workshop, Working), (12.0, Spot::Canteen, Eating), (13.0, Spot::Workshop, Working), (18.0, evening.0, evening.1), (21.5, home, Sleeping)],
            Job::Lamplighter => match self.lump_at {
                LumpAt::InShed => vec![(6.0, Spot::Plaza, LightingLamps), (7.0, home, Sleeping), (13.5, Spot::Store, Strolling), (15.0, Spot::Shed, CarryingBucket), (17.5, Spot::Plaza, LightingLamps), (18.5, Spot::Dock, LightingLamps), (19.5, Spot::Shed, CarryingBucket), (23.0, home, Sleeping)],
                LumpAt::OverShed => vec![(6.0, Spot::Plaza, LightingLamps), (7.0, home, Sleeping), (12.0, Spot::Shed, MindingLump), (17.5, Spot::Plaza, LightingLamps), (18.5, Spot::Shed, MindingLump), (23.0, home, Sleeping)],
                LumpAt::Lantern => vec![(6.0, Spot::Plaza, MindingLump), (8.0, home, Sleeping), (12.5, Spot::Canteen, Eating), (14.0, Spot::Plaza, MindingLump), (23.0, home, Sleeping)],
                LumpAt::Grounded => vec![(8.0, Spot::Shed, Moping), (22.0, home, Sleeping)],
                LumpAt::Gone => vec![(6.0, Spot::Plaza, LightingLamps), (7.0, home, Sleeping), (12.5, Spot::Canteen, Eating), (14.0, Spot::Lookout, Moping), (17.5, Spot::Plaza, LightingLamps), (18.5, Spot::Lookout, Moping), (22.0, home, Sleeping)],
            },
            Job::Hand => {
                let work = [Spot::Workshop, Spot::Store, Spot::Dock, Spot::Plaza][rng.count(0, 3) as usize];
                // Every other one waits for fizz in the morning when it is short.
                let morning = if short && rng.unit() < 0.5 { (7.5, Spot::Dock, Queueing) } else { (8.0, work, Working) };
                vec![morning, (12.0, Spot::Canteen, Eating), (13.0, work, Working), (17.5, evening.0, evening.1), (21.5, home, Sleeping)]
            }
        };
        for e in &mut v {
            e.0 += rng.range(-0.3, 0.3);
        }
        v.insert(0, (0.0, home, Sleeping));
        v
    }

    /// A number that differs when anything about the town does.
    pub fn print(&self) -> u64 {
        format!("{self:?}").bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }
}
