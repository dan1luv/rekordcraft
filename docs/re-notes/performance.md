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
to the memory cue (loop)»), «Call Memory Cue(Loop)», «Delete Memory Cue(Loop)»; ещё есть «Set Active Loop» (у нас есть:
значок петли после времени) и цвет («No Color») — сделан, см. `core/src/cue_color.rs`. Кнопки «Set Memory Cue(Loop)», «Call Previous / Next Memory Cue».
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
временно), 1Bar/2Bars/4Bars с маркером позиции, MUTE и ERASE как режимы клика по слоту. Нет: SEQUENCE LOAD.

**Слот сэмплера (снято с живого rekordbox).** Лицо слота: сверху волна сэмпла, снизу кнопка режима
(фиолетовая со значком: → One Shot, ⟲ Loop, пунктир — Gate; серая у пустого слота) и название; справа полоса
громкости. Под указателем вместо названия — MUTE (`Mute`), eject и EDIT. EDIT открывает редактор слота на
месте соседней колонки (на обе строки): One Shot | Loop | Gate, MT, SYNC (в One Shot недоступен: «Beat Sync
error. Beat Sync is not available in Oneshot mode.»); GAIN слота и BPM слота; ←| |→ — сдвиг старта
(«Only available for Oneshot mode»), /2, x2. Подсказки — строки `Play mode (Oneshot):`, `Play mode (Loop):`,
`Gate mode:`, `Master Tempo:`, `Slot Sync:`, `Adjustment of playback start point:`, `Sampler Quantize:` («Quantize
On/Off button for the sampler deck.»); значки `samplerSlot_btnOneShot/Loop/GateMode_on/off.svg`.
В rekordcraft: всё это; цвет кнопки слота — правым кликом (Reset и палитра 4 × 4). Loop — управление `repeat` деки
(в конце дорожки дальше с начала). Q — `[SamplerSequencer] quantize`: слот стартует на следующей доле
секвенсора, если он играет, иначе ведущей (или играющей) деки; блок движка режется на этой доле, так что
старт точен до кадра; без играющей доли — сразу. Тот же Q квантует запись секвенсора.

## PAD FX (снято с `PadFxSettings.xml`)

Режим правки (`PadFxView::PadFxPad::EditComponent`), сделано 2026-12-24: меню эффекта из четырёх групп —
BEAT FX (17: DELAY … PAN и SLIP LOOP; CHORUS и NOISE LFO в списке скрыты), SOUND COLOR FX (9), SCENE FX (9),
RELEASE FX (3). Поля: доля 1/16 … 32; roomSize 1 … 100; pitchShift и `color` −100 … 100 (у HPF и LPF 0 … 100);
LEVEL/DEPTH 0 … 100; HOLD (`holdType` 0 — ON, 1 — OFF). Новый эффект получает уровень или значение 50 (ROBOT 0).
Число можно ввести, вне диапазона — остаётся прежнее. У нас доля 32 есть не у всех эффектов: часть работает до 16.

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
  (`rekordcraft_release`). Ближайшие замены: FILTER LFO — фейзер, MT DELAY — эхо,
  BACKSPIN — тормоз. SLIP LOOP — ролл деки. SOUND COLOR FX пэдов — свой экземпляр CFX деки
  (`cfx.pads`), SCENE FX и часть BEAT FX — эффекты одиночного режима (`UnitControls::pad`).
- **SLICER**: диапазон 8/16/32/64 доли от сетки, восемь слайсов, текущий подсвечен. Нажатый пэд
  роллит свой слайс со SLIP (`rekordcraft_slice`, `rekordcraft_slice_size` в движке); по отпусканию трек
  идёт оттуда, где был бы. ◀ ▶ прыгают на диапазон, «⋯ 8 ⋯» и «1/2 ⟲»: клик — больше, правый клик —
  меньше. Диапазоны отсчитываются от доли, на которой стоял курсор при выборе SLICER. Slicer Loop (⟲):
  дека не выходит из диапазона (`DeckCmd::Range` в движке, это не петля трека); позиция вне его
  переносится внутрь, как в rekordbox. Обычный SLICER в rekordbox тоже завершает петлю и выключает SLIP
  — у нас петлю завершает только Slicer Loop.
