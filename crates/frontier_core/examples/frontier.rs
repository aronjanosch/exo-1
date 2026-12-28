//! The spike's one command line. `cargo run -p frontier_core --example frontier -- <command>`.
use frontier_core::layout::{METHODS, Method, Programme, plan};
use frontier_core::measure::{Measures, alike, measure, plan_sound};
use frontier_core::sites::{self, Site, World};
use frontier_core::explore::{self, CHATTER, Notes, STROLLER, TINKERER};
use frontier_core::story::{CLUES, Clues, Stage, Tells};
use frontier_core::town::{Act, Town};
use frontier_core::{Rng, draw, layout::Layout};
use std::path::{Path, PathBuf};

struct Args(Vec<String>);
impl Args {
    fn get(&self, k: &str) -> Option<String> {
        self.0.iter().find_map(|a| a.strip_prefix(&format!("--{k}=")).map(str::to_owned))
    }
    fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> T {
        self.get(k).map_or(default, |v| v.parse().unwrap_or_else(|_| panic!("--{k}={v}: not a number")))
    }
    fn world(&self) -> World {
        let w = self.get("world").unwrap_or_else(|| "hearth".into());
        World::parse(&w).unwrap_or_else(|| panic!("--world={w}: hearth, hearth30 or cinder"))
    }
    fn planet(&self) -> planet_core::Planet {
        let t = std::time::Instant::now();
        let cache = PathBuf::from("target/frontier-cache");
        std::fs::create_dir_all(&cache).expect("cache folder");
        let p = self.world().bake(&content(), self.get("planet-seed").map(|s| s.parse().expect("--planet-seed")), Some(&cache)).expect("bake");
        eprintln!("bake {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        p
    }
}

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let cmd = if a.is_empty() { String::new() } else { a.remove(0) };
    let a = Args(a);
    match cmd.as_str() {
        "sites" => cmd_sites(&a),
        "maps" => cmd_maps(&a),
        "compare" => cmd_compare(&a),
        "story" => cmd_story(&a),
        "visits" => cmd_visits(&a),
        "returns" => cmd_returns(&a),
        "bench" => cmd_bench(&a),
        "port" => cmd_port(&a),
        "export" => cmd_export(&a),
        "ways" => cmd_ways(&a),
        "fragile" => cmd_fragile(&a),
        _ => {
            eprintln!("commands: sites, maps, compare, story, visits, returns, bench, port, export, ways, fragile");
            std::process::exit(2);
        }
    }
}

fn cmd_sites(a: &Args) {
    let p = a.planet();
    let t = std::time::Instant::now();
    let (sites, survey) = sites::find(&p, a.num("seed", 1), a.num("per-class", 3), a.num("tries", 4000));
    println!("{} sites in {:.0} ms; {survey:?}", sites.len(), t.elapsed().as_secs_f64() * 1e3);
    for s in &sites {
        let (lat, lon) = s.lat_lon();
        let h = &s.shape;
        println!("{:<12} lat {lat:8.3} lon {lon:8.3}  slope {:4.1}°  tilt {:4.1}°  relief {:5.1} m  bowl {:6.1} m  water {:3.0} %", s.name(), h.mean_slope_deg, h.tilt_deg, h.relief_m, h.bowl_m, h.water_share * 100.0);
    }
}

/// Runs `f` over the items on all cores, results in order.
fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(x) = items.get(i) else { break v };
                        v.push((i, f(x)));
                    }
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().expect("worker")).collect()
    });
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

fn method_name(m: Method) -> String {
    format!("{m:?}").to_lowercase()
}

