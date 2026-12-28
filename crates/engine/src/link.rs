//! Ableton Link: one tempo and one beat with the other programs and devices on the local network
//! that have it on, Ableton Live among them.
//!
//! [`Link`] is the app's handle. While it is on, a thread of its own talks to the others
//! ([`node`] has the protocol, [`net`] the sockets) and keeps the session's timeline where the
//! audio thread reads it without waiting ([`LinkCore`]).

mod net;
mod node;

pub use node::{MAX_BPM, MIN_BPM};

use net::Face;
use node::{Node, Timeline};
use std::sync::atomic::{fence, AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicU8, Ordering::*};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

/// Microseconds of a clock all threads share. It starts at a second: 0 means "none" to Link.
fn now_us() -> i64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as i64 + 1_000_000
}

const NO_WISH: u8 = 2;

struct State {
    on: AtomicBool,
    peers: AtomicU32,
    /// The timeline, in this computer's time; `turn` is odd while it is written.
    turn: AtomicU32,
    tempo: AtomicI64,
    beat: AtomicI64,
    time: AtomicI64,
    /// A tempo to set, f64 bits; 0: none.
    set_bpm: AtomicU64,
    /// Start Stop Sync: the session starts and stops together.
    start_stop: AtomicBool,
    playing: AtomicBool,
    /// Start (1) or stop (0) the session.
    set_playing: AtomicU8,
}

impl State {
    fn publish(&self, t: Timeline) {
        let turn = self.turn.load(Relaxed);
        self.turn.store(turn.wrapping_add(1), Relaxed);
        fence(Release);
        self.tempo.store(t.tempo, Relaxed);
        self.beat.store(t.beat, Relaxed);
        self.time.store(t.time, Relaxed);
        self.turn.store(turn.wrapping_add(2), Release);
    }

    /// None while it is being written.
    fn timeline(&self) -> Option<Timeline> {
        let turn = self.turn.load(Acquire);
        let t = Timeline { tempo: self.tempo.load(Relaxed), beat: self.beat.load(Relaxed), time: self.time.load(Relaxed) };
        fence(Acquire);
        (turn.is_multiple_of(2) && self.turn.load(Relaxed) == turn).then_some(t)
    }
}

/// The app's handle.
pub struct Link {
    state: Arc<State>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Link {
    pub(crate) fn new() -> (Link, LinkCore) {
        let state = Arc::new(State {
            on: AtomicBool::new(false),
            peers: AtomicU32::new(0),
            turn: AtomicU32::new(0),
            // 120 BPM, as every Link program starts.
            tempo: AtomicI64::new(500_000),
            beat: AtomicI64::new(0),
            time: AtomicI64::new(now_us()),
            set_bpm: AtomicU64::new(0),
            start_stop: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            set_playing: AtomicU8::new(NO_WISH),
        });
        let core = LinkCore { state: state.clone(), last: Timeline { tempo: 500_000, beat: 0, time: 0 }, heard: None, latency_us: 0.0, was_on: false, playing: false, decks: [None; PLAYERS] };
        (Link { state, thread: Mutex::new(None) }, core)
    }

    pub fn on(&self) -> bool {
        self.state.on.load(Relaxed)
    }

    /// Join the others on the network, or leave them.
    pub fn set_on(&self, on: bool) {
        let mut thread = self.thread.lock().unwrap_or_else(|e| e.into_inner());
        if on == self.on() {
            return;
        }
        self.state.on.store(on, Release);
        if on {
            self.state.set_playing.store(NO_WISH, Relaxed);
            self.state.playing.store(false, Relaxed);
            let state = self.state.clone();
            *thread = std::thread::Builder::new().name("ableton-link".into()).spawn(move || run(&state, net::interfaces)).ok();
            if thread.is_none() {
                self.state.on.store(false, Release);
            }
        } else if let Some(t) = thread.take() {
            let _ = t.join();
            self.state.peers.store(0, Relaxed);
        }
    }

    /// The others in the session.
    pub fn peers(&self) -> u32 {
        self.state.peers.load(Relaxed)
    }

    fn timeline(&self) -> Timeline {
        loop {
            if let Some(t) = self.state.timeline() {
                return t;
            }
            std::hint::spin_loop();
        }
    }

    pub fn bpm(&self) -> f64 {
        // One just set shows at once.
        match self.state.set_bpm.load(Relaxed) {
            0 => self.timeline().bpm(),
            b => f64::from_bits(b),
        }
    }

    /// Everybody's tempo.
    pub fn set_bpm(&self, bpm: f64) {
        if self.on() && bpm.is_finite() {
            self.state.set_bpm.store(bpm.clamp(MIN_BPM, MAX_BPM).to_bits(), Relaxed);
        }
    }

    /// Where the session is in a bar of `beats`: 0 … 1.
    pub fn phase(&self, beats: f64) -> f64 {
        (self.timeline().beat_at(now_us()) as f64 / 1e6 / beats).rem_euclid(1.0)
    }

    /// Start Stop Sync: the decks that follow Link start and stop with the session, and it with
    /// them.
    pub fn set_start_stop(&self, on: bool) {
        self.state.start_stop.store(on, Relaxed);
    }

    pub fn playing(&self) -> bool {
        self.state.playing.load(Relaxed)
    }
}

/// For tests, the app's too.
#[doc(hidden)]
impl Link {
    /// On, with a session at `bpm` whose beat 0 is now, and no network.
    pub fn pretend(&self, bpm: f64) {
        self.state.set_bpm.store(0, Relaxed);
        self.state.set_playing.store(NO_WISH, Relaxed);
        self.state.publish(Timeline { tempo: (60e6 / bpm).round() as i64, beat: 0, time: now_us() });
        self.state.on.store(true, Relaxed);
    }

