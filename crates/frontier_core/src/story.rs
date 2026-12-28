//! What the port shows and says at a given moment, as things in a place: something to see, hear
//! or read. Clues, consequences and prices all come out of here, worked out from the town. A
//! crew notices what it comes near enough to; nothing is pushed at it.
use crate::ground::Ground;
use crate::layout::built::{Built, EASY_MAX_DEG, Reach, WALKER_MAX_DEG};
use crate::layout::{Layout, Role};
use crate::town::*;
use glam::DVec2;
use std::collections::BTreeMap;

/// Real seconds in one hour of the port (a 20 minute day).
pub const HOUR_S: f64 = 50.0;
/// The residents' pace (m/s).
const STROLL: f64 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sense {
    /// Seen from as far as the thing's size allows.
    See,
    Hear,
    /// Only from close by.
    Read,
}

/// What it tells about the matter with the fizz.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tells {
    Nothing,
    /// Something is wrong with the fizz.
    Short,
    /// Where it goes: the pipe is tapped at the shed.
    Leak,
    /// The lamplighter is up to something.
    Odd,
    /// Something lives in there, and why.
    Why,
    /// One half of a moment: says nothing alone, everything when someone elsewhere gets the
    /// other half at the same time.
    Beat,
}

/// How the port gives the matter away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clues {
    /// Everything can be seen all day: frost to the shed, a hum, a gap in the door.
    Loud,
    /// Only from close by, and nothing leads there.
    Quiet,
    /// Quiet, and the lump drinks in gulps: the needle at the dock drops at the moment the shed
    /// gulps.
    Beats,
    /// The same gulps, and the tap is inside: no one place shows both the loss and the taker.
    /// Alone one has to catch both halves one after the other.
    Split,
}
pub const CLUES: [Clues; 4] = [Clues::Loud, Clues::Quiet, Clues::Beats, Clues::Split];

/// The lump drinks every so many hours (75 s) for so long (8 s).
pub const GULP_EVERY_H: f64 = 1.5;
const GULP_H: f64 = 0.16;

#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    /// The same thing in two visits has the same key; what it says may differ.
    pub key: &'static str,
    pub at: DVec2,
    /// Height of the thing over the ground (m).
    pub up: f64,
    pub range: f64,
    pub sense: Sense,
    pub tells: Tells,
    pub text: String,
}

/// The port as a stage: the plan, the ground, the ways between the spots.
pub struct Stage<'a> {
    pub layout: &'a Layout,
    pub built: &'a Built,
    spots: BTreeMap<Spot, DVec2>,
    walks: BTreeMap<(Spot, Spot), Vec<DVec2>>,
    /// Where the tap sits on the pipe.
    pub tap: DVec2,
    pub clues: Clues,
}