/// One SVG per site and method: `maps --out=DIR [--world=] [--seed=] [--per-class=] [--site=ridge-0]`.
fn cmd_maps(a: &Args) {
    let out = PathBuf::from(a.get("out").expect("--out=DIR"));
    std::fs::create_dir_all(&out).expect("out folder");
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 1), 4000);
    let only = a.get("site");
    let seed = a.num("layout-seed", 1);
    let world = a.get("world").unwrap_or_else(|| "hearth".into());
    let jobs: Vec<(&Site, Method)> = sites.iter().filter(|s| only.as_ref().is_none_or(|o| *o == s.name())).flat_map(|s| METHODS.map(|m| (s, m))).collect();
    for line in each(&jobs, |(s, m)| {
        let l = plan(*m, &s.ground, Programme { homes: a.num("homes", 8) }, seed);
        let (x, b) = measure(&s.ground, &l);
        let title = format!("{} · {world} · {} · layout seed {seed}", s.name(), method_name(*m));
        let file = out.join(format!("{world}-{}-{}.svg", s.name(), method_name(*m)));
        std::fs::write(&file, draw::map(&title, &l, &x, &b)).expect("write map");
        format!("{:<12} {:<7} {}  {:?}", s.name(), method_name(*m), if x.broken().is_empty() { "ok".into() } else { x.broken().join(", ") }, l.faults)
    }) {
        println!("{line}");
    }
}

/// Every method on the same sites and seeds: `compare [--world=] [--per-class=] [--layouts=]`.
fn cmd_compare(a: &Args) {
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 6), 6000);
    let seeds: u64 = a.num("layouts", 5);
    let homes = a.num("homes", 8);
    type Row = (Method, sites::Class, usize, Measures, Layout, f64);
    let jobs: Vec<(usize, Method, u64)> = (0..sites.len()).flat_map(|i| METHODS.into_iter().flat_map(move |m| (1..=seeds).map(move |s| (i, m, s)))).collect();
    let rows: Vec<Row> = each(&jobs, |&(i, m, seed)| {
        let t = std::time::Instant::now();
        let l = plan(m, &sites[i].ground, Programme { homes }, seed);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        (m, sites[i].class, i, measure(&sites[i].ground, &l).0, l, ms)
    });
    println!("{} sites, {seeds} layouts each, {homes} homes", sites.len());
    let mean = |v: &[&Row], f: &dyn Fn(&Measures) -> f64| { let x: Vec<f64> = v.iter().map(|r| f(&r.3)).filter(|x| x.is_finite()).collect(); x.iter().sum::<f64>() / x.len().max(1) as f64 };
    println!("\n| method | class | n | sound | easy doors | dock s | detour | way mean ° | stairs % | plinth m | buried m | earth m3 | dock seen | shed hidden | approach ° | turn | plan ms |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for m in METHODS {
        for c in std::iter::once(None).chain(sites::CLASSES.map(Some)) {
            let v: Vec<&Row> = rows.iter().filter(|r| r.0 == m && c.is_none_or(|c| c == r.1)).collect();
            if v.is_empty() { continue; }
            println!(
                "| {} | {} | {} | {:.0} % | {:.0} % | {:.1} | {:.2} | {:.1} | {:.0} | {:.1} | {:.1} | {:.0} | {:.0} % | {:.0} % | {:.0} | {:.2} | {:.1} |",
                method_name(m), c.map_or("all".into(), |c| format!("{c:?}").to_lowercase()), v.len(),
                mean(&v, &|m| m.broken().is_empty() as u8 as f64 * 100.0), mean(&v, &|m| 100.0 * m.reached_easily as f64 / m.buildings as f64), mean(&v, &|m| m.to_dock_s), mean(&v, &|m| m.detour), mean(&v, &|m| m.way_mean_deg), mean(&v, &|m| m.stairs_share * 100.0),
                mean(&v, &|m| m.plinth_max_m), mean(&v, &|m| m.buried_max_m), mean(&v, &|m| m.earth_m3), mean(&v, &|m| m.dock_seen as u8 as f64 * 100.0), mean(&v, &|m| !m.shed_seen as u8 as f64 * 100.0), mean(&v, &|m| m.approach_deg), mean(&v, &|m| m.turn_spread),
                v.iter().map(|r| r.5).sum::<f64>() / v.len() as f64
            );
        }
    }
    println!("\nPlanned again until it holds (at most 8 tries), share sound after 1 / 2 / 4 / 8 tries:");
    let jobs2: Vec<(usize, u64)> = (0..sites.len()).flat_map(|i| (1..=seeds).map(move |s| (i, s))).collect();
    let tries: Vec<(usize, Option<usize>, Vec<&str>)> = each(&jobs2, |&(i, s)| {
        let (_, m, _, thrown) = plan_sound(&sites[i].ground, Programme { homes }, s, 8);
        (i, m.broken().is_empty().then_some(thrown.len() + 1), m.broken())
    });
    for c in std::iter::once(None).chain(sites::CLASSES.map(Some)) {
        let v: Vec<_> = tries.iter().filter(|t| c.is_none_or(|c| sites[t.0].class == c)).collect();
        let by = |n: usize| 100.0 * v.iter().filter(|t| t.1.is_some_and(|k| k <= n)).count() as f64 / v.len().max(1) as f64;
        println!("  {:<9} {:>3.0} % {:>3.0} % {:>3.0} % {:>3.0} %", c.map_or("all".into(), |c| format!("{c:?}").to_lowercase()), by(1), by(2), by(4), by(8));
    }
    let mut never: Vec<String> = tries.iter().filter(|t| t.1.is_none()).map(|t| format!("{} ({})", sites[t.0].name(), t.2.join(", "))).collect();
    never.sort();
    never.dedup_by_key(|n| n.split(' ').next().expect("name").to_string());
    println!("  never: {}", never.join("; "));
    println!("\nWhat breaks (share of layouts):");
    for m in METHODS {
        let v: Vec<&Row> = rows.iter().filter(|r| r.0 == m).collect();
        let mut n = std::collections::BTreeMap::<String, usize>::new();
        for r in &v {
            for b in r.3.broken() { *n.entry(b.into()).or_default() += 1; }
            for f in &r.4.faults { *n.entry(format!("{f:?}")).or_default() += 1; }
        }
        let mut n: Vec<_> = n.into_iter().collect();
        n.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("  {:<7} {}", method_name(m), n.iter().map(|(k, c)| format!("{k} {:.0} %", 100.0 * *c as f64 / v.len() as f64)).collect::<Vec<_>>().join(", "));
    }
    println!("\nAlike (1 = the same port), same site other seed / same seed other site:");
    for m in METHODS {
        let of = |i: usize, s: usize| &rows[jobs.iter().position(|j| *j == (i, m, s as u64 + 1)).expect("ran")].4;
        let pairs: Vec<(usize, usize)> = (0..sites.len()).map(|i| (i, (i + 7) % sites.len())).collect();
        let r = each(&pairs, |&(i, j)| (if seeds > 1 { alike(of(i, 0), of(i, 1)) } else { f64::NAN }, alike(of(i, 0), of(j, 0))));
        let avg = |f: &dyn Fn(&(f64, f64)) -> f64| r.iter().map(f).sum::<f64>() / r.len() as f64;
        println!("  {:<7} {:.2} / {:.2}", method_name(m), avg(&|x| x.0), avg(&|x| x.1));
    }
}

