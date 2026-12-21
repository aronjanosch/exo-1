//! Frame-time bookkeeping with bounded memory, for long play sessions (#377): the on-screen
//! meter's rolling window, the session report (cold start kept apart from warm play), the
//! coalescing of console spike lines and the list of unique warnings.
//! Times `t` are seconds since the run started; frame intervals are milliseconds of wall time
//! between two frames as the player sees them. Nothing here grows with the session's length.
use std::collections::VecDeque;

/// Nearest-rank percentile of a sorted list; `None` when it is empty.
pub fn percentile(sorted: &[f64], q: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    Some(sorted[((sorted.len() - 1) as f64 * q.clamp(0.0, 1.0)).round() as usize])
}

fn usable(ms: f64) -> bool {
    ms.is_finite() && ms >= 0.0
}

/// What the meter shows: the last few seconds of frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub n: usize,
    pub fps: f64,
    pub mean_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

/// The last `window_s` seconds of frame intervals, at most `cap` of them.
#[derive(Clone, Debug)]
pub struct Rolling {
    window_ms: f64,
    cap: usize,
    buf: VecDeque<f64>,
}

impl Rolling {
    pub fn new(window_s: f64, cap: usize) -> Rolling {
        Rolling { window_ms: window_s * 1000.0, cap: cap.max(1), buf: VecDeque::new() }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn push(&mut self, ms: f64) {
        if !usable(ms) {
            return;
        }
        self.buf.push_back(ms);
        // Summed fresh each push: the window is at most `cap` values and a running sum drifts.
        let mut sum: f64 = self.buf.iter().sum();
        while self.buf.len() > self.cap || (self.buf.len() > 1 && sum - self.buf[0] >= self.window_ms) {
            sum -= self.buf.pop_front().unwrap_or(0.0);
        }
    }

    pub fn stats(&self) -> Option<Meter> {
        let mut v: Vec<f64> = self.buf.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        let p95 = percentile(&v, 0.95)?;
        let sum: f64 = v.iter().sum();
        let n = v.len();
        Some(Meter { n, fps: if sum > 0.0 { n as f64 * 1000.0 / sum } else { 0.0 }, mean_ms: sum / n as f64, p95_ms: p95, max_ms: v[n - 1] })
    }
}

/// The meter's text: `58 fps  17.2 ms  p95 21.0`; no frames yet: `-- fps`.
pub fn meter_text(m: Option<Meter>) -> String {
    match m {
        Some(m) => format!("{:.0} fps  {:.1} ms  p95 {:.1}", m.fps, m.mean_ms, m.p95_ms),
        None => "-- fps".into(),
    }
}

/// Fixed bins: 0.5 ms up to 100 ms, 10 ms up to 1 s, 50 ms up to 5 s, one bin above. Percentiles
/// read the bin's upper edge (capped at the largest value seen), so they are exact to half a
/// millisecond where play happens and memory stays constant however long the session runs.
const FINE: usize = 200;
const COARSE: usize = 90;
const LONG: usize = 80;
const BINS: usize = FINE + COARSE + LONG + 1;

fn bin(ms: f64) -> usize {
    if ms < 100.0 {
        ((ms / 0.5) as usize).min(FINE - 1)
    } else if ms < 1000.0 {
        (FINE + ((ms - 100.0) / 10.0) as usize).min(FINE + COARSE - 1)
    } else if ms < 5000.0 {
        (FINE + COARSE + ((ms - 1000.0) / 50.0) as usize).min(BINS - 2)
    } else {
        BINS - 1
    }
}

fn upper(i: usize) -> f64 {
    if i < FINE {
        (i + 1) as f64 * 0.5
    } else if i < FINE + COARSE {
        100.0 + (i - FINE + 1) as f64 * 10.0
    } else if i < BINS - 1 {
        1000.0 + (i - FINE - COARSE + 1) as f64 * 50.0
    } else {
        f64::INFINITY
    }
}

#[derive(Clone, Debug)]
pub struct Histogram {
    counts: Vec<u64>,
    n: u64,
    sum: f64,
    max: f64,
}

impl Default for Histogram {
    fn default() -> Self {
        Histogram { counts: vec![0; BINS], n: 0, sum: 0.0, max: 0.0 }
    }
}

impl Histogram {
    pub fn add(&mut self, ms: f64) {
        if !usable(ms) {
            return;
        }
        self.counts[bin(ms)] += 1;
        self.n += 1;
        self.sum += ms;
        self.max = self.max.max(ms);
    }
    pub fn n(&self) -> u64 {
        self.n
    }
    pub fn mean(&self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / self.n as f64)
    }
    pub fn max(&self) -> Option<f64> {
        (self.n > 0).then_some(self.max)
    }
    pub fn quantile(&self, q: f64) -> Option<f64> {
        if self.n == 0 {
            return None;
        }
        let rank = ((q.clamp(0.0, 1.0) * self.n as f64).ceil() as u64).clamp(1, self.n);
        let mut seen = 0;
        for (i, c) in self.counts.iter().enumerate() {
            seen += c;
            if seen >= rank {
                return Some(upper(i).min(self.max));
            }
        }
        Some(self.max)
    }
}

