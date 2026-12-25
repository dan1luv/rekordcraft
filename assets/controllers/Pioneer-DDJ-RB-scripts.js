// rekordcraft's settings for the Pioneer DDJ-RB, loaded after the DDJ-SB2 script it shares.
// The jogs start in vinyl mode (touching the top scratches), as in rekordbox, instead of the
// DDJ-SB2 mapping's CDJ mode.
PioneerDDJSB2.vinylModeOnStartup = true;

// A platter let go while it still turns (a backspin) sends ring ticks, not platter ticks: in
// vinyl mode the track follows them until the platter stops, as rekordbox does; otherwise the
// ring bends the pitch as before.
PioneerDDJSB2.jogRingTick = function(channel, control, value, status, group) {
    var deck = PioneerDDJSB2.channelGroups[PioneerDDJSB2.deckSwitchTable[group]];
    var delta = PioneerDDJSB2.getJogWheelDelta(value);
    if (PioneerDDJSB2.scratchMode[deck] && engine.isScratching(deck + 1)) {
        engine.scratchTick(deck + 1, delta);
    } else {
        PioneerDDJSB2.pitchBendFromJog(group, delta);
    }
};

// LOOP IN / OUT pressed during a loop: the jog moves that loop point, as in rekordbox, even in
// vinyl mode (touching the top does not scratch then).
PioneerDDJSB2.adjustingLoop = function(group) {
    return engine.getValue(PioneerDDJSB2.deckSwitchTable[group], "loop_adjust") > 0;
};
PioneerDDJSB2.sb2JogTouch = PioneerDDJSB2.jogTouch;
PioneerDDJSB2.jogTouch = function(channel, control, value, status, group) {
    if (value && PioneerDDJSB2.adjustingLoop(group)) {
        return;
    }
    PioneerDDJSB2.sb2JogTouch(channel, control, value, status, group);
};
PioneerDDJSB2.sb2JogPlatterTick = PioneerDDJSB2.jogPlatterTick;
PioneerDDJSB2.jogPlatterTick = function(channel, control, value, status, group) {
    var deck = PioneerDDJSB2.channelGroups[PioneerDDJSB2.deckSwitchTable[group]];
    if (PioneerDDJSB2.adjustingLoop(group) && !engine.isScratching(deck + 1)) {
        PioneerDDJSB2.pitchBendFromJog(PioneerDDJSB2.deckSwitchTable[group], PioneerDDJSB2.getJogWheelDelta(value));
        return;
    }
    PioneerDDJSB2.sb2JogPlatterTick(channel, control, value, status, group);
};

// LOOP OUT as in rekordbox 6 with this controller: it closes a loop, and pressed again during
// the loop it leaves it (SHIFT + LOOP OUT is RELOOP/EXIT).
PioneerDDJSB2.loopOutOrExit = function(channel, control, value, status, group) {
    if (!value) {
        return;
    }
    var deck = PioneerDDJSB2.deckSwitchTable[group];
    var key = engine.getValue(deck, "loop_enabled") ? "reloop_exit" : "loop_out";
    engine.setValue(deck, key, 1);
    engine.setValue(deck, key, 0);
};

// The browse knob as in rekordbox: turning moves the cursor where it is (tracks or the
// playlist tree), pressing moves it between the track list and the playlists.
PioneerDDJSB2.rotarySelector = function(channel, control, value, _status) {
    engine.setValue("[Library]", "MoveVertical", PioneerDDJSB2.getRotaryDelta(value));
};
PioneerDDJSB2.rotarySelectorClick = function(channel, control, value, _status) {
    if (value) {
        engine.setValue("[Library]", "MoveFocusForward", 1);
    }
};

// LOAD as in rekordbox: one press loads the selected track; a second press within 0.4 s is
// INSTANT DOUBLES, the other deck's track at its position.
PioneerDDJSB2.lastLoadPress = {};
PioneerDDJSB2.loadButton = function(channel, control, value, status, group) {
    if (!value) {
        return;
    }
    var now = Date.now();
    var last = PioneerDDJSB2.lastLoadPress[group] || 0;
    PioneerDDJSB2.lastLoadPress[group] = now;
    if (now - last < 400) {
        engine.setValue(group, "CloneFromDeck", group === "[Channel1]" ? 2 : 1);
    } else {
        engine.setValue(group, "LoadSelectedTrack", 1);
    }
};

