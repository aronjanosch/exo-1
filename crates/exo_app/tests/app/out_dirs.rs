use crate::common;

const CHILD: &str = "EXO_OUT_DIRS_CHILD";

/// Child mode: write the folder this process would use to the file named in the env var.
#[test]
fn child_reports_its_out_dir() {
    let Ok(report) = std::env::var(CHILD) else { return };
    std::fs::write(report, common::out_dir("full").to_string_lossy().as_bytes()).unwrap();
}

#[test]
fn two_processes_get_different_out_dirs_under_the_target_tmpdir() {
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let run = |tag: &str| {
        let report = tmp.join(format!("out-dirs-{}-{tag}.txt", std::process::id()));
        let st = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["out_dirs::child_reports_its_out_dir", "--exact", "--nocapture"])
            .env(CHILD, &report)
            .status()
            .unwrap();
        assert!(st.success());
        std::fs::read_to_string(report).unwrap()
    };
    let (a, b) = (run("a"), run("b"));
    assert_ne!(a, b, "two runs share {a}");
    for d in [&a, &b] {
        assert!(std::path::Path::new(d).starts_with(&tmp), "{d} is outside {}", tmp.display());
    }
}

#[test]
fn old_runs_go_and_other_tests_folders_stay() {
    let tmp = common::out_dir("old-runs");
    for d in ["exo-hud-1", "exo-hud-22", "exo-hud-look-3", "exo-hud-", "coarse-cache"] {
        std::fs::create_dir(tmp.join(d)).unwrap();
    }
    let left = || {
        let mut v: Vec<_> = std::fs::read_dir(&tmp).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    common::drop_old_runs(&tmp, "exo-hud-", std::time::Duration::from_secs(3600));
    assert_eq!(left().len(), 5, "a run younger than the age stays");
    common::drop_old_runs(&tmp, "exo-hud-", std::time::Duration::ZERO);
    assert_eq!(left(), ["coarse-cache", "exo-hud-", "exo-hud-look-3"]);
}