    pub fn pretend_playing(&self, on: bool) {
        self.state.playing.store(on, Relaxed);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.set_on(false);
    }
}

/// How long the thread sleeps at most: a tempo set or a deck started is told this late.
const WAIT_MS: i32 = 10;
/// Networks come and go.
const SCAN_US: i64 = 5_000_000;

fn run(state: &State, interfaces: impl Fn() -> Vec<std::net::Ipv4Addr>) {
    let seed = {
        // Different on every run and computer: the standard library's hash keys are random.
        use std::hash::{BuildHasher, Hasher};
        std::collections::hash_map::RandomState::new().build_hasher().finish()
    };
    let before = state.timeline().unwrap_or(Timeline { tempo: 500_000, beat: 0, time: 0 });
    let mut node = Node::new(seed, before.bpm(), now_us());
    let mut faces: Vec<Face> = Vec::new();
    let mut scan = 0;
    let mut out = Vec::new();
    let mut buf = [0u8; node::MAX_DATAGRAM];
    while state.on.load(Acquire) {
        let now = now_us();
        if now >= scan {
            scan = now + SCAN_US;
            let ips = interfaces();
            faces.retain(|f| ips.contains(&f.ip));
            for ip in ips {
                if !faces.iter().any(|f| f.ip == ip) {
                    // One without multicast is left out.
                    faces.extend(Face::open(ip));
                }
            }
            node.faces = faces.iter().filter_map(|f| f.address().ok()).collect();
        }
        let bpm = state.set_bpm.load(Relaxed);
        if bpm != 0 {
            node.set_bpm(f64::from_bits(bpm), now);
        }
        let start_stop = state.start_stop.load(Relaxed);
        let wish = state.set_playing.swap(NO_WISH, Relaxed);
        if wish != NO_WISH && start_stop {
            node.set_playing(wish == 1, now);
        }
        for f in &faces {
            for s in [&f.group, &f.own] {
                // A bounded number, so a flood does not hold the rest up.
                for _ in 0..64 {
                    let Ok((n, std::net::SocketAddr::V4(from))) = s.recv_from(&mut buf) else { break };
                    node.receive(&buf[..n], from, f.ip, now_us(), &mut out);
                }
            }
        }
        node.tick(now_us(), &mut out);
        for m in out.drain(..) {
            if let Some(f) = faces.iter().find(|f| f.ip == m.from) {
                // A network that has just gone; the next scan sees it.
                let _ = f.own.send_to(&m.data, m.to);
            }
        }
        let t = node.local();
        if state.timeline() != Some(t) {
            state.publish(t);
        }
        // Taken, unless another came meanwhile.
        let _ = state.set_bpm.compare_exchange(bpm, 0, Relaxed, Relaxed);
        state.peers.store(node.peers() as u32, Relaxed);
        // A start or stop asked for meanwhile is newer than what the node knows.
        if start_stop && state.set_playing.load(Relaxed) == NO_WISH {
            state.playing.store(node.start_stop().playing, Relaxed);
        }
        net::wait(&faces, WAIT_MS);
    }
    for m in node.leave() {
        if let Some(f) = faces.iter().find(|f| f.ip == m.from) {
            let _ = f.own.send_to(&m.data, m.to);
        }
    }
}

/// What Start Stop Sync starts and stops: the decks and the sampler's sequencer.
pub(crate) const PLAYERS: usize = crate::NUM_DECKS + 1;

/// The audio thread's side.
pub(crate) struct LinkCore {
    state: Arc<State>,
    last: Timeline,
    /// When the next buffer is due, evened out: callbacks come unevenly.
    heard: Option<f64>,
    /// From rendering a buffer to hearing it.
    pub latency_us: f64,
    was_on: bool,
    /// Whether the session played, and what follows it did, at the last buffer.
    playing: bool,
    decks: [Option<bool>; PLAYERS],
}

impl LinkCore {
    /// The session's tempo and beat when the buffer of `frames` about to be rendered is heard;
    /// None while Link is off.
    pub fn begin(&mut self, frames: usize, rate: u32) -> Option<(f64, f64)> {
        let now = now_us() as f64;
        let len = frames as f64 * 1e6 / f64::from(rate.max(1));
        let at = match self.heard {
            // More than a few buffers off: the output stopped for a while.
            Some(due) if (now - due).abs() < len * 3.0 + 20_000.0 => due + (now - due) * 0.05,
            _ => now,
        };
        self.heard = Some(at + len);
        if !self.state.on.load(Relaxed) {
            self.was_on = false;
            return None;
        }
        if let Some(t) = self.state.timeline() {
            self.last = t;
        }
        Some((self.last.bpm(), self.last.beat_at((at + self.latency_us) as i64) as f64 / 1e6))
    }

