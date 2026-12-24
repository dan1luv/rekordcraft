# rekordcraft против руководства rekordbox 7.2.14

Сверка от 2026-12-11. Руководство (PDF пользователя) прочитано целиком, включая картинки
(они вынуты `pdfimages`). Код rekordcraft проверен по состоянию ветки `sampler-and-sequencer`
(незакоммиченное включено). Номера страниц — по PDF.

Скриншоты в руководстве сняты с разных версий. Текущий вид rekordbox 7 — на стр. 122, 124,
127–142 и 217 (тёмно-серые панели, синие подсветки). Стр. 139, 197, 200 и часть EXPORT —
старый скин (оранжевый MASTER, красный Q). При расхождении верить живому rekordbox 7 и
стр. 122/217, а не старым кадрам и не тексту «lights up in red».

Пометки: **[нет]** — нет совсем, **[часть]** — есть, но не как в rekordbox,
**[проверить]** — надо сверить с живым rekordbox.

---

## 1. PERFORMANCE: деки и панель трека (стр. 124–126, 150–165)

**Сделано 2026-12-11 (деки и пэды):**
- BEAT JUMP: пары ◀/▶, FINE (5 мс), 1/8…128, три колонки.
- KEY SHIFT: 8 колонок, как в живом rekordbox: +12…−12, затем −12, −5, +12, +7, затем
  SEMITONE UP/DOWN, KEY SYNC, KEY RESET. Текущий ключ — серый с синей рамкой.
- MEMORY CUE: время мм:сс:мс.
- Шаг темпа по диапазону (0,02 / 0,04 / 0,5 %); сброс темпа двойным кликом по проценту;
  сброс ключа двойным кликом по ключу.
- SYNC RATE ×1 → ×2 → ×½ справа от BEAT SYNC, настройка Display SYNC RATE.
- Полоса фраз под обзором трека.
- Полоса слайсера на большой волне и затенение участков ACTIVE CENSOR (затенение на экране
  не проверено).

Раскладки экранных пэдов BEAT JUMP и KEY SHIFT не совпадают с `*.pad.csv`: CSV — раскладка
пэдов контроллера.

- **[есть] Темп [+]/[−]:** шаг процента по диапазону: 0,02 % при ±6, 0,04 % при ±10/±16,
  0,5 % при WIDE (стр. 150), кнопки внутри джога под процентом, как в rekordbox 7.
- **[сделано] Tempo reset, SYNC RATE, полоса фраз под обзором, сброс ключа двойным кликом**
  (см. «Сделано» выше). Полосы сцен LIGHTING нет.
- **[часть] Формат времени:** «-05:16.2 00:00.0». Десятые мельче, прошедшее время тусклее.
  **[проверить]**, совпадает ли размер у нас.
- **[есть] Switch JOG Display** (Preferences > View > Display Type, стр. 126, 226), сверено с
  rekordbox 7: CURRENT CUE / SLIP — красная метка cue в полосе между синим кругом и белым
  кольцом; при SLIP вся эта полоса красная, метка жёлто-оранжевая. HOT CUE COUNTDOWN — метки
  cue и красной полосы SLIP нет; красная дуга в той же полосе от 12 часов против часовой
  стрелки длиной (время до следующей hot cue) / (5 оборотов по 1,8 с) × 360°, дальше — пусто.
- **[есть] Cue Point Sampler:** CUE держать — играет, отпустить — возврат (стр. 155). Экранная
  CUE в PERFORMANCE — это `cue_default` движка (CDJ), проверено тестом `cdj_cue`.
- **[есть] KEY SYNC:** один переключатель на все деки (кнопка любой деки включает и выключает
  его везде, проверено в rekordbox 7). Деки, кроме мастера (или первой играющей), берут
  наименьший сдвиг (−6…+6, при равенстве вверх) до совместимой тональности: тот же номер
  Camelot или соседний, A или B (5A против 1B → +1 = 12A, 7A → +1 = 2A). Остаётся включённым
  при загрузке трека. После выключения сдвиг остаётся; совместимые ключи тогда синие (стр. 164).
- **[есть] Instant Doubles:** перетащить название трека с одной деки на другую или LOAD дважды
  на контроллере. Копируются позиция, игра, луп, темп, сдвиг ключа, MT, Q, SLIP и режим пэдов;
  KEY SYNC выключается на всех деках, как в rekordbox (стр. 163).
