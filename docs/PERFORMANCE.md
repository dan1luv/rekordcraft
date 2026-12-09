# Режим Performance: план

Цель: играть сеты прямо в rekordcraft. Деки, микшер, эффекты, сэмплер и поддержка
**всех контроллеров, которые поддерживает Mixxx**, через его же маппинги (XML + JS) без
переделки. Внешне похоже на Performance в rekordbox, внутри устроено как Mixxx.

С версии 0.9 проект под GPL-3.0-or-later. Это позволяет:
- брать из Mixxx (GPL-2.0-or-later) маппинги контроллеров и при необходимости код, например DSP эффектов;
- подключать GPL-библиотеки, например Rubber Band.

GPL-3.0, а не 2.0, нужен потому, что мы уже линкуем OpenSSL 3 (Apache-2.0) через SQLCipher.
Apache-2.0 совместим с GPLv3, но не с GPLv2.

## Главная идея: контролы с именами Mixxx

Всё состояние плеера живёт в одном реестре контролов, и названия у них ровно как в Mixxx:
`[Channel1],play`, `[Master],crossfader`, `[EffectRack1_EffectUnit1],mix`, `[Sampler3],start_play`.

Реестр читают и пишут:
- **аудиодвижок**: исполняет и публикует положение, VU и beat_active;
- **интерфейс** egui;
- **контроллерный движок**: маппинги Mixxx работают с этими именами напрямую.

Поэтому маппинг из Mixxx заработает, как только реализованы контролы, которые он трогает.
Проверить это можно автоматически (см. этап 5).

Реестр:
- значение `f64` в атомике;
- «параметр» 0..1 и обратное преобразование, как в Mixxx: линейное, логарифмическое для громкости и EQ, тумблер;
- подписки на изменения;
- алиасы старых имён (`[Master]` ↔ `[Main]`, `[Channel1],filterLow` → EQ-рэк и т.п.).

## Архитектура

```
crates/core      библиотека, анализ, экспорт (как сейчас)
crates/engine    НОВЫЙ: аудиодвижок + реестр контролов, без GUI
crates/control   НОВЫЙ: контроллеры (MIDI/HID/bulk), маппинги Mixxx, JS-движок
crates/app       egui: режимы Export и Performance
```

- **Аудио.** Один поток cpal на всё приложение вместо отдельного потока на каждый `Player`.
  - Выходы: Master и Headphones (cue). Это два стерео-канала одного многоканального
    устройства или два устройства. Booth добавим позже.
  - Связь с GUI и контроллерами без блокировок: очередь команд (`rtrb`) и атомики.
  - В аудиоколбэке нет аллокаций и мьютексов. Сейчас там `Mutex` + `try_lock`, на живом сете это
    даст выпадения звука.
- **Деки.** 4 деки, превью-дека и сэмплеры (до 64; это деки без своего интерфейса).
  - Трек декодируется в память фоном, как сейчас. Позже декодирование станет потоковым,
    чтобы длинные миксы не занимали гигабайты.
- **Темп и тональность.**
  - Без keylock меняем скорость ресемплером; линейную интерполяцию заменим на кубическую или sinc.
  - С keylock растягиваем время: сначала `signalsmith-stretch` (MIT, Rust-обвязка), затем Rubber Band
    как вариант «качество» (теперь разрешено лицензией).
- **Контроллеры.** Отдельный поток со своим циклом событий: MIDI (`midir`), HID (`hidapi`),
  USB bulk (`rusb`), таймеры скриптов, подписки `makeConnection`.
- **JS.** `rquickjs` (QuickJS, ES2023). Mixxx использует QJSEngine (ES7+), так что
  синтаксис маппингов поддерживается. Каждый контроллер получает свой контекст.

## Этапы

Каждый этап заканчивается рабочей сборкой и релизом.

### 0. Лицензия (сделано в рабочей копии)
- LICENSE → GPL-3.0; `license = "GPL-3.0-or-later"`; README.
- Старый текст MIT сохранён в `docs/LICENSE-MIT-0.8.txt`.
- Код Георгия (irbgeo) был под MIT. Его можно включать в GPL-проект, если сохранить уведомление MIT,
  что и сделано. Тем не менее стоит предупредить Георгия о переходе.

