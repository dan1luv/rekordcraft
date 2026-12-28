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

/// PLAY pressed while CUE is held keeps the deck playing after CUE is let go, as on a CDJ
/// and in rekordbox; a controller's toggling PLAY button writes 0 then (it reads `play` as 1).
#[test]
fn play_while_cue_held_keeps_playing() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    e.set(&d.cue_default, 1.0);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    for play in [1.0, 0.0] {
        e.set(&d.cue_default, 1.0);
        run(&mut core, 4800);
        assert_eq!(d.play.get(), 1.0);
        e.set(&d.play, play);
        run(&mut core, 64);
        e.set(&d.cue_default, 0.0);
        run(&mut core, 4800);
        assert_eq!(d.play.get(), 1.0, "PLAY ({play}) while CUE held: the deck stopped on release");
        assert!(d.playposition.get() > 0.5, "went back to the cue");
        // Back to the cue for the next round.
        e.set(&d.cue_default, 1.0);
        e.set(&d.cue_default, 0.0);
        run(&mut core, 64);
    }
}

/// The jog held still during playback (vinyl mode scratching): CUE sets the cue point where
/// the hand holds the track and the deck stays paused there, as on a CDJ, instead of jumping
/// back to the old cue point.
#[test]
fn cue_while_jog_held_sets_the_cue_there() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 48_000);
    // The hand stops the platter.
    e.set(&d.p.scratch2_enable, 1.0);
    e.set(&d.p.scratch2, 0.0);
    run(&mut core, 4800);
    let here = d.playposition.get() * d.duration.get();
    assert!(here > 0.5, "the deck did not play");
    e.set(&d.cue_default, 1.0);
    run(&mut core, 64);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    let cue = d.cue_point.get() / 2.0 / f64::from(RATE);
    assert!((cue - here).abs() < 0.05, "cue at {cue}, the hand held {here}");
    // Let go: paused on the new cue.
    e.set(&d.p.scratch2_enable, 0.0);
    run(&mut core, 4800);
    assert_eq!(d.play.get(), 0.0);
    assert!((d.playposition.get() * d.duration.get() - cue).abs() < 0.05);
}

/// The jog moved by hand on a stopped deck (vinyl mode): let go, it goes back to the cue
/// point, as rekordbox does.
#[test]
fn jog_on_stopped_deck_returns_to_cue() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    e.set(&d.cue_default, 1.0);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    let cue = d.playposition.get();
    e.set(&d.p.scratch2_enable, 1.0);
    e.set(&d.p.scratch2, 1.0);
    run(&mut core, 9600);
    assert!(d.playposition.get() > cue + 0.01, "the jog did not move the track");
    e.set(&d.p.scratch2, 0.0);
    e.set(&d.p.scratch2_enable, 0.0);
    run(&mut core, 64);
    assert_eq!(d.play.get(), 0.0);
    assert!((d.playposition.get() - cue).abs() < 1e-6, "not back on the cue: {}", d.playposition.get());
}

#[test]
fn rate_follows_slider() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    // A deck starts at ±6, as rekordbox's; this test runs at ±8.
    assert!((d.rate_range.get() - 0.06).abs() < 1e-9);
    e.set(&d.rate_range, 0.08);
    // The fader down (rate below 0) is faster, as on a CDJ.
    e.set(&d.rate, -0.5);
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
    assert!((d.rate.get() - 0.5).abs() < 1e-9, "slower: the fader up");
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
    // Stopped elsewhere, with Gate Cue on: plays while held, back to it on release.
    e.set(&d.p.gate_cue, 1.0);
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
fn a_hot_cue_on_a_stopped_deck_plays_on_as_rekordbox() {
    // rekordbox 7 with Gate Cue off (its default): the deck jumps to the hot cue and plays,
    // and goes on playing when the pad is let go.
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    let h = &d.p.hotcues[0];
    e.set(&d.playposition, 0.1);
    run(&mut core, 64);
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    e.set(&h.activate, 1.0);
    run(&mut core, 4800);
    e.set(&h.activate, 0.0);
    run(&mut core, 24_000);
    assert_eq!(d.play.get(), 1.0);
    assert!(secs(&e, Channel::Deck(1)) > 6.5);
}

#[test]
fn smart_cue_moves_the_cue_point_to_the_hot_cue_called() {
    // rekordbox 7's Smart Cue ("Overwrite the current Cue with a Hot Cue"): calling a hot
    // cue makes it the cue point; off, the cue point stays.
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    let h = &d.p.hotcues[0];
    e.set(&d.playposition, 0.1);
    run(&mut core, 64);
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    run(&mut core, 64);
    let cue_was = d.cue_point.get();
    e.set(&d.playposition, 0.5);
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    run(&mut core, 64);
    assert_eq!(d.cue_point.get(), cue_was);
    e.set(&d.p.smart_cue, 1.0);
    e.set(&h.activate, 1.0);
    e.set(&h.activate, 0.0);
    run(&mut core, 64);
    assert!((d.cue_point.get() - h.position.get()).abs() < 1.0);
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
    // SYNC RATE ×2 and ×½ force double or half of the leader's tempo.
    e.set(&c.p.sync_rate, 2.0);
    run(&mut core, 64);
    assert!((c.bpm.get() - 256.0).abs() < 1e-6, "bpm ×2 {}", c.bpm.get());
    e.set(&c.p.sync_rate, 1.0);
    run(&mut core, 64);
    assert!((c.bpm.get() - 64.0).abs() < 1e-6, "bpm ×1 {}", c.bpm.get());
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
fn a_keylock_stretcher_comes_with_the_first_track() {
    let (e, mut core) = Engine::offline();
    assert!(e.stretched.iter().all(|s| !s.load(Relaxed)), "none at start");
    let ch = Channel::Sampler(3);
    e.send(ch, DeckCmd::Load { samples: tone(1.0, 440.0), rate: RATE });
    e.send(ch, DeckCmd::Load { samples: tone(1.0, 440.0), rate: RATE });
    let made: Vec<usize> = (0..e.stretched.len()).filter(|&i| e.stretched[i].load(Relaxed)).collect();
    assert_eq!(made, [ch.index()], "only the loaded channel, once");
    run(&mut core, 64);
    assert!(core.decks[ch.index()].keylock_ready());
    assert!(!core.decks[Channel::Sampler(4).index()].keylock_ready());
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

#[test]
fn cue_point_sent_with_the_load_survives_it() {
    // The app loads a track and sends its cue point before the audio thread has run.
    let (e, mut core) = Engine::offline();
    let d = e.deck(Channel::Deck(1));
    let at = 2.0 * f64::from(RATE);
    e.send(Channel::Deck(1), DeckCmd::Load { samples: tone(10.0, 440.0), rate: RATE });
    e.send(Channel::Deck(1), DeckCmd::CuePoint(at));
    e.send(Channel::Deck(1), DeckCmd::Seek(at));
    run(&mut core, 64);
    assert!((d.cue_point.get() / 2.0 - at).abs() < 1.0, "cue point kept: {}", d.cue_point.get());
    assert!((d.playposition.get() - 0.2).abs() < 1e-3, "on the cue point");
    // So CUE plays from it while held, instead of setting a new one.
    e.set(&d.cue_default, 1.0);
    run(&mut core, 4800);
    assert_eq!(d.play.get(), 1.0);
    e.set(&d.cue_default, 0.0);
    run(&mut core, 64);
    assert!((d.cue_point.get() / 2.0 - at).abs() < 1.0);
    assert!((d.playposition.get() - 0.2).abs() < 1e-3);
}

#[test]
fn a_fast_spin_is_not_capped_at_three_times() {
    let (e, _core) = Engine::offline();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.p.scratch2, 7.5);
    assert_eq!(d.p.scratch2.get(), 7.5);
}

#[test]
fn loop_in_goto_jumps_to_the_loop_start() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.loop_start, 48_000.0 * 2.0 * 2.0);
    e.set(&d.loop_end, 48_000.0 * 2.0 * 4.0);
    e.set(&d.playposition, 0.5);
    run(&mut core, 512);
    e.set(&d.loop_in_goto, 1.0);
    run(&mut core, 512);
    let at = d.playposition.get() * 10.0;
    assert!((at - 2.0).abs() < 0.1, "{at}");
}

fn tap(e: &Engine, core: &mut Core, c: &crate::Control) {
    e.set(c, 1.0);
    run(core, 64);
    e.set(c, 0.0);
    run(core, 64);
}

/// Seconds into the 10 s test tone.
fn at_s(d: &crate::deck::DeckControls) -> f64 {
    d.playposition.get() * 10.0
}

fn seek_s(e: &Engine, core: &mut Core, d: &crate::deck::DeckControls, s: f64) {
    e.set(&d.playposition, s / 10.0);
    run(core, 64);
}

#[test]
fn loop_in_and_out_make_a_loop_and_in_is_the_cue_point() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    seek_s(&e, &mut core, d, 2.0);
    tap(&e, &mut core, &d.loop_in);
    assert!((d.cue_point.get() / 2.0 / 48_000.0 - 2.0).abs() < 0.01, "IN sets the cue point");
    seek_s(&e, &mut core, d, 3.0);
    tap(&e, &mut core, &d.loop_out);
    assert!(d.loop_enabled.get_bool());
    // A new IN outside a loop starts over: the old loop is gone.
    tap(&e, &mut core, &d.reloop_exit);
    seek_s(&e, &mut core, d, 5.0);
    tap(&e, &mut core, &d.loop_in);
    assert!(d.loop_end.get() < 0.0);
}

#[test]
fn reloop_always_goes_back_to_the_loop_in() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.loop_start, 48_000.0 * 2.0 * 2.0);
    e.set(&d.loop_end, 48_000.0 * 2.0 * 4.0);
    seek_s(&e, &mut core, d, 1.0);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!(d.loop_enabled.get_bool());
    assert!((at_s(d) - 2.0).abs() < 0.05, "{}", at_s(d));
}

#[test]
fn jumping_out_of_a_loop_ends_it_and_keeps_its_markers() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.loop_start, 48_000.0 * 2.0 * 2.0);
    e.set(&d.loop_end, 48_000.0 * 2.0 * 4.0);
    seek_s(&e, &mut core, d, 2.5);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!(d.loop_enabled.get_bool());
    seek_s(&e, &mut core, d, 7.0);
    assert!(!d.loop_enabled.get_bool());
    assert!(d.loop_end.get() > 0.0);
}

#[test]
fn loop_in_during_a_loop_lets_the_jog_move_it() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.loop_start, 48_000.0 * 2.0 * 2.0);
    e.set(&d.loop_end, 48_000.0 * 2.0 * 4.0);
    seek_s(&e, &mut core, d, 2.5);
    tap(&e, &mut core, &d.reloop_toggle);
    tap(&e, &mut core, &d.loop_out);
    assert_eq!(d.loop_adjust.get(), 2.0);
    e.set(&d.p.jog, 1.0);
    run(&mut core, 64);
    assert!(d.loop_end.get() > 48_000.0 * 2.0 * 4.0);
    tap(&e, &mut core, &d.loop_out);
    assert_eq!(d.loop_adjust.get(), 0.0);
}

#[test]
fn loading_over_a_playing_loop_stops_and_clears_it() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.loop_start, 48_000.0 * 2.0 * 2.0);
    e.set(&d.loop_end, 48_000.0 * 2.0 * 4.0);
    seek_s(&e, &mut core, d, 2.5);
    tap(&e, &mut core, &d.reloop_toggle);
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    assert!(d.loop_enabled.get_bool() && d.play.get_bool());
    e.send(Channel::Deck(1), DeckCmd::Unload);
    run(&mut core, 64);
    e.send(Channel::Deck(1), DeckCmd::Load { samples: tone(10.0, 220.0), rate: RATE });
    run(&mut core, 64);
    assert!(!d.play.get_bool(), "the new track does not start by itself");
    assert!(!d.loop_enabled.get_bool());
    assert!(d.loop_start.get() < 0.0 && d.loop_end.get() < 0.0);
}

