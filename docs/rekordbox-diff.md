# Отличия rekordcraft от rekordbox 7 (Export, 1 PLAYER)

Снято 2026-12-07 с живого rekordbox (только просмотр, настройки не менялись).

## 1. Браузер — список треков
- [x] Колонки по умолчанию: Attribute, Preview, Artwork, Track Title, Artist, BPM, Comments, Rating, Time, Key, Date Added. У нас сохранён набор с `#`, Bitrate и Track Title в конце, плюс лишняя пустая колонка между `#` и Preview.
- [x] Preview: волна заполняет почти всю высоту строки и всю ширину колонки. У нас она тонкая и короче.
- [x] Artwork: обложка обрезается до ширины колонки, заполняя ячейку. У нас картинка маленькая и растянута по горизонтали.
- [x] Подсказки колонки статуса — английский текст rekordbox:
  - "Hot Cue/Memory Cue set";
  - "Collection Radar/Streaming Radar Analyzed";
  - для `?★`: "...cannot be used because there is no analysis data... [Add New Analysis Data]";
  - "Now playing".
- [x] Меню по правому клику на заголовке:
  - "Auto-fit this column" и "Auto-fit all columns";
  - затем все колонки с галочками ✓ (без чекбоксов) в порядке rekordbox;
  - колонка сортировки серая.
- [x] Меню строки:
  - структура групп rekordbox;
  - Analysis Lock ▸ (Enable/Disable);
  - Add to Playlist ▸ (списки в 2 колонки);
  - Auto load hot cues ▸;
  - Reset DJ play count;
  - Add New Analysis Data;
  - Track information ▸ (Publish / Do not publish).
- [x] Наведение на пункт меню: синий текст без подсветки фона.

## 2. Сайдбар
- [x] Подсказки иконок: Display Collection / Playlists / Related Track List / Track Suggestion / Apple Music / Spotify / rekordbox xml / Explorer / Devices, Show the Cloud Export, Show the CloudDirectPlay Filter, Display Histories, Display Recordings.
- [x] Дерево: корень "All Tracks" с числом справа, плейлисты сразу под "Playlists". У нас есть лишняя папка и шестерёнка.

## 3. Меню-бар
- [x] File:
  - Import ▸ (Track / Folder / Playlist);
  - Manage Missing Tracks и Display Duplicates;
  - Library ▸ (Backup, Restore, Backed up device library management, Import from ver.5);
  - Export Collection in xml format;
  - убрать лишнее: Relocate ×2, Analyze All, Sync Device.
- [x] View:
  - Appearance ▸ Dark/Light;
  - Dual Player;
  - "Track Suggestion" on Subpanel;
  - Information window;
  - Vertical и Horizontal sub-browser.
- [x] Track:
  - Analysis Lock ▸;
  - Add to Playlist ▸;
  - Auto Relocate;
  - убрать Track Information.
- [x] Playlist: Import Playlist, Arrange, Renumber track order, Export playlist to file.

## 4. Дека
- [x] Меню ☰:
  - пункты "Blue / RGB / 3Band";
  - подменю Enable / Disable вместо On / Off;
  - Active Loop по умолчанию Enable;
  - Beat Count открывается влево, если справа нет места.
- [x] Подсказки левой колонки:
  - "Track Search (back)": с начала, двойное нажатие — предыдущий трек;
  - "Track Search (forward)";
  - Jump back / Jump forward;
  - выбор величины прыжка (32Bars ▾);
  - Reset zoom.
- [x] Панель GRID EDIT: порядок и подсказки:
  - set first beat;
  - BPM;
  - TAP;
  - shift grid ◂ ▸;
  - widen / narrow interval;
  - ×2, ×½;
  - adjust whole track / from current position;
  - undo, redo;
  - metronome on/off, metronome volume;
  - lock.
- [ ] PHRASE EDIT справа: CUT, выпадающий список, CLEAR, затем Q и ☰.
- [ ] Строка трека: название жирным над обложкой, исполнитель, оставшееся время, прошедшее время, тональность, BPM.