/// The ways the matter can go: what the crew does on the first evening.
fn branches() -> Vec<(&'static str, Vec<Act>)> {
    vec![
        ("leave it", vec![]),
        ("shut the tap", vec![Act::ShutTap]),
        ("ask, then shut", vec![Act::AskLamplighter, Act::ShutTap]),
        ("widen the catcher", vec![Act::WidenCatcher]),
        ("ask and widen", vec![Act::AskLamplighter, Act::WidenCatcher]),
    ]
}

/// One site's port, planned and built.
fn one_port(a: &Args) -> (String, Site, Layout, frontier_core::layout::built::Built) {
    let p = a.planet();
    let want = a.get("site").unwrap_or_else(|| "valley-0".into());
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 1), 4000);
    let s = sites.into_iter().find(|s| s.name() == want).unwrap_or_else(|| panic!("--site={want}: not found"));
    let m = METHODS.into_iter().find(|m| method_name(*m) == a.get("method").unwrap_or_else(|| "grown".into())).expect("--method");
    let l = plan(m, &s.ground, Programme { homes: a.num("homes", 8) }, a.num("layout-seed", 1));
    let (_, b) = measure(&s.ground, &l);
    (want, s, l, b)
}

/// The same first evening, every branch, looked at again later: `story [--site=] [--people=]`.
fn cmd_story(a: &Args) {
    let (name, _, l, b) = one_port(a);
    let stage = Stage::new(&l, &b, Clues::Split).expect("a port with all its places");
    let start = Town::new(a.num("town-seed", 1), a.num("people", 10), stage.homes());
    println!("{name}, start state {:016x}", start.print());
    let hour = a.num("hour", 17.6);
    let first = stage.sights(&start, hour);
    println!("\nFirst visit, {hour:.1} h:");
    for s in &first { println!("  [{:?}/{:?}] {}", s.sense, s.tells, s.text); }
    for (what, acts) in branches() {
        println!("\n== {what}");
        for days in [3u32, 10, 30, 90] {
            let mut t = start.clone();
            acts.iter().for_each(|&x| t.act(x));
            t.advance(days);
            println!("  day {days:>2}: tank {:>3.0}, price {:.2}, lump {:.2} {:?}, short for {} days, print {:016x}", t.tank, t.price, t.lump, t.lump_at, t.short_days, t.print());
            if days == 10 || days == 30 {
                for s in stage.sights(&t, hour).iter().filter(|s| !first.iter().any(|f| f.key == s.key && f.text == s.text)) {
                    println!("      {} {}", if stage.from_the_air(s) { "^" } else { " " }, s.text);
                }
            }
        }
    }
}

