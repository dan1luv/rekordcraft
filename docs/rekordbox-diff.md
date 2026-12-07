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
- [ ] rekordbox: EXPORT ▾, layout ▾, ◉ запись, info, шестерёнка, облако, индикаторы, часы.
- [ ] У нас лишние элементы: "N tracks in collection", выбор устройства и кнопка "Export selected".
