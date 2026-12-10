# Performance-режим rekordbox 7: что известно из кода и ресурсов

Источник: rekordbox 7.3.0.0379 (macOS). Код rekordbox не переносится, здесь только описание своими словами.

## Где что лежит

- **Пэды:** `Contents/Resources/pad/*.pad.csv`, по строке на пэд A…P (два банка по 8), `function=…,value=…`.
  `Mode.pad.csv` — меню режимов и их порядок.
- **Движок плеера:** `RbxFrameworx/Source/DJ/DjPlayer/Unit/…` (`Cue/CueBehavior.cpp`, `Slip/`, `Sync/`,
  `Stretch/VinylSpeedAdjustor.cpp`…). Символов нет, но имена функций вшиты для логов (`doReloop`, `doExitLoop`…),
  по ним находятся адреса (см. controller.md).
- **Интерфейс:** классы `djplay::*` (RTTI-имена есть): `PlayCuePanelDJ`, `PlayerControllPanel`, `LoopInOutController`,
  `AutoBeatLoopController`, `VirtualDeckPanel`, `MemoryCuePanel`, `PadFxView`, `SlicerView`, `StemsPanel`,
  `ActiveCensorView`, `CallSequenceView`, `GrooveCircuitView`, `MixPointLinkComp`, `PianoPlayPanel` и др.
  Раскладки в данных нет (`skins/*.xml` — старый простой плеер): координаты зашиты в код компонентов.

## Пэды (из pad/*.pad.csv)

| Режим | A…H | I…P |
|---|---|---|
| HOT CUE | A…H | I…P |
| BEAT LOOP | 1/64, 1/32, 1/16, 1/8, 1/4, 1/2, 1, 2 | 4, 8, 16, 32, 64, 128, 256, 512 |
| BEAT JUMP | −1, +1, −2, +2, −4, +4, −8, +8 | ±16, ±32, ±64, ±128 |
| KEY SHIFT | +4, +5, +6, +7, 0, +1, +2, +3 | −4, −3, −2, −1, −8, −7, −6, −5 |
| KEYBOARD | как KEY SHIFT (хот-кью с транспонированием) | |
| SAMPLER, PAD FX1/2, SLICER, SP.SCRATCH | слоты 1…16 | |
| ACTIVE CENSOR | REV ROLL, TRANS, ECHO, V.BRAKE, IN, OUT, CLEAR, ON/OFF | |
| SEQUENCE CALL | 1…8 | |
| STEMS | VOCAL, INST, BASS, DRUMS, FX VOCAL, FX INST, FX BASS, FX DRUMS (+ M/S) | |
| TRANSPORT | хот-кью A…D, PREV/NEXT TRACK, SLIP, TEMPO RESET, BPM −/+, CUE/LOOP CALL </>, PLAY, CUE, PITCH BEND −/+ | |

Пэды rekordcraft (BEAT LOOP, BEAT JUMP, KEY SHIFT) теперь по этим таблицам, с двумя банками.

**KEYBOARD** (`djplay::KeyboardView`, `setKeyCue`): на экране клавиши +12 … −12 колонками по четыре
(+12…+9, +8…+5, +4…+1, 0…−3, −4…−7, −8…−11, −12), видны две колонки, листаются горизонтальной полосой
(раскладка снята из accessibility-дерева rekordbox: все 25 кнопок есть в нём, невидимые — правее).
Таблица `Keyboard.pad.csv` (+4…+7, 0…+3, …) — это раскладка аппаратных пэдов контроллера, не экрана.
Подписи белые, по центру. Рядом с меню режима: шестерёнка — «KEYBOARD Edit button» (пэды становятся
хот-кью A–H; заданный выбирается, пустой ставится в позиции и выбирается) и меню «B ⌄» — выбор из заданных
хот-кью («If no Hot Cues are displayed, click a KEYBOARD Edit button…»). Пэд: ключ, затем хот-кью как
обычный пэд хот-кью; 0 — исходный ключ.