impl<'a> Stage<'a> {
    /// None when the plan lacks a place the matter needs.
    pub fn new(layout: &'a Layout, built: &'a Built, clues: Clues) -> Option<Stage<'a>> {
        let door = |r| layout.find(r).map(|b| b.door());
        let mut spots = BTreeMap::from([
            (Spot::Dock, door(Role::Dock)?),
            (Spot::Canteen, door(Role::Canteen)?),
            (Spot::Store, door(Role::Store)?),
            (Spot::Workshop, door(Role::Workshop)?),
            (Spot::Catcher, door(Role::Condenser)?),
            (Spot::Shed, door(Role::Shed)?),
            (Spot::Plaza, layout.plaza.at),
            (Spot::Lookout, layout.lookout.at),
        ]);
        for (i, h) in layout.homes().enumerate() {
            spots.insert(Spot::Home(i as u16), h.door());
        }
        let shed = door(Role::Shed)?;
        let tap = *layout.pipe.iter().min_by(|a, b| a.distance(shed).total_cmp(&b.distance(shed)))?;
        let mut walks = BTreeMap::new();
        for (&a, &p) in &spots {
            let easy: Reach = built.habits(p, EASY_MAX_DEG);
            let mut hard: Option<Reach> = None;
            for (&b, &q) in &spots {
                let way = built.walk(&easy, q).or_else(|| built.walk(hard.get_or_insert_with(|| built.habits(p, WALKER_MAX_DEG)), q));
                walks.insert((a, b), way.unwrap_or_else(|| vec![p, q]));
            }
        }
        Some(Stage { layout, built, spots, walks, tap, clues })
    }

    pub fn homes(&self) -> usize {
        self.layout.homes().count()
    }

    pub fn spot(&self, s: Spot) -> DVec2 {
        self.spots.get(&s).copied().unwrap_or(self.layout.plaza.at)
    }

    /// Where someone is at an hour of the town's day, what they do, and whether they are on the way.
    pub fn whereabouts(&self, town: &Town, who: usize, hour: f64) -> (DVec2, Doing, bool) {
        let plan = town.plan(who);
        self.on_plan(&plan, who, hour)
    }

    fn on_plan(&self, plan: &[(f64, Spot, Doing)], who: usize, hour: f64) -> (DVec2, Doing, bool) {
        let i = plan.iter().rposition(|e| e.0 <= hour).unwrap_or(0);
        let (from_h, spot, doing) = plan[i];
        let stand = self.spot(spot) + DVec2::from_angle(who as f64 * 2.4) * (0.8 + 0.25 * (who % 6) as f64);
        if i > 0 && let Some(way) = self.walks.get(&(plan[i - 1].1, spot)) {
            let mut left = (hour - from_h) * HOUR_S * STROLL;
            for w in way.windows(2) {
                let d = w[0].distance(w[1]);
                if left < d {
                    return (w[0].lerp(w[1], left / d), doing, true);
                }
                left -= d;
            }
        }
        (stand, doing, false)
    }

    /// Everything there is to notice at this hour.
    pub fn sights(&self, t: &Town, hour: f64) -> Vec<Sight> {
        let mut v: Vec<Sight> = Vec::new();
        let mut put = |key, at: DVec2, up, range, sense, tells, text: String| v.push(Sight { key, at, up, range, sense, tells, text });
        use Sense::*;
        use Tells::*;
        let (dock, shed, plaza) = (self.spot(Spot::Dock), self.spot(Spot::Shed), self.spot(Spot::Plaza));
        let short = t.tank < TANK_SHORT;
        let night = !(6.0..18.5).contains(&hour);

        // The machine's side of it.
        let low = t.tank < 120.0;
        put("gauge", dock, 2.0, 7.0, Read, if low { Short } else { Nothing }, match () {
            _ if short => "tank gauge on the red pin, needle twitching".into(),
            _ if low => "tank gauge under half; a pencil line for every evening, each a bit lower".into(),
            _ => "tank gauge near full".into(),
        });
        put("price", dock, 2.5, 14.0, Read, if t.price > 1.2 { Short } else { Nothing }, format!("price board: top-up at {:.1} times the usual", t.price));
        if t.price < 0.8 {
            put("banner", dock, 8.0, 150.0, See, Nothing, "a banner over the dock: FIZZ CHEAP, TAKE TWO".into());
        }
        if short {
            put("shutter", dock, 3.0, 60.0, See, Short, "dock shutter half down, chalked SOLD OUT BY NOON".into());
        }
        if t.tap_open && t.lump_at != LumpAt::Gone {
            if self.clues == Clues::Loud {
                put("frost", self.tap, 0.4, 16.0, See, Leak, "the pipe is white with frost down to the shed and bare beyond it".into());
            }
            if self.clues == Clues::Split {
                put("hatch", self.tap, 0.5, 5.0, Read, Odd, "a locked hatch in the shed's wall, right where the pipe goes by".into());
            } else {
                put("tap", self.tap, 0.5, if self.clues == Clues::Loud { 5.0 } else { 3.0 }, Read, Leak, "a brass tap on the pipe, a hose into the shed wall".into());
            }
            if matches!(self.clues, Clues::Beats | Clues::Split) && hour.rem_euclid(GULP_EVERY_H) < GULP_H {
                put("needle", dock, 2.0, 9.0, See, Beat, "clack: the needle drops a finger's width, just now".into());
                put("gulp", shed, 1.0, 14.0, Hear, Beat, "GLUP, says the shed, just now".into());
                put("knock", self.tap, 0.4, 8.0, Hear, Beat, "the pipe knocks, just now, uphill to downhill".into());
            }
        } else if !t.tap_open {
            put("tap", self.tap, 0.5, 5.0, Read, Leak, "the tap by the shed, shut".into());
        }
        let catcher = self.layout.find(Role::Condenser).map_or(plaza, |b| b.at);
        put("sails", catcher, 13.0, 260.0, See, Nothing, if t.catcher_wide { "the fog catcher's sails stand out wide".into() } else { "the fog catcher's sails, half furled".into() });

        // The lump itself.
        let (high, across) = t.lump_shape();
        match t.lump_at {
            LumpAt::InShed => {
                if self.clues == Clues::Loud {
                    put("hum", shed, 1.0, 13.0, Hear, Odd, "a low hum from the shed, two notes, content".into());
                }
                put("lump", shed, 1.2, if self.clues == Clues::Loud { 3.0 } else { 1.8 }, See, Why, "through the gap in the door: something round and pale, bobbing on a leash".into());
            }
            LumpAt::OverShed => put("lump", shed, high, 40.0 * across, See, Why, "a pale lump the size of a hut floats on a rope over a shed with no roof".into()),
            LumpAt::Lantern => put("lump", plaza, high, 40.0 * across, See, Why, "the lump floats over the plaza with the port's big lamp hung under it".into()),
            LumpAt::Grounded => put("lump", shed + (self.tap - shed) * 0.5, 0.8, 30.0, See, Why, "a slack grey thing under blankets in front of the shed".into()),
            LumpAt::Gone => {
                put("shed", shed, 1.5, 12.0, See, Nothing, "the shed stands open and empty, a leash on the nail".into());
                put("lump", self.spot(Spot::Lookout), 90.0, 320.0, See, Why, "far up over the lookout, a pale dot that does not move off".into());
            }
        }
        if night {
            if t.lamps_lit() {
                put("lamps", plaza, 4.0, 200.0, See, Nothing, if t.lump_at == LumpAt::Lantern { "one great light over the plaza".into() } else { "a string of lamps along the ways".into() });
            } else {
                put("lamps", plaza, 4.0, 200.0, See, Odd, "not one lamp lit".into());
            }
        }
        let store = self.spot(Spot::Store);
        if matches!(t.lump_at, LumpAt::InShed | LumpAt::Grounded) {
            put("shelf", store, 1.5, 6.0, Read, Odd, "the store's blanket shelf is bare: 'ask O.'".into());
        } else if t.short_days > 3 {
            put("shelf", store, 1.5, 6.0, Read, Short, "bottled fizz on the store's shelf, at a shameless price".into());
        }

        // The people's side of it.
        let day: Vec<_> = (0..t.people.len()).map(|i| self.on_plan(&t.plan(i), i, hour)).collect();
        let mut queue = 0;
        let mut said: Vec<(Fact, DVec2)> = Vec::new();
        for (i, &(at, doing, moving)) in day.iter().enumerate() {
            let p = &t.people[i];
            match doing {
                Doing::Queueing if !moving => queue += 1,
                Doing::CarryingBucket if moving => put("bucket", at, 1.2, 45.0, See, Odd, format!("{} hurries along with a bucket and a blanket", p.name)),
                Doing::CarryingBucket => put("keeper", at, 1.2, 10.0, See, Why, format!("{} sits in the shed door and hums back at it", p.name)),
                Doing::MindingLump => put("keeper", at, 1.2, 40.0, See, Nothing, format!("{} holds the rope and beams", p.name)),
                Doing::Moping => put("keeper", at, 1.2, 40.0, See, Odd, format!("{} sits and looks at {}", p.name, if t.lump_at == LumpAt::Gone { "the sky" } else { "the blankets" })),
                _ => {}
            }
            // Two or more together talk; what they say is what the first one knows best.
            let company = (0..day.len()).any(|j| j != i && !day[j].2 && day[j].0.distance(at) < 4.0);
            if !moving && company && doing != Doing::Sleeping && !(p.job == Job::Lamplighter && !t.in_the_open)
                && let Some((f, h)) = p.knows.iter().next_back()
            {
                // One of a group says it, not all of them.
                if said.iter().any(|s| s.0 == *f && s.1.distance(at) < 8.0) {
                    continue;
                }
                said.push((*f, at));
                let (tells, line) = says(*f, h, t);
                put(talk_key(*f), at, 1.6, 9.0, Hear, tells, format!("{}: \"{line}\"", p.name));
            }
        }
        if queue >= 2 {
            put("queue", dock, 1.5, 70.0, See, Short, format!("{queue} people with empty bottles wait at the dock"));
        }
        let gapers = day.iter().filter(|d| d.1 == Doing::Gaping && !d.2).count();
        if gapers >= 2 {
            put("crowd", if t.lump_at == LumpAt::Lantern { plaza } else { shed }, 1.5, 70.0, See, Nothing, format!("{gapers} people stand with their heads back"));
        }
        v
    }

    /// Whether someone at `q` gets it. Hearing and reading go by distance, seeing by line of sight.
    pub fn notices(&self, q: DVec2, s: &Sight) -> bool {
        let d = q.distance(s.at);
        d <= s.range && match s.sense {
            Sense::Hear => true,
            _ => d < 4.0 || self.built.sees(q, s.at, s.up),
        }
    }

    /// Whether it stands out to a crew on approach, 250 m out and 60 m over the pad.
    pub fn from_the_air(&self, s: &Sight) -> bool {
        // Read at a glance from a moving ship: big, high or lit.
        s.sense == Sense::See && s.range >= 100.0
    }

    pub fn outside(&self, q: DVec2) -> bool {
        !Ground::inside(q, 4.0)
    }
}

