use super::*;
use std::f32::consts::TAU;

const RATE: u32 = 48_000;

/// A stereo sine of `secs` seconds.
fn tone(secs: f64, hz: f32) -> Arc<Vec<f32>> {
    let n = (secs * f64::from(RATE)) as usize;
    let mut v = Vec::with_capacity(n * 2);
    for i in 0..n {
        let x = (i as f32 * hz * TAU / RATE as f32).sin() * 0.5;
        v.push(x);
        v.push(x);
    }
    Arc::new(v)
}

fn run(core: &mut Core, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    core.process(&mut out, 2, RATE);
    out
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

fn setup() -> (Engine, Core) {
    let (e, mut core) = Engine::offline();
    e.send(Channel::Deck(1), DeckCmd::Load { samples: tone(10.0, 440.0), rate: RATE });
    run(&mut core, 64);
    (e, core)
}

#[test]
fn registry_has_mixxx_names() {
    let (e, _core) = Engine::offline();
    for (g, k) in [
        ("[Channel1]", "play"),
        ("[Channel4]", "cue_default"),
        ("[Channel2]", "beatloop_0.5_toggle"),
        ("[Channel2]", "beatjump_4_forward"),
        ("[Master]", "crossfader"),
        ("[Main]", "crossfader"),
        ("[Master]", "headVolume"),
        ("[Master]", "num_decks"),
        ("[App]", "num_samplers"),
        ("[Sampler16]", "play"),
        ("[PreviewDeck1]", "playposition"),
        ("[Mixer Profile]", "xFaderCurve"),
    ] {
        assert!(e.controls.find(g, k).is_some(), "{g},{k}");
    }
}

#[test]
fn load_and_play() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    assert_eq!(d.track_loaded.get(), 1.0);
    assert!((d.duration.get() - 10.0).abs() < 1e-9);
    assert!(peak(&run(&mut core, 512)) == 0.0, "silent while stopped");
    e.set(&d.play, 1.0);
    run(&mut core, 4800);
    let out = run(&mut core, 512);
    // Deck 1 sits left of a centred crossfader: unity gain.
    assert!(peak(&out) > 0.45, "playing: {}", peak(&out));
    assert!(d.playposition.get() > 0.0);
    e.set(&e.master.crossfader, 1.0);
    run(&mut core, 4800);
    assert!(peak(&run(&mut core, 512)) < 0.01, "crossfader cut deck 1");
}

#[test]
fn play_needs_a_track() {
    let (e, mut core) = Engine::offline();
    let d = e.deck(Channel::Deck(2));
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    assert_eq!(d.play.get(), 0.0);
}

#[test]
fn cdj_cue() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    // Stopped away from a cue: CUE sets it here.
    e.set(&d.cue_default, 1.0);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    assert!((d.cue_point.get() / 2.0 - 5.0 * f64::from(RATE)).abs() < 1.0);
    // On the cue: plays while held, back to the cue on release.
    e.set(&d.cue_default, 1.0);
    run(&mut core, 4800);
    assert_eq!(d.play.get(), 1.0);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    assert_eq!(d.play.get(), 0.0);
    assert!((d.playposition.get() - 0.5).abs() < 1e-6);
    // Playing: CUE returns and stops.
    e.set(&d.play, 1.0);
    run(&mut core, 9600);
    e.set(&d.cue_default, 1.0);
    run(&mut core, 64);
    assert_eq!(d.play.get(), 0.0);
    assert!((d.playposition.get() - 0.5).abs() < 1e-6);
}

#[test]
fn rate_follows_slider() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.rate, 0.5);
    run(&mut core, 64);
    assert!((d.rate_ratio.get() - 1.04).abs() < 1e-9);
    e.set(&d.play, 1.0);
    run(&mut core, 48_000);
    // One second of output moved 1.04 s through the track.
    let t = d.playposition.get() * d.duration.get();
    assert!((t - 1.04).abs() < 0.01, "t={t}");
    // Setting the ratio moves the slider back.
    e.set(&d.rate_ratio, 0.96);
    run(&mut core, 64);
    assert!((d.rate.get() + 0.5).abs() < 1e-9);
}

