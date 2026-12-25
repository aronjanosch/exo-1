//! The jobs that stream the planet in share the async compute pool. A gate lets one job per
//! pool thread through, collision first, then terrain, then plants: handed to the pool as they
//! come, a collision patch waited behind every terrain and plant job already there.
//!
//! Also how long each kind waits and works. `planet-flight` reads and clears that; a game nobody
//! reads it in keeps at most `KEPT` samples per series.
use bevy::tasks::{AsyncComputeTaskPool, Task};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Instant;

/// In the order the gate takes them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    /// Collision ring patches: the ship may stand on one within a fraction of a second.
    Collision,
    /// Terrain chunk meshes.
    Terrain,
    /// Scatter cells.
    Plants,
    /// Far map, orbit map, the next planet: long, rare jobs that do not pass the gate (one
    /// held back through a long low flight would never come).
    Other,
}

pub const KINDS: [(Kind, &str); 4] = [(Kind::Collision, "collision"), (Kind::Terrain, "terrain"), (Kind::Plants, "plants"), (Kind::Other, "other")];

const KEPT: usize = 100_000;

#[derive(Default)]
pub struct Log {
    /// Per kind: (ms from spawn to the start of the work, ms of work).
    pub jobs: [Vec<(f32, f32)>; 4],
    /// Terrain only: ms from a chunk being wanted to its job being spawned.
    pub held: Vec<f32>,
    /// Terrain only: ms from a finished job to its chunk on the GPU.
    pub upload: Vec<f32>,
    /// Terrain only: jobs thrown away before their chunk was used.
    pub dropped: u32,
}

static LOG: Mutex<Log> = Mutex::new(Log { jobs: [Vec::new(), Vec::new(), Vec::new(), Vec::new()], held: Vec::new(), upload: Vec::new(), dropped: 0 });

/// Writes to the log; the lock is held for a push only.
pub fn note(f: impl FnOnce(&mut Log)) {
    if let Ok(mut log) = LOG.lock() {
        f(&mut log);
    }
}

pub fn keep<T>(list: &mut Vec<T>, v: T) {
    if list.len() < KEPT {
        list.push(v);
    }
}

pub fn ms_since(t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1e3
}

/// Everything since the last call.
pub fn take() -> Log {
    LOG.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}

/// A job's place in the line: its kind, then when it came.
type Place = (Kind, u64);

#[derive(Default)]
struct Line {
    running: usize,
    limit: usize,
    next: u64,
    /// The waker is there once the pool has polled the job.
    waiting: BTreeMap<Place, Option<Waker>>,
}

impl Line {
    /// Lets the first in line through while there is room; wake them after unlocking.
    fn admit(&mut self) -> Vec<Waker> {
        let mut wake = Vec::new();
        while self.running < self.limit {
            let Some((_, waker)) = self.waiting.pop_first() else { break };
            self.running += 1;
            wake.extend(waker);
        }
        wake
    }
}

#[derive(Default)]
struct Gate(Mutex<Line>);

impl Gate {
    fn change(&self, f: impl FnOnce(&mut Line)) {
        let wake = {
            let mut line = self.0.lock().expect("stream gate");
            f(&mut line);
            line.admit()
        };
        wake.into_iter().for_each(Waker::wake);
    }

    fn enter(self: &Arc<Self>, kind: Kind, limit: usize) -> Turn {
        let mut place = (kind, 0);
        self.change(|l| {
            l.limit = limit;
            place.1 = l.next;
            l.next += 1;
            l.waiting.insert(place, None);
        });
        Turn { gate: self.clone(), place, taken: false }
    }
}

/// Waiting in line. Dropped before it got through (a cancelled job), it gives up its place.
struct Turn {
    gate: Arc<Gate>,
    place: Place,
    taken: bool,
}

/// Through the gate: one of the pool's threads is this job's until it is dropped.
struct Pass(Arc<Gate>);

impl Future for Turn {
    type Output = Pass;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Pass> {
        let gate = self.gate.clone();
        if let Some(waker) = gate.0.lock().expect("stream gate").waiting.get_mut(&self.place) {
            *waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        self.taken = true;
        Poll::Ready(Pass(gate))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.taken {
            let place = self.place;
            self.gate.change(|l| {
                // Not in line any more: let through but never started.
                if l.waiting.remove(&place).is_none() {
                    l.running -= 1;
                }
            });
        }
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.0.change(|l| l.running -= 1);
    }
}

static GATE: LazyLock<Arc<Gate>> = LazyLock::new(Arc::default);

/// A job on the pool, through the gate. `Kind::Other` goes straight to the pool.
pub fn spawn<T: Send + 'static>(kind: Kind, job: impl Future<Output = T> + Send + 'static) -> Task<T> {
    let pool = AsyncComputeTaskPool::get();
    let turn = (kind != Kind::Other).then(|| GATE.enter(kind, pool.thread_num()));
    let spawned = Instant::now();
    pool.spawn(async move {
        let _pass = match turn {
            Some(turn) => Some(turn.await),
            None => None,
        };
        let wait = ms_since(spawned);
        let start = Instant::now();
        let out = job.await;
        let exec = ms_since(start);
        note(|l| keep(&mut l.jobs[kind as usize], (wait, exec)));
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(turn: &mut Turn) -> Poll<Pass> {
        Pin::new(turn).poll(&mut Context::from_waker(Waker::noop()))
    }

    /// Collision that waited behind other work would let the ship fall through the ground, and a
    /// place lost to a cancelled job would stop all streaming.
    #[test]
    fn collision_goes_first_and_cancelled_jobs_give_their_place_back() {
        let gate: Arc<Gate> = Arc::default();
        let mut running = gate.enter(Kind::Plants, 1);
        let Poll::Ready(pass) = poll(&mut running) else { panic!("room for one") };
        let mut plants = gate.enter(Kind::Plants, 1);
        let mut terrain = gate.enter(Kind::Terrain, 1);
        let cancelled = gate.enter(Kind::Collision, 1);
        let mut collision = gate.enter(Kind::Collision, 1);
        assert!(poll(&mut collision).is_pending());
        drop(cancelled);
        drop(pass);
        assert!(poll(&mut terrain).is_pending() && poll(&mut plants).is_pending());
        let Poll::Ready(pass) = poll(&mut collision) else { panic!("collision first") };
        drop(pass);
        // Let through, then cancelled before it ran: the place passes on.
        drop(terrain);
        let Poll::Ready(pass) = poll(&mut plants) else { panic!("the place came back") };
        drop(pass);
        assert_eq!(gate.0.lock().unwrap().running, 0);
    }
}
