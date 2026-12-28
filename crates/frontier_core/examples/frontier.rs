//! The spike's one command line. `cargo run -p frontier_core --example frontier -- <command>`.
use frontier_core::layout::{METHODS, Method, Programme, plan};
use frontier_core::measure::{Measures, alike, measure};
use frontier_core::sites::{self, Site, World};
use frontier_core::{draw, layout::Layout};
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
        _ => {
            eprintln!("commands: sites, maps, compare");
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