#[test]
fn beatloop_and_beatjump() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    // 120 BPM grid: a beat every 0.5 s.
    let beats: Vec<(f64, bool)> = (0..20).map(|i| (f64::from(i) * 0.5 * f64::from(RATE), i % 4 == 0)).collect();
    e.send(Channel::Deck(1), DeckCmd::Beats(Arc::new(beats)));
    e.set(&d.quantize, 1.0);
    e.set(&d.playposition, 0.11); // 1.1 s
    run(&mut core, 64);
    let toggle = &d.beatloops[BEAT_SIZES.iter().position(|b| *b == 4.0).unwrap()][0];
    e.set(toggle, 1.0);
    e.set(toggle, 0.0);
    run(&mut core, 64);
    assert_eq!(d.loop_enabled.get(), 1.0);
    // Quantized to the beat at 1.0 s, four beats long.
    assert!((d.loop_start.get() / 2.0 - 48_000.0).abs() < 1.0);
    assert!((d.loop_end.get() / 2.0 - 144_000.0).abs() < 1.0);
    assert_eq!(d.beatloops[BEAT_SIZES.iter().position(|b| *b == 4.0).unwrap()][2].get(), 1.0);
    // The loop holds playback inside it.
    e.set(&d.play, 1.0);
    run(&mut core, 48_000 * 3);
    let t = d.playposition.get() * d.duration.get();
    assert!((1.0..3.0).contains(&t), "t={t}");
    e.set(toggle, 1.0);
    run(&mut core, 64);
    assert_eq!(d.loop_enabled.get(), 0.0);
    // Beat jump by 2 beats = 1 s.
    e.set(&d.play, 0.0);
    run(&mut core, 64);
    let before = d.playposition.get() * d.duration.get();
    let jump = &d.beatloops[BEAT_SIZES.iter().position(|b| *b == 2.0).unwrap()][3];
    e.set(jump, 1.0);
    run(&mut core, 64);
    let after = d.playposition.get() * d.duration.get();
    assert!((after - before - 1.0).abs() < 0.01, "{before} -> {after}");
}

#[test]
fn xfader_matches_mixxx() {
    // Additive, transform 1: both at unity in the middle, one fades out linearly.
    let (l, r) = xfade_gains(0.0, 1.0, xfade_power_calibration(1.0), false, false);
    assert_eq!((l, r), (1.0, 1.0));
    let (l, r) = xfade_gains(0.5, 1.0, xfade_power_calibration(1.0), false, false);
    assert!((l - 0.5).abs() < 1e-6 && r == 1.0);
    // Constant power: equal at the middle, sum of squares 1.
    let (l, r) = xfade_gains(0.0, 1.0, xfade_power_calibration(1.0), true, false);
    assert!((l - r).abs() < 1e-6 && (l * l + r * r - 1.0).abs() < 1e-5);
}

#[test]
fn unload_frees_on_handle_thread() {
    let (e, mut core) = setup();
    e.send(Channel::Deck(1), DeckCmd::Unload);
    run(&mut core, 64);
    assert_eq!(e.deck(Channel::Deck(1)).track_loaded.get(), 0.0);
    // The samples went to the trash queue, not freed by the audio thread.
    assert!(!e.shared.trash.is_empty());
    e.collect();
    assert!(e.shared.trash.is_empty());
}

/// Render `frames` into a 4-channel device buffer; returns (main L, phones L) peaks.
fn run4(core: &mut Core, frames: usize) -> (f32, f32) {
    let mut out = vec![0.0; frames * 4];
    core.process(&mut out, 4, RATE);
    let main = out.chunks_exact(4).fold(0f32, |m, f| m.max(f[0].abs()));
    let head = out.chunks_exact(4).fold(0f32, |m, f| m.max(f[2].abs()));
    (main, head)
}

