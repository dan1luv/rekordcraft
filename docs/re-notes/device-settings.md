# Per-drive settings

The device files take precedence over the saved manifest. A missing file starts with the bundled bytes and known values from the manifest. On a new drive, the four global display preferences supply initial values. The editor writes each change immediately and reverts the UI on failure. On a populated drive, DAT-only edits patch the changed fields and update existing manifest settings. If there are no manifest settings yet, the next export reads the DAT files directly. The settings-only manifest leaves browsing and first-export backup of an existing rekordbox library intact.

## DAT envelope

Under `PIONEER/`, each file begins with little-endian u32 96, three 32-byte strings and a little-endian u32 payload length at 100. Offsets below are decimal, relative to byte 104. A little-endian CRC-16/XMODEM follows the payload. DJMMYSETTING covers bytes from 0, the other three start at 104. The final two reserved bytes are retained. The writer checks size, header and CRC before replacing anything.

| File | Payload | Editable bytes |
|---|---:|---|
| DEVSETTING.DAT | 32 | 9 overview (1 half, 2 full), 10 waveform (1 blue, 3 RGB, 4 three-band), 12 key (1 classic, 2 alphanumeric), 13 position (1 centre, 2 left), 14 Basic divisions (1 timescale, 2 phrase, factory 0 preserved), 15 jog (1 artwork, 2 custom, factory 0 preserved) |
| MYSETTING.DAT | 40 | 8 on-air, 9 LCD, 10 quantize, 11 auto cue level, 12 language, 14–16 jog illumination and slip, 20 slot, 21 eject, 22 sync, 23 play, 24 quantize beat, 25–26 hot cue, 29 needle, 32 time, 33 jog, 34 auto cue, 35 master tempo, 36 range, 37 phase meter |
| MYSETTING2.DAT | 40 | 0 vinyl speed, 1 jog display, 2 pad brightness, 3 jog LCD, 4 divisions (0x80 timescale, 0x81 phrase), 5 gate cue, 6 overwrite current cue with hot cue (both 0x80 off, 0x81 on), 10 waveform/phase, 12 beat jump |
| DJMMYSETTING.DAT | 52 | 12–13 faders, 14–15 headphones, 16 FX quantize, 17 mic low cut, 18–19 talkover, 20–21 MIDI, 22–23 brightness, 24 long fader, 26 mono split B (0x80 stereo, 0x81 mono split, 0x82 none), 28–29 mic echo beats |

The extra offsets follow the settings readers, writers and option tables in the installed macOS rekordbox 7 build. Basic divisions and Player divisions are independent. For mic echo beats, store the denominator at 28 and numerator at 29, each with bit 7 set. Allowed beats are 1/8, 1/4, 1/2, 3/4, 1, 2, 4 and 8. For example, 3/4 is 84 83 in hex. Validate the pair as a unit and leave unrecognised values untouched.

The option bytes are listed in [fields.rs](../../crates/core/src/device_settings/fields.rs), following rekordcrate 0.3.0. Its parser asserts zero in some reserved positions used by newer factory files, including the mixer. Tests compare all stock bytes after editing, and independently exercise all four rekordcrate-generated files through its reader.

The root file `rekordbox_customimage.jpeg` is a JPEG up to 800 pixels per side. Import centres the source on a black square, compositing alpha and reducing larger images. The JPEG stays separate from the JSON. DEVSETTING and jog preparation follow Chris Le's GPL-2.0-or-later rbxport modules `rbl-devices/src/settings.rs` and `jog_image.rs`.

## DeviceSQL

The menu layouts follow rbxport `rbl-pdb/src/rows.rs` and `reference.rs`. All multi-byte fields below are little-endian.

| Table | Contents |
|---|---|
| 6 | Colour ID at 5, DeviceSQL string at 8 |
| 16 | Stable item IDs and translated labels. The UI uses the corresponding built-in dictionary. |
| 17 | Category item u16 at 0, row ID at 2, bit 0 of byte 5 hides the item, u16 at 6 is the one-based active order or zero |
| 18 | Sort item u16 at 0, row ID at 2, byte 4 bit 0 hides the item and bit 1 selects the second column independently, byte 5 holds the active order |
| 19 | Background at 9 (0 default, 1–8 palette), date string at 12, two bytes, version string, device name string |

A menu edit updates the existing pages, moving the heap tail and slot offsets when a string grows. Invalid chains, insufficient space or inconsistent readback abort the edit. The original files are backed up during replacement and restored on a reported failure. There is no cross-file guarantee after power loss. A full export also builds the two OneLibrary copies with the chosen menus, colours and name.

The local library can supply defaults for a name found in `djmdDevice` when no drive menu exists. The category and sort tables join `djmdMenuItems` and are library-wide in this schema. Only a temporary snapshot of the installed library is queried.