#[test]
fn quantized_reloop_keeps_the_beat_phase() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    // A 2-beat loop at 2.0–3.0 s; playing at 6.2 s, 0.2 s (0.4 beat) past a beat.
    e.set(&d.loop_start, f64::from(RATE) * 2.0 * 2.0);
    e.set(&d.loop_end, f64::from(RATE) * 2.0 * 3.0);
    e.set(&d.quantize, 1.0);
    e.set(&d.playposition, 6.2 / 60.0); // the grid's tone is 60 s
    run(&mut core, 64);
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!(d.loop_enabled.get_bool());
    assert!((d.playposition.get() * 60.0 - 2.2).abs() < 0.03, "{}", d.playposition.get() * 60.0);
    // Q off: back to the loop in itself.
    tap(&e, &mut core, &d.reloop_toggle);
    e.set(&d.quantize, 0.0);
    e.set(&d.playposition, 6.2 / 60.0); // the grid's tone is 60 s
    run(&mut core, 64);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!((d.playposition.get() * 60.0 - 2.0).abs() < 0.03, "{}", d.playposition.get() * 60.0);
}

#[test]
fn quantized_hot_cue_keeps_the_beat_phase() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    // A hot cue at 4.0 s; playing at 10.3 s, 0.3 s (0.6 beat) past a beat.
    e.set(&d.p.hotcues[0].position, f64::from(RATE) * 2.0 * 4.0);
    e.set(&d.quantize, 1.0);
    e.set(&d.playposition, 10.3 / 60.0); // the grid's tone is 60 s
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    tap(&e, &mut core, &d.p.hotcues[0].activate);
    // In time by a quarter of a beat: 0.1 beat past it, not 0.6.
    assert!((secs(&e, ch) - 4.05).abs() < 0.01, "{}", secs(&e, ch));
    // By a whole one it was pressed early for the next beat: 0.4 beat before it.
    e.set(&e.master.quantize.hotcue, 1.0);
    e.set(&d.playposition, 10.3 / 60.0);
    tap(&e, &mut core, &d.p.hotcues[0].activate);
    assert!((secs(&e, ch) - 3.8).abs() < 0.01, "{}", secs(&e, ch));
    e.set(&e.master.quantize.hotcue, 0.0);
    e.set(&d.playposition, 10.3 / 60.0);
    tap(&e, &mut core, &d.p.hotcues[0].activate);
    assert!((secs(&e, ch) - 4.0).abs() < 0.01, "{}", secs(&e, ch));
}

#[test]
fn points_are_set_by_snaps_beat_length() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    for (unit, at) in [(1.0, 6.0), (0.25, 6.125), (1.0 / 16.0, 6.15625), (0.0, 6.15)] {
        e.set(&e.master.quantize.snap, unit);
        e.set(&d.playposition, 6.15 / 60.0);
        run(&mut core, 64);
        tap(&e, &mut core, &d.p.hotcues[1].set);
        let set = d.p.hotcues[1].position.get() / 2.0 / f64::from(RATE);
        assert!((set - at).abs() < 0.002, "{unit}: {set}");
    }
}

#[test]
fn a_jump_that_waits_goes_to_the_point_on_its_beat() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    e.set(&e.master.quantize.wait, 1.0);
    e.set(&d.p.hotcues[0].position, f64::from(RATE) * 2.0 * 4.0);
    e.set(&d.playposition, 10.3 / 60.0);
    e.set(&d.play, 1.0);
    run(&mut core, 48);
    tap(&e, &mut core, &d.p.hotcues[0].activate);
    assert!(secs(&e, ch) > 10.3, "not yet: {}", secs(&e, ch));
    // The next quarter of a beat is at 10.375 s, 3600 frames on.
    run(&mut core, 4800);
    assert!((secs(&e, ch) - 4.027).abs() < 0.003, "{}", secs(&e, ch));
    // A loop, by a whole beat; stopped before it, nothing is left waiting.
    e.set(&d.loop_start, f64::from(RATE) * 2.0 * 20.0);
    e.set(&d.loop_end, f64::from(RATE) * 2.0 * 21.0);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!(!d.loop_enabled.get_bool() && secs(&e, ch) < 5.0);
    e.set(&d.play, 0.0);
    run(&mut core, 64);
    e.set(&d.play, 1.0);
    run(&mut core, RATE as usize);
    assert!(!d.loop_enabled.get_bool() && secs(&e, ch) < 6.0, "{}", secs(&e, ch));
    tap(&e, &mut core, &d.reloop_toggle);
    run(&mut core, RATE as usize / 2);
    assert!(d.loop_enabled.get_bool() && (20.0..20.5).contains(&secs(&e, ch)), "{}", secs(&e, ch));
}

#[test]
fn a_quantized_jump_into_a_short_loop_stays_inside_it() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    // Half a beat, 2.0–2.25 s; playing 0.8 beat past a beat.
    e.set(&d.loop_start, f64::from(RATE) * 2.0 * 2.0);
    e.set(&d.loop_end, f64::from(RATE) * 2.0 * 2.25);
    e.set(&d.playposition, 6.4 / 60.0);
    e.set(&d.play, 1.0);
    run(&mut core, 48);
    tap(&e, &mut core, &d.reloop_toggle);
    assert!((secs(&e, ch) - 2.15).abs() < 0.01, "0.3 beat in: {}", secs(&e, ch));
}

#[test]
fn quantized_reverse_turns_on_the_beat_and_comes_back_in_time() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    e.set(&d.playposition, 10.3 / 60.0);
    e.set(&d.play, 1.0);
    run(&mut core, 48);
    let from = secs(&e, ch);
    e.set(&d.reverse, 1.0);
    // On to the beat at 10.5 s, then back 0.1 s.
    run(&mut core, ((10.6 - from) * f64::from(RATE)).round() as usize);
    assert!((secs(&e, ch) - 10.4).abs() < 0.002, "{}", secs(&e, ch));
    // Forward: as far past a beat as if it had gone on, at 10.6 s.
    e.set(&d.reverse, 0.0);
    run(&mut core, 48);
    assert!((secs(&e, ch) - 10.601).abs() < 0.003, "{}", secs(&e, ch));
    // Q off: at once, and back from where it is.
    e.set(&d.quantize, 0.0);
    let from = secs(&e, ch);
    e.set(&d.reverse, 1.0);
    run(&mut core, 4800);
    e.set(&d.reverse, 0.0);
    run(&mut core, 48);
    assert!((secs(&e, ch) - from + 0.1).abs() < 0.003, "{} from {from}", secs(&e, ch));
}

#[test]
fn sync_leaves_a_jump_by_a_part_of_a_beat_where_it_landed() {
    let (e, mut core) = setup();
    let (a, b) = (Channel::Deck(1), Channel::Deck(2));
    for ch in [a, b] {
        load_with_grid(&e, &mut core, ch, 120.0);
        e.set(&e.deck(ch).playposition, 10.0 / 60.0);
        e.set(&e.deck(ch).p.sync_enabled, 1.0);
        e.set(&e.deck(ch).play, 1.0);
        e.set(&e.deck(ch).p.hotcues[0].position, f64::from(RATE) * 2.0 * 4.0);
    }
    run(&mut core, (0.3 * f64::from(RATE)) as usize);
    let apart = || ((secs(&e, b) - secs(&e, a)) * 2.0).rem_euclid(1.0);
    // The follower: half a beat off, and it stays so.
    tap(&e, &mut core, &e.deck(b).p.hotcues[0].activate);
    let off = apart();
    assert!((off - 0.5).abs() < 0.02, "{off}");
    run(&mut core, 5 * RATE as usize);
    assert!((apart() - off).abs() < 0.02, "{} was {off}", apart());
    // The leader jumps: the other one does not run after it.
    run(&mut core, (0.05 * f64::from(RATE)) as usize);
    tap(&e, &mut core, &e.deck(a).p.hotcues[0].activate);
    let off = apart();
    run(&mut core, 5 * RATE as usize);
    assert!((apart() - off).abs() < 0.02, "{} was {off}", apart());
    // SYNC again puts it back on the beat.
    e.set(&e.deck(b).p.sync_enabled, 0.0);
    run(&mut core, 64);
    e.set(&e.deck(b).p.sync_enabled, 1.0);
    run(&mut core, RATE as usize);
    let off = apart();
    assert!(off.min(1.0 - off) < 0.02, "{off}");
}

#[test]
fn a_sampler_plays_into_the_master_and_stops_at_its_end() {
    let (e, mut core) = Engine::offline();
    let ch = Channel::Sampler(3);
    e.send(ch, DeckCmd::Load { samples: tone(0.05, 440.0), rate: RATE });
    run(&mut core, 64);
    let d = e.deck(ch);
    tap(&e, &mut core, &d.start_play);
    let out = run(&mut core, 512);
    assert!(peak(&out) > 0.05, "the sample is heard: {}", peak(&out));
    run(&mut core, RATE as usize / 10);
    run(&mut core, 64);
    assert!(!d.play.get_bool(), "a one-shot sample stops at its end");
}

#[test]
fn the_sequencer_plays_back_a_recorded_slot_on_the_next_bar() {
    let (e, mut core) = Engine::offline();
    let ch = Channel::Sampler(2);
    e.send(ch, DeckCmd::Load { samples: tone(0.05, 440.0), rate: RATE });
    run(&mut core, 64);
    // 240 BPM: a 1-bar pattern is one second.
    e.set(&e.seq.bpm, 240.0);
    e.set(&e.seq.rec, 1.0);
    e.set(&e.seq.play, 1.0);
    run(&mut core, 64);
    let d = e.deck(ch);
    tap(&e, &mut core, &d.start_play);
    let hit = e.take_seq_hit().expect("the slot is recorded");
    assert_eq!(hit.0, 1);
    assert!(hit.1 < 0.05, "at the pattern's start (quantized): {}", hit.1);
    e.set(&e.seq.rec, 0.0);
    // Past the sample's end, then round to the bar's start: it plays again.
    run(&mut core, RATE as usize / 2);
    assert!(!d.play.get_bool(), "the one-shot ended");
    run(&mut core, RATE as usize / 2 + 512);
    assert!(d.play.get_bool(), "the sequencer started the slot again");
    // Muted, it stays quiet the next time round.
    e.set(&e.seq.mute, 2.0);
    run(&mut core, RATE as usize / 2);
    run(&mut core, RATE as usize / 2 + 512);
    assert!(!d.play.get_bool(), "a muted slot is not played");
}

#[test]
fn a_sequence_renders_one_pass_that_loops() {
    // 1 bar at 120 BPM: 2 s. A 0.05 s tone on beats 1 and 3, one 0.4 s long on the last eighth.
    let slot = |slot, secs, gain| seq::SeqSlot { slot, samples: tone(secs, 440.0), rate: RATE, gain, start: 0.0, looping: false, keylock: true, speed: 1.0 };
    let slots = [slot(1, 0.05, 1.0), slot(4, 0.4, 0.5)];
    // Slot 9's hit has no sample: it is left out.
    let out = seq::render(&slots, &[(1, 0.0), (1, 2.0), (4, 3.5), (9, 1.0)], 120.0, 4.0, RATE);
    assert_eq!(out.len(), 2 * 2 * RATE as usize);
    let at = |a: f64, b: f64| peak(&out[(a * f64::from(RATE)) as usize * 2..(b * f64::from(RATE)) as usize * 2]);
    assert!(at(0.0, 0.05) > 0.4 && at(1.0, 1.05) > 0.4, "{} {}", at(0.0, 0.05), at(1.0, 1.05));
    assert!(at(0.2, 0.99) < 1e-3 && at(1.06, 1.74) < 1e-3, "silent between them");
    let quiet = at(1.76, 2.0);
    assert!((quiet - 0.25).abs() < 0.02, "the slot's gain: {quiet}");
    assert!((at(0.06, 0.14) - 0.25).abs() < 0.02, "its end is heard at the start of the pass");
    // At a tempo whose bar is not a whole number of frames, and louder than a file holds.
    let loud = [slot(0, 0.05, 4.0)];
    let out = seq::render(&loud, &[(0, 0.0)], 127.31, 4.0, 44_100);
    assert_eq!(out.len() / 2, (240.0f64 / 127.31 * 44_100.0).round() as usize);
    assert!((peak(&out) - 1.0).abs() < 1e-3);
    assert!(peak(&out[..200]) > 0.1, "the first hit is on the first frame");
}

