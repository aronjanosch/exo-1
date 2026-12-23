//! #398: `starter_ship_loose_cargo_host` and `_guest` in one process over loopback; both must see
//! the cases rest in the same places with the same condition.
use crate::common;
use crate::scenario_starter_ship_crew::{app, run};
use exo_app::scenario::Script;

/// Both sides' cases agree this closely (m).
const AGREE_M: f64 = 0.02;

#[test]
fn starter_ship_loose_cargo_two_instances_see_the_same_damage() {
    let port = (33000 + std::process::id() % 400).to_string();
    let (h_dir, g_dir) = (common::out_dir("loose-cargo-host"), common::out_dir("loose-cargo-guest"));
    let mut host = app("starter_ship_loose_cargo_host", &[("--net-host", String::new()), ("--port", port.clone())], &h_dir);
    let mut guest = app("starter_ship_loose_cargo_guest", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &g_dir);
    run(&mut host, &mut guest, 900);
    for tag in ["REST1", "REST2"] {
        // "<tag> x y z condition x y z condition", small case then medium.
        let line = |a: &bevy::app::App| -> Vec<f64> {
            let report = &a.world().resource::<Script>().ctx.report;
            let line = report.iter().find(|l| l.starts_with(tag)).unwrap_or_else(|| panic!("no {tag} line"));
            line.split(' ').skip(1).map(|v| v.parse().unwrap()).collect()
        };
        let (h, g) = (line(&host), line(&guest));
        for (h, g) in h.chunks(4).zip(g.chunks(4)) {
            let off = (0..3).map(|k| (h[k] - g[k]).powi(2)).sum::<f64>().sqrt();
            println!("{tag}: {:.1} mm apart, condition host {} guest {}", off * 1e3, h[3], g[3]);
            assert!(off < AGREE_M && h[3] == g[3], "{tag}: host {h:?}, guest {g:?}");
        }
    }
}