- **[нет] Ableton Link:** кнопка LINK показывает «not ready yet». Окно Link: число
  участников, BPM, позиция доли (стр. 148–149).
- **[нет] DVS:** выбор INT / REL / ABS (стр. 126). У нас только INT, остальное заблокировано.

## 2. PERFORMANCE: пэды (стр. 127–134, рисунки там же)

Общее: 2 колонки × 4 ряда (A–D слева, E–H справа). Внизу слева имя режима со стрелками ⇅
(листание режимов), под пэдами горизонтальная полоса прокрутки.

**Сделано 2026-12-11, сверено с живым rekordbox 7.2:** вид пэдов задаёт Preferences > View >
Layout > PAD Mode (стр. 247: «[Auto]: Switch to the PAD Display automatically when connecting
to a DJ controller»; ключ `PadModeLayoutType` в rekordbox3.settings). Руководство выше
описывает LIST Display. PAD Display — пэды контроллера на экране: 4 × 2 в порядке
`*.pad.csv`; HOT CUE / BEAT LOOP / PAD FX листаются по ряду, полоса прокрутки справа;
BEAT JUMP (FINE…128, окно из четырёх, сдвиг на одно значение), KEY SHIFT (5 страниц, открыта
вторая: +4…+7 / 0…+3) и KEYBOARD — стрелками < > в правом нижнем углу (у деки 2 слева).
Кнопка режима по ширине текста. После отключения контроллера rekordbox остаётся в PAD Display;
у нас Auto держит его до перезапуска. Страницы KEYBOARD по краям (+12/+8…+11 и −12…−9)
взяты по аналогии с KEY SHIFT, на экране не проверены (нужен хот-кью в rekordbox).

- **[сделано] BEAT JUMP:** пары ◀/▶, FINE, 1/8…128.
- **[проверить] BEAT LOOP:** первая страница 1/64, 1/32, 1/16, 1/8 | 1/4, 1/2, 1, 2.
  У нас тот же порядок до 512, это совпадает.
- **[сделано] KEY SHIFT:** раскладка по живому rekordbox.
- **[часть] KEYBOARD:** то же расположение, плюс шестерёнка и выбор хот-кью «--- ⇅».
- **[часть] HOT CUE:** цветной квадрат с буквой и временем mm:ss, × при наведении.
  У нас пишется «Cue 1»: комментарий из импорта. Проверить, что rekordbox показывает
  комментарий, если он есть, и время, если нет.
- **[часть] MEMORY CUE:** время «00:55:337» (мм:сс:мс), цветная точка, значок петли
  (оранжевый — сохранённая, красный — активная), ×, кнопка MEMORY внизу справа.
  Сделано 2026-12-11: 10 ячеек в две колонки, время, петли оранжевым, × при наведении,
  комментарий двойным кликом. Нет цвета метки и активной (красной) петли.
- **[часть] PAD FX:** цветной квадрат, имя, значение справа (SWEEP 50, SLIP LOOP 1/4),
  плашка [R] у release FX, шестерёнка (режим правки «not ready yet»), банк 1 | 2.
- **[часть] SLICER:** внизу значок режима петли (Slicer Loop «not ready yet»), ◀ ▶,
  «<··· 8 ···>» — длина, «< 1/2 ⟲ >» — roll. На большом волновом виде голубая полоса
  с номерами 1–8, текущий кусок светлее (стр. 197). Полоса на волне сделана.
- **[часть] ACT. CENSR:** слева REV ROLL / TRANS (бит тусклый) / ECHO / V.BRAKE 3/4
  (выбранный в синей рамке). Справа IN (→ IN ADJ) / OUT (→ OUT ADJ) / CLEAR / ON/OFF.
  Внизу ◀ ▶ бита («not ready yet» у нас). На волне участки затенены серым, с флажками
  (стр. 203). Затенение сделано.
- **[нет] SAMPLE SCRATCH** (стр. 206): только с контроллера и горячими клавишами.
- **[нет] Режимы пэдов, которых нет вовсе:** DRUM-режимы GROOVE CIRCUIT (сама панель есть).

## 3. PERFORMANCE: большая волна (стр. 142)

- **[часть] Левая колонка значков:** ^ [zoom+] RST < [zoom−] v. Стрелки ^/v листают три
  страницы: zoom → (Matching-звено, ножницы CAPTURE) → (DRUM CAPTURE, «4», значок).
  Стрелки листают; «<» справа открывает CAPTURE. Matching-звена нет.