fn talk_key(f: Fact) -> &'static str {
    match f {
        Fact::DockShort => "talk-short",
        Fact::Blankets => "talk-blankets",
        Fact::LampsDark => "talk-dark",
        Fact::CatcherWide => "talk-wide",
        Fact::TapShut => "talk-shut",
        Fact::Lump => "talk-lump",
        Fact::RoofGone => "talk-roof",
        Fact::LetGo => "talk-letgo",
    }
}

/// Placeholder lines: what is known, how sure, and what it means for the speaker.
fn says(f: Fact, h: &Heard, t: &Town) -> (Tells, String) {
    let sure = match h.hops {
        0 => "",
        1 => "They say ",
        _ => "I heard from someone who heard: ",
    };
    let (tells, s) = match f {
        Fact::DockShort => (Tells::Short, "the tank's lower every evening. Same fog as ever."),
        Fact::Blankets => (Tells::Odd, "Ottla buys every blanket we get. And is never at supper."),
        Fact::LampsDark => (Tells::Odd, "nobody's lit a lamp since Ottla stopped coming down."),
        Fact::CatcherWide if t.tap_open => (Tells::Nothing, "that crew cranked the sails wide. Fizz for everybody."),
        Fact::CatcherWide => (Tells::Nothing, "that crew cranked the sails wide. We can't sell it all."),
        Fact::TapShut => (Tells::Leak, "that crew shut the tap up there. Fizz is cheap now. Ottla isn't talking."),
        Fact::Lump if t.lump_at == LumpAt::Lantern => (Tells::Why, "best lamp we ever had, and it hums."),
        Fact::Lump => (Tells::Why, "Ottla has a lump up there. A floating one. It drinks fizz."),
        Fact::RoofGone => (Tells::Why, "it took the roof with it. Nobody dares cut the rope."),
        Fact::LetGo => (Tells::Why, "Ottla let it go from the lookout. It hummed all the way up."),
    };
    (tells, format!("{sure}{s}"))
}