#[test]
fn eq_through_legacy_names() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    // 440 Hz sits in the mid band: killing it through the old name silences the tone.
    assert!(e.controls.set_value("[Channel1]", "filterMidKill", 1.0));
    assert_eq!(d.eq_kill[1].get(), 1.0);
    e.set(&d.play, 1.0);
    run(&mut core, 9600);
    assert!(peak(&run(&mut core, 2048)) < 0.1);
    e.controls.set_value("[Channel1]", "filterMidKill", 0.0);
    // The knob at MIDI 0 is a kill too (Mixxx's EQ taper).
    let p = d.eq[1].behavior.midi_to_param(0.0);
    e.controls.set_param(&d.eq[1], p);
    run(&mut core, 9600);
    assert!(peak(&run(&mut core, 2048)) < 0.1);
    // MIDI 64 is unity.
    e.controls.set_param(&d.eq[1], d.eq[1].behavior.midi_to_param(64.0));
    assert!((d.eq[1].get() - 1.0).abs() < 1e-9);
    run(&mut core, 9600);
    assert!(peak(&run(&mut core, 2048)) > 0.45);
}

#[test]
fn filter_knob_cuts() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    e.controls.set_value("[QuickEffectRack1_[Channel1]]", "super1", 0.02);
    run(&mut core, 24_000);
    assert!(peak(&run(&mut core, 2048)) < 0.05, "low pass closed");
    e.controls.set_value("[QuickEffectRack1_[Channel1]]", "enabled", 0.0);
    run(&mut core, 9600);
    assert!(peak(&run(&mut core, 2048)) > 0.45, "bypassed");
}

#[test]
fn pfl_to_headphones() {
    let (e, mut core) = setup();
    e.set_routing(0, Some(1));
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    // Fader down, PFL on, headMix at cue: heard in the phones only.
    e.set(&d.volume, 0.0);
    e.set(&d.pfl, 1.0);
    run4(&mut core, 9600);
    let (main, head) = run4(&mut core, 2048);
    assert!(main < 0.01 && head > 0.45, "main {main} head {head}");
    assert_eq!(e.master.head_enabled.get(), 1.0);
    // headMix to master only: the phones follow the (silent) master.
    e.set(&e.master.head_mix, 1.0);
    run4(&mut core, 9600);
    let (_, head) = run4(&mut core, 2048);
    assert!(head < 0.01, "head {head}");
    // Split: cue left, master right.
    e.set(&e.master.head_mix, 0.0);
    e.set(&e.master.head_split, 1.0);
    e.set(&d.volume, 1.0);
    run4(&mut core, 9600);
    let mut out = vec![0.0; 2048 * 4];
    core.process(&mut out, 4, RATE);
    let l = out.chunks_exact(4).fold(0f32, |m, f| m.max(f[2].abs()));
    let r = out.chunks_exact(4).fold(0f32, |m, f| m.max(f[3].abs()));
    assert!(l > 0.45 && r > 0.45);
    // On a stereo device there are no phones: the routing is ignored.
    run(&mut core, 64);
    assert_eq!(e.master.head_enabled.get(), 0.0);
}

#[test]
fn hot_master_is_limited() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    e.set(&d.pregain, 4.0);
    run(&mut core, 9600);
    let out = run(&mut core, 4096);
    assert!(peak(&out) <= dsp::LIMIT_CEILING + 1e-6, "{}", peak(&out));
    assert_eq!(e.master.limiter_active.get(), 1.0);
    assert_eq!(e.master.peak_indicator.get(), 1.0);
}

// ---- stage 3: hot cues, sync, scratch, slip ----

/// Load a deck with a tone and a grid at `bpm` (beats from 0 s).
fn load_with_grid(e: &Engine, core: &mut Core, ch: Channel, bpm: f64) {
    e.send(ch, DeckCmd::Load { samples: tone(60.0, 440.0), rate: RATE });
    let beat = 60.0 / bpm * f64::from(RATE);
    let beats: Vec<(f64, bool)> = (0..200).map(|i| (f64::from(i) * beat, i % 4 == 0)).collect();
    e.send(ch, DeckCmd::Beats(Arc::new(beats)));
    e.deck(ch).file_bpm.publish(bpm);
    run(core, 64);
}

fn secs(e: &Engine, ch: Channel) -> f64 {
    let d = e.deck(ch);
    d.playposition.get() * d.duration.get()
}

