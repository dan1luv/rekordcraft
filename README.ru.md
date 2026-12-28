<p align="center">
  <img src="assets/rekordcraft.png" width="96" alt="">
</p>

<h1 align="center">rekordcraft</h1>

<p align="center">
  Открытое DJ-приложение по образцу rekordbox, написанное на Rust: в режиме Export готовит флешки для плееров Pioneer DJ (CDJ / XDJ), в режиме Performance — деки, микшер и ваш DJ-контроллер.
</p>

<p align="center">
  <a href="https://github.com/dan1luv/rekordcraft/releases/latest"><img src="https://img.shields.io/github/v/release/dan1luv/rekordcraft?include_prereleases&label=download" alt="Скачать"></a>
  <img src="https://img.shields.io/badge/macOS-11%2B-black?logo=apple" alt="macOS 11+">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?logo=windows" alt="Windows 10/11">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/dan1luv/rekordcraft" alt="Лицензия GPL-3.0"></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <b>Русский</b>
</p>

![rekordcraft: дека с цветной волной над списком треков, справа панель похожих треков](docs/screenshots/main.png)

> [!WARNING]
> **Предварительная версия.** Экспорт совпадает с rekordbox байт в байт и читается независимым парсером, но **на настоящем CDJ/XDJ ещё не проверялся**. Пока используйте запасную флешку.

## Что умеет

- **Собирает библиотеку** из ваших файлов (mp3, m4a/mp4/aac, flac, wav, aiff) или из коллекции rekordbox (xml): теги, обложки, плейлисты и папки, My Tag, рейтинги, цвета.
- **Одна библиотека с rekordbox**: показывает коллекцию rekordbox (master.db) без экспорта в XML и записывает в неё изменения, пока rekordbox закрыт: рейтинги, цвета, комментарии, теги и My Tag, кью, бит-сетки, удачные пары треков и дерево плейлистов. Перед первой записью делается резервная копия master.db.
- **Браузер как в rekordbox**: щелчок по полю выделенного трека открывает его для правки (BPM тоже), столбцы те же, что в rekordbox, а справа есть панели My Tag, похожих треков (BPM + KEY или пары, которые вы отметили сами) и информации о треке.
- **Анализирует треки** на всех ядрах: BPM и бит-сетка (BPM совпадает с rekordbox на 91 % из 120 тестовых треков), тональность (Classic или Camelot), волны RGB / 3Band / BLUE и фразы (Intro, Up, Chorus …).
- **Играет их** в деке, устроенной как в rekordbox: хот-кью A–H, memory cue, лупы, квантайз, beat jump, CUE как на CDJ, скретч «как на виниле». 2 PLAYER ставит рядом два трека с BEAT SYNC, а DUAL PLAYER добавляет громкость, трёхполосный EQ и сдвиг тональности, чтобы примерить сведение.
- **Правит сетку и фразы**: GRID EDIT и PHRASE EDIT как в rekordbox, со сменой темпа внутри трека.
- **Режим Performance** (ранняя версия): две или четыре деки, устроенные как в rekordbox.
  - Микшер с EQ или изолятором, фильтром, наушниками и кроссфейдером; SYNC, keylock, slip, настройки квантайза.
  - Пэды: hot cue, loop, beat jump, key shift, slicer и slicer loop, сэмплер, PAD FX, где эффект для каждого пэда выбираете вы, и ACTIVE CENSOR, который закрывает эффектом отмеченные отрезки трека.
  - Эффекты: Sound Color FX, BEAT FX по три сразу или один из 34 со своими ручками, и MERGE FX, уход из трека одной кнопкой. Списки как в rekordbox, но звучание своё.
  - Сэмплер на 16 слотов с секвенсором: CAPTURE забирает лупы и слайсы с деки, SEQUENCE LOAD ставит паттерн на деку, SAMPLE SCRATCH даёт скретчить сэмпл с контроллера.
  - Automix сам играет список, плавно переводя один трек в другой, а MIX POINT LINK запускает следующий трек в отмеченном вами месте.
  - Split screen (новое в 0.15) выносит браузер в отдельное окно, например на второй экран.
  - Запись микса в WAV: начинается и заканчивается по звуку, по желанию делится на паузах.
