# Контроллеры

rekordcraft исполняет маппинги Mixxx (XML и JS) без изменений. Маппинги лежат в
`assets/controllers` и взяты из Mixxx 2.5.6 (`assets/controllers/MIXXX_VERSION`). Обновляются они
скриптом `scripts/sync-mixxx-controllers.sh`. Код Mixxx распространяется под GPL-2.0-or-later,
rekordcraft под GPL-3.0-or-later, поэтому его можно включать.

Маппинг Pioneer DDJ-RB (`Pioneer-DDJ-RB.midi.xml`) написан для rekordcraft. Это маппинг
DDJ-SB2 (у контроллеров общие MIDI-сообщения) плюс LOOP IN / OUT, MASTER LEVEL, громкость
наушников и ручки FX LEVEL/DEPTH. Номера сообщений взяты из списка
github.com/jbramsden/DDJ-RB-MIXXX. Свои файлы перечислены в `REKORDCRAFT_OWN`, и скрипт
обновления их сохраняет. Пэды, LOOP IN, FX BEAT и LOAD приведены к таблице rekordbox, кнопки
режимов пэдов переключают и режим на экране (`[ChannelN],rekordcraft_pad_mode`), джоги стартуют в режиме винила (см. `docs/re-notes/controller.md`).

Свои маппинги кладутся в папку `controllers` внутри папки библиотеки. Маппинг с тем же именем
файла заменяет встроенный.

## Как это устроено

- `crates/control`
  - `mapping.rs`: разбор `*.midi.xml` и `*.hid.xml`, то есть `info`, `devices`, `settings`,
    `scriptfiles`, `controls` и `outputs`.
  - `script.rs` и `prelude.js`: JS API Mixxx на QuickJS. Это `engine.*` (с `scratch*`,
    `brake`, `spinback`, `softStart`, `softTakeover`), `midi.*`, `controller.*` (с HID-отчётами),
    таймеры, `console` и `ColorMapper`.
  - `session.rs`: семантика `MidiController` из Mixxx. Опции `controls`, 14-битные пары,
    soft takeover, power window и long press у кнопок, а также LED-выходы без повторов.
  - `surface.rs`: контролы, которые есть в Mixxx, но которых нет в движке. Это помощники
    `_up`, `_down`, `_toggle` и прочие, `[Library]` и `[Playlist]`, псевдонимы `[Main]` и
    `[Master]`, а также заглушки.
  - `manager.rs`: поиск устройств (MIDI через midir, HID через hidapi), выбор маппинга
    по имени порта или по VID/PID и поток контроллеров с циклом примерно 1 мс.
- В приложении это `crates/app/src/controllers.rs` и Настройки › Controller.
  - Новое устройство включается само с подходящим маппингом.
  - Маппинг, его настройки и включение меняются в настройках. Там же видны лог скриптов
    и счётчики сообщений.
  - Действия маппинга (загрузка выбранного трека, движение по списку и плейлистам,
    запись) выполняет браузер.

## Покрытие

Тесты `every_bundled_mapping_parses` и `every_mapping_runs` в `crates/control/src/lib.rs`
работают без железа. Каждый маппинг загружается на свежем движке, после чего нажимается и
отпускается каждый вход, на HID-маппинги подаются отчёты, и в конце вызывается `shutdown`.

| | |
|---|---|
| Файлов маппингов | 159: 142 MIDI, 16 HID, 1 bulk |
| Разбираются | все |
| Скрипты стартуют | все, кроме EKS Otus HID |
| Ошибок скриптов при случайных нажатиях | 212 на всех маппингах |
| Неизвестных контролов | 71 |

Ошибки при случайных нажатиях почти всегда означают одно из двух:

- маппинг ждёт состояния, которого без железа нет (порядок нажатий, shift, калибровка);
- нет функции из списка ниже.

### Чего пока нет

Эти контролы вызываются из маппингов, но в rekordcraft их ещё нет. Записать в них можно,
но ничего не произойдёт. Список печатает `every_mapping_runs`. Самые частые:

- петли: `loop_scale`, `beatloop`, `loop_in_goto`, `loop_out_goto`, `loop_remove`,
  `loop_move_N_forward/backward`, `hotcue_N_activateloop`, `hotcue_N_cueloop`;
- `beatjump` (без размера), `sync_key`, `cue_play`, `cue_cdj`, `cuestop`, `preplay`;
- `[ChannelN] NextTrack/PrevTrack`, `slowfwd/slowback`, `local_bpm`, `beat_translate_curpos`;
- сэмплеры: `[SamplerN]` с `beatjump`, `volume`, `track_loaded`, `orientation` (этап 7);
- эффекты: блоки и слоты сверх 4×3, `parameterN_link_type` у QuickEffect;
- библиотека: `[Library] focused_widget`, `sort_column_toggle`, `AutoDjAddBottom`;
- микрофон и AUX: `input_configured`.

Ещё несколько имён в списке, например `undefined`, `null` и `hotcue_undefined_activate`, это
ошибки самих маппингов при нажатиях не по порядку. В Mixxx они тоже ничего не делают.

Заглушки в `surface.rs` дают маппингам стартовать. К ним относятся `repeat`, `bpm_tap`, `key`,
`vinylcontrol_*`, `waveform_zoom`, `beats_translate_*`, intro и outro, `[AutoDJ]`, второй микрофон,
`[Microphone]` `enabled`, `pfl` и `volume` (`talkover`, то есть MIC ON, и `vu_meter` настоящие),
пресеты цепочек эффектов и маршрутизация сэмплеров в блоки эффектов.

Блоки эффектов настоящие (`rekordcraft_engine::fx`). Одно отличие от Mixxx: `parameterK`
всегда от 0 до 1, а не в единицах эффекта. Маппинги почти всегда пишут параметры через
`setParameter`, поэтому для них разницы нет.

### Не поддерживается

- `*.bulk.xml` (USB bulk, Hercules DJControl MP3 e2 и похожие): нужен libusb.
- Экраны контроллеров на QML (Traktor S4 MK3, Denon SC).
- EKS Otus HID: `init` пакует пакет, длина которого не сходится с отчётом.
- Назначение функций на HID-контроллеры (окно MIDI setting работает только с MIDI).

## MIDI setting

Окно MIDI setting (кнопка MIDI вверху справа в PERFORMANCE) кладёт назначения пользователя поверх
маппинга, сам маппинг не меняется. Код лежит в `crates/control/src/learn.rs` (функции, коды,
перевод кодов), `rbcsv.rs` (файлы rekordbox) и `crates/app/src/midi_setting.rs` (окно).

- Код с назначенной функцией до маппинга не доходит. Перенесённый элемент маппинга переводится
  на границе в обе стороны, поэтому скрипт видит свой прежний номер.
- Нажатие кнопки режима пэдов возвращается контроллеру: только после этого контроллеры Pioneer DJ
  зажигают кнопку и переключают пэды.
- Из файла rekordbox берётся только отличие от заводского `MidiMappings/<имя>.midi.csv`, если
  rekordbox установлен.

## Проверка вживую

```bash
cargo run -p rekordcraft-control --example try_mapping -- "ddj-400"
```

Команда загружает маппинг на свежем движке, прогоняет `init` и `shutdown` и печатает лог.
Подключённые устройства и маппинг, который выберется для каждого, показывает
`cargo run -p rekordcraft-control --example devices`.