- **[нет] Matching:** звено справа на волне сохраняет пару треков как хорошее сочетание
  (стр. 143, 116). Потом его видно в RELATED TRACKS.
- **[сделано 2026-12-24] CAPTURE** (стр. 200–202): петля в белой рамке или полоса слайсера
  перетаскивается в слот сэмплера и пишется в [Sampler] > [Capture].
  Слайсер раскладывается на 8 слотов половины сэмплера, номер слайса — в один слот.
  Код: `perform/capture.rs`. С rekordbox на экране не сверялось.
- **[часть] Метки:** хот-кью — цветной флажок с буквой сверху, memory cue — красный
  треугольник снизу, первые доли тактов — красные засечки сверху и снизу,
  «10.4Bars» голубым у плейхеда. Плейхед красный. **[проверить]** цвета у нас.
- **[сделано 2026-12-16] Вертикальная волна:** раскладки 2 Deck Vertical и 4 Deck Vertical
  (стр. 172). Кнопки ‹ › ^ над волнами пока «not ready yet».
- **[сделано 2026-12-16] Раскладка Browse:** свёрнутые деки и большой браузер. Пункта
  View > Show/Hide Pad and Platter нет.
- **[есть] Порядок волн в 4-дековом режиме** (Preferences > View > Display Type > Enlarged
  Waveform), сверено с rekordbox 7: «Auto» / «Custom», под ним два списка — Horizontal layout и
  Vertical layout — с вариантами «1-2-3-4» и «3-1-2-4». Auto: по горизонтали 1-2-3-4, в
  Vertical столбцом 3-1-2-4 (как полосы микшера).

## 4. PERFORMANCE: FX (стр. 136–137, 176–187)

- **[нет] Single mode BEAT FX:** «Single mode is not ready yet». В single: эффект ▾⇅,
  ручка, «< 1 >» бит, параметры с переключателями (FEEDBACK, REV, FILTER, FREEZE),
  S — снимок параметров (SNAPSHOT).
- **[есть] Release FX и TAP** на панели FX. Release FX, как в rekordbox 7: меню VINYL BRAKE /
  ECHO / BACK SPIN, такт ‹ › от 1/16 до 32 (сначала 3/4); щелчок по полю играет эффект на
  деке, назначенной блоку (на всех играющих при M), и через такт ставит её на паузу.
  BACK SPIN звучит торможением (своего эффекта нет), как на пэдах PAD FX.
- **[часть] CFX:** нет USER-банка, параметра, CFX на мастере и настроек
  («not ready yet»). Нет режима multi (свой эффект на канал).
- **[нет] MERGE FX** (стр. 185–187): панель MFX, BUILD FX / BUILD SAMPLE / RELEASE FX /
  DROP SAMPLE, замок.
- **[есть] STEM FX:** кнопки INST / VOCAL / DRUMS справа от FX2 (стр. 122).
- **[есть] Выбор деки S** (сэмплер) **и M** (мастер), сверено с rekordbox 7: назначения
  складываются (1, 2 и S горят вместе), S — эффект на сэмплер (`group_[Sampler]_enable`).
  В rekordbox без контроллера M неактивна; у нас M работает и идёт одна: снимает остальные,
  а дека или S снимают M.

## 5. PERFORMANCE: сэмплер и секвенсор (стр. 139–140, 188–196)

Исправлено 2026-12-11 по руководству: повторный клик перезапускает слот, Shift+клик
останавливает; значок mute глушит слот; Q только для Loop; в секвенцию пишутся только
One Shot.

- **[сделано 2026-12-11] Банки играют в фоне:** при смене банка слот играет дальше,
  индикатор уровня серый; запуск того же места в новом банке гасит фоновый и запускает
  свой (стр. 189). На экране не проверено.