// SHIFT + LOAD sorts the track list, as in rekordbox: left by BPM, right by artist (Mixxx's
// column ids; again flips the order).
PioneerDDJSB2.sortByBpm = function(channel, control, value) {
    if (value) {
        engine.setValue("[Library]", "sort_column_toggle", 15);
    }
};
PioneerDDJSB2.sortByArtist = function(channel, control, value) {
    if (value) {
        engine.setValue("[Library]", "sort_column_toggle", 1);
    }
};

// The DDJ-RB's pad modes are not the DDJ-SB2's: only HOT CUE and SAMPLER pads show the
// deck's state; the SB2's loop lights would land on the SLICER and BEAT JUMP pads.
PioneerDDJSB2.sb2PadLedControl = PioneerDDJSB2.padLedControl;
PioneerDDJSB2.padLedControl = function(deck, groupNumber, shiftGroup, ledNumber, shift, active) {
    var ours = !shiftGroup && (groupNumber === PioneerDDJSB2.ledGroups.hotCue || groupNumber === PioneerDDJSB2.ledGroups.sampler);
    if (ours) {
        PioneerDDJSB2.sb2PadLedControl(deck, groupNumber, shiftGroup, ledNumber, shift, active);
    }
};

// The DDJ-RB has eight pads a deck, not the DDJ-SB2's four (rekordbox's table: HOT CUE 0x00-07,
// SAMPLER 0x30-37, SHIFT +8): hot cues 5-8 light pads 5-8 rather than the SB2's SHIFT pad
// group, and sampler slots 5-8 light theirs too. Decks 2 and 4 have slots 9-16, as in rekordbox,
// unless the sampler is set to eight slots.
PioneerDDJSB2.hotCueLeds = function(value, group, control) {
    for (var n = 1; n <= 8; n++) {
        if (control === "hotcue_" + n + "_enabled") {
            PioneerDDJSB2.sb2PadLedControl(group, PioneerDDJSB2.ledGroups.hotCue, false, n - 1, false, value);
            PioneerDDJSB2.sb2PadLedControl(group, PioneerDDJSB2.ledGroups.hotCue, false, n - 1, true, value);
        }
    }
};
PioneerDDJSB2.samplerLeds = function(value, group, _control) {
    var slot = parseInt(group.replace(/[^0-9]/g, ""), 10) - 1;
    var sixteen = engine.getValue("[Master]", "rekordcraft_sampler_slots") > 8;
    if (!(slot >= 0 && slot < (sixteen ? 16 : 8))) {
        return;
    }
    for (var channel = 0; channel < 4; channel++) {
        if (sixteen && channel % 2 !== Math.floor(slot / 8)) {
            continue;
        }
        PioneerDDJSB2.sb2PadLedControl(channel, PioneerDDJSB2.ledGroups.sampler, false, slot % 8, false, value);
        PioneerDDJSB2.sb2PadLedControl(channel, PioneerDDJSB2.ledGroups.sampler, false, slot % 8, true, value);
    }
};
PioneerDDJSB2.samplerSlots = function() {
    for (var n = 1; n <= 16; n++) {
        PioneerDDJSB2.samplerLeds(engine.getValue("[Sampler" + n + "]", "duration"), "[Sampler" + n + "]");
    }
};
PioneerDDJSB2.sb2BindNonDeckControlConnections = PioneerDDJSB2.bindNonDeckControlConnections;
PioneerDDJSB2.bindNonDeckControlConnections = function(isUnbinding) {
    PioneerDDJSB2.sb2BindNonDeckControlConnections(isUnbinding);
    for (var n = 5; n <= 16; n++) {
        PioneerDDJSB2.bindSamplerControlConnections("[Sampler" + n + "]", isUnbinding);
    }
    engine.connectControl("[Master]", "rekordcraft_sampler_slots", "PioneerDDJSB2.samplerSlots", isUnbinding);
};

