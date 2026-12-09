<p align="center">
  <img src="assets/rekordcraft.png" width="96" alt="">
</p>

<h1 align="center">rekordcraft</h1>

<p align="center">
  Подготовка флешек для плееров Pioneer DJ (CDJ / XDJ) — открытое приложение по образцу режима Export в rekordbox, написанное на Rust.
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

![rekordcraft: дека с цветной волной над списком треков](docs/screenshots/main.png)

> [!WARNING]
> **Предварительная версия.** Экспорт совпадает с rekordbox байт в байт и читается независимым парсером, но **на настоящем CDJ/XDJ ещё не проверялся**. Пока используйте запасную флешку.

## Что умеет

- **Собирает библиотеку** из ваших файлов (mp3, m4a/aac, flac, wav, aiff) или из коллекции rekordbox (xml): теги, обложки, плейлисты и папки, My Tag, рейтинги, цвета.
- **Анализирует треки** на всех ядрах: BPM и бит-сетка (BPM совпадает с rekordbox на 91 % из 120 тестовых треков), тональность (Classic или Camelot), волны RGB / 3Band / BLUE и фразы (Intro, Up, Chorus …).
- **Играет их** в деке, устроенной как в rekordbox: хот-кью A–H, memory cue, лупы, квантайз, beat jump, CUE как на CDJ, скретч «как на виниле», раскладка 2 PLAYER с BEAT SYNC.
- **Правит сетку и фразы**: GRID EDIT и PHRASE EDIT как в rekordbox, со сменой темпа внутри трека.
- **Экспортирует на флешку** в родном формате плееров: `export.pdb`, `exportExt.pdb` и файлы ANLZ с сеткой, волнами, кью, лупами и фразами, плюс настройки DJ System. Повторный экспорт дописывает флешку, а Sync приводит её в соответствие с плейлистами.
- **Следит за порядком в библиотеке**: пропавшие файлы и автопоиск, дубликаты, ежедневные бэкапы, история с плееров.

Все возможности подробно (на английском): **[docs/FEATURES.md](docs/FEATURES.md)**.

## Скриншоты

<p align="center"><img src="docs/screenshots/two-player.png" alt="2 PLAYER: две деки над одной общей волной"><br><sub>2 PLAYER: две деки над одной общей волной</sub></p>

<p align="center"><img src="docs/screenshots/deck-grid.png" alt="GRID EDIT и PHRASE EDIT под декой"><br><sub>GRID EDIT и PHRASE EDIT под декой</sub></p>

<p align="center"><img src="docs/screenshots/preferences.png" width="420" alt="Preferences › DJ System: что покажут плееры для экспортированной флешки"><br><sub>Preferences › DJ System: что покажут плееры для экспортированной флешки</sub></p>

## Установка

Скачайте из **[последнего релиза](https://github.com/dan1luv/rekordcraft/releases/latest)** и сверьте файлы с `SHA256SUMS`.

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

Сборка для Windows делается кросс-компиляцией на Маке и запускалась под Wine, но ещё не на настоящем ПК с Windows — буду рад отчётам.
</details>

## Перед экспортом на флешку

- **Сначала проверьте на запасной флешке** (см. предупреждение выше).
- **Экспорт пишет в папку `PIONEER` на флешке.** Если флешку уже экспортировал rekordcraft, он дописывает к тому, что там есть. Если на флешке библиотека rekordbox, он **заменит её** только треками rekordcraft (в Devices будет предупреждение). Если хотите её сохранить, сначала скопируйте папку `PIONEER`.
- Preferences › DJ System (цвет и положение волны, деления) и формат тональности записываются на флешку при каждом экспорте.

## Состояние

Ещё не сделано:
- **Проверка на настоящем CDJ/XDJ** — следующий шаг. Место настройки делений волны в `MYSETTING2.DAT` взято из открытого описания и на плеере ещё не проверено.
- Строка «тег → трек» в `exportExt.pdb` (таблица 4) — догадка: в эталонном экспорте таких строк нет. Категории тегов и сами теги совпадают байт в байт.
- Нет Sync Manager и LINK EXPORT.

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

Версия задаётся в одном месте — в `Cargo.toml` воркспейса.

### Устройство

- `crates/core` — библиотека, анализ и экспорт, без интерфейса:
  - `pdb.rs` запись export.pdb · `anlz.rs` запись ANLZ · `export.rs` весь экспорт;
  - `analysis.rs` декодирование и волны · `beat.rs` темп, сетка и такты · `phrase.rs` фразы и `PSSI`;
  - `library.rs` коллекция · `rbxml.rs` импорт и экспорт rekordbox xml.
- `crates/app` — интерфейс на egui.
- `docs/re-notes` — заметки о форматах по результатам изучения rekordbox 7 и открытых спецификаций. Код и графика rekordbox не копировались: форматы реализованы заново по этим описаниям.

## Спасибо

Работа с форматами опирается на открытые исследования [Deep Symmetry (dysentery, crate-digger)](https://djl-analysis.deepsymmetry.org/), [rekordcrate](https://github.com/Holzhaus/rekordcrate) (используется и в тестах) и [pyrekordbox](https://github.com/dylanljones/pyrekordbox).

## Лицензия

GPL-3.0-or-later, см. [LICENSE](LICENSE). С версии 0.9 проект перешёл с MIT на GPL, чтобы использовать маппинги контроллеров и код [Mixxx](https://mixxx.org) (GPL-2.0-or-later). Релизы до 0.8.1 по-прежнему доступны под MIT; текст той лицензии сохранён в [docs/LICENSE-MIT-0.8.txt](docs/LICENSE-MIT-0.8.txt).

rekordcraft — независимый проект. Он не создан, не одобрен и никак не связан с AlphaTheta или Pioneer DJ; rekordbox, CDJ и XDJ — их товарные знаки.