/// Crews of two bots on many ports, for each way the port gives the matter away: who finds out
/// what, and whether talking would have helped.
fn cmd_visits(a: &Args) {
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 2), 6000);
    let (crews, limit) = (a.num("crews", 12u64), a.num("limit", 240.0));
    let jobs: Vec<(usize, Method, u64)> = (0..sites.len()).flat_map(|i| METHODS.into_iter().flat_map(move |m| (1..=2u64).map(move |s| (i, m, s)))).collect();
    let outs: Vec<Vec<(Method, Clues, Notes, Notes, Option<(f64, f64)>)>> = each(&jobs, |&(i, m, seed)| {
        let l = plan(m, &sites[i].ground, Programme::default(), seed);
        let (_, b) = measure(&sites[i].ground, &l);
        let mut out = Vec::new();
        for clues in CLUES {
            let Some(stage) = Stage::new(&l, &b, clues) else { return out };
            let start = Town::new(seed, 10, stage.homes());
            for c in 0..crews {
                let (hour, ta, tb, s1, s2) = crew(c, i, seed);
                let (one, two) = (explore::visit(&stage, &start, hour, limit, &ta, s1), explore::visit(&stage, &start, hour, limit, &tb, s2));
                let hunch = explore::on_a_hunch(&stage, hour, &one, &two);
                out.push((m, clues, one, two, hunch));
            }
        }
        out
    });
    println!("{} sites x 2 layouts, {crews} crews of two, {limit:.0} s ashore, landing between 7 and 19 h", sites.len());
    println!("| clues | method | visits | short | leak | why | all of it alone | s | together | s | talking wins | by s | nothing |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for clues in CLUES {
        for m in METHODS {
            let v: Vec<_> = outs.iter().flatten().filter(|o| o.0 == m && o.1 == clues).map(|o| (&o.2, &o.3)).collect();
            let n = v.len().max(1) as f64;
            let pc = |t: Tells| 100.0 * v.iter().filter(|x| x.0.knows(t) || x.1.knows(t)).count() as f64 / n;
            let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len().max(1) as f64;
            let alone: Vec<Option<f64>> = v.iter().map(|x| [x.0.solved(), x.1.solved()].into_iter().flatten().min_by(f64::total_cmp)).collect();
            let both: Vec<Option<f64>> = v.iter().map(|x| explore::solved_together(x.0, x.1)).collect();
            // Talking wins: together they had it 10 s before either alone, or neither ever did.
            let gain: Vec<f64> = both.iter().zip(&alone).filter_map(|(b, a)| b.map(|b| a.unwrap_or(limit) - b)).filter(|g| *g > 10.0).collect();
            let some = |x: &[Option<f64>]| x.iter().flatten().copied().collect::<Vec<f64>>();
            println!(
                "| {clues:?} | {} | {} | {:.0} % | {:.0} % | {:.0} % | {:.0} % | {:.0} | {:.0} % | {:.0} | {:.0} % | {:.0} | {:.0} % |",
                method_name(m), v.len(), pc(Tells::Short), pc(Tells::Leak), pc(Tells::Why), 100.0 * some(&alone).len() as f64 / n, mean(&some(&alone)), 100.0 * some(&both).len() as f64 / n, mean(&some(&both)), 100.0 * gain.len() as f64 / n, mean(&gain),
                100.0 * v.iter().filter(|x| [Tells::Leak, Tells::Why, Tells::Odd, Tells::Beat].iter().all(|&t| !x.0.knows(t) && !x.1.knows(t))).count() as f64 / n
            );
        }
    }
    let v: Vec<&(f64, f64)> = outs.iter().flatten().filter(|o| o.1 == Clues::Split && matches!(o.0, Method::Street | Method::Grown)).filter_map(|o| o.4.as_ref()).collect();
    let all = outs.iter().flatten().filter(|o| o.1 == Clues::Split && matches!(o.0, Method::Street | Method::Grown)).count();
    let mean = |f: &dyn Fn(&(f64, f64)) -> f64| v.iter().map(|x| f(x)).sum::<f64>() / v.len().max(1) as f64;
    println!("\nSplit, acting on a hunch (street and grown): {} of {all} crews get that far; as two after {:.0} s, alone after {:.0} s", v.len(), mean(&|x| x.0), mean(&|x| x.1));
}