// FX1-1…3 and FX2-1…3 as rekordbox's DDJ-RB: a press turns that effect on or off (its LED
// shows it), SHIFT and a press loads the next effect into the slot. The DDJ-SB2 mapping's
// press only focused the effect and needed a long press to turn it on.
PioneerDDJSB2.sb2EffectUnit = PioneerDDJSB2.EffectUnit;
PioneerDDJSB2.EffectUnit = function(unitNumber) {
    PioneerDDJSB2.sb2EffectUnit.call(this, unitNumber);
    var status = 0x93 + unitNumber;
    for (var i = 1; i <= 3; i++) {
        (function(button, n) {
            var effectGroup = "[EffectRack1_EffectUnit" + unitNumber + "_Effect" + n + "]";
            var note = 0x46 + n;
            button.disconnect();
            button.input = function(channel, control, value, _status) {
                if (value === 0) {
                    return;
                }
                if (control === note) {
                    script.toggleControl(effectGroup, "enabled");
                } else {
                    // SHIFT: the same button 28 notes up.
                    engine.setValue(effectGroup, "next_effect", 1);
                    engine.setValue(effectGroup, "next_effect", 0);
                }
            };
            var led = function(v) {
                midi.sendShortMsg(status, note, v > 0 ? 0x7F : 0x00);
            };
            engine.makeConnection(effectGroup, "enabled", led);
            led(engine.getValue(effectGroup, "enabled"));
        })(this.button[i], i);
    }
};

// SHIFT + BEAT ◀: BPM auto mode, the effects follow the deck's tempo (rekordbox's AUTO).
PioneerDDJSB2.fxAutoBeat = function(channel, control, value, status, group) {
    if (value > 0) {
        engine.setValue(group, "rekordcraft_tap_bpm", 0);
    }
};

// SHIFT + BEAT ▶: BPM tap mode, the tempo is the mean interval of the last taps (rekordbox's
// TAP); a pause of 2 s starts the count again.
PioneerDDJSB2.fxTaps = {};
PioneerDDJSB2.fxTapBeat = function(channel, control, value, status, group) {
    if (value === 0) {
        return;
    }
    var now = Date.now();
    var taps = PioneerDDJSB2.fxTaps[group] || [];
    if (taps.length > 0 && now - taps[taps.length - 1] > 2000) {
        taps = [];
    }
    taps.push(now);
    if (taps.length > 5) {
        taps.shift();
    }
    PioneerDDJSB2.fxTaps[group] = taps;
    if (taps.length >= 2) {
        var each = (taps[taps.length - 1] - taps[0]) / (taps.length - 1);
        var bpm = Math.min(300, Math.max(40, 60000 / each));
        engine.setValue(group, "rekordcraft_tap_bpm", bpm);
    }
};

// At start, ask the DDJ-RB where its knobs and faders are, so the app follows them from the
// first moment instead of only once each is moved. The DDJ-SB2's request (9B 09 7F) gets no
// answer from a DDJ-RB; Pioneer's SysEx request with the DDJ-RB's model code (00 0E) does.
// The answer also reports VINYL as pressed (90/91 17 7F); taken as a press it would toggle the
// jogs back to CDJ mode, so VINYL is ignored while the answer comes in.
PioneerDDJSB2.sb2Init = PioneerDDJSB2.init;
PioneerDDJSB2.init = function(id) {
    PioneerDDJSB2.sb2Init(id);
    PioneerDDJSB2.startingUp = true;
    engine.beginTimer(1000, function() {
        PioneerDDJSB2.startingUp = false;
    }, true);
    midi.sendSysexMsg([0xF0, 0x00, 0x40, 0x05, 0x00, 0x00, 0x00, 0x0E, 0x00, 0x03, 0x01, 0xF7], 12);
};
PioneerDDJSB2.sb2VinylButton = PioneerDDJSB2.vinylButton;
PioneerDDJSB2.vinylButton = function(channel, control, value, status, group) {
    if (PioneerDDJSB2.startingUp) {
        return;
    }
    PioneerDDJSB2.sb2VinylButton(channel, control, value, status, group);
};

// The pad mode buttons: the pads on screen go to the same mode, as in rekordbox (its table: HOT
// CUE 1B, PAD FX1 1E, SLICER 20, with SHIFT BEAT JUMP 69, PAD FX2 6B, SLICER LOOP 6D, SEQUENCE
// CALL 6F). SAMPLER (22) leaves the pads on screen as they are, there too (it may show the panel).
// The controller waits for the program: it lights the button and switches its pads only when
// the press is sent back to it.
PioneerDDJSB2.screenPadModes = {0x1B: 1, 0x1E: 2, 0x20: 3, 0x22: 15, 0x69: 4, 0x6B: 12, 0x6D: 13, 0x6F: 8};
PioneerDDJSB2.padModeButton = function(channel, control, value, status, group) {
    if (!value || PioneerDDJSB2.startingUp) {
        return;
    }
    midi.sendShortMsg(status, control, 0x7F);
    var mode = PioneerDDJSB2.screenPadModes[control];
    if (mode) {
        engine.setValue(PioneerDDJSB2.deckSwitchTable[group], "rekordcraft_pad_mode", mode);
    }
};