    /// Start Stop Sync. `decks` is whether each plays (the sequencer last); None for one that does
    /// not follow Link. Some when all that follow are to start or stop.
    pub fn start_stop(&mut self, decks: [Option<bool>; PLAYERS]) -> Option<bool> {
        let session = self.state.playing.load(Relaxed);
        let was = std::mem::replace(&mut self.decks, decks);
        if !self.state.start_stop.load(Relaxed) || !std::mem::replace(&mut self.was_on, true) {
            self.playing = session;
            return None;
        }
        // One that has just been told to follow has neither started nor stopped.
        let by_hand = decks.iter().zip(was).find_map(|(d, was)| d.filter(|d| was.is_some_and(|w| w != *d)));
        let to = if session != self.playing { Some(session) } else { by_hand };
        if let Some(on) = to {
            self.playing = on;
            if on != session {
                self.state.playing.store(on, Relaxed);
                self.state.set_playing.store(u8::from(on), Relaxed);
            }
            self.decks = decks.map(|d| d.map(|_| on));
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two in this computer find each other through the loopback interface. Only there: the test
    /// must not join a session on the network it runs in.
    #[test]
    fn two_programs_on_one_computer_find_each_other() {
        let (a, _) = Link::new();
        let (b, _) = Link::new();
        let on = |l: &Link| {
            l.state.on.store(true, Relaxed);
            let s = l.state.clone();
            *l.thread.lock().unwrap() = Some(std::thread::spawn(move || run(&s, || vec![std::net::Ipv4Addr::LOCALHOST])));
        };
        let until = |what: &str, ok: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !ok() {
                assert!(t.elapsed().as_secs() < 20, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        a.set_start_stop(true);
        b.set_start_stop(true);
        on(&a);
        a.set_bpm(133.0);
        std::thread::sleep(std::time::Duration::from_millis(700));
        on(&b);
        until("they meet", &|| a.peers() == 1 && b.peers() == 1);
        until("the older one's tempo", &|| (b.bpm() - 133.0).abs() < 0.01);
        until("the same beat", &|| {
            let (x, y) = (a.phase(4.0), b.phase(4.0));
            let d = (x - y).abs();
            d.min(1.0 - d) < 0.001
        });
        b.set_bpm(98.5);
        until("a tempo set by the other", &|| (a.bpm() - 98.5).abs() < 0.01);
        b.state.set_playing.store(1, Relaxed);
        until("started", &|| a.playing());
        b.set_on(false);
        until("gone", &|| a.peers() == 0);
        assert!((a.bpm() - 98.5).abs() < 0.01);
        a.set_on(false);
    }
}
