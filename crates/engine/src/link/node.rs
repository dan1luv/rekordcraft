//! What a peer of an Ableton Link session does, without the sockets: it takes the datagrams that
//! came in and the time, and says which to send.
//!
//! Peers announce themselves and their session's timeline and start/stop state by multicast.
//! A session's time ("ghost time") runs at the same speed on every computer; a peer that sees
//! another session measures where it is by pings, and the older session wins. Numbers are
//! big-endian, times microseconds, beats millionths of a beat.

use std::net::{Ipv4Addr, SocketAddrV4};

pub const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 76, 78, 75), 20808);
pub const MAX_DATAGRAM: usize = 512;

const DISCOVERY: &[u8; 8] = b"_asdp_v\x01";
const MEASURE: &[u8; 8] = b"_link_v\x01";
const ALIVE: u8 = 1;
const RESPONSE: u8 = 2;
const BYE: u8 = 3;
const PING: u8 = 1;
const PONG: u8 = 2;
/// Seconds an announcement holds.
const TTL: u8 = 5;
const ANNOUNCE_US: i64 = 250_000;
/// Changes are announced at once, but no closer together than this.
const ANNOUNCE_MIN_US: i64 = 50_000;
/// Two sessions this close in time are the same age.
const SESSION_EPS_US: i64 = 500_000;
const REMEASURE_US: i64 = 30_000_000;
const PING_TIMEOUT_US: i64 = 50_000;
const PING_ATTEMPTS: u8 = 5;
const MEASURE_POINTS: usize = 100;

pub const MIN_BPM: f64 = 20.0;
pub const MAX_BPM: f64 = 999.0;

pub type Id = [u8; 8];

/// Where a session's beats are: at `time`, beat `beat`, a beat every `tempo` microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    pub tempo: i64,
    pub beat: i64,
    pub time: i64,
}

impl Timeline {
    pub fn beat_at(&self, time: i64) -> i64 {
        self.beat + ((time - self.time) as f64 / self.tempo as f64 * 1e6).round() as i64
    }

    pub fn time_at(&self, beat: i64) -> i64 {
        self.time + ((beat - self.beat) as f64 * 1e-6 * self.tempo as f64).round() as i64
    }

    pub fn bpm(&self) -> f64 {
        60e6 / self.tempo as f64
    }
}

fn beat_us(bpm: f64) -> i64 {
    (60e6 / bpm.clamp(MIN_BPM, MAX_BPM)).round() as i64
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartStop {
    pub playing: bool,
    pub beat: i64,
    pub time: i64,
}

/// A datagram to send from interface `from`.
#[derive(Debug, Clone, PartialEq)]
pub struct Send {
    pub from: Ipv4Addr,
    pub to: SocketAddrV4,
    pub data: Vec<u8>,
}

struct Peer {
    id: Id,
    /// The interface it was seen on.
    via: Ipv4Addr,
    session: Id,
    start_stop: StartStop,
    /// Where it answers pings.
    endpoint: Option<SocketAddrV4>,
    expires: i64,
}

struct Session {
    id: Id,
    timeline: Timeline,
}

/// A session being measured with one of its peers.
struct Measure {
    session: Id,
    via: Ipv4Addr,
    to: SocketAddrV4,
    points: Vec<f64>,
    attempts: u8,
    deadline: i64,
}

pub struct Node {
    id: Id,
    /// The interfaces, and the port of each one's own socket.
    pub faces: Vec<SocketAddrV4>,
    session: Id,
    timeline: Timeline,
    /// The session's time minus this computer's.
    offset: i64,
    start_stop: StartStop,
    peers: Vec<Peer>,
    others: Vec<Session>,
    measures: Vec<Measure>,
    remeasure: i64,
    announced: i64,
    changed: bool,
    seed: u64,
}

fn put(out: &mut Vec<u8>, key: &[u8; 4], value: &[u8]) {
    out.extend(key);
    out.extend((value.len() as u32).to_be_bytes());
    out.extend(value);
}

/// The entries of a payload; it ends at one that is cut short.
fn entries(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (head, rest) = data.split_at_checked(8)?;
        let len = u32::from_be_bytes(head[4..].try_into().ok()?) as usize;
        let (value, rest) = rest.split_at_checked(len)?;
        data = rest;
        Some((&head[..4], value))
    })
}