/// The `cap` slowest frames, slowest first, each with what the caller knew about it.
#[derive(Clone, Debug)]
pub struct Worst<T> {
    cap: usize,
    pub list: Vec<(f64, T)>,
}

impl<T> Worst<T> {
    pub fn new(cap: usize) -> Worst<T> {
        Worst { cap, list: Vec::new() }
    }
    pub fn qualifies(&self, ms: f64) -> bool {
        self.cap > 0 && usable(ms) && (self.list.len() < self.cap || self.list.last().is_some_and(|w| ms > w.0))
    }
    /// `make` runs only for a frame that enters the list (a spike line costs a format).
    pub fn offer(&mut self, ms: f64, make: impl FnOnce() -> T) {
        if !self.qualifies(ms) {
            return;
        }
        let at = self.list.partition_point(|w| w.0 >= ms);
        self.list.insert(at, (ms, make()));
        self.list.truncate(self.cap);
    }
}

/// One part of the session: cold start or warm play.
#[derive(Clone, Debug)]
pub struct Part<T> {
    pub frames: u64,
    pub first_t: Option<f64>,
    pub last_t: f64,
    pub over: u64,
    pub hist: Histogram,
    pub worst: Worst<T>,
}

impl<T> Part<T> {
    fn new(worst: usize) -> Part<T> {
        Part { frames: 0, first_t: None, last_t: 0.0, over: 0, hist: Histogram::default(), worst: Worst::new(worst) }
    }
    pub fn secs(&self) -> f64 {
        self.first_t.map_or(0.0, |f| (self.last_t - f).max(0.0))
    }
}

/// Decides which spikes get a full console line: the first few of each part, and a spike at
/// least twice the loudest printed so far; the rest are counted and summed up every `every_s`.
/// At most `first` + log2(worst / threshold) full lines per part, and one count line per period.
#[derive(Clone, Debug)]
pub struct Coalesce {
    pub every_s: f64,
    pub first: u32,
    lines: u32,
    loudest: f64,
    since: f64,
    frames: u64,
    pending: u64,
    pending_worst: f64,
}

/// A counted period: `spikes` of `frames` frames over the threshold in `secs`, the worst `worst_ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Counted {
    pub spikes: u64,
    pub frames: u64,
    pub secs: f64,
    pub worst_ms: f64,
}

impl Coalesce {
    pub fn new(every_s: f64, first: u32) -> Coalesce {
        Coalesce { every_s, first, lines: 0, loudest: 0.0, since: 0.0, frames: 0, pending: 0, pending_worst: 0.0 }
    }
    /// A new part (warm play after the cold start): its first spikes get full lines again.
    pub fn restart(&mut self) {
        self.lines = 0;
        self.loudest = 0.0;
    }
    fn frame(&mut self) {
        self.frames += 1;
    }
    /// True: print this spike's full line now.
    fn spike(&mut self, ms: f64) -> bool {
        if self.lines < self.first || ms >= 2.0 * self.loudest {
            self.lines += 1;
            self.loudest = self.loudest.max(ms);
            return true;
        }
        self.pending += 1;
        self.pending_worst = self.pending_worst.max(ms);
        false
    }
    /// The counted spikes once a period is over; a period without any starts afresh.
    pub fn tick(&mut self, t: f64) -> Option<Counted> {
        if t - self.since < self.every_s {
            return None;
        }
        let out = (self.pending > 0).then_some(Counted { spikes: self.pending, frames: self.frames, secs: t - self.since, worst_ms: self.pending_worst });
        self.since = t;
        self.frames = 0;
        self.pending = 0;
        self.pending_worst = 0.0;
        out
    }
}