### 1. Движок и две деки (основа сделана)
- Сделано: `crates/engine` (реестр с формулами Mixxx, один аудиопоток без блокировок, 4 деки + превью + 16 сэмплеров,
  кроссфейдер Mixxx, мастер gain/balance, VU, cue CDJ, темп, лупы, beatloop/beatjump по сетке, quantize);
  `audio::Player` приложения работает поверх движка. Keylock сделан на этапе 3.
- `crates/engine`: реестр контролов, один аудиопоток, микшер-шина.
- Деки 1–4:
  - `play`, `cue_default` (режимы CDJ / Pioneer / Mixxx), `playposition`, `rate`,
    `rateRange`, `rate_dir`, `track_loaded`, `duration`;
  - `beat_active`, `bpm`, `file_bpm`, `keylock`.
- Сетка, сигналы и hot cue берутся из анализа rekordcraft (`analysis.rs`, библиотека).
- Текущий `audio::Player` переезжает на движок. Export-режим и превью в браузере работают как раньше.
- Готово, когда: 2 деки играют одновременно без щелчков при буфере 256 кадров
  (нагрузку меряем существующим счётчиком `load`).

### 2. Микшер и наушники (движок сделан)
- Сделано в движке:
  - трёхполосный изолятор LR4 (246 / 2484 Гц) со шкалой ручек Mixxx, kill;
  - старые имена `filterLow` / `filterLowKill`;
  - фильтр `super1` (ФНЧ↔ФВЧ, шкала Mixxx);
  - PFL до фейдера, `headMix`, `headSplit`, `headGain`;
  - выбор пар выходов для мастера и наушников (Preferences › Audio › Outputs);
  - лимитер мастера.
- Нагрузка: 21 канал с EQ, фильтром и PFL — 2.1% реального времени при буфере 256.
- Осталось: ручки EQ, фильтра и PFL в интерфейсе (этап 4); booth-выход.
- Каналы:
  - `pregain`, `volume`;
  - трёхполосный EQ (изолятор Linkwitz–Riley 4-го порядка, контролы `[EqualizerRack1_[ChannelN]_Effect1],parameter1..3`
    и `button_parameter1..3` для kill);
  - фильтр (`[QuickEffectRack1_[ChannelN]],super1`);
  - `pfl`, `orientation`, VU (`vu_meter`, `peak_indicator`).
- Мастер: `crossfader` с кривыми (`xFaderCurve`, `xFaderMode`), `gain`, `balance`, лимитер.
- Наушники: `headMix`, `headSplit`, `headGain`.
- Настройки: выбор устройств и каналов Master/Headphones.

### 3. Возможности деки (движок сделан)
- Сделано в движке (`crates/engine/src/perform.rs`):
  - hot cue 1–36: `hotcue_N_activate` / `_activate_preview` / `_set` / `_clear` / `_goto` /
    `_gotoandplay` / `_gotoandstop` / `_position` / `_endposition` / `_enabled` (`_status`) / `_color` / `_type`.
    На остановленной деке играет, пока кнопка нажата, и возвращается при отпускании, как на CDJ.
    При активном лупе сохраняется сохранённый луп;
  - связь с библиотекой в обе стороны: метки трека публикуются в контролы. Метки, которые поставил
    или стёр контроллер, и перенос cue записываются в библиотеку, а значит, попадают в экспорт;
  - sync как в Mixxx: лидер явный (`sync_leader`) или выбранный автоматически, темп ×½ / ×1 / ×2.
    Фаза выравнивается при включении и при старте, потом держится поправкой скорости до ±3 %.
    Есть `sync_mode`, однократные `beatsync` / `beatsync_tempo` / `beatsync_phase` и старое имя `sync_master`;
  - скретч и jog: `scratch2` / `scratch2_enable`, `jog` (сглаженный, как в Mixxx), `wheel`.
    Остановленная дека двигается рукой, неподвижный «диск» молчит;
  - slip (`slip_enabled`): после лупа, скретча или реверса воспроизведение встаёт туда,
    где был бы трек. Также `beatlooproll_X_activate`, `beatlooproll_activate`, `reverseroll`, `play_stutter`,
    `loop_move`, `beat_distance`;
  - keylock на `signalsmith-stretch` (MIT, C++) и `pitch_adjust` (сдвиг тональности в полутонах).
    Для Windows libstdc++ линкуется статически, .exe по-прежнему без лишних DLL.