#[test]
fn hotcue_set_jump_preview_clear() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    let h = &d.p.hotcues[2];
    e.set(&d.playposition, 0.1); // 6 s
    run(&mut core, 64);
    // Empty: activate sets it here.
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    run(&mut core, 64);
    assert_eq!(h.enabled.get(), 1.0);
    assert!((h.position.get() / 2.0 - 6.0 * f64::from(RATE)).abs() < 1.0);
    assert_eq!(e.take_notice(Channel::Deck(1)), Some(perform::Notice::HotCue { n: 3, at: Some((6.0 * f64::from(RATE), None)) }));
    // Stopped elsewhere: plays while held, back to it on release.
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    e.set(&h.activate, 1.0);
    run(&mut core, 24_000);
    assert_eq!(d.play.get(), 1.0);
    assert!(secs(&e, Channel::Deck(1)) > 6.4);
    e.set(&h.activate, 0.0);
    run(&mut core, 64);
    assert_eq!(d.play.get(), 0.0);
    assert!((secs(&e, Channel::Deck(1)) - 6.0).abs() < 0.01);
    // Playing: jumps and keeps playing.
    e.set(&d.playposition, 0.5);
    e.set(&d.play, 1.0);
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    run(&mut core, 4800);
    assert_eq!(d.play.get(), 1.0);
    assert!((secs(&e, Channel::Deck(1)) - 6.1).abs() < 0.02);
    e.set(&h.clear, 1.0);
    run(&mut core, 64);
    assert_eq!(h.enabled.get(), 0.0);
    assert_eq!(e.take_notice(Channel::Deck(1)), Some(perform::Notice::HotCue { n: 3, at: None }));
    // The app writes cues straight into the controls (no notice back).
    h.position.publish(2.0 * 48_000.0);
    run(&mut core, 64);
    assert_eq!(e.take_notice(Channel::Deck(1)), None);
}

#[test]
fn hotcue_saves_the_active_loop() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.quantize, 1.0);
    e.set(&d.playposition, 0.1);
    let four = &d.beatloops[BEAT_SIZES.iter().position(|b| *b == 4.0).unwrap()][1];
    e.set(four, 1.0);
    e.set(&d.p.hotcues[0].set, 1.0);
    run(&mut core, 64);
    assert_eq!(d.p.hotcues[0].kind.get(), 4.0);
    e.set(&d.reloop_toggle, 1.0); // loop off
    e.set(&d.playposition, 0.5);
    e.set(&d.p.hotcues[0].goto, 1.0);
    run(&mut core, 64);
    assert_eq!(d.loop_enabled.get(), 1.0);
    assert!((secs(&e, Channel::Deck(1)) - 6.0).abs() < 0.01);
}

#[test]
fn sync_follows_leader_tempo_and_phase() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 128.0);
    load_with_grid(&e, &mut core, Channel::Deck(2), 124.0);
    let (a, b) = (e.deck(Channel::Deck(1)), e.deck(Channel::Deck(2)));
    e.set(&a.play, 1.0);
    e.set(&a.p.sync_enabled, 1.0);
    run(&mut core, 48_000);
    // Deck 2 a third of a beat out, then synced and started.
    e.set(&b.playposition, 0.0042);
    e.set(&b.p.sync_enabled, 1.0);
    e.set(&b.play, 1.0);
    run(&mut core, 64);
    assert_eq!(a.p.sync_leader.get(), 1.0);
    assert_eq!(b.p.sync_mode.get(), 1.0);
    assert!((b.bpm.get() - 128.0).abs() < 1e-6, "bpm {}", b.bpm.get());
    run(&mut core, 48_000 * 3);
    let (fa, fb) = (a.p.beat_distance.get(), b.p.beat_distance.get());
    let err = (fa - fb).abs().min(1.0 - (fa - fb).abs());
    assert!(err < 0.01, "phase {fa} vs {fb}");
    // A track at half the tempo syncs at double speed's half: 64 → plays at 64, not 128.
    load_with_grid(&e, &mut core, Channel::Deck(3), 65.0);
    let c = e.deck(Channel::Deck(3));
    e.set(&c.p.sync_enabled, 1.0);
    run(&mut core, 64);
    assert!((c.bpm.get() - 64.0).abs() < 1e-6, "bpm {}", c.bpm.get());
    // Explicit leader.
    e.set(&b.p.sync_leader, 1.0);
    run(&mut core, 64);
    assert_eq!(b.p.sync_leader.get(), 2.0);
    assert_eq!(a.p.sync_leader.get(), 0.0);
}

