# Контроллер: как rekordbox 7 связывает DDJ-RB с интерфейсом

Источник: rekordbox 7.3.0.0379 (macOS), его таблица `Contents/Resources/MidiMappings/DDJ-RB.midi.csv`
и имена исходных файлов в бинарнике. Всё описано своими словами, код rekordbox не переносится.

## Как устроено

- **Таблица.** Для каждого контроллера rekordbox поставляет CSV: имя действия, его вход (статус + номер
  ноты/CC), каналы дек, выход (светодиод) и опции (`Fast`, `Priority=N`, `Blink=600`, `RO`).
  - Имя действия вида `LoopIn+Shift`, `Browse+Press`, `LoopIn+LongPress` — это и есть логика
    «контроллер → интерфейс». Длинное нажатие и двойной клик различает сам rekordbox, а не контроллер.
  - `RO` у строки значит, что её нельзя переназначить в MIDI LEARN.
- **Пользовательские правки** лежат в `~/Library/Application Support/Pioneer/rekordbox6/MidiMappings/`.
  Файл из одной строки-заголовка (`@file,1,DDJ-RB`) значит, что правок нет.
- **Джоги в таблице закомментированы:** `JogScratch` B022, `JogPitchBend` B023, `JogSearch` B01F (с SHIFT),
  `JogTouch` 9036 / 9067, `WheelPitchBend` B021, `WheelSearch` B026. Их обрабатывает код
  (`ControllerJog.cpp`, `BackSpinCore.cpp`, `ControllerVinylSpeedAdjust.cpp`, `ScratchJudgement.cpp`),
  символов функций в бинарнике нет.

## Джог (по настройкам и поведению)

- `VirtualDeckRpm = 33`: один оборот джога = 1,8 с трека.
- Vinyl Speed Adjust: `BrakeValue` (TOUCH/BRAKE) и `StartValue` (RELEASE/START), по умолчанию 0 = почти сразу.
- Бэкспин естественный, потому что отпущенное колесо крутится само и шлёт тики боковины (B021),
  а трек идёт за ним. При спине вперёд трек идёт за колесом до скорости деки и играет дальше.
- `BackSpinLengthSetting` (BB45) — настройка длины бэкспина в утилитах самого контроллера.

## Действия DDJ-RB

| Действие | Вход | Что делает |
|---|---|---|
| Browse | B640 | выбор трека / папки |
| Browse+Shift | B664 | масштаб волны |
| Browse+Press | 9641 | вперёд (открыть папку) |
| Browse+Press+Shift | 9642 | назад (закрыть папку) |
| Load (дека 1 / 2) | 9646 / 9647 | загрузка; двойное нажатие = Instant Double |
| Load1+Shift / Load2+Shift | 9658 / 9659 | сортировка по BPM / по артисту |
| PlayPause, +Shift | 900B, 9047 | play/pause |
| Cue / Cue+Shift | 900C / 9048 | CUE / в начало трека |
| TempoSlider, +Shift | B000, B005 | темп (14 бит) |
| Sync / Sync+Shift | 9058 / 905C | SYNC (мигает 600 мс) / MASTER |
| LoopIn / +Shift / долгое нажатие | 9010 / 904C / 9045 | LOOP IN / RE-TRIGGER / 4-битная петля |
| LoopOut / +Shift | 9011 / 904D | LOOP OUT / RELOOP-EXIT |
| Shift | 903F, 913F | SHIFT деки 1, 2 |
| ChannelFaderStartPlay / Cue | 9066 / 9052 | fader start |
| Gain, EQ High/Mid/Low | B004, B007, B00B, B00F | 14 бит |
| HeadphoneCue / +Shift | 9054 / 9068 | CUE в наушники / TAP BPM |
| MasterCue / +Shift | 965B / 9678 | CUE мастера / переключение панелей |
| MasterLevel, HeadphonesVolume | B608, B60D | только аппаратно |
| FX1-1, +Shift | B402, B412 | глубина эффекта |
| FX1-1On / +Shift | 9447 / 9463 | вкл. / выбор эффекта |
| FX1BeatDown / +Shift | 944A / 9466 | бит − / AUTO BEAT |
| FX1BeatUp / +Shift | 944B / 946B | бит + / TAP |
| FX2 — то же | B502…956B | |
| CFX CH1 / CH2 | B617 / B618 | ручка COLOR FX |
| Индикатор уровня канала | выход B002 | |

### Пэды (каналы 7 / 8 = деки 1 / 2; режим переключается ответом программы, см. ниже)

| Ноты | Режим | С SHIFT (+8) |
|---|---|---|
| 0x00–07 | HOT CUE | удалить HOT CUE |
| 0x10–17 | PAD FX1, слот 1–8, пока нажат | то же |
| 0x20–27 | SLICER 1–8 | — |
| 0x30–37 | SAMPLER слот 1–8 play | stop |
| 0x40–47 | BEAT JUMP: REV1 FWD1 REV2 FWD2 REV3 FWD3 REV4 FWD4 | то же |
| 0x50–57 | PAD FX2, слот 1–8, пока нажат | то же |
| 0x60–67 | SLICER LOOP | 0x6C / 0x6D: сдвиг слайсера влево / вправо |
| 0x70–77 | SEQUENCE CALL слот 1–8 play | stop |