- Нагрузка: 21 канал плюс keylock на 4 деках — 3.8 % реального времени при буфере 256.
- Осталось: тормоз и раскрутка (это функции JS API `engine.brake` / `engine.spinback`, этап 5)
  и сглаживание `engine.scratchTick` (alpha-beta фильтр, этап 5). Ещё не сделаны `key` (определение тональности)
  и цвета hot cue из библиотеки: в `anlz` цвет пока не читается.
- Hot cue 1–36:
  - `hotcue_N_activate`, `_clear`, `_gotoandplay`, `_set`, `_enabled`, `_color`;
  - сохраняются в библиотеку, то есть потом попадают в экспорт на флешку.
- Лупы:
  - `loop_in`, `loop_out`, `reloop_toggle`, `loop_halve`, `loop_double`;
  - `beatloop_X_toggle`, `beatloop_size`, `beatlooproll_X_activate`;
  - `beatjump_X_forward` и `_backward`, `loop_move`.
- Sync:
  - `sync_enabled`, `sync_leader`, `beatsync`, `beatsync_phase`;
  - лидер выбирается как в Mixxx: явный или по умолчанию.
- Скретч и jog: `engine.scratchEnable/Tick/Disable` (alpha-beta фильтр), `jog`, `wheel`.
- Прочее: `slip_enabled`, `reverse`, `reverseroll`, тормоз, раскрутка, `quantize`, `key`, `pitch_adjust`.

### 4. Интерфейс Performance (основа сделана)
- Сделано (`crates/app/src/perform.rs`):
  - переключатель EXPORT / PERFORMANCE в верхней строке. У режимов свои деки:
    при переключении деки уходящего режима выгружаются, а треки нового загружаются снова;
  - раскладки 2 DECK и 4 DECK (деки 1 и 3 слева, 2 и 4 справа). Сверху увеличенные волны всех дек
    с общим зумом;
  - дека: название, BPM, сдвиг темпа, тональность, время, обзор с перемоткой, CUE, PLAY,
    SYNC / LEADER / KEY / SLIP / Q, диапазон темпа, 8 пэдов hot cue (банки A–H / I–P,
    Shift-клик или правый клик стирает), IN / OUT / RELOOP, ½ / ×2, авто-луп, beat jump с размером,
    слайдер темпа;
  - микшер: TRIM, HI / MID / LOW, FILTER, CUE (PFL), сторона кроссфейдера, VU и фейдер на канал;
    кроссфейдер, MASTER, CUE/MST, PHONES, индикатор мастера;
  - всё рисуется прямо из контролов движка, поэтому экран, клавиатура и контроллер показывают одно и то же;
  - загрузка двойным кликом в выбранную деку, перетаскиванием на деку, из меню Load (Deck 1–4)
    и клавишами (Shift+← / Shift+→);
  - клавиатура: раскладка Mixxx по умолчанию (`assets/keyboard.cfg`, формат Mixxx).
    Её можно заменить своим `keyboard.cfg` в папке данных rekordcraft.
    Клавиши берутся по месту на клавиатуре, поэтому работают и в русской раскладке;
  - запись микса: кнопка REC, Cmd+R или `[Recording],toggle_recording`.
    Пишется WAV 24 бит в Music/rekordcraft/Recordings.
- Осталось: FX сверху (этап 6), пэды сэмплера (этап 7), запись во FLAC, редактор клавиш в Preferences,
  перетаскивание дорожки за волну на деке, цвета hot cue из библиотеки.
- Переключатель Export / Performance, как в rekordbox.
- Раскладки 2 и 4 деки:
  - большие волны с выравниванием по сетке;
  - микшер в центре, FX сверху, сэмплер-пэды;
  - браузер библиотеки снизу (используем существующий).
- Клавиатура: раскладка по умолчанию, можно переназначить.
- Запись микса в WAV или FLAC (`[Recording],toggle_recording`).

### 5. Контроллеры: движок маппингов Mixxx
Основной объём работы.

- **Маппинги.** Кладём `res/controllers` из Mixxx, закреплённого на релизе 2.5.x (около 250 маппингов,
  `*.midi.xml`, `*.hid.xml`, `*.bulk.xml` и JS-библиотеки).
  - Обновляем скриптом `scripts/sync-mixxx-controllers.sh`, версия записывается в `assets/controllers/MIXXX_VERSION`.
  - Пользовательские маппинги ищутся также в папке данных приложения.