- **SEQ. CALL**: пэды 1–8 — сохранённые последовательности сэмплера. Клик загружает и запускает,
  повторный клик по играющей — стоп. Во время записи запрещено (сообщение rekordbox).
- **ACT. CENSR** (`perform/censor.rs`, доделано 2026-12-24): участки, эффект и ON хранятся по треку
  (`prefs.perf_censor`); REV ROLL — `reverseroll`, остальные — PAD FX деки. Как в rekordbox
  (`ActiveCensorBehavior`): участки не пересекаются; доля своя у каждого участка (TRANS 1/8 и 1/4,
  V.BRAKE 1/16 … 32, у нас до 16); IN ADJ / OUT ADJ ведёт край за декой до второго нажатия; CLEAR — только
  участок под декой; при реверсе эффекта нет; смена трека выключает ON, если у нового трека он не сохранён.
  На волне полоса и метка у IN: серые, при ON жёлтые. Место значка в списке треков rekordbox не проверено.
  С базой rekordbox (`djmdActiveCensor`) участки не связаны.
- **SP.SCRATCH** (`perform/scratch.rs`, 2026-12-24), как `SamplerControlPanel::SampleScratch`: пэд грузит на
  деку сэмпл слота показанного банка; деке передаётся MT слота. One Shot — с точки старта и сразу играет;
  Loop — петля на весь сэмпл, SYNC деки как у слота; Gate — CUE, пока пэд держат. С SHIFT пэд снимает с деки
  свой сэмпл, чужой не трогает. При 16 слотах у дек 2 и 4 слоты 9–16. Отличие: если Gate-пэд отпустить до конца
  загрузки, у нас сэмпл не начинает играть.

## Rec panel: Master Out (recording source)

- rekordbox draws the Master Out selector in the Rec panel only while a controller is
  connected (`MainComponent::MasterLevelComp::showMasterOut`). Its tooltip strings are
  "Recording source:" / "Select a channel to be recorded."; the source labels are built from
  ` : MASTER OUT`, ` : DECK`, ` : SAMPLER` and others (`recSourceSelector`,
  `setRecInputChannel`).
- rekordcraft: the menu offers Master Out, Deck 1–2 (1–4 with four decks) and Sampler. The
  engine (`Engine::set_record_source`) records the chosen channel after its fader instead of
  the master; the choice is fixed when recording starts. Without a controller the master is
  recorded.

## MIX POINT LINK

- Classes `MixPointLinkComp`, `DjPlayerMixPointLink`; commands MixPointLink Set, Silent,
  Deck Select, CueSelect Back/Next, Exit, Panel; settings MixPointLinkEnable,
  MixPointLinkBpmSyncAutoChange, MixPointLinkShowBeatGrid, MixPointLinkShowTimeScale,
  MixPointLinkZoomOutLimit.
- Panel (seen live, the second top-bar icon): it takes the enlarged waveforms' place and is
  taller. Toolbar: MIX IN | MIX OUT, MIX POINT SELECT < >, SILENT (crossed-out waveform icon)
  with – EDIT, ↔ (toggle Mix In / Mix Out), MIX POINT LINK. Each deck lane has its number and
  a `[ ]` pill (lit when that deck has the MIX IN / MIX OUT point; a click clears it); a time
  ruler and scroll bar run above the lanes; "MIX IN :" and "MIX OUT :" under them. The play
  position sits at the lane's left edge.