## 5. Верхняя панель
- [x] rekordbox: EXPORT ▾, layout ▾, ◉ запись, info, шестерёнка, облако, индикаторы, часы.
- [x] У нас лишние элементы: "N tracks in collection", выбор устройства и кнопка "Export selected".

# Второй осмотр (2026-12-07)

Осмотрено в фоновом режиме: CUE/LOOP, 2 PLAYER, Simple Player, Full Browser, раздел Collection, Preferences.
Почти совпадает: раскладки, нижняя панель CUE/LOOP, раздел Collection (All / Date Added / Genre / Artist / Album).

## 6. Дека
- [x] Пустая дека: rekordbox ничего не пишет. У нас «not analyzed», «Load a track: double-click it in the list», «Drag or double-click a track to load it».
- [x] Длина авто-лупа по умолчанию: у rekordbox 8, у нас 4. rekordbox помнит её для каждой деки отдельно, в 2 PLAYER было 8 и 16.
- [x] 2 PLAYER: справа между деками кнопка-цепочка (общий зум двух волн). У нас её нет.

## 7. Preferences
- [x] Отдельное окно macOS (800×828), а не панель поверх главного окна.
- [x] Категории PLAN и CLOUD (у нас их нет; можно показать закрытыми).
- [x] View: «Show the selected track in the center» и «Highlight played tracks (LINK EXPORT)» + RESET у нас закрыты.
- [x] DJ System: настройки CDJ, записываемые на флешку, у нас закрыты:
  - имя на экране (остаётся закрытым: нужен аккаунт);
  - цвет фона (остаётся закрытым);
  - цвет волны BLUE / RGB / 3Band;
  - положение волны LEFT / CENTER;
  - деления Time Scale / Phrase.
- [x] Advanced › rekordbox xml: «Export beat grid information: None / BPM change points» у нас закрыто, хотя экспорт в xml теперь есть.
- [x] Advanced › Auto Relocate Search Folders: у rekordbox галочки Music / Movies / Desktop и «Specified user folders». У нас список папок.

## 8. Прочее
- [x] Меню приложения в строке меню называется «rekordcraft — Export» (заголовок окна), у rekordbox — «rekordbox».
- [ ] Не осмотрено: меню правого клика по плейлисту/папке (в фоне не открыть), окно Track Information, страница Keyboard.

## Настройки устройства

По щелчку на имя накопителя открываются шесть вкладок. Стрелка слева сворачивает дерево. Изменения сразу записываются на устройство. Просмотр вкладок и выбор строки не запускают запись. При ошибке интерфейс показывает сообщение и возвращает предыдущее значение.

- При первом открытии категории берутся из временной копии OneLibrary, если она доступна и список корректен. После локального сохранения приоритет у `export.pdb`.
- Waveform Divisions в «Основных» сохраняется в DEVSETTING.DAT независимо от параметра проигрывателя в MYSETTING2.DAT. Заводской ноль отображается как TIMESCALE. Ранее сохранённое в манифесте PHRASE переносится при следующем сохранении, если байт ещё нулевой.
- В «Моих настройках» доступны GATE CUE, SMART CUE, MONO SPLIT (B) и восемь значений MIC ECHO BEATS. Неизвестные сочетания байтов эха отображаются как «—» и сохраняются без изменений до явного выбора.
- Изображение для джога можно импортировать из PNG или JPEG и удалить. Для «Copy from [Preferences]» выберите файл в Preferences → DJ System → General. Приложение хранит путь к файлу, поэтому при копировании он должен быть доступен.
- Изменения параметров проигрывателя и микшера записываются в DAT. На устройстве с библиотекой они не перезаписывают `export.pdb`. Изменения меню обновляют существующий `export.pdb` и манифест. Для устройств с OneLibrary нужен следующий экспорт, чтобы обновить обе базы SQLite. Имя устройства относится к библиотеке и не переименовывает системный том.
- Для известного имени устройства без собственного меню доступны общие категории и сортировка из временной копии `master.db`. В этой схеме у строк меню нет идентификатора накопителя. Данные на самом устройстве имеют приоритет.
- Повреждённые или неизвестные форматы и переполненные страницы меню блокируют запись. При ошибке замены файлов приложение пытается вернуть исходные версии. Автоматического восстановления после физического отключения в середине записи нет.