/// What the console gets for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Nothing,
    /// A spike worth its own line (the caller formats it).
    Line,
}

/// The whole session's frames in constant memory: cold start (the first `cold_s` seconds:
/// window, shaders, assets) apart from warm play, the worst frames of each with their details,
/// the last spikes, and the console coalescing.
#[derive(Clone, Debug)]
pub struct Report<T> {
    pub threshold_ms: f64,
    pub cold_s: f64,
    pub cold: Part<T>,
    pub warm: Part<T>,
    /// The last spikes (t, ms), oldest first.
    pub recent: VecDeque<(f64, f64)>,
    recent_cap: usize,
    pub coalesce: Coalesce,
    warm_started: bool,
}

pub const RECENT: usize = 32;
pub const WORST: usize = 8;

impl<T> Report<T> {
    pub fn new(threshold_ms: f64, cold_s: f64) -> Report<T> {
        Report {
            threshold_ms,
            cold_s,
            cold: Part::new(WORST),
            warm: Part::new(WORST),
            recent: VecDeque::new(),
            recent_cap: RECENT,
            coalesce: Coalesce::new(30.0, 5),
            warm_started: false,
        }
    }

    pub fn frames(&self) -> u64 {
        self.cold.frames + self.warm.frames
    }

    /// One frame at `t` that took `ms`; `make` gives its details if it is one of the worst.
    pub fn frame(&mut self, t: f64, ms: f64, make: impl FnOnce() -> T) -> Say {
        if !usable(ms) || !t.is_finite() {
            return Say::Nothing;
        }
        let cold = t < self.cold_s;
        if !cold && !self.warm_started {
            self.warm_started = true;
            self.coalesce.restart();
        }
        let part = if cold { &mut self.cold } else { &mut self.warm };
        part.frames += 1;
        part.first_t.get_or_insert(t);
        part.last_t = t;
        part.hist.add(ms);
        part.worst.offer(ms, make);
        self.coalesce.frame();
        if ms <= self.threshold_ms {
            return Say::Nothing;
        }
        part.over += 1;
        self.recent.push_back((t, ms));
        while self.recent.len() > self.recent_cap {
            self.recent.pop_front();
        }
        if self.coalesce.spike(ms) { Say::Line } else { Say::Nothing }
    }

    /// The short summary; `detail` turns a worst frame's details into text.
    pub fn summary(&self, detail: impl Fn(&T) -> String) -> Vec<String> {
        let mut out = vec![format!("frame report: {} frames, spike threshold {:.0} ms, cold start = first {:.0} s", self.frames(), self.threshold_ms, self.cold_s)];
        for (name, p, show) in [("cold start", &self.cold, 3usize), ("warm", &self.warm, WORST)] {
            if p.frames == 0 {
                out.push(format!("  {name}: no frames"));
                continue;
            }
            let q = |x: f64| p.hist.quantile(x).map_or("?".into(), |v| format!("{v:.1}"));
            let secs = p.secs();
            let fps = if secs > 0.0 { format!("{:.1}", p.frames as f64 / secs) } else { "?".into() };
            out.push(format!(
                "  {name}: {} frames in {secs:.1} s ({fps} fps), mean {:.1} ms, p50 {} p95 {} p99 {} max {:.1} ms, over {:.0} ms: {} ({:.1} %)",
                p.frames,
                p.hist.mean().unwrap_or(0.0),
                q(0.5),
                q(0.95),
                q(0.99),
                p.hist.max().unwrap_or(0.0),
                self.threshold_ms,
                p.over,
                100.0 * p.over as f64 / p.frames as f64
            ));
            for (ms, d) in p.worst.list.iter().take(show) {
                out.push(format!("    worst {ms:.1} ms: {}", detail(d)));
            }
        }
        if !self.recent.is_empty() {
            let list: Vec<String> = self.recent.iter().rev().take(12).map(|(t, ms)| format!("{t:.1}s {ms:.0}")).collect();
            out.push(format!("  last spikes (t ms, newest first): {}", list.join(", ")));
        }
        out
    }
}