#[test]
fn a_sample_starts_at_its_start_point() {
    let (e, mut core) = Engine::offline();
    let ch = Channel::Sampler(1);
    e.send(ch, DeckCmd::Load { samples: tone(1.0, 440.0), rate: RATE });
    run(&mut core, 64);
    let s = e.deck(ch);
    e.set(&s.start_point, 250.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    run(&mut core, RATE as usize / 10);
    assert!((secs(&e, ch) - 0.35).abs() < 0.005, "{}", secs(&e, ch));
    // Past the sample's end (a shorter one was loaded): it does not run off.
    e.set(&s.start_point, 5000.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    run(&mut core, 64);
    assert!(secs(&e, ch) <= 1.0);
    // In a sequence's file too: a 0.5 s tone from 0.4 s sounds for 0.1 s.
    let slot = seq::SeqSlot { slot: 0, samples: tone(0.5, 440.0), rate: RATE, gain: 1.0, start: 400.0, looping: false, keylock: true, speed: 1.0 };
    let out = seq::render(&[slot], &[(0, 0.0)], 120.0, 4.0, RATE);
    let at = |a: f64, b: f64| peak(&out[(a * f64::from(RATE)) as usize * 2..(b * f64::from(RATE)) as usize * 2]);
    assert!(at(0.0, 0.09) > 0.4 && at(0.12, 1.9) < 1e-3, "{} {}", at(0.0, 0.09), at(0.12, 1.9));
}

/// The clicks in `out`: when each starts, in seconds, and its energy (two in one place have more).
fn clicks(out: &[f32]) -> Vec<(f64, f32)> {
    let (mut found, mut quiet) = (Vec::<(f64, f32)>::new(), usize::MAX);
    for (i, f) in out.chunks_exact(2).enumerate() {
        if f[0].abs() > 0.02 {
            if quiet > RATE as usize / 20 {
                found.push((i as f64 / f64::from(RATE), 0.0));
            }
            quiet = 0;
        } else {
            quiet = quiet.saturating_add(1);
        }
        if let Some(l) = found.last_mut() {
            l.1 += f[0] * f[0];
        }
    }
    found
}

#[test]
fn the_samplers_metronome_clicks_once_a_beat() {
    let (e, mut core) = Engine::offline();
    // Nothing plays: no clicks.
    e.set(&e.seq.metronome, 1.0);
    assert!(clicks(&run_blocks(&mut core, RATE as usize)).is_empty());
    // One bar at 120 BPM, gone round twice: a click every half second and none doubled where
    // the pattern starts over.
    e.set(&e.seq.bpm, 120.0);
    e.set(&e.seq.bars, 1.0);
    e.set(&e.seq.play, 1.0);
    let hits = clicks(&run_blocks(&mut core, RATE as usize * 4 - 2000));
    assert_eq!(hits.len(), 8, "{hits:?}");
    let single = hits[0].1;
    for (i, (t, energy)) in hits.iter().enumerate() {
        assert!((t - i as f64 * 0.5).abs() < 0.003, "click {i} at {t}");
        assert!((energy / single - 1.0).abs() < 0.1, "click {i} is doubled: {hits:?}");
    }
    e.set(&e.seq.play, 0.0);
    run(&mut core, RATE as usize / 5);
    // The sequencer stopped, a deck plays: on the deck's beats, in its loop too.
    let ch = Channel::Deck(1);
    load_with_grid(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    e.set(&d.pregain, 0.0);
    e.send(ch, DeckCmd::Loop(Some((0.0, f64::from(RATE)))));
    e.set(&d.play, 1.0);
    let hits = clicks(&run_blocks(&mut core, RATE as usize * 4 - 2000));
    assert_eq!(hits.len(), 8, "{hits:?}");
    for w in hits.windows(2) {
        assert!((w[1].0 - w[0].0 - 0.5).abs() < 0.003, "{hits:?}");
        assert!((w[1].1 / single - 1.0).abs() < 0.1, "a doubled click: {hits:?}");
    }
    // Off: silent.
    e.set(&e.seq.metronome, 0.0);
    run(&mut core, RATE as usize / 5);
    assert!(clicks(&run_blocks(&mut core, RATE as usize)).is_empty());
}

/// A PAD FX effect of the single mode and one of the CFX change the deck, and leave the sound
/// as it was once they are off and rung out.
#[test]
fn pad_effects_leave_no_trace() {
    let play = |on: bool| {
        let (e, mut core) = Engine::offline();
        let ch = Channel::Deck(1);
        load_with_grid(&e, &mut core, ch, 120.0);
        let mut out = Vec::new();
        e.set(&e.deck(ch).play, 1.0);
        let pad = e.fx.units[crate::fx::UNITS].pad.as_ref().unwrap();
        let color = &e.cfx.pads[0];
        for (single, kind) in [("SPIRAL", "SPACE"), ("REV ROLL", "FILTER"), ("NOISE", "CRUSH"), ("ROBOT", "GATE COMP")] {
            let n = crate::single::EFFECTS.iter().position(|m| m.name == single).unwrap();
            e.set(&pad.effect, n as f64);
            e.set(&pad.beat, 0.5);
            e.set(&pad.knobs[1], 0.4);
            e.set(&pad.on, on as u8 as f64);
            out.push(run(&mut core, RATE as usize));
            e.set(&pad.on, 0.0);
            run(&mut core, RATE as usize * 16);
            out.push(run(&mut core, RATE as usize / 4));
            e.set(&color.kind, crate::cfx::NAMES.iter().position(|k| *k == kind).unwrap() as f64);
            e.set(&color.knob, 0.9);
            e.set(&color.enabled, on as u8 as f64);
            out.push(run(&mut core, RATE as usize / 2));
            e.set(&color.enabled, 0.0);
            // Its reverb rings for six seconds.
            run(&mut core, RATE as usize * 16);
            out.push(run(&mut core, RATE as usize / 4));
            e.send(ch, DeckCmd::Seek(0.0));
        }
        out
    };
    for (n, (dry, wet)) in play(false).iter().zip(&play(true)).enumerate() {
        let off = dry.iter().zip(wet).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(if n % 2 == 0 { off > 0.01 } else { off < 1e-3 }, "{n}: {off}");
    }
}

#[test]
fn slicer_loop_keeps_the_deck_in_its_range() {
    for keylock in [false, true] {
        let (e, mut core) = Engine::offline();
        let ch = Channel::Deck(1);
        load_with_grid(&e, &mut core, ch, 120.0);
        let d = e.deck(ch);
        if keylock {
            e.set(&d.keylock, 1.0);
            e.set(&d.rate_ratio, 1.02);
        }
        let speed = if keylock { 1.02 } else { 1.0 };
        let r = f64::from(RATE);
        // Beats 4 to 12: 2 s to 6 s.
        e.send(ch, DeckCmd::Seek(2.0 * r));
        e.send(ch, DeckCmd::Range(Some((2.0 * r, 6.0 * r))));
        e.set(&d.play, 1.0);
        for i in 1..=60 {
            run(&mut core, RATE as usize / 5);
            let at = secs(&e, ch);
            let want = 2.0 + (f64::from(i) * 0.2 * speed) % 4.0;
            let off = (at - want + 2.0).rem_euclid(4.0) - 2.0;
            assert!((2.0..=6.001).contains(&at) && off.abs() < 0.05, "keylock {keylock}: {at} instead of {want}");
        }
        assert_eq!(d.loop_enabled.get(), 0.0, "not a loop of the track");
        // Moved out of the range, it is back in it, as far from its beginning.
        e.send(ch, DeckCmd::Seek(9.0 * r));
        run(&mut core, 64);
        assert!((secs(&e, ch) - 5.0).abs() < 0.02, "{}", secs(&e, ch));
        // A slice held over the range's end: let go, the track is where it would have been.
        e.set(&d.p.slice_size, 0.5);
        e.set(&d.p.slice, 3.0 * r);
        run(&mut core, RATE as usize * 3 / 2);
        assert!((3.0..3.26).contains(&secs(&e, ch)), "{}", secs(&e, ch));
        e.set(&d.p.slice, -1.0);
        run(&mut core, 64);
        let want = 2.0 + (3.0 + 1.5 * speed) % 4.0;
        assert!((secs(&e, ch) - want).abs() < 0.05, "keylock {keylock}: {} instead of {want}", secs(&e, ch));
        // Let go of, it plays on past the end.
        e.send(ch, DeckCmd::Seek(5.9 * r));
        e.send(ch, DeckCmd::Range(None));
        run(&mut core, RATE as usize / 2);
        assert!(secs(&e, ch) > 6.2);
    }
}

#[test]
fn a_loop_just_short_of_the_end_goes_round() {
    // SEQUENCE LOAD's file: a second, and 16 frames more.
    let (e, mut core) = Engine::offline();
    let secs = 1.0 + 16.5 / f64::from(RATE);
    e.send(Channel::Deck(1), DeckCmd::Load { samples: tone(secs, 440.0), rate: RATE });
    e.send(Channel::Deck(1), DeckCmd::Loop(Some((0.0, f64::from(RATE)))));
    run(&mut core, 64);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 5 * RATE as usize / 2);
    assert!(d.play.get_bool() && d.loop_enabled.get_bool());
    assert!((d.playposition.get() - 0.5).abs() < 0.01, "{}", d.playposition.get());
    // Faster, with Master Tempo.
    e.set(&d.keylock, 1.0);
    e.set(&d.rate_ratio, 1.05);
    run(&mut core, 3 * RATE as usize);
    assert!(d.play.get_bool() && d.loop_enabled.get_bool());
}

#[test]
fn a_sampler_master_leads_synced_decks() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 128.0);
    let a = e.deck(Channel::Deck(1));
    e.set(&a.p.sync_enabled, 1.0);
    e.set(&e.seq.bpm, 124.0);
    e.set(&e.seq.master, 1.0);
    run(&mut core, 64);
    assert!((a.bpm.get() - 124.0).abs() < 1e-6, "bpm {}", a.bpm.get());
    assert_eq!(a.p.sync_leader.get(), 0.0, "the sampler leads, not the deck");
    // In phase with the sequencer while both play.
    e.set(&e.seq.play, 1.0);
    e.set(&a.play, 1.0);
    run(&mut core, 48_000 * 3);
    let (fa, fs) = (a.p.beat_distance.get(), e.seq.beat.get().rem_euclid(1.0));
    let err = (fa - fs).abs().min(1.0 - (fa - fs).abs());
    assert!(err < 0.02, "phase {fa} vs {fs}");
}

/// Render `secs` in real time, as an output does: Link's beat runs on the clock.
fn run_live(core: &mut Core, secs: f64) {
    let t = std::time::Instant::now();
    let mut done = 0.0;
    while done < secs {
        run(core, 480);
        done += 0.01;
        std::thread::sleep(std::time::Duration::from_secs_f64(done).saturating_sub(t.elapsed()));
    }
}

/// How far deck `d`'s beat is from Link's, in beats.
fn off_link(e: &Engine, d: &DeckControls) -> f64 {
    (d.p.beat_distance.get() - e.link.phase(1.0) + 0.5).rem_euclid(1.0) - 0.5
}

#[test]
fn ableton_link_leads_synced_decks() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 128.0);
    load_with_grid(&e, &mut core, Channel::Deck(2), 128.0);
    let (a, b) = (e.deck(Channel::Deck(1)), e.deck(Channel::Deck(2)));
    e.set(&a.p.sync_enabled, 1.0);
    e.link.pretend(120.0);
    e.set(&a.play, 1.0);
    run_live(&mut core, 0.5);
    assert!((a.bpm.get() - 120.0).abs() < 1e-3 && (b.bpm.get() - 128.0).abs() < 1e-6, "{} {}", a.bpm.get(), b.bpm.get());
    assert!(a.p.sync_leader.get() == 0.0 && a.p.sync_mode.get() == 1.0);
    // On the beat from the start, and 10 ms of a buffer is 0.02 of a beat.
    assert!(off_link(&e, a).abs() < 0.05, "{}", off_link(&e, a));
    // A one-shot sync: the tempo and the beat, once.
    e.set(&b.play, 1.0);
    e.set(&b.p.beatsync, 1.0);
    run_live(&mut core, 0.2);
    assert!((b.bpm.get() - 120.0).abs() < 1e-3 && off_link(&e, b).abs() < 0.05);
    // Off: the deck is its own again, at the tempo it had.
    e.link.set_on(false);
    e.set(&a.rate_ratio, 1.0);
    run_live(&mut core, 0.05);
    assert!((a.bpm.get() - 128.0).abs() < 1e-6);
}