- **XML-маппинг:**
  - `info` (имя, автор, `devices` с VID/PID для автоопределения) и `settings` (2.4+);
  - `scriptfiles`, а также ES-модули для HID в 2.5;
  - `controls` с `status`, `midino` и опциями `normal`, `invert`, `rot64`, `rot64inv`,
    `rot64fast`, `diff`, `button`, `switch`, `spread64`, `herc-jog`, `selectknob`, `soft-takeover`,
    `script-binding`, `fourteen-bit-msb/lsb`;
  - `outputs` с `on`, `off`, `minimum` и `maximum`.
- **JS API:**
  - `engine`: `getValue`, `setValue`, `getParameter`, `setParameter`, `getDefaultValue`, `reset`,
    `makeConnection`, `connectControl`, `trigger`, `beginTimer`, `stopTimer`,
    `scratch*`, `softTakeover*`, `brake`, `spinback`, `softStart`, `getSetting`, `log`;
  - `midi`: `sendShortMsg`, `sendSysexMsg`, `sendMsg`;
  - `controller`: `send`, `sendFeatureReport`, `getInputReport`;
  - `console.*`, `print`;
  - обработчики `init`, `shutdown`, `incomingData`.
- **Проверка без железа.** Тест `control/tests/mappings.rs` прогоняет каждый маппинг на фиктивном устройстве:
  1. загрузка и `init`;
  2. каждое входящее сообщение из `controls`;
  3. `shutdown`.

  Тест собирает список контролов, которых у нас ещё нет. Из него получается таблица покрытия
  `docs/controllers.md`: какой маппинг работает полностью, а какому чего не хватает. Таблица
  же задаёт порядок реализации контролов: сначала те, что нужны большинству маппингов.
- **Интерфейс.**
  - Настройки › Контроллеры: список устройств, автоопределение маппинга, его настройки, включение и выключение.
  - Позже: режим обучения (MIDI learn) для своих маппингов.
- Экраны контроллеров на QML (Traktor S4 Mk3, Denon SC) пока вне рамок.
- Готово, когда:
  - тест покрытия зелёный для всех MIDI-маппингов;
  - ваш контроллер работает вживую.

### 6. Эффекты
- Модель как в Mixxx:
  - 4 блока `[EffectRack1_EffectUnitN]`, в каждом 3 слота;
  - контролы `mix`, `super1`, `enabled`, `group_[ChannelN]_enable`, `focused_effect`;
  - у слотов `[..._EffectM]` есть `parameterK`, `meta`, `effect_selector`, `enabled`.
- Сами эффекты:
  - Echo, Reverb, Filter, Flanger, Phaser, Bitcrusher, Autopan, Tremolo, Moog filter,
    Distortion, Glitch, Pitch shift, White noise, Compressor;
  - DSP можно переносить из Mixxx.
- Поверх этого рисуем интерфейс Beat FX в стиле rekordbox: выбор эффекта, такт по сетке, ручка Level/Depth.

### 7. Сэмплер
- `[SamplerN]`: деки без своего интерфейса. Контролы `start_play`, `cue_gotoandplay`, `eject`, `pregain`, `play` и прочие.
- Пэды в интерфейсе. Банки сохраняются в данных приложения. Загрузка из браузера перетаскиванием.

### 8. Библиотека с контроллера
- `[Library]`: `MoveVertical`, `MoveFocus`, `GoToItem`, `focused_widget`.
- `[ChannelN],LoadSelectedTrack`, `[Playlist]` для старых маппингов.
- История сета, которая затем экспортируется как плейлист.

## Риски
- **Задержка и стабильность.** Нужен аудиоколбэк без блокировок с самого начала (этап 1),
  иначе всё остальное придётся переделывать.
- **Совместимость JS.** Часть маппингов опирается на особенности QJSEngine, например `this` в
  глобальных функциях и `engine.connectControl` со строкой. Тест покрытия покажет такие места.
- **HID и bulk.** На macOS нужен доступ к устройствам, а некоторые HID-устройства (NI) требуют
  отключить драйвер производителя. На Windows HID работает без драйвера, bulk требует WinUSB (Zadig).
- **Проверка на железе.** Без реальных контроллеров проверяем только тестом покрытия.
  Вживую проверяем на контроллере пользователя.