#[test]
fn beatsync_matches_the_other_deck() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 126.0);
    load_with_grid(&e, &mut core, Channel::Deck(2), 120.0);
    let (a, b) = (e.deck(Channel::Deck(1)), e.deck(Channel::Deck(2)));
    e.set(&a.play, 1.0);
    run(&mut core, 30_000);
    e.set(&b.playposition, 0.003);
    e.set(&b.p.beatsync, 1.0);
    run(&mut core, 64);
    assert!((b.bpm.get() - 126.0).abs() < 1e-6);
    let (fa, fb) = (a.p.beat_distance.get(), b.p.beat_distance.get());
    let err = (fa - fb).abs().min(1.0 - (fa - fb).abs());
    // Deck 2 stopped, deck 1 moved on by one buffer since: close, not exact.
    assert!(err < 0.02, "phase {fa} vs {fb}");
    assert_eq!(b.p.sync_enabled.get(), 0.0, "beatsync is one-shot");
}

#[test]
fn scratch_and_jog() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    // Scratching backwards at half speed from a stop: moves and sounds.
    e.set(&d.p.scratch2_enable, 1.0);
    e.set(&d.p.scratch2, -0.5);
    run(&mut core, 4800);
    let out = run(&mut core, 48_000);
    assert!((secs(&e, Channel::Deck(1)) - (30.0 - 0.55)).abs() < 0.02, "{}", secs(&e, Channel::Deck(1)));
    assert!(peak(&out) > 0.3);
    // Platter held still: silent.
    e.set(&d.p.scratch2, 0.0);
    run(&mut core, 9600);
    assert!(peak(&run(&mut core, 2048)) < 0.01);
    e.set(&d.p.scratch2_enable, 0.0);
    // Jog nudges a playing deck forward.
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    let t0 = secs(&e, Channel::Deck(1));
    for _ in 0..50 {
        e.controls.set(&d.p.jog, 1.0);
        run(&mut core, 480);
    }
    let moved = secs(&e, Channel::Deck(1)) - t0;
    assert!(moved > 0.5 + 0.01, "jog added nothing: {moved}");
}

#[test]
fn slip_roll_returns_to_timeline() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.playposition, 0.1); // 6 s
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    // Hold a 1/2-beat roll for 2 s: the loop repeats, then playback lands where it would be.
    let roll = &d.p.rolls[BEAT_SIZES.iter().position(|b| *b == 0.5).unwrap()];
    e.set(roll, 1.0);
    run(&mut core, 96_000);
    let during = secs(&e, Channel::Deck(1));
    assert!(during < 6.3, "looping: {during}");
    e.set(roll, 0.0);
    run(&mut core, 64);
    run(&mut core, 64);
    let after = secs(&e, Channel::Deck(1));
    assert!((after - 8.0).abs() < 0.03, "after roll: {after}");
    assert_eq!(d.loop_enabled.get(), 0.0);
    // Reverse roll: backwards while held, then on the timeline.
    e.set(&d.p.reverseroll, 1.0);
    run(&mut core, 48_000);
    assert!(secs(&e, Channel::Deck(1)) < 7.1);
    e.set(&d.p.reverseroll, 0.0);
    run(&mut core, 64);
    run(&mut core, 64);
    assert!((secs(&e, Channel::Deck(1)) - 9.0).abs() < 0.03, "{}", secs(&e, Channel::Deck(1)));
}

/// Frequency of a (roughly sinusoidal) signal by counting upward zero crossings of the left channel.
fn freq(out: &[f32]) -> f64 {
    let l: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
    let ups = l.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    ups as f64 / (l.len() as f64 / f64::from(RATE))
}

