//! GPU time per frame, on demand: `EXO_GPU_DIAG=1` for the whole frame, `EXO_GPU_DIAG=stages` for
//! shadows, opaque, transparent and post as well (the marks between them cost some overlap, so
//! compare whole frames with `1`). Bevy's own render diagnostics record no GPU time on Apple GPUs,
//! which take timestamps only at the edge of a pass; `bevy_metal_timestamps` works there too.
//! Needs the feature `gpu_time`, which `dynamic` (`cargo dev`) brings along.
use bevy::prelude::*;

/// The run's GPU frame times, in constant memory.
#[derive(Resource, Default)]
pub struct GpuTimes {
    pub hist: diag_core::Histogram,
    /// The last measured frame (ms); arrives a few frames late.
    pub last_ms: f64,
    /// Mean ms per stage over the last frames, with `stages`.
    pub stages: Vec<(&'static str, f32)>,
}

impl GpuTimes {
    pub fn line(&self) -> Option<String> {
        let (p50, p99, max) = (self.hist.quantile(0.5)?, self.hist.quantile(0.99)?, self.hist.max()?);
        let mut s = format!("gpu: {} frames, p50 {p50:.1} ms, p99 {p99:.1}, max {max:.1}", self.hist.n());
        if !self.stages.is_empty() {
            let parts: Vec<String> = self.stages.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect();
            s += &format!(" (last frames, mean: {})", parts.join(", "));
        }
        Some(s)
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<GpuTimes>();
    let Ok(want) = std::env::var("EXO_GPU_DIAG") else { return };
    if want == "0" || app.get_sub_app(bevy::render::RenderApp).is_none() {
        return;
    }
    measure(app, want == "stages");
}

#[cfg(not(feature = "gpu_time"))]
fn measure(_: &mut App, _: bool) {
    eprintln!("EXO_GPU_DIAG: this build cannot measure GPU time, add `--features gpu_time`");
}

#[cfg(feature = "gpu_time")]
fn measure(app: &mut App, stages: bool) {
    use bevy_metal_timestamps::{GpuFrameTime, GpuStageTimes, GpuStageTimesPlugin, GpuTimestampsPlugin, STAGE_NAMES};
    app.add_plugins(GpuTimestampsPlugin);
    if stages {
        app.add_plugins(GpuStageTimesPlugin);
    }
    let read = move |frame: Res<GpuFrameTime>, per: Option<Res<GpuStageTimes>>, mut out: ResMut<GpuTimes>, mut seen: Local<u64>| {
        let new = (frame.frames - *seen) as usize;
        *seen = frame.frames;
        for ms in frame.history.iter().rev().take(new) {
            out.hist.add(f64::from(*ms));
        }
        out.last_ms = frame.last_ms.map_or(0.0, f64::from);
        if let Some(per) = per.filter(|p| new > 0 && !p.history.is_empty()) {
            out.stages = STAGE_NAMES.into_iter().zip(per.mean_ms()).collect();
        }
    };
    app.add_systems(Last, read.before(super::gpu_time));
}
