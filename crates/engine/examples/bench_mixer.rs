//! Worst case for the mixer: every channel playing with its EQ and filter engaged and PFL on.
//! Prints the time to render one 256-frame buffer against its real-time budget.
//! With `keylock` as an argument, the four decks also play with keylock on; with `stems`, their
//! effects are for some of the parts only (STEM FX); with `swap`, they play four drum loops each.

use rekordcraft_engine::deck::DeckCmd;
use rekordcraft_engine::stems::Stems;
use rekordcraft_engine::swap::Loop;
use rekordcraft_engine::{Channel, Engine, NUM_DECKS, NUM_SAMPLERS};
use std::sync::Arc;

fn main() {
    let keylock = std::env::args().any(|a| a == "keylock");
    let split = std::env::args().any(|a| a == "stems");
    let (e, mut core) = Engine::offline();
    e.set_routing(0, Some(1));
    let rate = 44_100u32;
    let tone: Arc<Vec<f32>> = Arc::new((0..rate * 30).flat_map(|i| {
        let x = (i as f32 * 0.03).sin() * 0.1;
        [x, x]
    }).collect());
    let mut chans: Vec<Channel> = (1..=NUM_DECKS as u8).map(Channel::Deck).collect();
    chans.push(Channel::Preview);
    chans.extend((1..=NUM_SAMPLERS as u8).map(Channel::Sampler));
    for ch in &chans {
        e.send(*ch, DeckCmd::Load { samples: tone.clone(), rate });
        if split && matches!(ch, Channel::Deck(_)) {
            let st = Stems::new(tone.len() / 2, true);
            st.set_scale(1.0);
            for k in 0..st.pieces() {
                st.set(k, vec![vec![0; st.range(k).len() * 2]; 3]);
            }
            e.send(*ch, DeckCmd::Stems(Some(Arc::new(st))));
        }
    }
    let mut out = vec![0.0f32; 256 * 4];
    core.process(&mut out, 4, 48_000);
    for ch in &chans {
        let d = e.deck(*ch);
        e.set(&d.play, 1.0);
        e.set(&d.rate, 0.3);
        e.set(&d.pfl, 1.0);
        e.set(&d.eq[0], 2.0);
        e.set(&d.eq[2], 0.5);
        e.set(&d.filter, 0.3);
        if keylock && matches!(ch, Channel::Deck(_)) {
            e.set(&d.keylock, 1.0);
        }
    }
    if split {
        e.set(&e.master.stem_fx[0], 0.0);
        e.set(&e.master.stem_fx[3], 0.0);
    }
    if std::env::args().any(|a| a == "swap") {
        let beat = rate as usize / 2;
        for n in 1..=NUM_DECKS as u8 {
            let d = e.deck(Channel::Deck(n));
            e.set(&d.file_bpm, 120.0);
            e.set(&d.swap_multi, 1.0);
            e.send(Channel::Deck(n), DeckCmd::Beats(Arc::new((0..60).map(|i| ((i * beat) as f64, i % 4 == 0)).collect())));
            for k in 0..4 {
                let audio = Loop { samples: Arc::new(tone[..beat * 8].to_vec()), beats: 4 };
                e.send(Channel::Deck(n), DeckCmd::Swap(k, Some(audio)));
            }
        }
        core.process(&mut out, 4, 48_000);
        for n in 1..=NUM_DECKS as u8 {
            e.deck(Channel::Deck(n)).swap[..4].iter().for_each(|s| e.set(&s[0], 1.0));
        }
        (0..200).for_each(|_| core.process(&mut out, 4, 48_000));
        assert!(e.deck(Channel::Deck(1)).swap[3][2].get() >= 0.0, "the loops play");
    }
    let n = 2000;
    let t0 = std::time::Instant::now();
    for _ in 0..n {
        core.process(&mut out, 4, 48_000);
    }
    let per = t0.elapsed().as_secs_f64() / f64::from(n);
    let budget = 256.0 / 48_000.0;
    let what = if keylock { "keylock on 4 decks, " } else { "" };
    println!("{what}{} channels: {:.1} µs per 256-frame buffer, {:.1}% of real time", chans.len(), per * 1e6, per / budget * 100.0);
}