- **[есть] Цвет кнопок слотов:** правый клик по кнопке слота — меню rekordbox 7: «Reset»
  (фиолетовый #962ed2) и палитра 4 × 4, цвет хранится по слоту и банку. Preferences > View >
  Color > SAMPLER color: «Sync with Frequency» (цвет частот трека по его RGB-волне) или
  «Fixed» (по умолчанию, как в rekordbox). Цвета палитры сняты с экрана, возможна
  погрешность в несколько единиц из-за цветового профиля.
- **[часть] Волна слота** в rekordbox раскрашена по частотам (RGB). У нас она следует
  настройке Waveform color (RGB / 3Band / BLUE), как превью в списке. **[проверить]**, следует
  ли ей rekordbox или всегда рисует RGB.
- **[есть] GAIN слота** в редакторе слота: -12..+12 дБ, по умолчанию центр (0 дБ), двойной
  щелчок сбрасывает, синяя дуга от минимума, как в rekordbox 7. Слот звучит с GAIN панели ×
  GAIN слота (через `pregain` канала `[SamplerN]`); значения хранятся по банкам.
  **[нет] Сдвиг старта ←| |→** — «not ready yet».
- **[есть] Gate:** по отпусканию слот останавливается и встаёт в начало, следующее нажатие
  играет с начала; так же в rekordbox 7 (проверено на экране).
- **[нет] OUTPUT 1 2 3 4 A** — только во внешнем режиме микшера.
- **[нет] OSC sampler:** переключатель (значок сетки справа от MASTER), 4 доп. слота.
- **[есть] Слот сэмплера:** Shift+клик останавливает его (стр. 139, пункт 1 — это пэд слота).
- **[нет] SEQUENCE LOAD:** перетащить панель секвенсора на деку — трек «PATTERN *(*)»,
  в настройках «Load the sequence and automatically play».
- **[часть] SEQ. CALL:** пэды P1–P8 с длиной «2Bars». Повторный клик — с начала,
  Shift+клик — пауза.
- **[проверить] Удаление секвенции:** × при наведении на слот секвенции.
- **[есть] Track Type:** правый клик по треку > Track Type, сверено с rekordbox 7: «Oneshot
  Sample» / «Loop Sample» / «Normal Track», текущий пункт неактивен. В первой колонке списка
  → у Oneshot, ↩ у Loop. Образец, загруженный в слот, задаёт его режим (One Shot / Loop);
  обычная дорожка оставляет режим слота.
- **[нет] Sample Pack:** File > Additional contents.

## 6. PERFORMANCE: прочие панели

- **[частично] STEMS** (стр. 207–209): есть ACTIVE STEM (MUTE / SOLO, 3 или 4 части) под
  обзором трека, разделяет отдельная программа Stemd. Есть STEM ISO с кнопкой STEM
  под фейдером, режим пэдов STEMS, STEM FX и волна только звучащих частей (STEM
  Waveform Display). Нет настройки порядка частей (Layout).
- **[часть] GROOVE CIRCUIT** (стр. 138, 210–215): есть DRUM SWAP, DRUM CAPTURE, свои пресеты и
  DRUM RELEASE FX. Нет заводских пресетов (это файлы rekordbox) и режимов пэдов.
- **[нет] Микрофон** (стр. 169–171): MIC ON, LOW MID HI, эффект, TALK OVER,
  FEEDBACK REDUCER. Строка микрофона на стр. 122.
- **[сделано] Наушники и назначение кроссфейдера** сверены с живым rekordbox.
- **[сделано 2026-12-11] Блокировка микшера без контроллера:** rekordbox без подключённого
  контроллера гасит микшер (ручки без указателей, нет CUE и ручек фейдеров, MIX/LEVEL
  тусклые). У нас так же, значения сбрасываются в исходные.
- **[нет] Микшер:** у сэмплера фейдер громкости и CUE в панели микшера, когда открыты
  и микшер, и сэмплер (стр. 190).
- **[сделано 2026-12-11] Клик по словам HIGH / MID / LOW** выключает полосу (kill), слово
  синее, указатель ручки серый, ручка не действует (стр. 167). Сверено с живым rekordbox.
- **[есть] Automix** (стр. 166): окно со списком, сведение на деках 1 и 2, все настройки. Правила сведения — в `performance.md`.
- **[часть] Запись** (стр. 173–175): автостарт по звуку, автостоп после 20 с тишины,
  деление по тишине, выравнивание громкости, импорт и окно тегов есть
  (`app/src/recordings.rs`). Нет Share Mix (Mixcloud/YouTube). Это необязательно.
- **[часть] MIX POINT LINK** (стр. 217–221):
  - **[сделано 2026-12-16]** полоса обзора: белая рамка тянется мышью и сдвигает вид дорожек. Вид неподвижен при воспроизведении, по дорожкам идут серые линии позиций, счётчик тактов по центру;
  - **[сделано]** шкала времени через 14 с;
  - **[проверить]** в пилюле у номера деки две половины «C[» (MIX OUT) и «]C» (MIX IN)
    с буквой точки;
  - **[нет]** нижняя строка «MIX IN : DECK1 0:59 ×   MIX OUT : DECK3 3:26 ×»;
  - **[нет]** SILENT EDIT;
  - **[нет]** настройки: включение функции, точка по умолчанию, авто-переключение
    IN/OUT, время, сетка, авто BEAT→BPM SYNC, ограничение масштаба.
- **[нет] Верхняя полоса:** значок видео (плёнка) и LIGHTING. На стр. 217 порядок такой:
  FX, MPL, сэмплер, микшер, запись, видео, свет. Индикатор провалов звука, батарея.
- **[нет] Split screen:** второй браузер справа внизу (стр. 143).

## 7. Collection и браузер (стр. 7–59, 79–81)

- **[часть] Колонки:** у нас 20. В rekordbox есть ещё Cloud, Composer, Lyricist,
  Key-цвет (Traffic Light есть), Mix Name, Original Artist, Play Count, Sample Rate,
  Bit Depth, Size, Location, Date Created, Release Date, DJ Play Count, Stock Date,
  Status (★, CUE, замок, «!»). Перечень — из живого rekordbox. **[проверить]**
- **[есть] Маркеры cue на превью-волне:** хот-кью — квадрат цвета метки с чёрной буквой у верха
  волны, левый край на точке; memory cue — красный треугольник вершиной вниз. Включаются в
  Preferences > View > Layout > Display Cue Markers on Preview (по умолчанию вкл., стр. 7, 88).
- **[проверить] Превью по Artwork:** наведение играет с начала, клик +30 с, увёл мышь —
  стоп (стр. 87).
- **[есть] Alphabet Search** (EXPORT, стр. 29), сверено с rekordbox 7: буквы ищут по началу
  текста в отсортированной колонке (по артисту «m» → M.I.A., по дате — ничего), выделенный
  трек прокручивается наверх; пока фокус в списке, буквы не идут в шорткаты плеера. Без
  сортировки у нас — по названию. Пауза 1 с начинает новый поиск.
- **[часть] Фильтр поиска:** выбор колонки поиска есть.
- **[часть] Ярлыки (shortcuts):** до 8 перетаскиванием, удаление, порядок (стр. 10–11).
  **[проверить]**, есть ли у нас.
- **[часть] RELATED TRACKS:** меню подборок, окно условий и подборки из `djmdRelatedTracks`
  есть (`core/src/related.rs`, там же про порядок результатов). Нет: Matching, битрейта,
  папок и создания подборок, превращения в плейлист, выбора дек 1–4; галочки форматов из
  rekordbox не переносятся (биты `Form` не разобраны).
- **[часть] Track Suggestion** (стр. 35–38): Era, Mood и Association считаются локально, меню в
  заголовке панели и раздел в дереве (`core/src/suggestion.rs`, там же веса и точность). Нет:
  Collection Radar и Streaming Radar (данные анализа на сервере rekordbox), большого списка с
  колонкой [Rank], выбора любой папки или плейлиста как источника, дек 1–4.
- **[часть] INTELLIGENT CUE CREATION** (стр. 41–44): CUE Analysis Auto / Manual, «Set to
  1.1 Bars», повтор через N тактов, запрет перезаписи, комментарии к cue
  (`core/src/intelligent_cue.rs`). Auto ставит метки по нашим фразам: у rekordbox для этого своя
  нейросеть (`detect_cue_model`), места будут отличаться. Список значений Bars Setting не сверен.
  Нет: CUE Analysis Playlist (личные привычки, `cue_personal_trend.json`).
- **[есть] Playlist** (стр. 40, 45, 53, 249–250): экспорт в .txt и .m3u8, импорт .pls, Sort Items, плейлист из
  папки Explorer (`app/src/playlist_files.rs`). .txt — UTF-16 с BOM, колонки списка через табуляцию, рейтинг
  звёздочками, строки через LF, без колонки «Просмотр»; .m3u8 — UTF-8 без BOM, CRLF, секунды без
  округления вверх. Оба побайтно сверены с файлами rekordbox 7 (русский язык, 56 треков).
  Обложка плейлиста (Add / Change / Delete Artwork) — в обе стороны с `master.db` и в `exportLibrary.db`;
  запись и удаление сверены с rekordbox 7 (`core/src/rbsync.rs`, заголовок модуля).
- **[нет] Collaborative Playlist:** нужен облачный аккаунт, не делаем.
- **[нет] SYNC MANAGER** (iTunes и синхронизация с устройством), Mobile, Cloud — не делаем.
- **[нет] iTunes / Apple Music XML** в дереве (стр. 15–16).
- **[часть] Artwork:** нельзя добавить обложку перетаскиванием jpg/png во вкладку Artwork
  окна информации (стр. 26).
- **[проверить] Reload Tag:** кнопка в окне информации.
- **[часть] Missing files:** есть. **[проверить]** окно «Missing File Manager»:
  Auto Relocate, Relocate, Delete.
- **[часть] Duplicates:** у rekordbox «Merge Duplicate Files» и выбор представителя
  (стр. 246). У нас только список.
- **[есть] Histories:** «HISTORY yyyy-mm-dd»: трек попадает в историю после 1 минуты игры
  (стр. 19). Отметка «сыграно» в списке — через 5 с.
- **[нет в rekordbox 7] Время до «сыгранного»:** в руководстве 1–60 с (стр. 240), но в
  Preferences rekordbox 7.2.14 такой настройки нет (View, Advanced, поиск); у нас 5 с.
- **[нет] Analysis:** режимы Normal / Dynamic / Auto, «high precision BeatGrid»,
  Vocal-анализ, Cloud / Radar. «[?]» и «Add New Analysis Data» для старых треков.
- **[нет] Импорт библиотеки rekordbox 5 и My Tag в Intelligent Playlist** (File > Library).

## 8. EXPORT-режим (стр. 60–120)

- **[есть] Раскладка DUAL PLAYER** (стр. 61, 66, 116–117): DUAL CONTROL, AUTO GAIN,
  3 BAND EQ, KEY SYNC / сдвиг ключа / сброс на каждом плеере. Места взяты с рисунка в
  руководстве, с живым rekordbox не сверялись.
  AUTO GAIN: `djmdMixerParam.GainHigh/GainLow` — две половины float32 (множитель), он
  доводит трек до −10 LUFS (BS.1770). Ручное значение в базу rekordbox не пишется.
- **[проверить] 2 PLAYER** (стр. 63, 76). Первые три кнопки строки по руководству двигают
  сетку, у нас это бит-джамп и возврат к CUE. Слева у плеера круглые CUE и ▶,
  вертикальный кроссфейдер A/B. В строке плеера:
  - кнопки сетки и MEMORY;
  - AT / MT, «< 8 >» — бит-джамп;
  - «− 119.89 +», bend;
  - справа MT, RST, Q.
  Между плеерами две большие волны с полосой фраз (CHORUS) посередине. Справа список
  HOT CUE A–H «00:01 CUE(Auto) ×» и вкладки MEMORY | HOT CUE | INFO.
- **[часть] 1 PLAYER, вкладка CUE/LOOP** (стр. 74): хот-кью A–H, MEMORY,
  предыдущая / следующая точка, удалить, AU/MA, Q, меню (цвет волны, анализ, экспорт).
  Горячие клавиши хот-кью только A–C — так и у rekordbox: его номера команд 0x301e–0x3020
  (A–C) идут подряд, следом 0x3021 Clear A, места для D–H нет.
- **[проверить] 1 PLAYER, вкладка GRID** (стр. 75): 17 кнопок, включая Analysis Lock
  и PHRASE EDIT (CUT, тип, CLEAR, перетаскивание границы).
- **[часть] Вкладка INFO** (стр. 72): Rating, Color, Comment, File type, File size,
  Sample rate, Bit rate.
- **[есть] Active Loop** (стр. 98), сверено с rekordbox 7: у сохранённой петли в списке MEMORY
  после белого времени начала стоит оранжевый значок петли («Set Active Loop»); щелчок делает
  её активной (значок красный), щелчок по активной снимает флаг; активная петля у трека одна —
  новая снимает флаг со старой. Так же в списке HOT CUE (у rekordbox есть ActiveLoop Select
  (HotCue)). На флешку — `status = 4` в `PCPT` (как читают rekordcrate и crate-digger;
  выгрузку rekordbox побайтно не сверяли — не было флешки). Active Loop Playback включает
  именно активную петлю. **[есть]** на обзорной волне от флажка активной петли вниз до полосы
  времени идёт тонкая красная линия; у остальных меток на обзоре только флажок (сверено с
  rekordbox 7).
- **[часть] Хот-кью в EXPORT:** до 8 (A–H). Зелёный — cue, оранжевый — петля.
  Smart Cue и Gate Cue в настройках (стр. 99, 241). **[есть]** Preferences › Advanced ›
  Other › HOT CUE, обе выключены по умолчанию, как в rekordbox 7 (проверено на экране):
  без Gate Cue хот-кью на паузе прыгает и трек играет дальше, с Gate Cue играет только пока
  нажата и возвращается на неё; Smart Cue делает вызванную хот-кью точкой CUE. Работает на
  пэдах PERFORMANCE, в EXPORT и с контроллера (`rekordcraft_gate_cue` / `rekordcraft_smart_cue`
  деки); `hotcue_X_preview` из маппингов Mixxx всегда «гейтит».
- **[есть] Hot Cue Bank Lists** (стр. 100–102): папки, обложка, сохранение A–H из плеера,
  воспроизведение из списка (`app/src/bank_ui.rs`). Вид взят с рисунка на стр. 100, с живым
  rekordbox не сверен: списков в нём не было. Нет обмена с `djmdHotCueBanklist` и
  `djmdSongHotCueBanklist` в `master.db` по той же причине.
- **[есть] USB:** перенос треков, плейлистов и Hot Cue Bank List на устройство,
  настройки устройства (стр. 104), Import Playlist / Folder с флешки (стр. 103),
  Update Collection (стр. 108), перенос на 2 устройства сразу и отмена переноса (стр. 105).
- **[нет] PRO DJ LINK, LINK EXPORT, Tag List для CDJ, LINK MONITOR:** сеть, не делаем.
- **[часть] Recording в EXPORT:** настройки и окна после записи есть, значения по умолчанию
  взяты из `rekordbox3.settings` (−38 дБ, 3 с). У rekordbox в EXPORT источник только внешний
  вход, у нас — мастер или дека, внешнего входа нет. Не сверено: диапазон ползунка порога,
  уровень после выравнивания, вид окон.
- **[есть] Tempo Control в 2 PLAYER:** − / + шагают на 0,02 %, двойной клик по BPM открывает
  поле ввода (Return применяет), изменённый темп белый, RST сбрасывает — как в rekordbox 7.

## 9. Preferences (стр. 223–244)

Есть у нас: View (Display Type, Layout, Color), Audio, Analysis, DJ System,
Controller (MIDI/HID), Keyboard (только просмотр), Advanced.

Нет:
- **View > Display Type:**
  - Language;
  - Waveform Drawing Rate;
  - Full/Preview Waveform (полная или половинная волна);
  - Switch JOG Display;
  - диапазон ключей Traffic Light;
  - «Display key information on the database».
- **View > Layout:**
  - Inflyte и стриминги;
  - SEARCH MOBILE;
  - CUE Analysis Playlist;
  - Display Cue Markers on Preview;
  - Display SYNC RATE;
  - Always show types of phrases;
  - Vocal (Enlarged / Full);
  - Effect Panel;
  - Enlarged Waveform (порядок 4 дек);
  - PAD Mode.
- **View > Color:**
  - Skin (Dark / Light);
  - HOT CUE color (CDJ / COLD1 / COLD2 / COLORFUL);
  - PAD FX color;
  - SAMPLER color — **[есть]**.
- **Audio:**
  - Mixer Mode Internal / External (6 выходов: деки 1–4, сэмплер, превью);
  - Booth Output;
  - входные каналы для записи;
  - Preview Volume;
  - Control Device Information.
- **Analysis:**
  - Track Analysis Mode (Normal / Dynamic / Auto);
  - high precision BeatGrid;
  - Vocal;
  - Write the value to the ID3 tag (ключ);
  - Analysis Process (Performance / Power saving);
  - вкладка CUE Analysis — **[есть]**.
- **[есть] Controller > Deck** (стр. 233–234): Eject/Load Lock, Needle Lock, Memory Cue Call Lock,
  Load Setting, Auto Cue и Level, Continuous Playing, Sync Type BEAT / BPM, «sync with double/half
  BPM», Smart Cue и Gate Cue. Нет:
  - Load Method (только для DDJ-RZ);
  - Vinyl Speed Adjust (Touch/Brake, Release/Start);
  - JOG Rotation Speed и возврат на CUE после вращения джога;
  - длины AUTO BEAT LOOP для кнопки контроллера.
- **[есть] Controller > Mixer** (стр. 235): Auto Gain с ручкой в GRID EDIT, Channel Fader Curve,
  CROSSFADER Curve, Output Level (−21 дБ…NONE). Форма кривых своя, с rekordbox не сверена. Нет:
  - EQ / ISOLATOR и EQ Type (DJM-900NXS / NXS2);
  - Output Level до +9 дБ (режим микшера External, которого у нас нет).
- **Controller > Effect:**
  - RELEASE FX Unit Number;
  - Apply RELEASE FX on CFX;
  - Enable MERGE FX.
- **Controller > Sampler:**
  - число сэмплеров;
  - «Do not overwrite the loaded Slot» — **[есть]**;
  - Capture: папка и «Capture the loop in an empty slot» — **[есть]**; банк для слайсера — нет;
  - Auto Panel Mode;
  - Sequence Load.
- **[есть] Controller > Recordings:** папка, порог тишины, старт и стоп записи, автоделение,
  нормализация, автоимпорт, окно тегов (у нас Advanced › Recordings в обоих режимах).
- **Controller > MIX POINT LINK:** весь блок (см. п. 6).
- **Controller > Others:**
  - Quantize Mode (сразу со сдвигом или на следующей доле);
  - Type: SNAP с длиной доли;
  - QUANTIZE: HOT CUE, LOOP / SAMPLER(LOOP), REVERSE, SEQUENCER;
  - Setting «All Decks» для Q;
  - Ableton Link (Start Stop Sync, окно).
- **Keyboard:** переназначение клавиш, наборы для Deck 1–4.
- **Advanced:**
  - Database: iTunes, Convert Grouping→Label;
  - Browse: Display speed, Drop-down menu по удержанию, Library Protection, Edit Library;
  - Playback time setting (1–60 с);
  - Others: Export Loop As Wav (частота), стриминги.
- **Extensions:** STEMS есть, кроме «ACTIVE STEM/STEM ISO/STEM FX Layout»; нет Video, Lighting.

## 10. Меню (стр. 245–250)

Нет:
- **File:** Additional contents (Sample Pack, GROOVE CIRCUIT pack);
  Library > Backed up device library management; Import library from ver. 5;
  Import My Tag in Intelligent Playlists from ver. 5.
- **View:**
  - Skin;
  - 2/4 Deck Horizontal/Vertical и Browse (PERFORMANCE);
  - Show/Hide Pad and Platter;
  - Show Split Screen;
  - Information Window;
  - Sub Browser Window;
  - ~~Automix.~~ Сделано.
- **Track:** Show/Hide information; Cloud Library Sync.
- **Playlist:** Playlist display setting; Sort Items; Collaborative; Auto Upload.
- **Help:** User's Manual, Online support, Tutorial Videos, Update Manager — ссылки,
  можно на свои.

## 11. Форматы (стр. 253–255)

- **[часть] Расширения:** нет .mp4 (AAC) и .fla (FLAC). У нас список импорта: mp3, m4a,
  aac, flac, wav, aif, aiff (core/src/library.rs:11). Apple Lossless (.m4a) декодирует
  symphonia. **[проверить]**
- **[нет] Видео:** mpg, mp4, m4v, mov, avi.
- **Файловые системы для экспорта:** FAT16 / FAT32 / exFAT / HFS+, NTFS запрещён.
  **[проверить]**, что мы предупреждаем на NTFS / HFS, как rekordbox (значок).

## 12. Мелочи, замеченные на рисунках

- Верхняя полоса справа: PAD (тусклая), MIDI (окно MIDI setting сделано), (i), плашка плана, шестерёнка, ручка
  мастера, индикатор уровня, полоса провалов, часы (стр. 122).
- Панель трека: справа от KEY SYNC значение «< B ±0 >», под ним стрелки (стр. 124).
- Панель записи: «Master Out ▾», ручка уровня, индикатор, красная REC,
  «00:00:00 / 03:00:00».
- Окно Automix (стр. 166): заголовок «Automix (5 Tracks)», кнопки старт / очистить /
  сохранить / настройки, колонки как в браузере.