Кнопки режимов — 901B, 9069, 901E, 906B, 9020, 906D, 9022, 906F. **Режим переключает не сам
контроллер:** он шлёт нажатие и ждёт, пока программа вернёт ему то же сообщение (9n nn 7F), и только
тогда зажигает кнопку и меняет ноты пэдов (`MidiMapDDJRB::getMidiInputData`). Те же кнопки переключают
режим пэдов на экране (`UiPlayer::deviceMode` → `PlayerComponent::setPadMode`), GRID EDIT при этом
уступает место пэдам; SAMPLER (9022) режим на экране не меняет. Обратной связи нет: режим,
выбранный на экране (например, STEMS), на пэды контроллера не действует. У нас то же:
`[ChannelN],rekordcraft_pad_mode`.

## Маппинг rekordcraft

Маппинг DDJ-RB (`assets/controllers/Pioneer-DDJ-RB.midi.xml` + `Pioneer-DDJ-RB-scripts.js`) основан на
DDJ-SB2 и приведён к этой таблице:

- **Пэды.** HOT CUE и SAMPLER — все 8 пэдов, как в таблице rekordbox: хот-кью A–H (SHIFT удаляет) и слоты сэмплера 1–8 (SHIFT останавливает), подсветка на своих пэдах. У SB2 пэдов 4, и хот-кью 5–8 были на SHIFT-группе — у DDJ-RB по ней ничего не горело и не нажималось. BEAT JUMP: назад / вперёд на 1, 2, 4, 8 битов (то, что
  REV1…REV4 — это 1, 2, 4, 8, не проверено). Режимы PAD FX1/2, SLICER, SLICER LOOP и SEQUENCE CALL
  отключены: этих функций в rekordcraft нет, а пэды SB2 там вызывали петли, low kill и загрузку трека.
  Светодиоды петель SB2 на этих пэдах тоже не горят.
- **LOOP IN:** удержание — 4-битная петля, SHIFT — RE-TRIGGER (`loop_in_goto`).
- **FX** (по инструкции DDJ-RB и `MidiMappings/DDJ-RB.midi.csv` rekordbox): FX ON — вкл. / выкл.
  эффекта слота 1 (светодиод показывает `enabled`), SHIFT + FX ON — следующий эффект (`next_effect`).
  BEAT ◀ / ▶ — `beats_down` / `beats_up`: бит, а у эффектов без бита их собственная настройка в % (шаг 10 %, `Manifest::pct_param`: у Reverb — Decay, у Filter — резонанс), не глубина.
  LEVEL/DEPTH (B402 / B412) — глубина эффекта слота 1 (`meta`), как «FX1-1 Effect Depth» rekordbox.
  SHIFT + BEAT ◀ — BPM auto mode, SHIFT + BEAT ▶ — BPM tap mode: `[EffectRack1_EffectUnitN]
  rekordcraft_tap_bpm` (0 — темп деки, иначе темп тапов), те же режимы у кнопок AUTO / TAP на
  экране. В SB2 короткое нажатие FX только выбирало эффект.
- **LOAD:** двойное нажатие — INSTANT DOUBLES (`CloneFromDeck`), SHIFT + LOAD — сортировка
  (`[Library] sort_column_toggle`: 15 BPM, 1 артист).
- **Не сделано:** MASTER CUE и переключение панелей, fader start.

## Петли в rekordbox (наблюдение в интерфейсе, 2026-12-09)

- AU: клик по размеру ставит петлю этого размера от ближайшего бита, второй клик выходит; `<` `>` во время петли меняют её длину, без петли только размер.
- MA: IN ставит начало петли и cue point, старая петля пропадает; OUT замыкает петлю.
- IN или OUT во время петли: точку двигает джог (CDJ), повторное нажатие заканчивает подстройку.
- RELOOP всегда прыгает на начало петли, откуда бы ни играл трек.
- Переход по треку за пределы петли выключает её, а маркеры остаются для RELOOP.
- CUE во время петли: стоп на cue point, петля остаётся.
- Шаг подстройки джогом (2 мс на тик) подобран, не взят из rekordbox.

## Петли в коде rekordbox (DjPlayer/Unit/Cue)

Функции найдены по строкам `__func__` для логов (`doReloop`, `doLoop`, `doExitLoop`, `doAdjustLoopPoint`,
`doAutoBeatLoop`, `exitAutoBeatLoop`…) в `CueBehavior.cpp` и `QuantizedCueBehavior.cpp`, адрес по ADRP+ADD,
начало по LC_FUNCTION_STARTS, декомпиляция в Ghidra headless без общего анализа.

- RELOOP = петля из сохранённых IN/OUT с переходом на IN; с квантайзом переход ждёт бита.
- EXIT снимает только переход в конце петли (и авто-бит-петлю); IN/OUT остаются для RELOOP.
- Кнопки вызывают эти функции через виртуальные таблицы и очередь сообщений, поэтому связь
  «кнопка → функция» статически не прослеживается; она взята из наблюдений в интерфейсе (выше).
- На DDJ-RB (проверено в rekordbox 6, где контроллер ещё поддерживается): повторное LOOP OUT во время петли
  выходит из неё; SHIFT + LOOP OUT — RELOOP/EXIT. LOOP IN во время петли у rekordcraft включает подстройку
  начала джогом (не сверено с rekordbox 6).
