#![allow(dead_code)] // perf.rs uses a part of this
//! Runs a scripted scenario headless until it is done and checks it passed.
use exo_app::{build_app, scenario::Script, walker::WalkStats, Options};

pub fn run_scenario(o: &Options) -> bevy::app::App {
    let mut app = build_app(o);
    app.finish();
    app.cleanup();
    let t0 = std::time::Instant::now();
    while !app.world().resource::<Script>().done {
        app.update();
        // The ring builds patches on worker threads in wall time; give them a moment.
        std::thread::sleep(std::time::Duration::from_micros(200));
        assert!(t0.elapsed().as_secs() < 600, "scenario timed out");
    }
    let failures = app.world().resource::<Script>().ctx.failures;
    let rescues = app.world().resource::<WalkStats>().rescues;
    println!("{:?} scenario: {failures} failures, {rescues} rescues, {:.1} s wall", o.scenario, t0.elapsed().as_secs_f64());
    assert_eq!((failures, rescues), (0, 0));
    app
}

/// Output folder for one test run: inside the target dir, unique per process,
/// created fresh. Nothing fixed in /tmp, so lanes running the same test at once do not collide.
/// Older runs of the same test go: the ship's recordings alone had grown to 8 GB in one target dir.
pub fn out_dir(name: &str) -> std::path::PathBuf {
    let tmp = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    drop_old_runs(tmp, &format!("exo-{name}-"), std::time::Duration::from_secs(3600));
    let d = tmp.join(format!("exo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Removes `<prefix><pid>` folders untouched for `age`; a younger one may belong to a test that
/// still runs beside this one.
pub fn drop_old_runs(tmp: &std::path::Path, prefix: &str, age: std::time::Duration) {
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(prefix)).is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a >= age));
        if pid && old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