#[test]
fn start_stop_sync_starts_and_stops_what_follows_link() {
    let (e, mut core) = Engine::offline();
    for n in 1..=3 {
        load_with_grid(&e, &mut core, Channel::Deck(n), 120.0);
    }
    let d = [1, 2, 3].map(|n| e.deck(Channel::Deck(n)));
    e.set(&d[0].p.sync_enabled, 1.0);
    e.set(&d[1].p.sync_enabled, 1.0);
    e.set(&e.seq.link, 1.0);
    e.link.pretend(120.0);
    let playing = |core: &mut Core| {
        run(core, 480);
        run(core, 480);
        (d.map(|d| d.play.get_bool()), e.seq.play.get_bool(), e.link.playing())
    };
    // Off, as it is at first: nothing follows.
    e.link.pretend_playing(true);
    assert_eq!(playing(&mut core), ([false; 3], false, true));
    e.link.pretend_playing(false);
    e.link.set_start_stop(true);
    assert_eq!(playing(&mut core), ([false; 3], false, false));
    e.link.pretend_playing(true);
    assert_eq!(playing(&mut core), ([true, true, false], true, true));
    // One stopped by hand stops them all, and the session.
    e.set(&d[1].play, 0.0);
    assert_eq!(playing(&mut core), ([false; 3], false, false));
    e.set(&d[0].play, 1.0);
    assert_eq!(playing(&mut core), ([true, true, false], true, true));
    // LINK turned on for a deck that is stopped is not a stop.
    e.set(&d[2].p.sync_enabled, 1.0);
    assert_eq!(playing(&mut core), ([true, true, false], true, true));
}

#[test]
fn the_sequencer_keeps_to_links_beat() {
    let (e, mut core) = Engine::offline();
    e.link.pretend(120.0);
    e.set(&e.seq.link, 1.0);
    e.set(&e.seq.bpm, 120.0);
    run_live(&mut core, 0.13);
    e.set(&e.seq.play, 1.0);
    run_live(&mut core, 2.0);
    let off = |e: &Engine| (e.seq.beat.get() - e.link.phase(1.0) + 0.5).rem_euclid(1.0) - 0.5;
    assert!(off(&e).abs() < 0.26);
    run_live(&mut core, 6.0);
    assert!(off(&e).abs() < 0.06, "{}", off(&e));
}

#[test]
fn a_slice_rolls_and_the_track_goes_on_where_it_would_be() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 48_000);
    // Slice at 0 s, rolling half a beat (0.25 s), held for a second.
    e.set(&d.p.slice_size, 0.5);
    e.set(&d.p.slice, 0.0);
    for _ in 0..8 {
        run(&mut core, 6_000);
        assert!(secs(&e, Channel::Deck(1)) < 0.26, "in the slice: {}", secs(&e, Channel::Deck(1)));
    }
    e.set(&d.p.slice, -1.0);
    run(&mut core, 64);
    run(&mut core, 64);
    let t = secs(&e, Channel::Deck(1));
    assert!((t - 2.0).abs() < 0.02, "back where it would be: {t}");
}

#[test]
fn recording_takes_the_chosen_channel() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let a = e.deck(Channel::Deck(1));
    e.set(&a.play, 1.0);
    let take = |e: &Engine, core: &mut Core, source: u8| {
        e.set_record_source(source);
        e.set_recording(true);
        run(core, 4_800);
        e.set_recording(false);
        let mut out = Vec::new();
        e.take_recorded(&mut out);
        out.iter().fold(0f32, |m, f| m.max(f[0].abs()))
    };
    assert!(take(&e, &mut core, 0) > 0.01, "the master has deck 1");
    assert!(take(&e, &mut core, 1) > 0.01, "deck 1's channel");
    assert_eq!(take(&e, &mut core, 2), 0.0, "deck 2 is silent");
    assert_eq!(take(&e, &mut core, 5), 0.0, "the sampler is silent");
}

#[test]
fn deck_two_takes_a_typed_bpm() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    load_with_grid(&e, &mut core, Channel::Deck(2), 120.0);
    let b = e.deck(Channel::Deck(2));
    e.set(&b.bpm, 124.0);
    run(&mut core, 480);
    assert!((b.bpm.get() - 124.0).abs() < 1e-6, "bpm {}", b.bpm.get());
    // After a sync on and off, too.
    e.set(&b.p.sync_enabled, 1.0);
    run(&mut core, 480);
    e.set(&b.p.sync_enabled, 0.0);
    run(&mut core, 480);
    e.set(&b.bpm, 118.0);
    run(&mut core, 480);
    assert!((b.bpm.get() - 118.0).abs() < 1e-6, "bpm {}", b.bpm.get());
}

#[test]
fn a_looping_sample_plays_on_from_its_start() {
    let (e, mut core) = Engine::offline();
    let ch = Channel::Sampler(1);
    e.send(ch, DeckCmd::Load { samples: tone(0.5, 440.0), rate: RATE });
    run(&mut core, 64);
    let s = e.deck(ch);
    e.set(&s.repeat, 1.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    for _ in 0..10 {
        run(&mut core, RATE as usize / 10);
    }
    assert_eq!(s.play.get(), 1.0, "still playing after twice its length");
    assert!(secs(&e, ch) < 0.5);
    // Without repeat it stops at its end.
    e.set(&s.repeat, 0.0);
    for _ in 0..10 {
        run(&mut core, RATE as usize / 10);
    }
    assert_eq!(s.play.get(), 0.0);
}

#[test]
fn with_q_a_sample_waits_for_the_next_beat() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 120.0);
    let a = e.deck(Channel::Deck(1));
    e.set(&a.play, 1.0);
    // 0.1 s into a beat of 0.5 s.
    run(&mut core, RATE as usize / 10);
    let ch = Channel::Sampler(1);
    e.send(ch, DeckCmd::Load { samples: tone(2.0, 440.0), rate: RATE });
    run(&mut core, 64);
    let s = e.deck(ch);
    e.set(&s.repeat, 1.0);
    e.set(&e.seq.quantize, 1.0);
    e.set(&e.master.quantize.wait, 1.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    run(&mut core, RATE as usize / 4);
    assert_eq!(s.play.get(), 0.0, "waits for the beat");
    run(&mut core, RATE as usize / 4);
    assert_eq!(s.play.get(), 1.0, "started on the beat");
    // Started on the beat at 0.5 s: the deck is at 0.6 s, the sample 0.1 s in.
    let off = secs(&e, Channel::Deck(1)) - 0.5 - secs(&e, ch);
    assert!(off.abs() < 0.005, "off by {off}");
    // Without waiting: at once, as far into it as the deck is into its beat (0.6 s: 0.1 s).
    e.set(&s.stop, 1.0);
    e.set(&e.master.quantize.wait, 0.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    run(&mut core, 64);
    assert_eq!(s.play.get(), 1.0, "at once");
    let off = (secs(&e, Channel::Deck(1)) - secs(&e, ch)).rem_euclid(0.5);
    assert!(secs(&e, ch) < 0.5 && off.min(0.5 - off) < 0.005, "off by {off}");
    // Q off: from its start.
    e.set(&s.stop, 1.0);
    e.set(&e.seq.quantize, 0.0);
    e.set(&s.start_play, 1.0);
    e.set(&s.start_play, 0.0);
    run(&mut core, 64);
    assert_eq!(s.play.get(), 1.0);
    assert!(secs(&e, ch) < 0.01);
}

#[test]
fn cfx_every_effect_changes_the_sound_and_stays_finite() {
    for (k, name) in crate::cfx::NAMES.iter().enumerate() {
        for side in [0.05, 0.95] {
            let (e, mut core) = setup();
            let d = e.deck(Channel::Deck(1));
            e.set(&d.play, 1.0);
            let dry = run(&mut core, 4096);
            e.set(&e.cfx.channels[0].kind, k as f64);
            e.set(&e.cfx.channels[0].knob, side);
            run(&mut core, 24_000);
            let wet = run(&mut core, 4096);
            assert!(wet.iter().all(|x| x.is_finite()), "{name} {side}: not finite");
            let diff = wet.iter().zip(&dry).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(diff > 0.01, "{name} {side}: no change");
            assert!(peak(&wet) < 1.5, "{name} {side}: too loud");
        }
    }
}

#[test]
fn cfx_centre_is_dry_and_master_knob_works() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    run(&mut core, 9600);
    let before = peak(&run(&mut core, 2048));
    e.set(&e.cfx.channels[crate::cfx::MASTER].knob, 0.02);
    run(&mut core, 24_000);
    assert!(peak(&run(&mut core, 2048)) < before * 0.1, "master low pass");
    e.set(&e.cfx.channels[crate::cfx::MASTER].knob, 0.5);
    run(&mut core, 24_000);
    assert!(peak(&run(&mut core, 2048)) > before * 0.9, "back to dry");
}

/// Near the ends of its range the channel filter stays clean: a low sine through an almost
/// closed low-pass, a high sine through an almost closed high-pass, with no hiss or crackle
/// (fast sample-to-sample changes a smooth sine has not).
#[test]
fn filter_is_clean_near_the_ends() {
    for (knob, hz) in [(0.02, 30.0), (0.08, 40.0), (0.98, 12_000.0), (0.92, 9_000.0)] {
        let mut f = crate::dsp::Filter::new(48_000.0);
        let n = 48_000;
        let mut buf: Vec<f32> = (0..n).flat_map(|i| {
            let v = (2.0 * std::f32::consts::PI * hz * i as f32 / 48_000.0).sin() * 0.8;
            [v, v]
        }).collect();
        for b in buf.chunks_mut(1024) {
            f.process(b, knob, 48_000.0);
        }
        let l: Vec<f32> = buf.chunks_exact(2).skip(24_000).map(|fr| fr[0]).collect();
        let amp = l.iter().fold(0f32, |m, v| m.max(v.abs()));
        // A sine's second difference is amp·(2π·hz/rate)²; anything above that is noise.
        let w = 2.0 * std::f32::consts::PI * hz / 48_000.0;
        let d2 = l.windows(3).map(|s| (s[0] - 2.0 * s[1] + s[2]).abs()).fold(0f32, f32::max);
        assert!(d2 <= amp * w * w * 1.5 + 1e-6, "knob {knob}: amp {amp}, second difference {d2} (sine: {})", amp * w * w);
    }
}

#[test]
fn old_cues_do_not_cross_a_track_change() {
    let (e, mut core) = setup();
    let ch = Channel::Deck(1);
    let h = &e.deck(ch).p.hotcues[0];
    tap(&e, &mut core, &h.activate);
    assert!(h.enabled.get_bool());
    e.send(ch, DeckCmd::Unload);
    assert_eq!(e.take_notice(ch), None, "old cue while the next file decodes");
    e.send(ch, DeckCmd::Load { samples: tone(2.0, 220.0), rate: RATE });
    run(&mut core, 64);
    assert_eq!(e.take_notice(ch), None, "old cue after loading");
    tap(&e, &mut core, &h.clear);
    assert_eq!(e.take_notice(ch), Some(perform::Notice::HotCue { n: 1, at: None }));
}

#[test]
fn headphone_pair_never_overwrites_master() {
    let (e, mut core) = setup();
    e.set(&e.deck(Channel::Deck(1)).play, 1.0);
    // Also cover a device change that makes the requested master pair unavailable.
    for main in [0, 1] {
        e.set_routing(main, Some(0));
        let out = run(&mut core, 2048);
        assert!(peak(&out) > 0.4, "silent master on pair {main}");
        assert_eq!(e.master.head_enabled.get(), 0.0);
    }
}

#[test]
fn explicit_master_can_move_to_another_deck() {
    let (e, mut core) = Engine::offline();
    for n in [1, 2] {
        load_with_grid(&e, &mut core, Channel::Deck(n), 120.0);
        let d = e.deck(Channel::Deck(n));
        e.set(&d.p.sync_leader, 1.0);
        run(&mut core, 64);
        assert_eq!(d.p.sync_leader.get(), 2.0);
    }
    assert_eq!(e.deck(Channel::Deck(1)).p.sync_leader.get(), 0.0);
}

