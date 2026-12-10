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
