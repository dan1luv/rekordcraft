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
каждый ряд — доли 1/16, 1/8, 1/4, 1/2. Соответствие `fxType` → подпись пэда (снято с экрана rekordbox 7, PAD FX1/2 деки 1 по умолчанию):
1 ECHO, 3 REVERB (число — roomSize), 4 TRANS, 5 FILTER LFO, 6 FLANGER, 10 ROLL, 11 REV ROLL, 12 MT DELAY,
19 CRUSH, 20 SPACE, 21 DUB ECHO, 25 SWEEP (fxGroup 1: число — `color`), 28 SLIP LOOP (fxGroup 2),
29 V.BRAKE, 30 ECHO, 31 BACKSPIN (fxGroup 3: release FX, на пэде белый квадрат «R» перед названием).
Справа на пэде число: доля такта (1/16…16, целые без «/1»), `color` для fxGroup 1, `roomSize` для REVERB.
Пэды идут по столбцам: пэды 1–4 — левый столбец сверху вниз, 5–8 — правый; 9–16 — после прокрутки.
Слева квадратик цвета `colorTableIndex`. Под пэдами: шестерёнка (редактор PAD FX) и кнопки банков 1 / 2.

SLICER: пэды 1–8 с номером по центру (серый, пока дека пуста), снизу ряд: ⟲ (возврат к Slicer Loop),
◀ ▶ (сдвиг диапазона), «⋯ 8 ⋯» (длина домена в тактах), «< 1/2 ⟲>» (длина ролла слайса).
SEQ. CALL: 8 пустых пэдов, на них имена сохранённых последовательностей сэмплера.
ACTIVE CENSOR: левый столбец REV ROLL, TRANS 1/4, ECHO, V.BRAKE 3/4 (выбор эффекта цензора, выбранный
в синей рамке), правый — IN, OUT, CLEAR, ON/OFF (серые без трека); снизу ◀ ▶ и < >.

## Режимы пэдов в rekordcraft (сделано 2026-12-10)

- **PAD FX**: банки 1/2 с раскладкой rekordbox по умолчанию (`crates/app/src/perform/padfx.rs`). Эффект
  включён, пока пэд нажат. Работает на отдельном блоке эффектов деки (`fx::PAD_UNITS`,
  `[EffectRack1_EffectUnit5…8]`), после фейдера и до FX1/FX2, поэтому PAD FX и Beat FX звучат вместе.
  Release FX: V.BRAKE и BACKSPIN — тормоз; ECHO — дека затухает за долю, остаётся хвост эха
  (`rekordcraft_release`). Ближайшие замены: FILTER LFO — фейзер, SWEEP — фильтр, SPACE — реверб,
  MT DELAY и DUB ECHO — эхо, BACKSPIN — тормоз. SLIP LOOP — ролл деки, REV ROLL — ролл задом наперёд.
  Шестерёнка (редактор PAD FX) — «not ready yet».
- **SLICER**: диапазон 8/16/32/64 доли от сетки, восемь слайсов, текущий подсвечен. Нажатый пэд
  роллит свой слайс со SLIP (`rekordcraft_slice`, `rekordcraft_slice_size` в движке); по отпусканию трек
  идёт оттуда, где был бы. ◀ ▶ прыгают на диапазон, «⋯ 8 ⋯» и «1/2 ⟲»: клик — больше, правый клик —
  меньше. Slicer Loop (⟲) — «not ready yet».
- **SEQ. CALL**: пэды 1–8 — сохранённые последовательности сэмплера. Клик загружает и запускает,
  повторный клик по играющей — стоп. Во время записи запрещено (сообщение rekordbox).
- **ACT. CENSR**: участки IN/OUT по треку (`prefs.perf_censors`). При ON/OFF на участке играет
  выбранный эффект (REV ROLL — `reverseroll`, TRANS 1/4, ECHO, V.BRAKE 3/4), потом трек идёт
  оттуда, где был бы. ◀ ▶ — к предыдущему или следующему участку. < > (доля эффекта) — «not ready
  yet». Участки на волне не рисуются.