/// The metronome of a silent track, at frame `at` of the output: one click per beat at 120 BPM
/// with the tempo at +5%, with and without Master Tempo; each click lands where its beat is heard.
#[test]
fn metronome_clicks_with_master_tempo() {
    for keylock in [false, true] {
        let (e, mut core) = Engine::offline();
        let ch = Channel::Deck(1);
        e.send(ch, DeckCmd::Load { samples: Arc::new(vec![0.0; 10 * RATE as usize * 2]), rate: RATE });
        // A beat every half second, from 1 s on.
        let beats: Vec<(f64, bool)> = (2..20).map(|k| (f64::from(k) * f64::from(RATE) / 2.0, k % 4 == 2)).collect();
        e.send(ch, DeckCmd::Metronome(Arc::new(beats)));
        run(&mut core, 64);
        let d = e.deck(ch);
        e.set(&d.keylock, if keylock { 1.0 } else { 0.0 });
        e.set(&d.rate_ratio, 1.05);
        e.set(&d.play, 1.0);
        let out = run(&mut core, 3 * RATE as usize);
        // Onsets: frames where the click starts after silence.
        let mut onsets = Vec::new();
        let mut quiet = 0;
        for (i, f) in out.chunks_exact(2).enumerate() {
            if f[0].abs() > 0.01 {
                if quiet > 2000 {
                    onsets.push(i as f64);
                }
                quiet = 0;
            } else {
                quiet += 1;
            }
        }
        // At 1.05 the beat at source frame s is heard at output frame s / 1.05.
        let want: Vec<f64> = (2..6).map(|k| f64::from(k) * f64::from(RATE) / 2.0 / 1.05).collect();
        assert!(onsets.len() >= want.len(), "keylock {keylock}: clicks at {onsets:?}");
        for (got, want) in onsets.iter().zip(&want) {
            assert!((got - want).abs() < 0.01 * f64::from(RATE), "keylock {keylock}: click at {got}, beat heard at {want}");
        }
    }
}

/// A deck playing a track made of three known parts (quiet enough for the limiter to rest), and the parts as they are stored.
fn stem_setup(secs: f64, four: bool) -> (Engine, Core, Arc<stems::Stems>, Vec<Vec<i16>>) {
    let n = (secs * f64::from(RATE)) as usize;
    let part = |hz: f32| -> Vec<i16> { (0..n * 2).map(|i| ((((i / 2) as f32 * hz * TAU / RATE as f32).sin() * 0.08) * 32767.0) as i16).collect() };
    let mut parts = vec![part(500.0), part(1_100.0)];
    if four {
        parts.push(part(60.0));
    }
    let drums = tone(secs, 3_000.0);
    // Stored at half level: `scale` brings them back.
    let mix: Vec<f32> = (0..n * 2).map(|i| drums[i] * 0.4 + parts.iter().map(|p| f32::from(p[i]) * 2.0 / 32767.0).sum::<f32>()).collect();
    let (e, mut core) = Engine::offline();
    let ch = Channel::Deck(1);
    e.send(ch, DeckCmd::Load { samples: Arc::new(mix), rate: RATE });
    let st = Arc::new(stems::Stems::new(n, four));
    e.send(ch, DeckCmd::Stems(Some(st.clone())));
    st.set_scale(2.0 / 32767.0);
    run(&mut core, 64);
    e.set(&e.deck(ch).play, 1.0);
    (e, core, st, parts)
}

fn fill(st: &stems::Stems, parts: &[Vec<i16>], k: usize) {
    let r = st.range(k);
    assert!(st.set(k, parts.iter().map(|p| p[r.start * 2..r.end * 2].to_vec()).collect()));
}

/// The level of `hz` in the left channel.
fn level(v: &[f32], hz: f32) -> f32 {
    let (mut s, mut c) = (0.0f32, 0.0f32);
    for (i, f) in v.chunks_exact(2).enumerate() {
        let a = i as f32 * hz * TAU / RATE as f32;
        s += f[0] * a.sin();
        c += f[0] * a.cos();
    }
    (s * s + c * c).sqrt() * 2.0 / (v.len() / 2) as f32
}