- **STEMS** (по умолчанию выключено): на каждой деке можно выключить или оставить одни вокал, инструменты, бас и ударные, сводить их ручками EQ, накладывать эффекты только на выбранные партии и заменять ударные трека петлями в GROOVE CIRCUIT. Партии отделяет на вашем компьютере [Stemd](https://github.com/NTSR-Division/stemd), бесплатная программа, которую rekordcraft предложит скачать (Mac с Apple silicon, Windows).
- **DJ-контроллеры**: rekordcraft исполняет маппинги MIDI и HID из [Mixxx](https://mixxx.org) без изменений, поэтому работают контроллеры, которые поддерживает Mixxx (около 160 маппингов). Контроллер подхватывается при подключении, а в окне MIDI setting (как MIDI LEARN в rekordbox, читает и его файлы) на любую кнопку можно назначить любую функцию, в том числе STEMS; подробности в [docs/controllers.md](docs/controllers.md).
- **Клавиатура**: без контроллера деками управляют клавиши набора Performance 1 из rekordbox. Любую можно поменять в Preferences › Keyboard.
- **Экспортирует на флешку** в родном формате плееров: `export.pdb`, `exportExt.pdb` и файлы ANLZ с сеткой, волнами, кью, лупами и фразами, плюс настройки DJ System. Повторный экспорт дописывает флешку, а Sync приводит её в соответствие с плейлистами. Можно писать сразу на две флешки и остановить экспорт. Библиотека rekordbox на флешке сохраняется. У каждой флешки свои настройки, на тех же шести вкладках, что в rekordbox (цвет фона, волна, формат тональности, картинка на джоге, категории и сортировка, названия цветов, настройки плеера и микшера). Они сразу записываются на флешку и сохраняются при следующих экспортах.
- **Читает флешки обратно**: Update Collection возвращает в коллекцию кью, сетки и рейтинги, изменённые на плеере, а Import Playlist копирует плейлисты вместе с треками с чужой флешки.
- **Следит за порядком в библиотеке**: поиск пропавших файлов, в том числе когда переехала вся папка, объединение дубликатов без потери мест в плейлистах (новое в 0.15), защита от случайных правок, ежедневные бэкапы, история с плееров.

Все возможности подробно (на английском): **[docs/FEATURES.md](docs/FEATURES.md)**.

## Скриншоты

<sub>Треки, исполнители и обложки на скриншотах выдуманы.</sub>

<p align="center"><img src="docs/screenshots/performance.png" alt="Режим Performance: две деки, микшер и эффекты над браузером; на деке 2 настраиваются PAD FX"><br><sub>Режим Performance: две деки, микшер и эффекты над браузером; на деке 2 настраиваются PAD FX</sub></p>

<p align="center"><img src="docs/screenshots/performance-4deck.png" alt="Четыре деки с сэмплером и его секвенсором; на деке 2 включён slicer"><br><sub>Четыре деки с сэмплером и его секвенсором; на деке 2 включён slicer</sub></p>

<p align="center"><img src="docs/screenshots/dual-player.png" alt="DUAL PLAYER: два трека рядом в режиме Export, с громкостью, EQ и сдвигом тональности"><br><sub>DUAL PLAYER: два трека рядом в режиме Export, с громкостью, EQ и сдвигом тональности</sub></p>

<p align="center"><img src="docs/screenshots/device-settings.png" alt="Настройки флешки, на тех же вкладках, что в rekordbox"><br><sub>Настройки флешки, на тех же вкладках, что в rekordbox</sub></p>

<p align="center"><img src="docs/screenshots/deck-grid.png" alt="GRID EDIT и PHRASE EDIT под декой"><br><sub>GRID EDIT и PHRASE EDIT под декой</sub></p>

<p align="center"><img src="docs/screenshots/preferences.png" width="420" alt="Preferences › Controller: как работает квантайз в режиме Performance"><br><sub>Preferences › Controller: как работает квантайз в режиме Performance</sub></p>

## Установка

Скачайте из **[последнего релиза](https://github.com/dan1luv/rekordcraft/releases/latest)** и сверьте файлы с `SHA256SUMS`. Дальше программа обновляется сама: она проверяет новые версии при запуске и через Help › Check for Updates…, а скачанное сверяет с `SHA256SUMS`.

<details open>
<summary><b>macOS</b> 11 и новее, Apple silicon или Intel</summary>

Откройте `rekordcraft-<версия>-macos.dmg` и перетащите rekordcraft в «Программы».

Приложение не нотаризовано Apple, поэтому первый запуск блокируется сообщением «Не удаётся открыть rekordcraft». Один раз сделайте что-то одно:
- правый клик по rekordcraft в «Программах» → «Открыть» → ещё раз «Открыть»;
- или «Системные настройки» › «Конфиденциальность и безопасность» › «Всё равно открыть»;
- или в Терминале: `xattr -dr com.apple.quarantine /Applications/rekordcraft.app`.

Библиотека хранится в `~/Library/Application Support/rekordcraft/`.
</details>

<details open>
<summary><b>Windows</b> 10 или 11, 64-бит</summary>

Распакуйте `rekordcraft-<версия>-windows-x64.zip` куда угодно и запустите `rekordcraft.exe`, установщика нет. Программа не подписана, поэтому SmartScreen может написать «Система Windows защитила ваш компьютер»: нажмите «Подробнее», затем «Выполнить в любом случае».

Флешки видны в Devices по букве диска (все диски, кроме системного). Библиотека хранится в `%APPDATA%\rekordcraft`.

Сборка для Windows делается кросс-компиляцией через mingw-w64 и проверена на ноутбуке с Windows. Буду рад отчётам.
</details>

## Перед экспортом на флешку

- **Сначала проверьте на запасной флешке** (см. предупреждение выше).
- **Экспорт пишет в папку `PIONEER` на флешке.** Если флешку уже экспортировал rekordcraft, он дописывает к тому, что там есть. Если на флешке библиотека rekordbox, он **сохраняет её** и добавляет к ней треки rekordcraft. Перед первой записью базы rekordbox копируются в `PIONEER/rekordbox/backup-<время>/`. Часть полей у треков rekordbox не переносится (My Tag, mix name, дата релиза, счётчик проигрываний), и rekordbox может перестать считать флешку своей, поэтому, если библиотека важна, сначала скопируйте папку `PIONEER`.
- Preferences › DJ System (цвет и положение волны, деления) и формат тональности задают настройки новой флешки. Дальше у каждой флешки свои настройки: выберите её в разделе «Устройства», чтобы их поменять.

## Состояние

Ещё не сделано:
- **Проверка на настоящем CDJ/XDJ** — следующий шаг. Место настройки делений волны в `MYSETTING2.DAT` взято из открытого описания и на плеере ещё не проверено.
- Строка «тег → трек» в `exportExt.pdb` (таблица 4) — догадка: в эталонном экспорте таких строк нет. Категории тегов и сами теги совпадают байт в байт.
- Нет Sync Manager, LINK EXPORT и Ableton Link.
- Режим Performance мало проверялся с настоящими контроллерами, а большая часть нового в 0.14 и 0.15 ещё не сравнивалась с rekordbox на слух. Пока нет микрофона, отдельных выходов на внешний микшер, DVS, DRUM-пэдов для GROOVE CIRCUIT, записи во FLAC и цветов hot cue. План в [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

Что ещё осталось, чтобы внешне и по поведению совпасть с rekordbox, собрано в [docs/rekordbox-diff.md](docs/rekordbox-diff.md).

## Сборка из исходников

Нужен Rust (stable), на macOS ещё Xcode command line tools.

```sh
cargo run --release -p rekordcraft          # запустить из исходников
cargo test --release                        # тесты, см. docs/FEATURES.md › Verification
```

Приложение для macOS и файлы релиза:

```sh
scripts/install-macos.sh                    # собрать и скопировать rekordcraft.app в /Applications
scripts/release-macos.sh                    # target/dist: универсальные .dmg, .zip и SHA256SUMS
scripts/release-windows.sh                  # добавляет .zip для Windows (нужно: brew install mingw-w64)
```

Под Wine или CrossOver сборку для Windows запускайте с `WGPU_BACKEND=vulkan`: Wine не умеет компилировать шейдеры Direct3D 12.

Версия задаётся в одном месте — в `Cargo.toml` воркспейса. Релизы собирает GitHub Actions по тегу версии, см. [docs/RELEASING.md](docs/RELEASING.md).

### Устройство

- `crates/core` — библиотека, анализ и экспорт, без интерфейса:
  - `pdb.rs` запись export.pdb · `anlz.rs` запись ANLZ · `export.rs` весь экспорт;
  - `analysis.rs` декодирование и волны · `beat.rs` темп, сетка и такты · `phrase.rs` фразы и `PSSI`;
  - `library.rs` коллекция · `rbxml.rs` импорт и экспорт rekordbox xml.
- `crates/engine` — аудиодвижок: деки, микшер, эффекты, сэмплер и секвенсор в одном аудиопотоке без блокировок; контролы названы как в Mixxx.
- `crates/control` — контроллеры MIDI и HID: XML-маппинги Mixxx и их JS на QuickJS.
- `crates/app` — интерфейс на egui.
- `assets/controllers` — маппинги из Mixxx 2.5.6 (`scripts/sync-mixxx-controllers.sh`).
- `docs/re-notes` — заметки о форматах по результатам изучения rekordbox 7 и открытых спецификаций. Код и графика rekordbox не копировались: форматы реализованы заново по этим описаниям.

## Спасибо

Работа с форматами опирается на открытые исследования [Deep Symmetry (dysentery, crate-digger)](https://djl-analysis.deepsymmetry.org/), [rekordcrate](https://github.com/Holzhaus/rekordcrate) (используется и в тестах) и [pyrekordbox](https://github.com/dylanljones/pyrekordbox).

## Лицензия

GPL-3.0-or-later, см. [LICENSE](LICENSE). С версии 0.9 проект перешёл с MIT на GPL, чтобы использовать маппинги контроллеров и код [Mixxx](https://mixxx.org) (GPL-2.0-or-later). Релизы до 0.8.1 по-прежнему доступны под MIT; текст той лицензии сохранён в [docs/LICENSE-MIT-0.8.txt](docs/LICENSE-MIT-0.8.txt).

rekordcraft — независимый проект. Он не создан, не одобрен и никак не связан с AlphaTheta или Pioneer DJ; rekordbox, CDJ и XDJ — их товарные знаки.
