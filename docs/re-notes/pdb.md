# export.pdb: как rekordbox 7 пишет базу на USB

Источник: rekordbox 7 (arm64-срез, sha256 `a2353b1a…40e5`), Ghidra 12.2 через REA.
Код rekordbox не переносится; здесь только архитектура и адреса для точечных вопросов.

## Главный вывод

`export.pdb` пишет не код rekordbox, а встроенный движок **DeviceSQL** (Encirq, префиксы `edb_*` / `TE*`).
Схема таблиц скомпилирована в сгенерированные функции `_DEV_MODULE*_*` (их 104).
Формат страниц (заголовок файла, страницы, строки, куча строк) целиком спрятан внутри общего движка, который работает со схемой как с данными.
Трассировать его по декомпиляции долго и малоэффективно.

Поэтому раскладку байтов берём из открытой спецификации сообщества: Deep Symmetry, *crate-digger* / «Rekordbox export structure analysis», и Rust-крейт `rekordcrate`.
Проверяем её на эталонном экспорте.
REA используем только для точечных вопросов: порядок колонок, значения флагов, какие таблицы заполняются.

## Слои

| Слой | Адрес | Символ | Роль |
|---|---|---|---|
| приложение | `0x1015cb088` | `db::dsqlAddTrack` | добавить трек в device-БД |
| приложение | `0x1015c39b8` | `db::dsqlFillContentData` | собрать строку трека из master-БД |
| приложение | `0x1015ca19c` | `db::dsqlGetAndAddArtistID` | найти/создать артиста, вернуть ID |
| обёртка | `0x100f9a968` | `DevAddContent_` | C-обёртка вызова модуля |
| обёртка | `0x10101399c` | `_DevAddContent` | вход в сгенерированный модуль |
| схема | — | `_DEV_MODULE5_DEVADDCONTENT` | сгенерированная вставка трека |
| движок | `0x10275374c` | `_edb_dyn_Insert` | вставка строки в именованную таблицу (`TENamedTableInsert`) |
| движок | `0x1027560b4` | `_edb_dyn_PageManagerOpen` | открыть файл БД |
| движок | `0x102765650` | `_TEPageMgrCreate` | регистрирует менеджер страниц (см. ниже) |
| движок | — | `TETransactionCommit` | сброс страниц на диск |

`RbDBIndex`: `0` — master (`Mst*`), `1` — device `export.pdb` (`Dev*`), `2` — shared (`shd*`).
Функции `db::ext*`, по всей видимости, относятся к `exportExt.pdb`.

### `_TEPageMgrCreate`

Не трогает файл.
Выделяет дескриптор менеджера страниц размером 0x160 байт, копирует в него имя и строку параметров и кладёт дескриптор в односвязный список движка (поле `+0xE0` контекста).
Читаемые параметры:
- `INIT_CLOSED` — создать закрытым;
- `SAS` — имя storage-адаптера, ищется через `_TE_SAS_Lookup`; ошибка `0xFFFFE696`, если адаптер не найден.

Размер страницы задаётся не здесь. Строки движка, которые его касаются:
- `DEFAULT_PAGE_SIZE=4096`;
- `MAX_DEFAULT_PAGE_SIZE=8192`;
- `MAX_PAGE_SIZE=65536`.

Это согласуется с публичной спецификацией: страницы `export.pdb` — 4096 байт.

## Сгенерированные модули вставки (device)

- `DEV_MODULE2_DEVADDMATCHINGCATEGORY`, `DEV_MODULE2_DEVADDMATCHINGMENUITEM` — меню/категории браузера плеера;
- `DEV_MODULE4_DEVINSERTNEWALBUM`;
- `DEV_MODULE5_DEVADDCONTENT` — трек;
- `DEV_MODULE5_DEVADDHOTCUEBANKLIST`, `DEV_MODULE5_DEVADDTRACKTOHOTCUEBANKLIST`;
- `DEV_MODULE5_DEVADDPLAYLIST`.

Артисты, жанры, лейблы, ключи, цвета и артворк вставляются через аналогичные `Dev*` модули. Полный список — `grep DEV_MODULE` по дампу символов.

## Ссылки на строку `export.pdb` (не писатели)

`FolderListTreeViewItem::openItem`, `notifyRBMDBUpdated`, `preProcessForMergingDB`, `DBFileDef::getFile`, `deleteDeviceDBFile` — открытие, слияние и удаление файла.

## План реализации в Rust

1. Писатель страниц по публичной спецификации:
   - заголовок файла: таблицы, `first_page` / `last_page`;
   - страницы 4096 байт;
   - группы строк с битовыми масками присутствия;
   - DeviceSQL-строки: short ASCII / long ASCII / UTF-16LE.
2. Таблицы для минимального рабочего экспорта:
   - tracks, artists, albums, genres, labels, keys, colors, artwork;
   - playlist_tree, playlist_entries;
   - columns / menu.
3. Проверка:
   - разобрать эталонный экспорт rekordbox и наш файл одним парсером (`rekordcrate`) и сравнить;
   - затем проверить на реальном плеере или в rekordbox.
4. REA — только для расхождений, например неизвестных `u16` в строке трека или порядка таблиц в заголовке.

## Открытые вопросы

- Какие таблицы rekordbox 7 обязательно заполняет; например, `history` и `columns` пишутся всегда?
- Нужен ли `exportExt.pdb` для новых плееров, или хватает `export.pdb` + ANLZ.
- Всё проверяется только на эталонном экспорте: 3–5 треков, плейлист, hot cue.

## Поля строки трека (сверено с флешкой rekordbox 7, 909 треков, 2026-12-17)

Сверка: `cargo run --release -p rekordcraft-core --example compare_pdb -- <export.pdb rekordbox> <папка библиотеки> <папка для нашего экспорта>`; `STATS=поле,…` показывает, как часто встречается каждое значение по типам файлов. `query_onelib` выполняет SQL над `exportLibrary.db` (только чтение).

- `0x14` и `0x18`: MASTERCONTENTID и MASTERDBID, те же числа, что `masterContentId` и `masterDbId` в `exportLibrary.db` (совпадают на всех треках). Мы пишем id трека и `MASTER_DB_ID`.
- `0x56`: `analysedBits` из `exportLibrary.db` (57 у 748 треков, 41 у 154, 105 у 7). Пишем 57.
- Строки 2, 3, 4: счётчики обновлений `informationUpdateCount`, `analysisDataUpdateCount`, `cueUpdateCount` (совпадают с базой у 884, 798 и 797 треков из 896).
- Строка 6 (`kuvo_public` в rekordcrate): `"ON"` на всех треках (`isKuvoDeliverStatusOn` = 1). Строка 7: автозагрузка хот-кью, `"ON"`.
- Строка 10: `dateCreated`, строка 15: `dateAdded` (то, что плеер показывает как DATE ADDED). Совпадают с базой на всех 896 треках; раньше мы писали в 15 дату экспорта.
- Битрейт WAV/AIFF: частота × глубина × каналы / 1000 с округлением вниз (2116 для 24 бит 44,1 кГц).