#[test]
fn stems_mute_each_part_and_leave_the_track_alone_with_all_on() {
    let hz = [500.0, 1_100.0, 60.0, 3_000.0];
    for keylock in [false, true] {
        let (e, mut core, st, parts) = stem_setup(12.0, true);
        (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
        let d = e.deck(Channel::Deck(1));
        assert_eq!(d.stem_count.get(), 4.0);
        assert!(e.controls.find("[Channel1_Stem4]", "mute").is_some(), "Mixxx's name of the vocal");
        // With keylock the stretcher reads the parts instead of the plain player.
        e.set(&d.keylock, keylock as u8 as f64);
        e.set(&d.p.pitch_adjust, if keylock { 12.0 } else { 0.0 });
        let k = if keylock { 2.0 } else { 1.0 };
        run(&mut core, 24_000);
        let whole = run(&mut core, 24_000);
        for (off, mute) in d.stem_mute.iter().enumerate() {
            e.set(mute, 1.0);
            run(&mut core, 24_000);
            let out = run(&mut core, 24_000);
            for (i, hz) in hz.iter().enumerate() {
                let (was, is) = (level(&whole, hz * k), level(&out, hz * k));
                if i == off {
                    assert!(is < was * 0.02, "keylock {keylock}: part {i} muted, {was} then {is}");
                } else {
                    assert!((is - was).abs() < was * 0.1, "keylock {keylock}: part {i} stays while {off} is muted, {was} then {is}");
                }
            }
            e.set(mute, 0.0);
        }
    }
    // All on: the very samples of the track.
    let (e, mut core, st, parts) = stem_setup(4.0, true);
    let bare = { let (_e, mut core, ..) = stem_setup(4.0, true); run(&mut core, 48_000) };
    (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
    assert_eq!(run(&mut core, 48_000), bare);
    drop(e);
}

/// STEM ISO: the knobs' curve (rekordbox's: silent at the left, half a quarter round,
/// a flat middle, +6 dB) and what each knob turns, also with the mode off.
#[test]
fn stem_iso_knobs_set_the_parts_volumes() {
    for (at, gain) in [(0.0, 0.0), (8.0, 0.0384), (64.0, 0.5082), (120.0, 0.9672), (125.0, 1.0), (130.0, 1.0), (192.0, 1.4976), (255.0, 1.9953)] {
        let g = stems::iso_gain(at / 255.0);
        assert!((g - gain).abs() < 0.003, "{at}: {g}, not {gain}");
    }
    let hz = [500.0, 1_100.0, 60.0, 3_000.0];
    let (e, mut core, st, parts) = stem_setup(12.0, true);
    (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
    let d = e.deck(Channel::Deck(1));
    run(&mut core, 24_000);
    let whole = run(&mut core, 24_000);
    for (knob, turns) in [vec![0], vec![1, 2], vec![3]].into_iter().enumerate() {
        for (at, gain) in [(0.0, 0.0), (64.0 / 255.0, 0.508), (1.0, 1.995)] {
            e.set(&d.stem_iso[knob], at);
            run(&mut core, 24_000);
            let out = run(&mut core, 24_000);
            for (i, hz) in hz.iter().enumerate() {
                let want = if turns.contains(&i) { gain } else { 1.0 };
                let is = level(&out, *hz) / level(&whole, *hz);
                assert!((is - want).abs() < 0.03, "knob {knob} at {at}: part {i} at {is}, not {want}");
            }
        }
        e.set(&d.stem_iso[knob], 0.5);
    }
    // A muted part stays muted whatever its knob.
    e.set(&d.stem_mute[stems::VOCAL], 1.0);
    e.set(&d.stem_iso[0], 1.0);
    run(&mut core, 24_000);
    assert!(level(&run(&mut core, 24_000), 500.0) < 0.005);
}

#[test]
fn stems_not_there_yet_play_the_whole_track_without_a_click() {
    let (e, mut core, st, parts) = stem_setup(6.0, true);
    let d = e.deck(Channel::Deck(1));
    // Only the first two pieces are there: 2.7 s.
    fill(&st, &parts, 0);
    fill(&st, &parts, 1);
    assert!(!st.set(1, Vec::new()) && !st.set(2, vec![vec![0; 4]; 3]), "a filled piece and a wrong size are refused");
    e.set(&d.stem_mute[stems::VOCAL], 1.0);
    run(&mut core, 9_600);
    let muted = run(&mut core, 48_000);
    assert!(level(&muted, 500.0) < 0.01);
    let edge = run(&mut core, 96_000);
    let after = run(&mut core, 48_000);
    assert!(level(&after, 500.0) > 0.12, "the vocal is heard where the parts are missing");
    // The steepest step over the edge is no more than the track's own.
    let step = |v: &[f32]| v.chunks_exact(2).zip(v.chunks_exact(2).skip(1)).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
    assert!(step(&edge) <= step(&after) * 1.1, "{} against {}", step(&edge), step(&after));
}

#[test]
fn three_stems_keep_the_bass_with_the_instruments_and_leave_with_the_track() {
    let (e, mut core, st, parts) = stem_setup(4.0, false);
    (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
    let ch = Channel::Deck(1);
    let d = e.deck(ch);
    assert_eq!(d.stem_count.get(), 3.0);
    // The bass switch does nothing: there is no such part.
    e.set(&d.stem_mute[stems::BASS], 1.0);
    run(&mut core, 4_800);
    assert!(level(&run(&mut core, 24_000), 1_100.0) > 0.12);
    e.set(&d.stem_mute[stems::DRUMS], 1.0);
    run(&mut core, 4_800);
    let out = run(&mut core, 24_000);
    assert!(level(&out, 3_000.0) < 0.005 && level(&out, 500.0) > 0.12 && level(&out, 1_100.0) > 0.12);
    // Another track: the old parts go, those of a different length are not taken.
    e.send(ch, DeckCmd::Load { samples: tone(2.0, 440.0), rate: RATE });
    run(&mut core, 64);
    assert_eq!(d.stem_count.get(), 0.0);
    e.send(ch, DeckCmd::Stems(Some(st.clone())));
    run(&mut core, 64);
    assert_eq!(d.stem_count.get(), 0.0);
    e.collect();
    assert_eq!(Arc::strong_count(&st), 1, "handed back, not freed on the audio thread");
}

/// STEM FX: the effects are for the parts chosen; the others go past them, all else the same.
#[test]
fn stem_fx_leaves_the_other_parts_alone() {
    let hz = [500.0, 1_100.0, 60.0, 3_000.0];
    for keylock in [false, true] {
        let (e, mut core, st, parts) = stem_setup(12.0, true);
        (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
        let d = e.deck(Channel::Deck(1));
        e.set(&d.keylock, keylock as u8 as f64);
        e.set(&d.p.pitch_adjust, if keylock { 12.0 } else { 0.0 });
        let k = if keylock { 2.0 } else { 1.0 };
        run(&mut core, 24_000);
        let whole = run(&mut core, 24_000);
        // Splitting changes nothing while no effect is on, the EQ and the fader turned too.
        let same = |out: &[f32], gain: f32, what: &str| {
            for (i, hz) in hz.iter().enumerate() {
                let (was, is) = (level(&whole, hz * k) * gain, level(out, hz * k));
                assert!((is - was).abs() < was * 0.1, "keylock {keylock}, {what}: part {i}, {was} then {is}");
            }
        };
        e.set(&e.master.stem_fx[stems::VOCAL], 0.0);
        run(&mut core, 24_000);
        same(&run(&mut core, 24_000), 1.0, "split");
        e.set(&d.volume, 0.5);
        run(&mut core, 24_000);
        same(&run(&mut core, 24_000), d.volume.get() as f32, "split, the fader down");
        e.set(&d.volume, 1.0);
        // CFX's filter, turned all the way: only the vocal is left of a closed low pass.
        let c = &e.cfx.channels[0];
        e.set(&c.knob, -1.0);
        let filtered = |core: &mut Core| {
            run(core, 24_000);
            let out = run(core, 24_000);
            [level(&out, 500.0 * k) / level(&whole, 500.0 * k), level(&out, 3_000.0 * k) / level(&whole, 3_000.0 * k)]
        };
        let [vocal, drums] = filtered(&mut core);
        assert!((vocal - 1.0).abs() < 0.1 && drums < 0.05, "keylock {keylock}: vocal {vocal}, drums {drums}");
        // Everything through it again, by the button or by force.
        e.set(&e.master.stem_fx_all, 1.0);
        let [vocal, drums] = filtered(&mut core);
        assert!(vocal < 0.1 && drums < 0.05, "keylock {keylock}: vocal {vocal}, drums {drums}");
        e.set(&e.master.stem_fx_all, 0.0);
        // None chosen: no effect at all.
        e.master.stem_fx.iter().for_each(|f| e.set(f, 0.0));
        e.set(&d.p.pitch_adjust, if keylock { 12.0 } else { 0.0 });
        run(&mut core, 24_000);
        same(&run(&mut core, 24_000), 1.0, "none");
        e.set(&c.knob, 0.0);
    }
}

/// Three parts: INST's button carries the bass; without parts everything goes through.
#[test]
fn stem_fx_without_a_bass_part_or_without_parts() {
    let (e, mut core, st, parts) = stem_setup(8.0, false);
    let d = e.deck(Channel::Deck(1));
    run(&mut core, 24_000);
    let whole = run(&mut core, 24_000);
    e.set(&e.cfx.channels[0].knob, -1.0);
    e.set(&e.master.stem_fx[stems::INST], 0.0);
    run(&mut core, 24_000);
    let out = run(&mut core, 24_000);
    assert!(level(&out, 1_100.0) < level(&whole, 1_100.0) * 0.05, "no parts yet: the whole track is filtered");
    (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
    run(&mut core, 24_000);
    let out = run(&mut core, 24_000);
    let kept = |hz: f32| level(&out, hz) / level(&whole, hz);
    assert!((kept(1_100.0) - 1.0).abs() < 0.05 && kept(500.0) < 0.1 && kept(3_000.0) < 0.05, "{} {} {}", kept(1_100.0), kept(500.0), kept(3_000.0));
    // The meters show the whole deck.
    assert!(d.vu_meter.get() > 0.0);
}

/// Pressing a STEM FX button while playing makes no click, with keylock and without.
#[test]
fn stem_fx_switches_without_a_click() {
    for keylock in [false, true] {
        let (e, mut core, st, parts) = stem_setup(12.0, true);
        (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
        let d = e.deck(Channel::Deck(1));
        e.set(&d.keylock, keylock as u8 as f64);
        e.set(&d.rate, if keylock { 0.5 } else { 0.0 });
        run(&mut core, 24_000);
        let step = |v: &[f32]| v.chunks_exact(2).zip(v.chunks_exact(2).skip(1)).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        let plain = step(&run(&mut core, 48_000));
        let mut worst = 0f32;
        for (k, on) in [(0, 0.0), (3, 0.0), (0, 1.0), (3, 1.0), (1, 0.0), (1, 1.0)] {
            e.set(&e.master.stem_fx[k], on);
            worst = worst.max(step(&run(&mut core, 24_000)));
        }
        assert!(worst < plain * 1.15, "keylock {keylock}: {worst} against {plain}");
    }
}

/// Clicks at the start of every beat of `beats` at `bpm`, the first of them the loudest.
fn click_loop(beats: usize, bpm: f64, rate: u32) -> Vec<f32> {
    let beat = 60.0 / bpm * f64::from(rate);
    let mut v = vec![0.0; (beat * beats as f64).round() as usize * 2];
    for b in 0..beats {
        let at = (b as f64 * beat).round() as usize;
        for i in 0..200 {
            let x = (1.0 - i as f32 / 200.0) * if b == 0 { 0.8 } else { 0.4 } * if i % 20 < 10 { 1.0 } else { -1.0 };
            v[(at + i) * 2] = x;
            v[(at + i) * 2 + 1] = x;
        }
    }
    v
}

/// Frames in a beat at 120 BPM.
const BEAT: usize = RATE as usize / 2;

/// The loudest places of the sounds louder than `level`, in frames, and how loud they are.
fn onsets(x: &[f32], level: f32) -> Vec<(usize, f32)> {
    let mut v: Vec<(usize, usize, f32)> = Vec::new();
    for (i, f) in x.chunks_exact(2).enumerate() {
        let a = f[0].abs();
        if a > level {
            match v.last_mut() {
                Some((from, at, p)) if i - *from < 9_000 => {
                    if a > *p {
                        (*at, *p) = (i, a);
                    }
                }
                _ => v.push((i, i, a)),
            }
        }
    }
    v.into_iter().map(|(_, at, p)| (at, p)).collect()
}

#[test]
fn a_drum_loop_is_fitted_to_the_track() {
    // 123 BPM at 48 kHz to a track of 128 BPM at 44.1 kHz.
    let frames = (4.0 * 60.0 / 128.0 * f64::from(RATE)).round() as usize;
    let out = swap::fit(&click_loop(4, 123.0, 48_000), 48_000, frames, RATE);
    assert_eq!(out.len(), frames * 2);
    // Twice round, to see the first beat whole.
    let twice: Vec<f32> = out.iter().chain(&out).copied().collect();
    let on: Vec<usize> = onsets(&twice, 0.12).iter().map(|o| o.0).collect();
    let beat = frames as f64 / 4.0;
    for k in 1..7 {
        let want = k as f64 * beat;
        assert!(on.iter().any(|o| (*o as f64 - want).abs() < 0.006 * f64::from(RATE)), "beat {k} at {want}, heard at {on:?}");
    }
    // The same tempo and rate: the same sound.
    let same = click_loop(4, 128.0, RATE);
    let fit = swap::fit(&same, RATE, same.len() / 2, RATE);
    assert!(same.iter().zip(&fit).all(|(a, b)| (a - b).abs() < 1e-4));
}

/// A deck at 120 BPM with parts (the drums a tone), and a loop of `beats` in slots 1 and 2.
fn swap_setup(beats: usize) -> (Engine, Core) {
    let (e, mut core, st, parts) = stem_setup(12.0, true);
    (0..st.pieces()).for_each(|k| fill(&st, &parts, k));
    let ch = Channel::Deck(1);
    let c = e.deck(ch);
    e.set(&c.file_bpm, 120.0);
    let beat = f64::from(RATE) / 2.0;
    e.send(ch, DeckCmd::Beats(Arc::new((0..24).map(|i| (f64::from(i) * beat, i % 4 == 0)).collect())));
    for k in 0..2 {
        e.send(ch, DeckCmd::Swap(k, Some(swap::Loop { samples: Arc::new(click_loop(beats, 120.0, RATE)), beats: beats as u32 })));
    }
    // Only the loops are to be heard.
    for k in [stems::VOCAL, stems::INST, stems::BASS] {
        e.set(&c.stem_mute[k], 1.0);
    }
    run_blocks(&mut core, 4_410);
    (e, core)
}

/// As a sound card asks for it.
fn run_blocks(core: &mut Core, frames: usize) -> Vec<f32> {
    (0..frames.div_ceil(245)).flat_map(|_| run(core, 245)).collect()
}

/// The onsets' places in the beat (0..1, the nearest beat at 0) when `v` starts at frame `from`
/// of the track.
fn off_beat(v: &[f32], from: usize) -> Vec<f64> {
    onsets(v, 0.3).iter().map(|(i, _)| { let b = (from + i) as f64 / BEAT as f64; b - b.round() }).collect()
}

#[test]
fn a_drum_loop_takes_the_drums_place_on_the_beat() {
    let (e, mut core) = swap_setup(4);
    let c = e.deck(Channel::Deck(1));
    assert!(level(&run_blocks(&mut core, 4_410), 3_000.0) > 0.05, "the drums sound at first");
    let from = (c.playposition.get() * c.track_samples.get() / 2.0).round() as usize;
    e.set(&c.swap[0][0], 1.0);
    let v = run_blocks(&mut core, BEAT * 6);
    let on = onsets(&v, 0.3);
    // Only the drums (the drums) until the next beat; the loop starts there, from its loud first beat.
    let first = on.iter().position(|(i, _)| (from + i) >= BEAT - 500).unwrap();
    let hits = &on[first..];
    assert!(hits.len() >= 5, "{hits:?}");
    assert!(hits[0].1 > hits[1].1 * 1.5 && hits[4].1 > hits[3].1 * 1.5, "{hits:?}");
    assert!(off_beat(&v, from)[first..].iter().all(|o| o.abs() < 0.02));
    assert!(c.stem_mute[stems::DRUMS].get_bool() && c.swap[0][2].get() >= 0.0);
    assert!(level(&run_blocks(&mut core, 4_410), 3_000.0) < 0.02, "no drums of the track");
    // Another slot in SINGLE: the first one gives way.
    e.set(&c.swap[1][0], 1.0);
    run_blocks(&mut core, BEAT);
    assert!(!c.swap[0][0].get_bool() && c.swap[1][0].get_bool());
    // Stopped: the drums are back.
    e.set(&c.swap[1][0], 0.0);
    run_blocks(&mut core, 2_205);
    assert!(!c.stem_mute[stems::DRUMS].get_bool());
    assert!(level(&run_blocks(&mut core, 4_410), 3_000.0) > 0.05);
    // The drums turned on by hand take over.
    e.set(&c.swap[0][0], 1.0);
    run_blocks(&mut core, BEAT);
    e.set(&c.stem_mute[stems::DRUMS], 0.0);
    run_blocks(&mut core, 2_205);
    assert!(!c.swap[0][0].get_bool() && !c.stem_mute[stems::DRUMS].get_bool());
    // PLAY / PAUSE stops the loop as well, and it does not start on a deck that stands.
    e.set(&c.swap[0][0], 1.0);
    run_blocks(&mut core, BEAT);
    assert!(c.stem_mute[stems::DRUMS].get_bool());
    e.set(&c.play, 0.0);
    run_blocks(&mut core, 490);
    assert!(!c.swap[0][0].get_bool() && !c.stem_mute[stems::DRUMS].get_bool());
    e.set(&c.swap[0][0], 1.0);
    run_blocks(&mut core, 490);
    assert!(!c.swap[0][0].get_bool());
}

#[test]
fn drum_loops_play_along_in_multi() {
    let (e, mut core) = swap_setup(4);
    let c = e.deck(Channel::Deck(1));
    e.set(&c.swap_multi, 1.0);
    e.set(&c.swap[0][0], 1.0);
    e.set(&c.swap[1][0], 1.0);
    run_blocks(&mut core, BEAT);
    assert!(c.swap[0][0].get_bool() && c.swap[1][0].get_bool());
    assert!(!c.stem_mute[stems::DRUMS].get_bool());
    let two = peak(&run_blocks(&mut core, BEAT));
    e.set(&c.swap[1][1], 0.0);
    run_blocks(&mut core, 2_205);
    assert!(peak(&run_blocks(&mut core, BEAT)) < two * 0.8, "one of them is turned down");
    // Back to SINGLE: they stop.
    e.set(&c.swap_multi, 0.0);
    run_blocks(&mut core, 2_205);
    assert!(!c.swap[0][0].get_bool() && !c.swap[1][0].get_bool());
}

#[test]
fn a_drum_loop_keeps_to_the_beat() {
    for keylock in [0.0, 1.0] {
        let (e, mut core) = swap_setup(3);
        let c = e.deck(Channel::Deck(1));
        e.set(&c.stem_mute[stems::DRUMS], 1.0);
        e.set(&c.keylock, keylock);
        e.set(&c.rate_ratio, 1.1);
        e.set(&c.swap[0][0], 1.0);
        run_blocks(&mut core, 30_000);
        // A one-beat loop: the three beats of the drum loop go on over it.
        e.set(&c.beatloops[6][1], 1.0);
        let v = run_blocks(&mut core, BEAT * 4);
        let hits = onsets(&v, 0.1);
        let gaps: Vec<f64> = hits.windows(2).map(|w| (w[1].0 - w[0].0) as f64 / (BEAT as f64 / 1.1)).collect();
        assert!(gaps.len() >= 3 && gaps.iter().all(|g| (g - 1.0).abs() < 0.03), "keylock {keylock}: {gaps:?}");
        assert!(hits.windows(3).any(|w| w[1].1 > w[0].1 * 1.3 && w[1].1 > w[2].1 * 1.3), "keylock {keylock}: {hits:?}");
        // A jump off the beat: the hits are where they were in it before.
        e.set(&c.beatloops[6][0], 1.0);
        let place = |core: &mut Core| {
            let from = (c.playposition.get() * c.track_samples.get() / 2.0).round();
            let (at, _) = *onsets(&run_blocks(core, BEAT * 2), 0.1).last().unwrap();
            (from + at as f64 * 1.1) / BEAT as f64
        };
        let before = place(&mut core);
        e.send(Channel::Deck(1), DeckCmd::Seek(BEAT as f64 * 12.3));
        run_blocks(&mut core, 4_410);
        let moved = place(&mut core) - before;
        assert!((moved - moved.round()).abs() < 0.03, "keylock {keylock}: moved by {moved} beats");
        // Played backwards there is no beat to keep to.
        e.set(&e.master.quantize.reverse, 0.0);
        e.set(&c.reverse, 1.0);
        run_blocks(&mut core, 490);
        assert!(!c.swap[0][0].get_bool());
    }
}

/// The loop goes where the drums go: through the effects by STEM FX's DRUMS, and past them in
/// MULTI while DRUM RELEASE FX is for the track's own drums.
#[test]
fn stem_fx_is_for_the_drum_loop_too() {
    for (drums, multi, drum_fx, dulled) in [(1.0, 0.0, 1.0, true), (0.0, 0.0, 0.0, false), (1.0, 1.0, 0.0, true), (1.0, 1.0, 1.0, false)] {
        let (e, mut core) = swap_setup(4);
        let c = e.deck(Channel::Deck(1));
        // CFX's low pass, closed; the vocal past it, so that there are two ways.
        e.set(&e.cfx.channels[0].knob, -1.0);
        e.set(&e.master.stem_fx[stems::VOCAL], 0.0);
        e.set(&e.master.stem_fx[stems::DRUMS], drums);
        e.set(&c.swap_multi, multi);
        e.set(&c.drum_fx, drum_fx);
        e.set(&c.swap[0][0], 1.0);
        run_blocks(&mut core, BEAT * 2);
        let out = peak(&run_blocks(&mut core, BEAT * 2));
        assert!(if dulled { out < 0.15 } else { out > 0.3 }, "drums {drums}, multi {multi}, release {drum_fx}: {out}");
    }
}

#[test]
fn needle_lock_holds_a_playing_deck() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.needle_lock, 1.0);
    // Stopped: it goes.
    e.set(&d.playposition, 0.5);
    run(&mut core, 64);
    assert!((d.playposition.get() - 0.5).abs() < 1e-3);
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    e.set(&d.playposition, 0.1);
    run(&mut core, 64);
    assert!((d.playposition.get() - 0.5).abs() < 0.01, "{}", d.playposition.get());
    e.set(&d.needle_lock, 0.0);
    e.set(&d.playposition, 0.1);
    run(&mut core, 64);
    assert!((d.playposition.get() - 0.1).abs() < 0.01, "{}", d.playposition.get());
}

#[test]
fn mixer_settings_change_the_decks_level() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.play, 1.0);
    let mut level = |c: &Arc<Control>, v: f64| {
        e.set(c, v);
        run(&mut core, 9600);
        peak(&run(&mut core, 4800))
    };
    let full = level(&d.volume, 1.0);
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    // The curves meet at the top and bend in between.
    assert!(near(level(&e.master.fader_curve, 2.0), full));
    assert!(near(level(&d.volume, 0.5), full * 0.25));
    assert!(near(level(&e.master.fader_curve, 0.5), full * 0.5f32.sqrt()));
    assert!(near(level(&e.master.fader_curve, 1.0), full * 0.5));
    // Output Level and Auto Gain multiply with the fader and the trim.
    assert!(near(level(&e.master.deck_level, 0.5), full * 0.25));
    assert!(near(level(&d.auto_gain, 0.5), full * 0.125));
    assert!(near(level(&d.pregain, 2.0), full * 0.25));
}

#[test]
fn bpm_sync_leaves_the_beat_and_multiples_can_be_off() {
    let (e, mut core) = Engine::offline();
    load_with_grid(&e, &mut core, Channel::Deck(1), 128.0);
    load_with_grid(&e, &mut core, Channel::Deck(2), 124.0);
    let (a, b) = (e.deck(Channel::Deck(1)), e.deck(Channel::Deck(2)));
    e.set(&e.master.bpm_sync, 1.0);
    e.set(&a.play, 1.0);
    e.set(&a.p.sync_enabled, 1.0);
    run(&mut core, 48_000);
    e.set(&b.playposition, 0.0042);
    e.set(&b.p.sync_enabled, 1.0);
    e.set(&b.play, 1.0);
    let off = || (a.p.beat_distance.get() - b.p.beat_distance.get()).rem_euclid(1.0);
    run(&mut core, 64);
    assert!((b.bpm.get() - 128.0).abs() < 1e-6, "bpm {}", b.bpm.get());
    let first = off();
    assert!(first > 0.05 && first < 0.95, "out of phase at first: {first}");
    run(&mut core, 48_000 * 3);
    assert!((off() - first).abs() < 0.01, "{first} became {}", off());
    // One-shot sync takes the tempo alone too.
    e.set(&b.p.sync_enabled, 0.0);
    e.set(&b.p.beatsync, 1.0);
    run(&mut core, 64);
    assert!((off() - first).abs() < 0.01);
    // Back to BEAT SYNC.
    e.set(&e.master.bpm_sync, 0.0);
    e.set(&b.p.sync_enabled, 1.0);
    run(&mut core, 48_000 * 3);
    assert!(off() < 0.01 || off() > 0.99, "{}", off());
    // Half the tempo, when multiples are allowed.
    load_with_grid(&e, &mut core, Channel::Deck(3), 65.0);
    let c = e.deck(Channel::Deck(3));
    e.set(&c.p.sync_enabled, 1.0);
    run(&mut core, 64);
    assert!((c.bpm.get() - 64.0).abs() < 1e-6, "bpm {}", c.bpm.get());
    e.set(&e.master.sync_multiples, 0.0);
    run(&mut core, 64);
    assert!((c.bpm.get() - 128.0).abs() < 1e-6, "bpm {}", c.bpm.get());
}

/// A track of short clicks, one per beat, with its grid; the deck keeps its key (Master Tempo).
fn load_clicks(e: &Engine, core: &mut Core, ch: Channel, bpm: f64) {
    let beat = 60.0 / bpm * f64::from(RATE);
    let mut v = vec![0.0; RATE as usize * 40];
    let beats: Vec<(f64, bool)> = (0..).map(|k| f64::from(k) * beat).take_while(|at| at + 400.0 < v.len() as f64 / 2.0).enumerate().map(|(k, at)| (at, k % 4 == 0)).collect();
    for (at, _) in &beats {
        for k in 0..200 {
            let i = (at.round() as usize + k) * 2;
            v[i] = 0.5 * (k as f32 * 0.4).sin();
            v[i + 1] = v[i];
        }
    }
    e.send(ch, DeckCmd::Load { samples: Arc::new(v), rate: RATE });
    e.send(ch, DeckCmd::Beats(Arc::new(beats)));
    e.deck(ch).file_bpm.publish(bpm);
    e.set(&e.deck(ch).keylock, 1.0);
    run(core, 64);
}

/// Run on and find the clicks: how far from the beat each is heard, in milliseconds of output,
/// by the deck's published beat.
fn clicks_off(e: &Engine, core: &mut Core, ch: Channel, frames: usize) -> Vec<f64> {
    let d = e.deck(ch);
    let mut out = Vec::new();
    let mut quiet = 0;
    let mut done = 0;
    while done < frames {
        let from = d.p.beat_distance.get();
        for (i, f) in run(core, 256).chunks_exact(2).enumerate() {
            quiet += 1;
            if f[0].abs() > 0.15 {
                if quiet > 4000 {
                    let b = from + i as f64 / f64::from(RATE) * d.bpm.get() / 60.0;
                    out.push((b - b.round()) * 60_000.0 / d.bpm.get());
                }
                quiet = 0;
            }
        }
        done += 256;
    }
    out
}

#[test]
fn the_position_is_what_is_heard_with_master_tempo() {
    for ratio in [1.0, 0.94, 1.06, 1.3] {
        let (e, mut core) = Engine::offline();
        let ch = Channel::Deck(1);
        load_clicks(&e, &mut core, ch, 120.0);
        let d = e.deck(ch);
        e.set(&d.rate_ratio, ratio);
        e.set(&d.play, 1.0);
        // From the very start, where the track begins with a click.
        let off = clicks_off(&e, &mut core, ch, RATE as usize * 3);
        assert!(off.len() >= 5 && off.iter().all(|ms| ms.abs() < 4.0), "{ratio}: {off:?}");
        // Another tempo while it plays, and Master Tempo off and on: no jump.
        for (keylock, to) in [(1.0, ratio * 0.95), (0.0, ratio * 0.95), (1.0, ratio * 0.95), (1.0, 1.0), (1.0, 1.05)] {
            let before = secs(&e, ch);
            e.set(&d.keylock, keylock);
            e.set(&d.rate_ratio, to);
            run(&mut core, 256);
            let moved = secs(&e, ch) - before;
            assert!((moved - 256.0 / f64::from(RATE) * to).abs() < 0.003, "{ratio} → {to}: moved {moved}");
            run_blocks(&mut core, RATE as usize / 4);
            let off = clicks_off(&e, &mut core, ch, RATE as usize);
            assert!(!off.is_empty() && off.iter().all(|ms| ms.abs() < 4.0), "{ratio} → {to}, {keylock}: {off:?}");
        }
    }
}

#[test]
fn synced_decks_are_heard_together_with_master_tempo() {
    // Which deck is stretched: the follower, the leader, both.
    for (own, leader_ratio) in [(124.0, 1.0), (120.0, 1.05), (124.0, 1.05), (120.0, 1.0)] {
        // Each deck alone is heard on its own beat, and the beats agree.
        for heard in 1..=2u8 {
            let (e, mut core) = Engine::offline();
            load_clicks(&e, &mut core, Channel::Deck(1), 120.0);
            load_clicks(&e, &mut core, Channel::Deck(2), own);
            let (a, b) = (e.deck(Channel::Deck(1)), e.deck(Channel::Deck(2)));
            e.set(&a.rate_ratio, leader_ratio);
            e.set(&[b, a][usize::from(heard) - 1].volume, 0.0);
            e.set(&a.p.sync_leader, 1.0);
            e.set(&a.play, 1.0);
            run_blocks(&mut core, 30_000);
            e.set(&b.playposition, 0.06);
            e.set(&b.p.sync_enabled, 1.0);
            e.set(&b.play, 1.0);
            run_blocks(&mut core, RATE as usize / 2);
            let gap = |a: f64, b: f64| ((a - b + 0.5).rem_euclid(1.0) - 0.5).abs() * 500.0;
            for _ in 0..3 {
                let off = clicks_off(&e, &mut core, Channel::Deck(heard), RATE as usize);
                assert!(!off.is_empty() && off.iter().all(|ms| ms.abs() < 4.0), "{own} at {leader_ratio}, deck {heard}: {off:?}");
                let apart = gap(a.p.beat_distance.get(), b.p.beat_distance.get());
                assert!(apart < 3.0, "{own} at {leader_ratio}: {apart} ms apart");
            }
        }
    }
}

#[test]
fn loops_and_jumps_keep_their_place_with_master_tempo() {
    let (e, mut core) = Engine::offline();
    let ch = Channel::Deck(1);
    load_clicks(&e, &mut core, ch, 120.0);
    let d = e.deck(ch);
    e.set(&d.rate_ratio, 1.05);
    e.set(&d.play, 1.0);
    run_blocks(&mut core, RATE as usize * 2);
    let beat = f64::from(RATE) / 2.0;
    // Loops down to shorter than the stretcher's latency: the position stays inside.
    for beats in [2.0, 1.0, 0.125] {
        let a = (secs(&e, ch) * 2.0).floor() * beat;
        e.send(ch, DeckCmd::Loop(Some((a, a + beats * beat))));
        for _ in 0..200 {
            run(&mut core, 245);
            let at = secs(&e, ch) * f64::from(RATE);
            assert!(at >= a - 1.0 && at <= a + beats * beat + 1.0, "{beats}: {at} outside {a}");
        }
        if beats >= 1.0 {
            let off = clicks_off(&e, &mut core, ch, RATE as usize * 2);
            assert!(off.len() >= 3 && off.iter().all(|ms| ms.abs() < 4.0), "{beats}: {off:?}");
        }
        // Left just before its end, after the stretcher has read round it.
        while secs(&e, ch) * f64::from(RATE) < a + beats * beat - 700.0 {
            run(&mut core, 64);
        }
        e.send(ch, DeckCmd::Loop(None));
        run_blocks(&mut core, 6_000);
        assert!(secs(&e, ch) * f64::from(RATE) > a + beats * beat, "{beats}: goes on");
        let off = clicks_off(&e, &mut core, ch, RATE as usize);
        assert!(!off.is_empty() && off.iter().all(|ms| ms.abs() < 4.0), "{beats}, left: {off:?}");
    }
    // A beat jump goes from what is heard.
    let before = secs(&e, ch);
    e.set(e.controls.find("[Channel1]", "beatjump_4_forward").as_deref().unwrap(), 1.0);
    run(&mut core, 64);
    let moved = secs(&e, ch) - before;
    assert!((moved - 2.0).abs() < 0.003, "{moved}");
    let off = clicks_off(&e, &mut core, ch, RATE as usize);
    assert!(!off.is_empty() && off.iter().all(|ms| ms.abs() < 4.0), "jumped: {off:?}");
}

/// How far (seconds) deck 1 moves in `secs` seconds of small buffers.
fn moved(e: &Engine, core: &mut Core, secs: f64) -> f64 {
    let d = e.deck(Channel::Deck(1));
    let at = d.playposition.get();
    (0..(secs * f64::from(RATE) / 480.0).round() as usize).for_each(|_| drop(run(core, 480)));
    (d.playposition.get() - at) * d.duration.get()
}

/// Vinyl Speed Adjust: PLAY/PAUSE stops and starts the deck in a straight line of speed.
#[test]
fn play_stops_and_starts_like_a_platter() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    // At once until it is set.
    e.set(&d.play, 1.0);
    assert!((moved(&e, &mut core, 0.5) - 0.5).abs() < 0.001);
    e.set(&d.play, 0.0);
    assert_eq!(moved(&e, &mut core, 0.1), 0.0);
    e.set(&d.vinyl_brake, 1000.0);
    e.set(&d.vinyl_start, 500.0);
    // Keylock does not hold the pitch while the speed changes.
    e.set(&d.keylock, 1.0);
    e.set(&d.play, 1.0);
    let half = moved(&e, &mut core, 0.25);
    assert!((half - 0.0625).abs() < 0.005, "{half}");
    assert_eq!((d.play.get(), d.gliding.get()), (1.0, 1.0));
    assert!((d.glide_speed.get() - 0.5).abs() < 0.03);
    moved(&e, &mut core, 0.3);
    assert_eq!(d.gliding.get(), 0.0);
    assert!((moved(&e, &mut core, 0.5) - 0.5).abs() < 0.001);
    e.set(&d.play, 0.0);
    assert!((moved(&e, &mut core, 0.5) - 0.375).abs() < 0.01);
    assert_eq!((d.play.get(), d.gliding.get()), (0.0, 1.0));
    assert!(peak(&run(&mut core, 480)) > 0.1, "it is heard while it stops");
    // PLAY again before it stands: on from the speed it has.
    e.set(&d.play, 1.0);
    let on = moved(&e, &mut core, 0.25);
    assert!((on - 0.1875).abs() < 0.01, "{on}");
    e.set(&d.play, 0.0);
    moved(&e, &mut core, 1.1);
    assert_eq!((moved(&e, &mut core, 0.1), d.gliding.get()), (0.0, 0.0));
    assert_eq!(peak(&run(&mut core, 4800)), 0.0);
}

/// CUE, a jump or the hand end a stop under way, and a deck that follows another in sync starts
/// at once.
#[test]
fn a_stop_under_way_gives_way() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.vinyl_brake, 2000.0);
    for k in 0..3 {
        e.set(&d.playposition, 0.2);
        e.set(&d.play, 1.0);
        moved(&e, &mut core, 0.2);
        e.set(&d.play, 0.0);
        moved(&e, &mut core, 0.2);
        assert_eq!(d.gliding.get(), 1.0);
        match k {
            0 => e.set(&d.cue_default, 1.0),
            1 => e.set(&d.playposition, 0.5),
            _ => e.set(&d.p.scratch2_enable, 1.0),
        }
        moved(&e, &mut core, 0.02);
        assert_eq!((d.gliding.get(), moved(&e, &mut core, 0.2)), (0.0, 0.0), "{k}");
        e.set(&d.cue_default, 0.0);
        e.set(&d.p.scratch2_enable, 0.0);
    }
    // At the track's end a stopping deck has not played it out.
    e.set(&d.playposition, 0.98);
    e.set(&d.play, 1.0);
    moved(&e, &mut core, 0.05);
    e.set(&d.play, 0.0);
    moved(&e, &mut core, 1.0);
    assert_eq!(d.end_of_track.get(), 0.0);
    e.set(&d.vinyl_start, 2000.0);
    e.set(&d.playposition, 0.1);
    e.set(&d.p.sync_enabled, 1.0);
    d.p.sync_leader.publish(0.0);
    e.set(&d.play, 1.0);
    run(&mut core, 64);
    let follows = !d.p.sync_leader.get_bool();
    assert_eq!(d.gliding.get_bool(), !follows);
}