/// Warnings and errors from the log, each distinct text once with its count, at most `cap`;
/// the first error is kept whatever comes after it.
#[derive(Clone, Debug)]
pub struct UniqueLog {
    cap: usize,
    pub first_error: Option<String>,
    pub entries: Vec<(String, u64)>,
    /// Messages that did not fit (distinct texts beyond `cap`).
    pub other: u64,
}

/// Longest message kept (chars); a log line can carry a whole debug dump.
pub const MAX_MSG: usize = 240;

impl UniqueLog {
    pub const fn new(cap: usize) -> UniqueLog {
        UniqueLog { cap, first_error: None, entries: Vec::new(), other: 0 }
    }

    pub fn record(&mut self, error: bool, msg: &str) {
        let mut text: String = msg.chars().take(MAX_MSG).collect();
        if msg.chars().nth(MAX_MSG).is_some() {
            text.push('…');
        }
        let key = format!("{} {text}", if error { "ERROR" } else { "WARN" });
        if error && self.first_error.is_none() {
            self.first_error = Some(text);
        }
        if let Some(e) = self.entries.iter_mut().find(|e| e.0 == key) {
            e.1 += 1;
        } else if self.entries.len() < self.cap {
            self.entries.push((key, 1));
        } else {
            self.other += 1;
        }
    }

