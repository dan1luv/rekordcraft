//! Mixer Mode External in the app.

use super::*;

fn frame(app: &mut App, ctx: &egui::Context, events: Vec<egui::Event>) {
    app.sync_controller_prefs();
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1383.0, 900.0));
    let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
    ctx.run_ui(input, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        app.perf_panel(ui);
    })
    .textures_delta
    .clear();
}

fn click(app: &mut App, ctx: &egui::Context, pos: Pos2) {
    let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
    frame(app, ctx, vec![b(true)]);
    frame(app, ctx, vec![b(false)]);
    frame(app, ctx, vec![]);
}

#[test]
fn an_external_mixer_takes_over_in_performance_only() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    crate::audio::init_offline();
    let (mut app, ctx) = (App::test_app(), egui::Context::default());
    app.prefs.settings.controller.output_level = -6;
    app.prefs.settings.controller.output_level_external = 6;
    app.prefs.settings.controller.merge_fx = true;
    app.prefs.settings.controller.release_one = true;
    app.prefs.settings.mic.input = Some(String::new());
    let m = &e().master;
    frame(&mut app, &ctx, vec![]);
    assert!(!e().is_external() && m.deck_level.get() < 0.6 && e().merge.on.get_bool() && app.release_opts().one);
    e().set(&e().fx.units[0].routes[4], 1.0);

    app.prefs.settings.external_mixer = true;
    frame(&mut app, &ctx, vec![]);
    assert!(e().is_external() && m.deck_level.get() > 1.9);
    assert!(!e().merge.on.get_bool() && !app.release_opts().one && !e().fx.units[0].routes[4].get_bool());
    app.status.clear();
    app.automix_start();
    assert_eq!(app.status, "Automix can't start during External Mixer mode.");

    // CFX and the mixer say why they do nothing.
    let u = 1.0;
    let sz = app.perf_sizes(1383.0);
    click(&mut app, &ctx, Pos2::new(300.0, sz.fx_h + 5.0 * u));
    assert!(app.status.contains("CFX panel"), "{}", app.status);
    let decks = sz.fx_h + sz.cfx_h + sz.mfx_h + sz.wave_h;
    click(&mut app, &ctx, Pos2::new(1383.0 / 2.0, decks + 40.0));
    assert_eq!(app.status, USE_MIXER);

    app.set_mode(Mode::Export);
    app.sync_controller_prefs();
    assert!(!e().is_external() && m.deck_level.get() == 1.0);
    app.prefs.settings.external_mixer = false;
    app.set_mode(Mode::Performance);
    app.sync_controller_prefs();
    assert!(!e().is_external());
    app.prefs.settings.controller = Default::default();
    app.sync_controller_prefs();
}

#[test]
fn the_samplers_output_buttons_choose_its_channels() {
    let _guard = crate::audio::ENGINE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    crate::audio::init_offline();
    let (mut app, ctx) = (App::test_app(), egui::Context::default());
    app.prefs.perf_show_sampler = true;
    let h = app.perf_height(1383.0);
    // The second of 1–6, right of OUTPUT.
    let two = Pos2::new(150.0 + 34.0 + 15.0 + 6.0, h - 10.0);
    click(&mut app, &ctx, two);
    let sampler = rekordcraft_engine::external::SAMPLER;
    assert_eq!(app.prefs.settings.external_pairs[sampler], Some(4), "Internal: nothing to choose");
    app.prefs.settings.external_mixer = true;
    click(&mut app, &ctx, two);
    assert_eq!(app.prefs.settings.external_pairs[sampler], Some(1));
    assert_eq!(app.perf.external_pairs[sampler], Some(1), "the engine has it");
    app.prefs.settings.external_mixer = false;
    app.sync_controller_prefs();
}