/// The jog on a stopped deck stays where it was put when the setting is off.
#[test]
fn jog_stays_where_it_was_let_go_when_set_so() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.p.jog_return, 0.0);
    e.set(&d.cue_point, 0.0);
    e.set(&d.p.scratch2_enable, 1.0);
    e.set(&d.p.scratch2, 1.0);
    run(&mut core, 9600);
    let at = d.playposition.get();
    e.set(&d.p.scratch2, 0.0);
    e.set(&d.p.scratch2_enable, 0.0);
    run(&mut core, 64);
    assert!(at > 0.01 && d.playposition.get() == at);
}

/// The controller's AUTO BEAT LOOP button: the length on the deck, or the one set for it.
#[test]
fn auto_loop_has_its_own_length() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    e.set(&d.file_bpm, 120.0);
    let len = || (d.loop_end.get() - d.loop_start.get()) / 2.0 / f64::from(RATE);
    e.set(&d.beatloop_size, 2.0);
    e.set(&d.auto_loop_activate, 1.0);
    run(&mut core, 64);
    assert!((len() - 1.0).abs() < 0.01, "{}", len());
    e.set(&d.auto_loop_beats, 8.0);
    e.set(&d.auto_loop_activate, 1.0);
    run(&mut core, 64);
    assert!(d.loop_enabled.get_bool() && (len() - 4.0).abs() < 0.01, "{}", len());
}