type Look = explore::Taste;
/// Crew number `c`: landing hour, leanings, seeds.
fn crew(c: u64, site: usize, seed: u64) -> (f64, Look, Look, u64, u64) {
    let mut rng = Rng::derive(c * 1000 + site as u64, seed);
    let tastes = [TINKERER, CHATTER, STROLLER];
    (rng.range(7.0, 19.0), tastes[(c % 3) as usize], tastes[((c / 3 + c + 1) % 3) as usize], rng.next_u64(), rng.next_u64())
}

/// The same crews come back: what is new to them, in every branch.
fn cmd_returns(a: &Args) {
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 2), 6000);
    let (crews, days) = (a.num("crews", 6u64), a.num("days", 10u32));
    let jobs: Vec<(usize, Method, u64)> = (0..sites.len()).flat_map(|i| [Method::Street, Method::Grown].into_iter().flat_map(move |m| (1..=2u64).map(move |s| (i, m, s)))).collect();
    // (branch, news from the air, s to the first news ashore, pieces, someone names the cause)
    let outs: Vec<Vec<(usize, bool, Option<f64>, usize, bool)>> = each(&jobs, |&(i, m, seed)| {
        let l = plan(m, &sites[i].ground, Programme::default(), seed);
        let (_, b) = measure(&sites[i].ground, &l);
        let mut out = Vec::new();
        let Some(stage) = Stage::new(&l, &b, Clues::Split) else { return out };
        let start = Town::new(seed, 10, stage.homes());
        for c in 0..crews {
            let (hour, ta, tb, s1, s2) = crew(c, i, seed);
            let one = explore::visit(&stage, &start, hour, 240.0, &ta, s1);
            let two = explore::visit(&stage, &start, hour, 240.0, &tb, s2);
            let again = Rng::derive(s1, 7).range(7.0, 19.0);
            for (k, (_, acts)) in branches().iter().enumerate() {
                let mut t = start.clone();
                acts.iter().for_each(|&x| t.act(x));
                t.advance(days);
                let known = |key: &str, text: &str| [&one, &two].iter().any(|n| n.seen.get(key).is_some_and(|o| o.2 == text));
                // Hour and habit change some sights by themselves: news is what the first day
                // never showed.
                let news = |key: &str, text: &str| !known(key, text) && !(0..24).any(|h| stage.sights(&start, h as f64).iter().any(|s| s.key == key && (s.text == text || key.starts_with("talk"))));
                let air = stage.sights(&t, again).iter().any(|s| stage.from_the_air(s) && news(s.key, &s.text));
                let n = explore::visit(&stage, &t, again, 90.0, &ta, s2 ^ k as u64);
                let got: Vec<(&str, f64)> = n.seen.iter().filter(|(k, v)| news(k, &v.2)).map(|(k, v)| (*k, v.0)).collect();
                let named = got.iter().any(|g| matches!(g.0, "talk-shut" | "talk-wide" | "talk-roof" | "talk-letgo" | "talk-lump" | "talk-dark"));
                out.push((k, air, got.iter().map(|g| g.1).min_by(f64::total_cmp), got.len(), named));
            }
        }
        out
    });
    println!("Back after {days} days, 90 s ashore, {} sites x 4 layouts x {crews} crews", sites.len());
    println!("| branch | visits | from the air | news on foot | s to the first | pieces | someone tells |\n|---|---|---|---|---|---|---|");
    for (k, (what, _)) in branches().iter().enumerate() {
        let v: Vec<_> = outs.iter().flatten().filter(|b| b.0 == k).collect();
        let n = v.len().max(1) as f64;
        let got: Vec<f64> = v.iter().filter_map(|b| b.2).collect();
        println!("| {what} | {} | {:.0} % | {:.0} % | {:.0} | {:.1} | {:.0} % |", v.len(), 100.0 * v.iter().filter(|b| b.1).count() as f64 / n, 100.0 * got.len() as f64 / n, got.iter().sum::<f64>() / got.len().max(1) as f64, v.iter().map(|b| b.3).sum::<usize>() as f64 / n, 100.0 * v.iter().filter(|b| b.4).count() as f64 / n);
    }
}