fn int(b: &[u8], at: usize) -> Option<i64> {
    Some(i64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

impl Node {
    pub fn new(seed: u64, bpm: f64, now: i64) -> Node {
        let mut n = Node {
            id: [0; 8],
            faces: Vec::new(),
            session: [0; 8],
            timeline: Timeline { tempo: beat_us(bpm), beat: 0, time: 0 },
            offset: -now,
            start_stop: StartStop::default(),
            peers: Vec::new(),
            others: Vec::new(),
            measures: Vec::new(),
            remeasure: i64::MAX,
            announced: i64::MIN / 2,
            changed: true,
            seed,
        };
        n.id = n.new_id();
        n.session = n.id;
        n
    }

    fn new_id(&mut self) -> Id {
        std::array::from_fn(|_| {
            // splitmix64.
            self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            33 + ((z ^ (z >> 31)) % 94) as u8
        })
    }

    /// Alone again: a session of its own, which goes on where the last one was.
    fn found(&mut self, now: i64) {
        self.id = self.new_id();
        self.session = self.id;
        let beat = self.timeline.beat_at(now + self.offset);
        self.offset = -now;
        self.timeline = Timeline { beat, time: 0, ..self.timeline };
        self.start_stop.time = 0;
        self.measures.clear();
        self.remeasure = i64::MAX;
        self.changed = true;
    }

    /// The session's timeline in this computer's time.
    pub fn local(&self) -> Timeline {
        Timeline { time: self.timeline.time - self.offset, ..self.timeline }
    }

    pub fn start_stop(&self) -> StartStop {
        self.start_stop
    }

    /// The other peers of the session.
    pub fn peers(&self) -> usize {
        let mut ids: Vec<Id> = self.peers.iter().filter(|p| p.session == self.session).map(|p| p.id).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }

    pub fn set_bpm(&mut self, bpm: f64, now: i64) {
        let t = self.timeline;
        let tempo = beat_us(bpm);
        if tempo == t.tempo {
            return;
        }
        // Of two timelines the one that starts later holds, so this must start after the old one.
        let beat = t.beat_at(now + self.offset).max(t.beat + 1);
        self.timeline = Timeline { tempo, beat, time: t.time_at(beat) };
        self.changed = true;
    }

    pub fn set_playing(&mut self, playing: bool, now: i64) {
        let time = (now + self.offset).max(self.start_stop.time + 1);
        self.start_stop = StartStop { playing, beat: self.timeline.beat_at(time), time };
        self.changed = true;
    }

    fn state(&self, kind: u8, face: SocketAddrV4) -> Vec<u8> {
        let mut m = DISCOVERY.to_vec();
        m.extend([kind, TTL, 0, 0]);
        m.extend(self.id);
        if kind == BYE {
            m[9] = 0;
            return m;
        }
        let t = self.timeline;
        put(&mut m, b"tmln", &[t.tempo, t.beat, t.time].map(i64::to_be_bytes).concat());
        put(&mut m, b"sess", &self.session);
        let s = self.start_stop;
        put(&mut m, b"stst", &[&[u8::from(s.playing)][..], &s.beat.to_be_bytes(), &s.time.to_be_bytes()].concat());
        put(&mut m, b"mep4", &[&face.ip().octets()[..], &face.port().to_be_bytes()].concat());
        m
    }

    /// Say goodbye.
    pub fn leave(&self) -> Vec<Send> {
        self.faces.iter().map(|f| Send { from: *f.ip(), to: GROUP, data: self.state(BYE, *f) }).collect()
    }

    /// A datagram that came from `from` in on interface `via`.
    pub fn receive(&mut self, data: &[u8], from: SocketAddrV4, via: Ipv4Addr, now: i64, out: &mut Vec<Send>) {
        if let Some(m) = data.strip_prefix(DISCOVERY) {
            self.discovery(m, from, via, now, out);
        } else if let Some(m) = data.strip_prefix(MEASURE) {
            self.measured(m, from, via, now, out);
        }
    }

    fn discovery(&mut self, m: &[u8], from: SocketAddrV4, via: Ipv4Addr, now: i64, out: &mut Vec<Send>) {
        let Some((head, payload)) = m.split_at_checked(12) else { return };
        let id: Id = head[4..].try_into().unwrap_or_default();
        if id == self.id || head[2..4] != [0, 0] {
            return;
        }
        match head[0] {
            BYE => {
                self.peers.retain(|p| p.id != id || p.via != via);
                self.settle(now);
                return;
            }
            ALIVE => {
                if let Some(f) = self.faces.iter().find(|f| *f.ip() == via) {
                    out.push(Send { from: via, to: from, data: self.state(RESPONSE, *f) });
                }
            }
            RESPONSE => {}
            _ => return,
        }
        let (mut timeline, mut session, mut start_stop, mut endpoint) = (None, None, StartStop::default(), None);
        for (key, v) in entries(payload) {
            match key {
                b"tmln" => timeline = int(v, 0).zip(int(v, 8)).zip(int(v, 16)).map(|((tempo, beat), time)| Timeline { tempo, beat, time }),
                b"sess" => session = v.try_into().ok(),
                b"stst" => {
                    if let (Some(p), Some(beat), Some(time)) = (v.first(), int(v, 1), int(v, 9)) {
                        start_stop = StartStop { playing: *p != 0, beat, time };
                    }
                }
                b"mep4" if v.len() == 6 => endpoint = Some(SocketAddrV4::new(Ipv4Addr::new(v[0], v[1], v[2], v[3]), u16::from_be_bytes([v[4], v[5]]))),
                _ => {}
            }
        }
        // Tempos out of Link's range are not taken: a beat would last for ever, or no time.
        let range = beat_us(MAX_BPM)..=beat_us(MIN_BPM);
        let (Some(timeline), Some(session)) = (timeline.filter(|t| range.contains(&t.tempo)), session) else { return };
        let peer = Peer { id, via, session, start_stop, endpoint, expires: now + (i64::from(head[1]) + 1) * 1_000_000 };
        match self.peers.iter_mut().find(|p| p.id == id && p.via == via) {
            Some(p) => *p = peer,
            None => self.peers.push(peer),
        }
        if session == self.session {
            self.take(timeline);
            self.take_start_stop();
        } else if let Some(s) = self.others.iter_mut().find(|s| s.id == session) {
            if timeline.beat > s.timeline.beat {
                s.timeline = timeline;
            }
        } else {
            self.others.push(Session { id: session, timeline });
            self.measure(session, now, out);
        }
        self.settle(now);
    }

    fn take(&mut self, t: Timeline) {
        if t.beat > self.timeline.beat {
            self.timeline = t;
            self.changed = true;
        }
    }

    fn take_start_stop(&mut self) {
        let latest = self.peers.iter().filter(|p| p.session == self.session).map(|p| p.start_stop).max_by_key(|s| s.time);
        if let Some(s) = latest.filter(|s| s.time > self.start_stop.time) {
            self.start_stop = s;
            self.changed = true;
        }
    }

    /// Forget sessions nobody is in any more; alone in one that had others, found a new one.
    fn settle(&mut self, now: i64) {
        let peers = &self.peers;
        self.others.retain(|s| peers.iter().any(|p| p.session == s.id));
        let others = &self.others;
        let mine = self.session;
        self.measures.retain(|m| m.session == mine || others.iter().any(|s| s.id == m.session));
        if self.session != self.id && self.peers() == 0 {
            self.found(now);
        }
    }

    /// Start measuring `session`, with the peer that founded it if it is there.
    fn measure(&mut self, session: Id, now: i64, out: &mut Vec<Send>) {
        if self.measures.iter().any(|m| m.session == session) {
            return;
        }
        let there = || self.peers.iter().filter(|p| p.session == session && p.endpoint.is_some());
        let Some(p) = there().find(|p| p.id == session).or_else(|| there().next()) else { return };
        let Some(to) = p.endpoint else { return };
        let m = Measure { session, via: p.via, to, points: Vec::with_capacity(MEASURE_POINTS + 2), attempts: 0, deadline: now + PING_TIMEOUT_US };
        out.push(ping(&m, now, None));
        self.measures.push(m);
    }

    fn measured(&mut self, m: &[u8], from: SocketAddrV4, via: Ipv4Addr, now: i64, out: &mut Vec<Send>) {
        let Some((&kind, payload)) = m.split_first() else { return };
        // A ping carries one or two times, sent back with ours.
        if kind == PING && payload.len() <= 32 {
            let mut data = MEASURE.to_vec();
            data.push(PONG);
            put(&mut data, b"sess", &self.session);
            put(&mut data, b"__gt", &(now + self.offset).to_be_bytes());
            data.extend(payload);
            out.push(Send { from: via, to: from, data });
            return;
        }
        if kind != PONG {
            return;
        }
        let (mut session, mut ghost, mut last_ghost, mut sent) = (None, 0, 0, 0);
        for (key, v) in entries(payload) {
            match key {
                b"sess" => session = Id::try_from(v).ok(),
                b"__gt" => ghost = int(v, 0).unwrap_or(0),
                b"_pgt" => last_ghost = int(v, 0).unwrap_or(0),
                b"__ht" => sent = int(v, 0).unwrap_or(0),
                _ => {}
            }
        }
        let Some(k) = self.measures.iter().position(|m| m.to == from) else { return };
        let me = &mut self.measures[k];
        if session != Some(me.session) {
            // The peer has gone to another session.
            let gone = self.measures.swap_remove(k).session;
            self.failed(gone);
            return;
        }
        if ghost != 0 && sent != 0 {
            me.points.push(ghost as f64 - (now + sent) as f64 / 2.0);
            if last_ghost != 0 {
                me.points.push((ghost + last_ghost) as f64 / 2.0 - sent as f64);
            }
        }
        me.attempts = 0;
        me.deadline = now + PING_TIMEOUT_US;
        if me.points.len() > MEASURE_POINTS {
            let mut m = self.measures.swap_remove(k);
            self.join(m.session, median(&mut m.points).round() as i64, now, out);
        } else {
            out.push(ping(me, now, Some(ghost)));
        }
    }

    fn failed(&mut self, session: Id) {
        // The next announcement from it starts again.
        self.others.retain(|s| s.id != session);
    }

    /// `session` is `offset` from this computer's time: the older of it and ours is the one.
    fn join(&mut self, session: Id, offset: i64, now: i64, out: &mut Vec<Send>) {
        if session == self.session {
            self.offset = offset;
            self.remeasure = now + REMEASURE_US;
            return;
        }
        let Some(k) = self.others.iter().position(|s| s.id == session) else { return };
        let older = offset - self.offset;
        if older > SESSION_EPS_US || (older.abs() < SESSION_EPS_US && session < self.session) {
            let to = self.others.swap_remove(k);
            let was = Session { id: self.session, timeline: self.timeline };
            if self.peers.iter().any(|p| p.session == was.id) {
                self.others.push(was);
            }
            (self.session, self.timeline, self.offset) = (to.id, to.timeline, offset);
            // Playing or not is the new session's.
            self.start_stop = StartStop { time: 0, ..self.start_stop };
            self.take_start_stop();
            self.remeasure = now + REMEASURE_US;
            self.changed = true;
            self.tick(now, out);
        }
    }

    /// What is due: announcements, pings that were lost, peers that have gone.
    pub fn tick(&mut self, now: i64, out: &mut Vec<Send>) {
        if self.peers.iter().any(|p| p.expires <= now) {
            self.peers.retain(|p| p.expires > now);
            self.settle(now);
        }
        let mut lost = Vec::new();
        self.measures.retain_mut(|m| {
            if m.deadline > now {
                return true;
            }
            m.attempts += 1;
            m.deadline = now + PING_TIMEOUT_US;
            if m.attempts >= PING_ATTEMPTS {
                lost.push(m.session);
                return false;
            }
            out.push(ping(m, now, None));
            true
        });
        for s in lost {
            self.failed(s);
        }
        if self.remeasure <= now {
            self.remeasure = now + REMEASURE_US;
            self.measure(self.session, now, out);
        }
        let due = if self.changed { ANNOUNCE_MIN_US } else { ANNOUNCE_US };
        if now - self.announced >= due {
            self.announced = now;
            self.changed = false;
            out.extend(self.faces.iter().map(|f| Send { from: *f.ip(), to: GROUP, data: self.state(ALIVE, *f) }));
        }
    }
}

fn ping(m: &Measure, now: i64, ghost: Option<i64>) -> Send {
    let mut data = MEASURE.to_vec();
    data.push(PING);
    put(&mut data, b"__ht", &now.to_be_bytes());
    if let Some(g) = ghost {
        put(&mut data, b"_pgt", &g.to_be_bytes());
    }
    Send { from: m.via, to: m.to, data }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Computers on one network, each with a clock of its own.
    struct Net {
        nodes: Vec<(Node, i64)>,
        now: i64,
        /// Datagrams under way: when they come, to whom, from whom.
        wires: Vec<(i64, usize, SocketAddrV4, Vec<u8>)>,
        delay: i64,
    }

    fn face(k: usize) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, k as u8 + 1), 5000)
    }

    impl Net {
        fn new() -> Net {
            Net { nodes: Vec::new(), now: 1_000_000, wires: Vec::new(), delay: 300 }
        }

        fn add(&mut self, bpm: f64, clock: i64) -> usize {
            let k = self.nodes.len();
            let mut n = Node::new(k as u64 + 7, bpm, self.now + clock);
            n.faces.push(face(k));
            self.nodes.push((n, clock));
            k
        }

        fn deliver(&mut self, k: usize, out: Vec<Send>) {
            for s in out {
                assert!(s.data.len() <= MAX_DATAGRAM);
                for j in (0..self.nodes.len()).filter(|&j| if s.to == GROUP { true } else { s.to == face(j) }) {
                    self.wires.push((self.now + self.delay, j, face(k), s.data.clone()));
                }
            }
        }

        fn run(&mut self, us: i64) {
            let end = self.now + us;
            while self.now < end {
                self.now += 100;
                let (come, rest) = std::mem::take(&mut self.wires).into_iter().partition(|w| w.0 <= self.now);
                self.wires = rest;
                let come: Vec<(i64, usize, SocketAddrV4, Vec<u8>)> = come;
                for (_, k, from, data) in come {
                    let mut out = Vec::new();
                    let (n, clock) = &mut self.nodes[k];
                    n.receive(&data, from, *face(k).ip(), self.now + *clock, &mut out);
                    self.deliver(k, out);
                }
                for k in 0..self.nodes.len() {
                    let mut out = Vec::new();
                    let (n, clock) = &mut self.nodes[k];
                    n.tick(self.now + *clock, &mut out);
                    self.deliver(k, out);
                }
            }
        }

        /// Beats, at the same moment.
        fn beat(&self, k: usize) -> f64 {
            let (n, clock) = &self.nodes[k];
            n.local().beat_at(self.now + clock) as f64 / 1e6
        }
    }

    #[test]
    fn the_newer_session_joins_the_older() {
        let mut net = Net::new();
        let a = net.add(128.0, 0);
        net.run(3_000_000);
        let b = net.add(90.0, 77_000_000_000);
        net.run(2_000_000);
        for k in [a, b] {
            assert_eq!(net.nodes[k].0.peers(), 1);
            assert!((net.nodes[k].0.local().bpm() - 128.0).abs() < 0.01);
        }
        assert!((net.beat(a) - net.beat(b)).abs() < 0.001, "{} {}", net.beat(a), net.beat(b));
        // A tempo from either is everybody's, and the beat goes on.
        let before = net.beat(a);
        let now = net.now + net.nodes[b].1;
        net.nodes[b].0.set_bpm(140.0, now);
        net.run(200_000);
        assert!((net.nodes[a].0.local().bpm() - 140.0).abs() < 0.01);
        assert!((net.beat(a) - net.beat(b)).abs() < 0.001);
        assert!((net.beat(a) - before - 0.2 * 140.0 / 60.0).abs() < 0.01);
        // Start and stop.
        let now = net.now + net.nodes[a].1;
        net.nodes[a].0.set_playing(true, now);
        net.run(200_000);
        assert!(net.nodes[b].0.start_stop().playing);
        // A third one hears of it all.
        let c = net.add(100.0, -5_000_000);
        net.run(2_000_000);
        assert!((0..3).all(|k| net.nodes[k].0.peers() == 2) && net.nodes[c].0.start_stop().playing);
        assert!((net.beat(a) - net.beat(c)).abs() < 0.001);
    }

    #[test]
    fn those_who_leave_are_forgotten_and_the_beat_goes_on() {
        let mut net = Net::new();
        let a = net.add(120.0, 0);
        net.run(1_000_000);
        let b = net.add(120.0, 9_000_000);
        net.run(2_000_000);
        assert_eq!(net.nodes[b].0.peers(), 1);
        let bye = net.nodes[a].0.leave();
        // Gone: it announces nothing more.
        net.nodes[a].0.faces.clear();
        net.deliver(a, bye);
        let before = net.beat(b);
        net.run(1_000_000);
        assert_eq!(net.nodes[b].0.peers(), 0);
        assert!((net.beat(b) - before - 2.0).abs() < 0.001);
        // Without a goodbye it takes the seconds the last announcement holds.
        let c = net.add(120.0, 0);
        net.run(2_000_000);
        assert_eq!(net.nodes[b].0.peers(), 1);
        net.nodes[c].0.faces.clear();
        net.run(4_000_000);
        assert_eq!(net.nodes[b].0.peers(), 1);
        net.run(3_000_000);
        assert_eq!(net.nodes[b].0.peers(), 0);
    }

    #[test]
    fn an_announcement_is_laid_out_as_links() {
        let mut n = Node::new(1, 120.0, 5);
        (n.id, n.session) = (*b"ABCDEFGH", *b"abcdefgh");
        n.timeline = Timeline { tempo: 500_000, beat: 1, time: 2 };
        n.start_stop = StartStop { playing: true, beat: 3, time: 4 };
        let mut want = b"_asdp_v\x01\x01\x05\0\0ABCDEFGH".to_vec();
        want.extend(b"tmln\0\0\0\x18\0\0\0\0\0\x07\xa1\x20\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\x02");
        want.extend(b"sess\0\0\0\x08abcdefgh");
        want.extend(b"stst\0\0\0\x11\x01\0\0\0\0\0\0\0\x03\0\0\0\0\0\0\0\x04");
        want.extend(b"mep4\0\0\0\x06\x0a\0\0\x01\x13\x88");
        assert_eq!(n.state(ALIVE, face(0)), want);
    }

    #[test]
    fn broken_datagrams_do_nothing() {
        let mut n = Node::new(1, 120.0, 0);
        n.faces.push(face(0));
        let mut other = Node::new(2, 100.0, 0);
        other.faces.push(face(1));
        let whole = other.state(ALIVE, face(1));
        for len in 0..whole.len() {
            let mut out = Vec::new();
            n.receive(&whole[..len], face(1), *face(0).ip(), 10, &mut out);
        }
        let mut wild = whole.clone();
        // A length far past the end, then a tempo of nothing.
        wild[24..28].fill(0xff);
        n.receive(&wild, face(1), *face(0).ip(), 10, &mut Vec::new());
        let mut none = whole;
        none[28..36].fill(0);
        n.receive(&none, face(1), *face(0).ip(), 10, &mut Vec::new());
        n.receive(b"_link_v\x01", face(1), *face(0).ip(), 10, &mut Vec::new());
        assert_eq!((n.peers(), n.local().bpm()), (0, 120.0));
    }
}