**MEMORY CUE** (`djplay::MemoryCuePanel`, `MemoryCueTab`, `MemoryCueComp`): пункт меню режима пэдов
(«select the Pad/Memory Cue/Grid panel»); вместо пэдов список memory cue и memory loop трека, по четыре
строки (`MemoryCuePanel1…4`) с полосой прокрутки. В строке: время (`lblCueTime`), комментарий («Add comments
to the memory cue (loop)»), «Call Memory Cue(Loop)», «Delete Memory Cue(Loop)»; ещё есть «Set Active Loop» и цвет
(«No Color») — их в rekordcraft нет. Кнопки «Set Memory Cue(Loop)», «Call Previous / Next Memory Cue».
Настройка «Memory Cue Call Lock. Not available during playback» (`DeckMemoryCueCallLock`) — тоже нет.

## Чего в rekordcraft нет (по классам djplay)

SAMPLER (`GrooveCircuit`, сэмплер-деки), PAD FX (`PadFxView`), SLICER (`SlicerView`),
ACTIVE CENSOR, SEQUENCE CALL (`CallSequenceView`), STEMS (`StemsPanel`), панель MEMORY CUE (`MemoryCuePanel`),
MIX POINT LINK, освещение и видео.

**SAMPLER** (`djplay::GrooveCircuitView`, `SamplerSlot%d`, «Show/Hide Sampler panel»): панель под строкой
наушников/кроссфейдера, по умолчанию скрыта. Два ряда по 8 слотов (по четыре по сторонам центрального блока:
GAIN, CUE, фейдер громкости, BPM 120.00), внизу BANK 1–4, Q, BPM SYNC, MASTER, ± BPM и строка секвенсора
(запись, play, SAVE, PATTERN, 1Bar, MUTE, ERASE). Раскладка снята с живого rekordbox. В экранном меню режимов
пэдов SAMPLER нет: это режим только для пэдов контроллера (`Mode.pad.csv`: HOT CUE, PAD FX1, BEAT JUMP,
SAMPLER, KEYBOARD, KEY SHIFT, BEAT LOOP, PAD FX2, SLICER, ACTIVE CENSOR, SEQUENCE CALL, SP.SCRATCH).
В rekordcraft: 4 банка × 16 слотов на каналах `[Sampler1…16]`, BPM SYNC, ± BPM, SYNC слота, MASTER
(сэмплер-дека — sync master: «Sets sampler deck as Sync Master…»), секвенсор в движке (`crates/engine/src/seq.rs`,
группа `[SamplerSequencer]`: bpm, play, rec, bars 1/2/4, quantize до 1/16, mute — битовая маска слотов, master, beat).
Блок движка режется на ударе секвенсора, удар звучит с точностью до кадра. В панели: ● REC, ▶, SAVE (до 8
последовательностей, `prefs.perf_sampler_seqs`), PATTERN n (серый — не сохранена, красная точка — записана
временно), 1Bar/2Bars/4Bars с маркером позиции, MUTE и ERASE как режимы клика по слоту. Нет: режимов слота
One Shot / Loop / Gate, Q сэмплера, SEQUENCE CALL / SEQUENCE LOAD.

## PAD FX (снято с `PadFxSettings.xml`)

`~/Library/Application Support/Pioneer/rekordbox6/PadFxSettings.xml`: `PADFXINFO_500` на деку (`deckNo`),
режим (`modeIndex` 0 = PAD FX1, 1 = PAD FX2) и пэд (`padIndex` 0…15). Поля: `fxGroup` (0 — Beat FX,
1 — эффект с параметром `color`, 2 — эффект с `numerator/denominator` без уровня, 3 — release FX, `holdType` 1),
`fxType`, `numerator/denominator` — доля такта, `leveldepth`, `roomSize`, `pitchShift`, `color`, `holdType`
(2 — действует, пока пэд нажат; 1 — release, срабатывает при отпускании), `colorTableIndex` — цвет пэда.
PAD FX2 по умолчанию: пэды 1–4 — fxGroup 2 type 28 (1/16…1/2), 5–8 — type 11, 9–12 — type 4, 13–16 — type 12,
каждый ряд — доли 1/16, 1/8, 1/4, 1/2. Соответствие `fxType` → названию эффекта ещё не снято (искать таблицу
Beat FX в бинарнике rekordbox или в `FxUnitSettings7.xml`).