/// Costs on this machine: `bench [--world=] [--per-class=]`. One thread, so numbers add up.
fn cmd_bench(a: &Args) {
    fn row(what: &str, mut ms: Vec<f64>) {
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q) as usize];
        println!("| {what} | {} | {:.3} | {:.3} | {:.3} |", ms.len(), at(0.5), at(0.95), at(1.0));
    }
    let time = |f: &mut dyn FnMut()| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 };
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 4), 6000);
    println!("{} build, {} sites\n| step | n | median ms | p95 ms | worst ms |\n|---|---|---|---|---|", if cfg!(debug_assertions) { "dev (this crate at opt-level 3)" } else { "release" }, sites.len());
    row("ground patch, 171² samples", sites.iter().map(|s| time(&mut || { std::hint::black_box(frontier_core::ground::Ground::from_planet(&p, s.dir)); })).collect());
    for m in METHODS {
        for homes in [8, 20] {
            let mut worst = (0.0, String::new());
            let v = sites.iter().flat_map(|s| (1..=3u64).map(move |k| (s, k))).map(|(s, k)| {
                let t = time(&mut || { std::hint::black_box(plan(m, &s.ground, Programme { homes }, k)); });
                if t > worst.0 { worst = (t, format!("{} seed {k}", s.name())); }
                t
            }).collect();
            row(&format!("plan {}, {homes} homes (worst: {})", method_name(m), worst.1), v);
        }
    }
    let l = plan(Method::Grown, &sites[0].ground, Programme::default(), 1);
    row("measure", (0..20).map(|_| time(&mut || { std::hint::black_box(measure(&sites[0].ground, &l)); })).collect());
    let (_, b) = measure(&sites[0].ground, &l);
    row("stage (all walks between spots)", (0..5).map(|_| time(&mut || { std::hint::black_box(Stage::new(&l, &b, Clues::Split)); })).collect());
    let stage = Stage::new(&l, &b, Clues::Split).expect("stage");
    for n in [10, 50, 200, 1000] {
        let mut t = Town::new(1, n, stage.homes());
        row(&format!("one night, {n} people"), (0..200).map(|_| time(&mut || t.advance(1))).collect());
        row(&format!("where everyone is and what shows, {n} people"), (0..50).map(|i| time(&mut || { std::hint::black_box(stage.sights(&t, i as f64 * 0.45)); })).collect());
    }
    row("away for 365 days, 10 people", (0..20).map(|k| time(&mut || Town::new(k, 10, 8).advance(365))).collect());
}