#[test]
fn keylock_keeps_the_key() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.rate_ratio, 1.08);
    e.set(&d.play, 1.0);
    run(&mut core, 9600);
    let f = freq(&run(&mut core, 48_000));
    assert!((f - 475.2).abs() < 3.0, "no keylock: {f}");
    e.set(&d.keylock, 1.0);
    run(&mut core, 9600);
    let t0 = secs(&e, Channel::Deck(1));
    let out = run(&mut core, 48_000);
    let f = freq(&out);
    assert!((f - 440.0).abs() < 3.0, "keylock: {f}");
    assert!(peak(&out) > 0.3, "keylock output level {}", peak(&out));
    // Time still runs at 1.08.
    let t = secs(&e, Channel::Deck(1)) - t0;
    assert!((t - 1.08).abs() < 0.01, "moved {t}");
    // A jump while locked: the stretcher restarts there.
    e.set(&d.playposition, 0.5);
    run(&mut core, 9600);
    assert!((secs(&e, Channel::Deck(1)) - 30.2).abs() < 0.05, "{}", secs(&e, Channel::Deck(1)));
    // Off again: back to plain playback, position continuous within the latency.
    let before = secs(&e, Channel::Deck(1));
    e.set(&d.keylock, 0.0);
    run(&mut core, 4800);
    let after = secs(&e, Channel::Deck(1));
    assert!((after - before - 0.108).abs() < 0.03, "{before} -> {after}");
}

#[test]
fn pitch_adjust_and_loop_move() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    // +12 semitones at normal speed: an octave up, time unchanged.
    e.set(&d.p.pitch_adjust, 12.0);
    e.set(&d.play, 1.0);
    run(&mut core, 9600);
    let t0 = secs(&e, Channel::Deck(1));
    let f = freq(&run(&mut core, 48_000));
    assert!((f - 880.0).abs() < 6.0, "pitch: {f}");
    assert!((secs(&e, Channel::Deck(1)) - t0 - 1.0).abs() < 0.01);
    e.set(&d.p.pitch_adjust, 0.0);
    // loop_move: the loop and the position move by 4 beats (2 s at 120).
    e.set(&d.play, 0.0);
    e.set(&d.playposition, 0.1);
    let four = &d.beatloops[BEAT_SIZES.iter().position(|b| *b == 4.0).unwrap()][1];
    e.set(four, 1.0);
    run(&mut core, 64);
    let a = d.loop_start.get();
    e.set(&d.p.loop_move, 4.0);
    run(&mut core, 64);
    assert!((d.loop_start.get() - a - 2.0 * 2.0 * f64::from(RATE)).abs() < 2.0);
    assert!((secs(&e, Channel::Deck(1)) - 8.0).abs() < 0.01);
}

#[test]
fn records_the_master() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 4800);
    let mut got = Vec::new();
    e.take_recorded(&mut got);
    assert!(got.is_empty(), "not recording yet");
    e.set_recording(true);
    let out = run(&mut core, 4800);
    assert_eq!(e.take_recorded(&mut got), 0);
    assert_eq!(got.len(), 4800);
    // What is recorded is what the master plays.
    assert!(got.iter().zip(out.chunks_exact(2)).all(|(r, o)| (r[0] - o[0]).abs() < 1e-6 && (r[1] - o[1]).abs() < 1e-6));
    e.set_recording(false);
    run(&mut core, 4800);
    got.clear();
    e.take_recorded(&mut got);
    assert!(got.is_empty());
}

#[test]
fn deck_goes_through_its_effect_unit() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 4800);
    let before = peak(&run(&mut core, 512));
    // Unit 1 is on deck 1 from the start: a filter closed all the way cuts the 440 Hz tone.
    let n = fx::EFFECTS.iter().position(|m| m.name == "Filter").unwrap() + 1;
    let u = &e.fx.units[0];
    e.fx.load(&e.controls, 0, 0, n);
    e.set(&u.slots[0].enabled, 1.0);
    e.set(&u.super1, 0.0);
    run(&mut core, 9600);
    let after = peak(&run(&mut core, 512));
    assert!(after < before * 0.1, "filtered: {before} -> {after}");
    // Routed away from deck 1: the tone is back.
    e.set(&u.routes[0], 0.0);
    run(&mut core, 4800);
    assert!(peak(&run(&mut core, 512)) > before * 0.9);
}