    pub fn summary(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(e) = &self.first_error {
            out.push(format!("  first error: {e}"));
        }
        if !self.entries.is_empty() {
            out.push(format!("  log warnings and errors ({} distinct):", self.entries.len()));
            out.extend(self.entries.iter().map(|(k, n)| format!("    {n}x {k}")));
        }
        if self.other > 0 {
            out.push(format!("    {} more beyond the first {}", self.other, self.cap));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_recorded_gives_no_numbers_and_no_panic() {
        assert_eq!(Rolling::new(3.0, 100).stats(), None);
        assert_eq!(meter_text(None), "-- fps");
        let h = Histogram::default();
        assert_eq!((h.quantile(0.95), h.mean(), h.max()), (None, None, None));
        let r: Report<String> = Report::new(25.0, 15.0);
        let s = r.summary(|d| d.clone());
        assert!(s.iter().any(|l| l.contains("cold start: no frames")) && s.iter().any(|l| l.contains("warm: no frames")));
        assert!(UniqueLog::new(4).summary().is_empty());
        assert_eq!(percentile(&[], 0.5), None);
    }

    #[test]
    fn the_rolling_window_keeps_its_seconds_and_its_cap() {
        let mut r = Rolling::new(1.0, 1000);
        for _ in 0..10_000 {
            r.push(10.0);
        }
        // 1 s of 10 ms frames.
        assert_eq!(r.len(), 100);
        let m = r.stats().unwrap();
        assert!((m.fps - 100.0).abs() < 1e-9 && (m.mean_ms - 10.0).abs() < 1e-9);
        let mut capped = Rolling::new(1000.0, 50);
        (0..10_000).for_each(|i| capped.push(i as f64 % 7.0 + 1.0));
        assert_eq!(capped.len(), 50);
        // One long frame alone still shows.
        let mut long = Rolling::new(1.0, 100);
        long.push(5000.0);
        assert_eq!(long.stats().unwrap().max_ms, 5000.0);
    }

    #[test]
    fn bad_values_are_ignored() {
        let mut r = Rolling::new(1.0, 10);
        for v in [f64::NAN, f64::INFINITY, -1.0] {
            r.push(v);
        }
        assert!(r.is_empty());
        let mut rep: Report<u32> = Report::new(25.0, 0.0);
        assert_eq!(rep.frame(1.0, f64::NAN, || 0), Say::Nothing);
        assert_eq!(rep.frame(f64::NAN, 10.0, || 0), Say::Nothing);
        assert_eq!(rep.frames(), 0);
    }

    #[test]
    fn histogram_percentiles_match_the_data_to_half_a_millisecond() {
        let mut h = Histogram::default();
        let mut v = Vec::new();
        for i in 0..1000 {
            let ms = 10.0 + (i % 97) as f64 * 0.31;
            h.add(ms);
            v.push(ms);
        }
        v.sort_by(f64::total_cmp);
        for q in [0.5, 0.95, 0.99] {
            let exact = percentile(&v, q).unwrap();
            let got = h.quantile(q).unwrap();
            assert!(got >= exact - 0.5 && got <= exact + 0.5, "q {q}: {got} vs {exact}");
        }
        h.add(1766.0);
        assert_eq!(h.quantile(1.0), Some(1766.0));
        // Second-long frames keep their spread (50 ms bins up to 5 s).
        let mut slow = Histogram::default();
        (0..100).for_each(|i| slow.add(1000.0 + i as f64 * 10.0));
        assert!((slow.quantile(0.5).unwrap() - 1500.0).abs() <= 50.0);
        assert_eq!(h.max(), Some(1766.0));
    }

    #[test]
    fn cold_start_and_warm_play_are_counted_apart() {
        let mut r: Report<String> = Report::new(25.0, 15.0);
        r.frame(0.0, 16.0, || "a".into());
        r.frame(0.1, 1766.0, || "asset load".into());
        for i in 0..100 {
            r.frame(20.0 + i as f64 * 0.03, 30.0, || "warm".into());
        }
        r.frame(25.0, 151.0, || "broadphase".into());
        assert_eq!((r.cold.frames, r.warm.frames), (2, 101));
        assert_eq!(r.cold.worst.list[0].1, "asset load");
        assert_eq!(r.warm.worst.list[0], (151.0, "broadphase".into()));
        assert_eq!(r.warm.over, 101);
        let s = r.summary(|d| d.clone()).join("\n");
        assert!(s.contains("worst 1766.0 ms: asset load") && s.contains("worst 151.0 ms: broadphase"), "{s}");
    }

    #[test]
    fn hours_of_spiky_frames_stay_bounded_in_memory_and_console() {
        let mut r: Report<String> = Report::new(25.0, 15.0);
        let (mut lines, mut counted, mut made) = (0, 0, 0);
        // Three hours at 30 fps, every frame over the threshold, slowly getting worse.
        let n = 3 * 3600 * 30;
        for i in 0..n {
            let t = i as f64 / 30.0;
            let ms = 30.0 + (i % 1000) as f64 * 0.01 + t * 0.001;
            if r.frame(t, ms, || {
                made += 1;
                format!("frame {i}")
            }) == Say::Line
            {
                lines += 1;
            }
            if r.coalesce.tick(t).is_some() {
                counted += 1;
            }
        }
        assert_eq!(r.frames(), n as u64);
        assert!(r.recent.len() <= RECENT && r.warm.worst.list.len() <= WORST && r.cold.worst.list.len() <= WORST);
        // A few full lines per part, one count line per 30 s.
        assert!(lines <= 2 * 5 + 2 * 12, "{lines} full lines");
        assert!(counted <= 3 * 3600 / 30 + 1, "{counted} count lines");
        assert!(made < n / 20, "details made for {made} frames");
        assert!(r.summary(|d| d.clone()).len() < 30);
    }

    #[test]
    fn a_counted_period_reports_its_spikes_and_frames() {
        let mut r: Report<()> = Report::new(25.0, 0.0);
        for i in 0..300 {
            r.frame(i as f64 * 0.1, if i % 3 == 0 { 40.0 } else { 16.0 }, || ());
        }
        let c = r.coalesce.tick(30.0).unwrap();
        // 100 spikes, the first 5 printed in full.
        assert_eq!((c.spikes, c.frames, c.worst_ms), (95, 300, 40.0));
        assert_eq!(r.coalesce.tick(31.0), None);
    }

    #[test]
    fn unique_log_keeps_the_first_error_and_counts_repeats() {
        let mut l = UniqueLog::new(2);
        l.record(false, "texture missing");
        l.record(false, "texture missing");
        l.record(true, "device lost");
        l.record(true, "second error");
        l.record(false, &"x".repeat(1000));
        assert_eq!(l.first_error.as_deref(), Some("device lost"));
        assert_eq!(l.entries[0], ("WARN texture missing".into(), 2));
        assert_eq!(l.entries.len(), 2);
        assert_eq!(l.other, 2);
        let mut long = UniqueLog::new(1);
        long.record(false, &"é".repeat(1000));
        assert!(long.entries[0].0.chars().count() <= MAX_MSG + 6);
    }
}