/// The port the planner itself accepts, one map per site: `port --out=DIR [--world=] [--per-class=]`.
fn cmd_port(a: &Args) {
    let out = PathBuf::from(a.get("out").expect("--out=DIR"));
    std::fs::create_dir_all(&out).expect("out folder");
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 1), 6000);
    let world = a.get("world").unwrap_or_else(|| "hearth".into());
    let seed = a.num("layout-seed", 1);
    for line in each(&sites, |s| {
        let (l, m, b, thrown) = plan_sound(&s.ground, Programme { homes: a.num("homes", 8) }, seed, 8);
        let title = format!("{} · {world} · {} · seed {}, {} thrown away before", s.name(), method_name(l.method), l.seed, thrown.len());
        std::fs::write(out.join(format!("{world}-{}.svg", s.name())), draw::map(&title, &l, &m, &b)).expect("write map");
        format!("{:<12} {} thrown {thrown:?}", s.name(), if m.broken().is_empty() { "sound" } else { "NEVER" })
    }) {
        println!("{line}");
    }
}

/// Puts one port into the game: `export --site=ridge-0`. Writes `content/frontier/port.json` (the
/// site and the seed; the game plans it again) and level ground for the pad, the plaza and the
/// lookout as places in `content/place/`.
fn cmd_export(a: &Args) {
    let p = a.planet();
    let want = a.get("site").expect("--site=");
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 1), 6000);
    let s = sites.iter().find(|s| s.name() == want).expect("site");
    let (l, m, ..) = plan_sound(&s.ground, Programme::default(), a.num("layout-seed", 1), 8);
    assert!(m.broken().is_empty(), "{:?}", m.broken());
    let (east, north) = planet_core::look::tangent_frame(s.dir);
    // One place, the pad in its middle: everything the port does to the ground, by the same rule
    // the measures use (`layout::built::build`).
    let world = |q: glam::DVec2| (s.dir * p.radius + east * q.x + north * q.y).normalized();
    let mid = world(l.pad.at);
    let (e1, n1) = planet_core::look::tangent_frame(mid);
    let local = |q: glam::DVec2| [p.radius * world(q).dot(e1).asin(), p.radius * world(q).dot(n1).asin()];
    let mm = |v: f64| (v * 1000.0).round() / 1000.0;
    let spots: Vec<[f64; 5]> = [(l.pad, frontier_core::layout::PAD_ROLL), (l.plaza, 4.0), (l.lookout, 2.0)]
        .iter()
        .map(|(d, roll)| { let q = local(d.at); [mm(q[0]), mm(q[1]), d.r, mm(d.level), *roll] })
        .collect();
    let ways: Vec<_> = l.paths.iter().map(|w| serde_json::json!({
        "half_width_m": w.way.half_width(),
        "pts": w.pts.iter().zip(&w.z).map(|(q, z)| { let q = local(*q); [mm(q[0]), mm(q[1]), mm(*z)] }).collect::<Vec<_>>(),
    })).collect();
    let v = serde_json::json!({
        "_comment": "Spike frontier-port: written by `scripts/frontier export`, do not edit by hand.",
        "id": "frontier_port", "planet": "hearth",
        "lat_deg": mid.y.asin().to_degrees(), "lon_deg": mid.z.atan2(mid.x).to_degrees(),
        "edits": [{ "type": "ways", "order": 0, "spots": spots, "ways": ways, "rolloff_m": 2.5 }],
        "pads": [{ "id": "main", "at": [0.0, 0.0], "radius_m": l.pad.r }],
    });
    std::fs::write(content().join("place/frontier_port.json"), serde_json::to_string(&v).expect("json") + "\n").expect("write place");
    std::fs::create_dir_all(content().join("frontier")).expect("folder");
    let v = serde_json::json!({ "_comment": "Spike frontier-port: the site and the seed, written by `scripts/frontier export`.", "site": s.name(), "dir": s.dir.arr().map(|v| v.to_string()), "seed": a.num("layout-seed", 1u64), "print": format!("{:016x}", l.print()) });
    std::fs::write(content().join("frontier/port.json"), serde_json::to_string_pretty(&v).expect("json") + "\n").expect("write port");
    println!("{} as {} seed {}, print {:016x}", s.name(), method_name(l.method), l.seed, l.print());
}