/// LOOP IN held during playback: the controller reports the hold half a second later, and the
/// loop still starts at the loop in (where the cue point is), not at the beat reached by then.
#[test]
fn a_held_loop_in_loops_from_where_it_was_pressed() {
    let (e, mut core) = setup();
    let d = e.deck(Channel::Deck(1));
    let s = f64::from(RATE);
    e.send(Channel::Deck(1), DeckCmd::Beats(Arc::new((0..20).map(|i| (f64::from(i) * 0.48 * s, i % 4 == 0)).collect())));
    e.set(&d.file_bpm, 125.0);
    for (beats, held) in [(4.0, &d.auto_loop_activate), (1.0, &d.auto_loop_activate), (4.0, &d.auto_loop_toggle)] {
        e.set(&d.auto_loop_beats, beats);
        e.set(&d.loop_enabled, 0.0);
        e.set(&d.playposition, 0.0);
        e.set(&d.play, 1.0);
        moved(&e, &mut core, 0.97);
        e.set(&d.loop_in, 1.0);
        moved(&e, &mut core, 0.55);
        e.set(held, 1.0);
        run(&mut core, 64);
        let at = |c: &Control| c.get() / 2.0 / s;
        assert!((at(&d.cue_point) - 0.96).abs() < 0.001);
        assert!((at(&d.loop_start) - 0.96).abs() < 0.001, "{beats}: the loop starts at {}, the cue is at 0.96", at(&d.loop_start));
        assert!((at(&d.loop_end) - 0.96 - beats * 0.48).abs() < 0.001);
        // A loop shorter than the hold: the deck is back in it, in time.
        let pos = d.playposition.get() * d.duration.get();
        assert!(d.loop_enabled.get_bool() && (0.96..0.96 + beats * 0.48).contains(&pos), "{pos}");
        assert!(((pos - 1.52) / 0.48 - ((pos - 1.52) / 0.48).round()).abs() < 0.02, "off the beat: {pos}");
        e.set(&d.loop_in, 0.0);
    }
    // A loop in set long ago is not the one held now.
    e.set(&d.loop_enabled, 0.0);
    e.set(&d.playposition, 0.0);
    e.set(&d.loop_in, 1.0);
    moved(&e, &mut core, 5.0);
    e.set(&d.auto_loop_activate, 1.0);
    run(&mut core, 64);
    assert!(d.loop_start.get() / 2.0 / s > 4.0);
}

/// Peak of each of `channels` outputs.
fn peaks(core: &mut Core, frames: usize, channels: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * channels];
    core.process(&mut out, channels, RATE);
    (0..channels).map(|c| out.iter().skip(c).step_by(channels).fold(0f32, |m, s| m.max(s.abs()))).collect()
}

#[test]
fn external_mixer_mode_keeps_the_decks_apart() {
    let (e, mut core) = setup();
    e.send(Channel::Deck(2), DeckCmd::Load { samples: tone(10.0, 220.0), rate: RATE });
    e.set_external(Some(&[Some(0), Some(1), None, None, Some(2), Some(9)]));
    let d = [1, 2].map(|n| e.deck(Channel::Deck(n)));
    e.set(&d[0].play, 1.0);
    // What the mixer outside does is not done here.
    e.set(&d[0].volume, 0.0);
    e.set(&d[0].eq_kill[1], 1.0);
    e.set(&d[0].pregain, 4.0);
    e.set(&d[0].pfl, 1.0);
    e.set(&e.master.crossfader, 1.0);
    e.set(&e.master.gain, 0.0);
    peaks(&mut core, 9600, 6);
    let p = peaks(&mut core, 2048, 6);
    assert!(p[0] > 0.45 && p[0] < 0.55 && p[1] > 0.45, "{p:?}");
    assert!(p[2..].iter().all(|v| *v < 1e-4), "{p:?}");
    assert_eq!(e.master.head_enabled.get(), 0.0);

    // Output Level does.
    e.set(&e.master.deck_level, 0.5);
    e.set(&d[1].play, 1.0);
    peaks(&mut core, 9600, 6);
    let p = peaks(&mut core, 2048, 6);
    assert!((p[0] - 0.25).abs() < 0.03 && (p[2] - 0.25).abs() < 0.03, "{p:?}");
    e.set(&e.master.deck_level, 1.0);

    // Internal again: the master, with its faders.
    e.set_external(None);
    e.set(&e.master.gain, 1.0);
    e.set(&d[1].play, 0.0);
    peaks(&mut core, 48_000, 6);
    let p = peaks(&mut core, 2048, 6);
    assert!(p.iter().all(|v| *v < 0.01), "deck 1's fader is down: {p:?}");
}

#[test]
fn an_effect_on_two_decks_stays_on_each_in_external_mode() {
    let (e, mut core) = setup();
    // Deck 2 is silent; both have FX1, an echo.
    e.set_external(Some(&[Some(0), Some(1), None, None, None, None]));
    let u = &e.fx.units[0];
    e.set(&u.routes[0], 1.0);
    e.set(&u.routes[1], 1.0);
    e.set(&u.routes[4], 0.0);
    let echo = fx::EFFECTS.iter().position(|m| m.name == "Echo").unwrap() + 1;
    e.set(&u.slots[0].loaded_effect, echo as f64);
    peaks(&mut core, 64, 4);
    e.set(&u.slots[0].meta, 1.0);
    e.set(&u.slots[0].enabled, 1.0);
    e.set(&e.deck(Channel::Deck(1)).play, 1.0);
    peaks(&mut core, 48_000, 4);
    e.set(&e.deck(Channel::Deck(1)).play, 0.0);
    peaks(&mut core, 9600, 4);
    // The echo rings on deck 1's outputs alone.
    let p = peaks(&mut core, 24_000, 4);
    assert!(p[0] > 0.02 && p[2] < 1e-4, "{p:?}");
}

#[test]
fn the_booth_has_the_master_at_its_own_level() {
    let (e, mut core) = setup();
    e.set_routing(0, Some(1));
    e.set_booth(Some(2));
    e.set(&e.deck(Channel::Deck(1)).play, 1.0);
    e.set(&e.master.gain, 0.0);
    e.set(&e.master.booth_gain, 0.5);
    peaks(&mut core, 48_000, 6);
    let p = peaks(&mut core, 2048, 6);
    assert!(p[0] < 0.01 && (p[4] - 0.25).abs() < 0.03 && (p[5] - 0.25).abs() < 0.03, "{p:?}");
    // Never over the master or the headphones, or on a device without the pair.
    for pair in [0, 1] {
        e.set_booth(Some(pair));
        peaks(&mut core, 64, 6);
        assert_eq!(e.master.booth_enabled.get(), 0.0);
    }
    e.set_booth(Some(2));
    peaks(&mut core, 64, 4);
    assert_eq!(e.master.booth_enabled.get(), 0.0);
}
