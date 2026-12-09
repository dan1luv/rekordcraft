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