- rekordcraft (`crates/app/src/perform/mpl.rs`): points come from the deck's hot and memory
  cues (< > or a click near a cue marker), with rekordbox's error messages. MIX POINT LINK
  starts the paused MIX IN deck when its point is due
  (at the MIX OUT deck's speed), so both points arrive together; SILENT mutes it until its
  Silent end point; the link ends at the MIX IN point. BEAT SYNC is left as it is (the manual: "set
  [BEAT SYNC] to on in advance"). The MIX IN lane shows where that deck will be. Several
  links at once and controller functions: since 2026-12-28.
- Settings and defaults: enable on, default point MIX OUT, automatic switch on (only a click on a
  waveform or a marker switches, not < >), time and grid on, grid only when enlarged on (up to the
  fifth zoom step), BEAT→BPM SYNC off, zoom limit on. Zoom steps, seconds across: 8, 16, 48, 84 (at
  first), 120, 240, 480, 720, 1260, 1800. A click off the cues is quantized if the deck's Q is on.

## Руководство rekordbox 7.2.14 (PDF, глава PERFORMANCE, стр. 121–221; настройки 223–244)

Прочитано 2026-12-11. Ниже то, что меняет или дополняет снятое с живого rekordbox.

**Сэмплер (стр. 139, 188–192). Исправлено по руководству:**
- Клик по кнопке играющего слота запускает его **с начала заново** (и в One Shot, и в Loop). Останавливает **Shift+клик**. Раньше у нас повторный клик останавливал.
- Значок mute под указателем **глушит звук слота**. Это не MUTE секвенции, который есть только в режиме [Sequence MUTE mode].
- **Q сэмплера работает только для слотов в Loop**: «The Quantize function is only enabled in sampler slots which are set to [Play mode (Loop)]».
- **В секвенцию пишутся только слоты в One Shot**: «Recording a sequence is only possible for sampler slots in [Play mode (Oneshot)]».

**Сэмплер. Ещё не сделано:**
- Смена банка не останавливает игру. Слот прошлого банка играет в фоне, его серый индикатор уровня бежит. Запуск того же места в новом банке останавливает фоновый слот. У нас сейчас по одному плееру на место, и при смене банка трек меняется.
- Кнопка Play сэмплерной деки: Shift+клик останавливает все слоты.
- Цвет кнопок слотов: Preferences > View > Color > SAMPLER color, «Sync with Frequency». Цвет можно выбрать правым кликом.
- В Gate при отпускании воспроизведение ставится на паузу («pauses»).
- Режим Q для HOT CUE / LOOP / SAMPLER(LOOP) выбирается в Preferences > Controller > Others > [Mode]:
  - галочка: срабатывает сразу, позиция сдвигается так, чтобы доля не сбилась;
  - без галочки: срабатывает на следующей доле, как у нас.
- Слотов сэмплера 16, вместе с OSC — 20. Есть переключатель Sampler / OSC sampler.
- SEQUENCE LOAD: панель секвенсора перетаскивают на деку, трек называется «PATTERN *(*)». Можно запускать по кругу (Preferences > Controller > Sampler > Sequence Load).
- SEQ. CALL: повторный клик по тому же пэду играет с начала, Shift+клик — пауза.
- CAPTURE: петлю или диапазон слайсера перетаскивают в слот. Слайсер раскладывается на 8 слотов половины сэмплера. Файлы ложатся в [Sampler] > [Capture].

**Дека (стр. 124–126, 150–165). Не сделано:**
- **Шаг [+]/[-] темпа зависит от диапазона:** 0,02 % на ±6, 0,04 % на ±10 и ±16, 0,5 % на WIDE. У нас шаг 0,1 BPM. Нужно сверить с живым rekordbox.
- Двойной клик по проценту на плато сбрасывает темпо (tempo reset). При −100 % воспроизведение стоит.
- SYNC RATE в панели трека: [x 1] → [x 2] → [x 1/2]. x2 пропускается, если темп уйдёт за +100 %. На мастер-деке не показывается.
- BEAT JUMP: FINE (5 мс), 1/8, 1/4, 1/2, затем 1…128 долей. У нас только 1…128.
- KEY SHIFT: значения −12…+12, а также KEY SYNC, SEMITONE UP/DOWN и KEY RESET на пэдах.
- MEMORY CUE: до 10 точек на трек. Цвет метки, комментарий правым кликом, петля становится активной (красной).
- HOT CUE: до 16 на трек. Правый клик открывает комментарий и цвет. Клик во время петли сохраняет HOT CUE LOOP.
- Cue Point Sampler: удерживать CUE — играет, отпустить — возврат на точку cue.
- Track Type (правый клик по треку): Oneshot Sample / Loop Sample / Normal Track; образец задаёт режим слота, в который его загрузили.
- Конвертация Memory Cue в Hot Cue: правый клик по треку.
- Analysis Lock: замок в панели GRID EDIT.

**MIX POINT LINK (стр. 217–221, 237).** Подтверждено руководством то, что уже сделано. Остальное сделано 2026-12-25, несколько связок сразу — 2026-12-28.

Цепочки: rekordbox (`MixPointLinkComp`) хранит состояние (связано / точки стоят / пусто) для каждой пары «дека
MIX OUT → дека MIX IN», поэтому дека может быть концом одной связки и началом следующей. MIX OUT ставится на
играющей деке или на той, что запустит связка, и после её точки MIX IN («Set MIX POINT (MIX OUT) after MIX
POINT (MIX IN)»); если связка снята, снимается и та, что шла от её деки MIX IN. У нас то же (`perform/mpl.rs`).
Отличия и догадки: точки пройденной связки у нас убираются обе; что именно показывает панель инструментов при
нескольких связках и какую деку выбирают кнопки контроллера, с живым rekordbox не сверено.

**EQ / ISOLATOR (стр. 235).** По классам `Equalizer`, `EqualizerNXS2`, `Isolator`; по умолчанию EQ и DJM-900NXS2:
- EQ: −26,4…+6 дБ, около середины полка ровно 0. DJM-900NXS — три широких «колокола» на 70 Гц, 1 кГц и 13 кГц (Q у середины 0,08 / 0,11 / 0,08 и растёт вместе с отклонением). DJM-900NXS2 — полки 250 Гц (LOW) и 2,2 кГц (HIGH) и тот же колокол на 1 кГц.
- ISOLATOR: разделение на 284 Гц и 4649 Гц (Линквиц–Райли 4-го порядка), слева тишина, справа +6 дБ.
- У нас ход ручек задан формулами и 17 точками, а не таблицей на 256 значений. Выключенная полоса (надпись HIGH / MID / LOW, kill контроллера) — это ручка до упора влево, то есть в режиме EQ −26 дБ. Как она звучит в rekordbox, на слух не сверено.
- DUAL PLAYER в EXPORT всегда с изолятором: там полосы только выключаются.

**STEMS (rekordbox 7).** Найдено по именам классов в программе, сверено с окном на экране:
- STEM ISO: ручка 0…1, середина 0,5. Громкость берётся из таблицы на 256 значений: слева тишина, около середины «полка» ровно 1, справа +6 дБ. Наша формула (`iso_gain`) отличается от таблицы не больше чем на 0,01.
- Кнопка STEM только меняет ручки местами: EQ и громкости частей действуют независимо от неё. В середину ручки STEM ISO возвращаются при включении и выключении самой функции STEMS.
- «Takeover when switching to EQ/STEM ISO» выключен по умолчанию: ручка контроллера сразу ставит своё значение.
- Выключенная часть в ряду ACTIVE STEM: серая надпись без рамки.
- Пэды STEMS (`StemsPadView`): цветной квадрат и имя слева; часть, которая звучит, — голубая надпись и рамка. Первые четыре пэда — части, вторые четыре — STEM FX. При 3 Stems пэд BASS недоступен.
- STEM FX: четыре кнопки общие для всех дек, при запуске включены. Эффекты (BEAT FX, CFX, PAD FX, MERGE FX) идут только на выбранные части. Пока работает Release FX (MERGE FX) или ACTIVE CENSOR, rekordbox включает все четыре, потом возвращает выбор. У нас так сделано только для ACTIVE CENSOR.
- Место STEM FX: справа поверх рядов FX и CFX, 2×2, при 3 Stems столбик из трёх. Ряды при этом сужаются: каждый блок FX 605 единиц вместо 692 (в окне шириной 1383), AUTO / TAP 32 вместо 97, CFX сдвинут вправо.
- STEM Waveform Display: меняется только большая волна, по MUTE, а не по STEM ISO. Обзор остаётся от целого трека.
- «ACTIVE STEM/STEM ISO/STEM FX Layout» (`ExtensionLayout`): Auto (по умолчанию), Custom или Do not display. Custom — шесть
  раскладок: 1 и 2 названы по порядку (DRUMS-VOCAL-INST-BASS, DRUMS-BASS-INST-VOCAL; при 3 Stems без BASS), 3–6 —
  CUSTOM1–4; по умолчанию 5 (CUSTOM3). Auto — раскладка 1 с DDJ-FLX10 и PLX-CRSS12, иначе 5. У каждой свой порядок
  ACTIVE STEM, STEM FX и ручек STEM ISO: таблица в `app/src/stems/layout.rs`. Пэды STEMS идут в порядке ACTIVE STEM (и
  FX-пэды тоже), при 3 Stems неработающий BASS — четвёртый. Ручки HIGH / MID / LOW контроллера в режиме STEM ISO
  действуют по местам на экране. Do not display прячет ряд, STEM и STEM FX; пэды остаются в порядке Auto.

**GROOVE CIRCUIT (rekordbox 7).** По руководству (стр. 210–215) и размерам `GrooveCircuitView`, `DrumSwapSlot`. С живым окном не сверено: в rekordbox функция была выключена.
- Панель под каждой декой, около 52 единиц высотой. Верхний ряд: A, B и четыре слота. Нижний: SINGLE, MULTI, GAIN, папка, дискета, DRUM RELEASE FX.
- SINGLE сам выключает DRUMS в ACTIVE STEM и возвращает, только если выключил сам. Включить DRUMS рукой во время петли значит остановить петлю.
- Пока держат DRUM RELEASE FX, в STEM FX включены только DRUMS, потом выбор возвращается.
- Решено у нас без подтверждения: петля начинается со следующей доли; половинный или двойной темп, если он ближе; Lock сначала выключен; после захвата рамка гаснет; одновременно активен захват только одной деки.
- Функции контроллера (класс `GrooveCircuit`): слоты 1–4 показанного банка; пока идёт DRUM CAPTURE, нажатие записывает в слот. DRUM ROLL (1/16–8) и DRUM TRANS (1/16–16) — эффекты ROLL и TRANS из PAD FX с уровнем 50 %, пока держат; из нескольких удержанных работает последний, после него предыдущий. DRUM RELEASE FX их гасит. Огонь слота: играет — горит, идёт CAPTURE — мигает (500 мс).
- На DDJ-GRV6: пэды 1–4 — слоты, 5–8 — DRUM ROLL 1/8, 1/4, 1/2, 1; с SHIFT — банк A, банк B, SINGLE, MULTI и DRUM TRANS 1/8, 1/4, 1/2, 1.
- Не выяснено: предел ручек GAIN (у нас +9 дБ); что именно делает DRUM RELEASE FX с петлёй SINGLE после отпускания.

**MERGE FX (rekordbox 7).** По руководству (стр. 185–187), `MFXUnitPanel` и логике программы. С работающим MERGE FX в rekordbox не сверено.
- Пресеты, в порядке BUILD FX / BUILD SAMPLE / RELEASE FX / DROP SAMPLE:
  - SNARE RISER: FILTER ECHO, REPEAT SNARE9, IMPACT SNARE, –;
  - ROLL RISER: ROLL, MOBIUS UP SAW, BOOM DOWN LIFTER1, –;
  - JET RISER: JET ECHO, NOISE, VINYL BRAKE ECHO, NEEDLE SCRATCH NOISE;
  - SPACE RISER: SPACE UP, MOBIUS LFO UP SAW, UP ECHO OUT, –;
  - FILTER DROP: FILTER ECHO, NOISE, ECHO OUT, –;
  - SPACE DROP: SPACE DOWN, –, VINYL BRAKE ECHO, –;
  - ZIP DROP: ZIP DOWN, MOBIUS DOWN SAW, IMPACT KICK, –;
  - ECHO DROP: BRAKE DOWN ECHO, –, VINYL BRAKE ECHO, REWIND.
- MERGE FX1–4 сначала: SNARE RISER, SPACE RISER, SPACE DROP, ECHO DROP.
- DROP SAMPLE звучит после отпускания через 2 доли у эхо и реверберации, через 1000 мс у VINYL BRAKE ECHO, у остальных через 720–3600 мс (таблица в `merge.rs`).
- Ручка: в центре 0, в каждую сторону 0–100 %. REPEAT бьёт 1, 2, 4 или 8 раз на долю: до 25, 50, 75 % и выше. При отпускании ручка возвращается в центр.
- RELEASE FX идёт и на деку, и на звук BUILD. Когда звук затих, дека останавливается (если так настроено) или возвращается её обычный звук. Hot cue во время отпускания отменяет DROP SAMPLE и остановку.
- Панель: полоса 30 единиц, MFX1 с левого края, MFX2 с середины. Кнопки дек 18×18 на x = 64 и 84, кнопка MERGE FX 86×18 на x = 120, ручка 24×24 на x = 224.
- Решено у нас без подтверждения: звучание самих эффектов и всех сэмплов своё; остановка деки сначала выключена; из слота сэмплера берётся не больше минуты.

**Automix (rekordbox 7).** По руководству (стр. 166) и логике программы. С работающим Automix в rekordbox не сверено.
- Играют только деки 1 и 2, они назначены на стороны A и B. Назначения и SYNC потом возвращаются. Кривая кроссфейдера на это время линейная.
- Сведение начинается с последней фразы, без фраз — за 30 с до конца. Следующий трек стартует с первой фразы, без фраз — с точки CUE.
- Длина: 16 долей при одном жанре, 8 при разных, в темпе уходящего трека, если темпы отличаются не больше чем на 8 %, иначе в 120 BPM. Если темп, жанр или фразы одного из треков неизвестны, то 16 долей в 120 BPM. Не длиннее последней фразы и 24 с.
- Master Tempo включён. BEAT SYNC — только при темпах в пределах 8 %. После сведения темп плавно возвращается к своему: 400 долей на каждые 100 % разницы, не дольше 16 с.
- Настройки по умолчанию: Repeat включён, Random и удаление сыгранных выключены, ручной старт — при загрузке трека на свободную деку.
- Решено у нас без подтверждения: трек из одной фразы считается треком без фраз; один трек в списке только раз; двойной щелчок по умолчанию не загружает; при остановке во время сведения остаётся входящий трек.

**BEAT FX, single mode (rekordbox 7).** По руководству (стр. 136, 176–179), `RbxSingleFxUnitPanel`, `FxBeatParameter` и файлу настроек `FxUnitSettings7.xml`. С работающим single mode в rekordbox не сверено.
- Эффекты по порядку списка: ручка 1; ручка 2; кнопки. ↔ — ручка работает от центра в обе стороны.
  - DELAY: SWING ↔; LR RATIO ↔; LOW CUT, HI CUT
  - ECHO: FEEDBACK; FILTER ↔; REV, FREEZE
  - SPIRAL: FEEDBACK; PITCH ↔; LOW CUT, HI CUT
  - REVERB: ROOM SIZE; DECAY; LOW CUT, HI CUT
  - REV DELAY: SWING ↔; LR RATIO ↔; LOW CUT, HI CUT
  - MT DELAY: SWING ↔; TAP NUM; LOW CUT, HI CUT
  - PITCH ECHO: FEEDBACK; PITCH ↔; REV, FREEZE
  - TRANS: DUTY; SWING ↔; LOW CUT, HI CUT
  - PAN: LFO AMP; LFO; LOW CUT, HI CUT
  - FILTER: RESONANCE; LFO AMP; TONE, PHASE
  - FLANGER: FEEDBACK; LFO AMP; TONE, PHASE
  - PHASER: FEEDBACK; STAGE ↔; TONE, PHASE
  - SLIP ROLL: DUTY; SWING ↔; LOW CUT, HI CUT
  - ROLL: DUTY; SWING ↔; LOW CUT, HI CUT
  - REV ROLL: DUTY; SWING ↔; LOW CUT, HI CUT
  - ROBOT: PITCH ↔; MOD; LOW CUT, HI CUT
  - PITCH: PITCH ↔; –; LOW CUT, HI CUT
  - ENIGMA JET: FEEDBACK; MOD ↔; REV, FREEZE
  - MOBIUS SAW: ECHO LEVEL; MOD ↔; REV, FREEZE
  - MOBIUS TRI: ECHO LEVEL; MOD ↔; REV, FREEZE
  - LOW CUT ECHO: FEEDBACK; SWING ↔; REV, FREEZE
  - PING PONG: FEEDBACK; FILTER ↔; REV, FREEZE
  - HELIX: TIME ↔; SPEED ↔; LOW CUT, HI CUT
  - VINYL BRAKE: REPEAT; ECHO ↔; ON, BPF
  - STRETCH: LOW / HI CUT ↔; –; REPITCH, BPF
  - BPF ECHO: ECHO MIX; MOD; REV, FREEZE
  - NOISE: VOL; MOD; CRUSH, FREEZE
  - SPIRAL UP: ECHO MIX; PITCH; LOW CUT, HI CUT
  - REVERB UP: TIME; HPF; LOW CUT, HI CUT
  - HPF ECHO: ECHO MIX; MOD; REV, FREEZE
  - LPF ECHO: ECHO MIX; MOD; REV, FREEZE
  - CRUSH ECHO: ECHO MIX; MOD; REV, FREEZE
  - SPIRAL DOWN: ECHO MIX; PITCH; LOW CUT, HI CUT
  - REVERB DOWN: TIME; LPF; LOW CUT, HI CUT
- Ряды ‹ ›:
  - эхо (DELAY, ECHO, SPIRAL, REV DELAY, MT DELAY, PITCH ECHO, LOW CUT ECHO, PING PONG): 1/16, 1/8, 1/4, 1/2, 3/4, 1, 2, 4, 8, 16, сначала 1; повтор не длиннее 4000 мс;
  - TRANS, PAN, роллы, HELIX, VINYL BRAKE, STRETCH: то же без 3/4; сначала 1, у STRETCH 2, у VINYL BRAKE 4;
  - FILTER, FLANGER, PHASER: от 1/16 до 64 без 3/4, сначала 4;
  - ENIGMA JET, MOBIUS SAW, MOBIUS TRI: от −64 до 64 (минус — вниз), сначала 4;
  - REVERB: 1, 10, 25, 50, 75, 90, 100 %, сначала 50; ROBOT и PITCH: −50, −37, −25, 0, 26, 50, 100 %, сначала 0 и −50;
  - у остальных такта нет, ‹ › не работают.
- Такт запоминается для каждого эффекта, S — положение ручек параметров (не LEVEL/DEPTH и не кнопок). Сначала включён режим •••.
- Панель шириной 283 от края эффектов: поле эффекта x 6–76, список за ним, S у правого края; нижний ряд: LEVEL/DEPTH x 20, ‹ 41, такт 63, › 86; подписи параметров x 92 и 180, под ними ручка и кнопка.
- Решено у нас без подтверждения: звучание всех эффектов своё; при смене режима эффекты блока выключаются; первый круг роллов и HELIX звучит как сам трек; колебания TRANS, PAN и фильтров идут от включения, а не от сетки; FREEZE, нажатый заранее, сначала записывает один повтор; в single место FX1-1 контроллера — сам эффект, FX1-2 и FX1-3 — его параметры.

**Ableton Link (rekordbox 7).** По руководству (стр. 148–149, 238) и логике программы. С работающим Link в rekordbox не сверено.
- Кнопка LINK: «LINK», «1 LINK», «N LINKS», «99+ LINKS»; снизу полоса 2 точки, синяя слева по позиции в такте из 4 долей. Правая кнопка: «Show / Hide Ableton Link subscreen», только при включённом Link.
- Окно 200×180: число участников, BPM (две цифры после точки, 20–999), полоса доли, TAP, + и − (к ближайшей десятой; при удержании через 500 мс, потом каждые 50 мс).
- Настройки (Controller › Others), обе сначала выключены: «Enable Start Stop Sync.» и «Show the Ableton Link subscreen when Ableton Link is enabled.»
- Link — всегда мастер: кнопка SYNC деки и BPM SYNC сэмплера называются LINK, MASTER скрыт. Темп деки на LINK, изменённый на экране, меняет темп всех; слайдер контроллера и сброс темпа не работают.
- Start Stop Sync: PLAY любой деки на LINK или секвенсора запускает и останавливает все остальные и сессию; прослушивание с CUE не считается.
- С Automix, MIX POINT LINK и выходом из PERFORMANCE не сочетается: вопрос или отказ.
- Клавиши: команды cb00 (вкл/выкл), cb01 (TAP), cb02 (+), cb03 (−). MIDI: AbletonLinkTapBpm, AbletonLinkBpmUp, AbletonLinkBpmDown, AbletonLinkBpmUpDown.
- Решено у нас без подтверждения: TAP считает по 4–8 ударам; перетаскивание BPM — 0,1 на 3 точки; шаг ручки контроллера 0,1; конец трека не останавливает сессию.