/// Where a way lies under the bare ground: a game that only adds boxes cannot dig it, and the
/// walker meets the hill instead. `ways --site= [--at=x,y]` prints it for one port.
fn cmd_ways(a: &Args) {
    let p = a.planet();
    let want = a.get("site").expect("--site=");
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 1), 6000);
    let s = sites.iter().find(|s| s.name() == want).expect("site");
    let (l, ..) = plan_sound(&s.ground, Programme::default(), a.num("layout-seed", 1), 8);
    let at: Option<Vec<f64>> = a.get("at").map(|v| v.split(',').map(|x| x.parse().expect("--at=x,y")).collect());
    if let Some(a) = &at {
        let q = glam::dvec2(a[0], a[1]);
        for b in l.buildings.iter().filter(|b| b.distance(q) < 5.0) {
            println!("{:?} {:.2} m away, floor {:.1}", b.role, b.distance(q), b.floor);
        }
        println!("pad edge {:.1} m, plaza edge {:.1} m", q.distance(l.pad.at) - l.pad.r, q.distance(l.plaza.at) - l.plaza.r);
    }
    for (i, path) in l.paths.iter().enumerate() {
        let under = path.pts.iter().zip(&path.z).map(|(q, z)| s.ground.height(*q) - z);
        let deep = under.clone().fold(0.0, f64::max);
        println!("way {i} {:?}: {} points, up to {deep:.1} m under the ground, {:.0} % more than 0.3 m under", path.way, path.pts.len(), 100.0 * under.filter(|u| *u > 0.3).count() as f64 / path.pts.len() as f64);
        for (q, z) in path.pts.iter().zip(&path.z) {
            if at.as_ref().is_some_and(|a| q.distance(glam::dvec2(a[0], a[1])) < 9.0) {
                println!("   {:>6.1} {:>6.1}  way {z:>6.2}  ground {:>6.2}  slope there {:>3.0}°", q.x, q.y, s.ground.height(*q), s.ground.slope_deg(*q, 2.0));
            }
        }
    }
}

/// Whether a site and a seed are enough to get the same port again: every site moved by a hair.
fn cmd_fragile(a: &Args) {
    let p = a.planet();
    let (sites, _) = sites::find(&p, a.num("seed", 1), a.num("per-class", 4), 6000);
    println!("| moved by | same print | mean likeness | least |\n|---|---|---|---|");
    for (what, by) in [("nothing", 0.0), ("1 nm", 1e-9), ("1 mm", 1e-3), ("0.1 m", 0.1)] {
        let v = each(&sites, |s| {
            let (east, _) = planet_core::look::tangent_frame(s.dir);
            let again = frontier_core::ground::Ground::from_planet(&p, (s.dir * p.radius + east * by).normalized());
            let (one, two) = (plan(Method::Street, &s.ground, Programme::default(), 1), plan(Method::Street, &again, Programme::default(), 1));
            (one.print() == two.print(), alike(&one, &two))
        });
        println!("| {what} | {} of {} | {:.2} | {:.2} |", v.iter().filter(|x| x.0).count(), v.len(), v.iter().map(|x| x.1).sum::<f64>() / v.len() as f64, v.iter().map(|x| x.1).fold(1.0, f64::min));
    }
}
