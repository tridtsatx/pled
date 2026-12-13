## Тексты реестра настроек: названия вкладок, групп и записей на экранах настроек GUI и TUI.
## Английский первоисточник записи — её `label` / `description` в
## crates/pled-harness-config/src/registry.rs; файл повторяет его (тест следит, чтобы они совпадали),
## чтобы его можно было перевести. Записи, которых здесь нет, показываются текстом реестра.
##
## Ключи: registry-tab-<вкладка>, registry-group-<группа>, registry-apply-<режим>,
## registry-<ключ-через-дефисы>-label / -desc (`\n` в описании — перенос строки).

registry-tab-appearance = Внешний вид
registry-tab-model = Модель
registry-tab-input = Ввод
registry-tab-context = Контекст
registry-tab-files = Файлы
registry-tab-shell = Shell
registry-tab-sandbox = Sandbox
registry-tab-tools = Инструменты
registry-tab-providers = Провайдеры
registry-tab-network = Сеть
registry-tab-remote = Remote
registry-tab-updates = Обновления
registry-tab-privacy = Приватность
registry-tab-disk = Диск
registry-tab-plugins = Плагины

registry-group-language = Язык
registry-group-theme = Тема
registry-group-transcript = Лента
registry-group-images = Изображения
registry-group-motion = Анимация
registry-group-notifications = Уведомления
registry-group-defaults = По умолчанию
registry-group-fusion = Fusion
registry-group-role-defaults = Модели по ролям
registry-group-helper-models = Вспомогательные модели
registry-group-frontier-profile = Профиль Frontier
registry-group-standard-profile = Профиль Standard
registry-group-flash-profile = Профиль Flash
registry-group-nano-profile = Профиль Nano
registry-group-keys = Клавиши
registry-group-editor = Редактор
registry-group-mouse = Мышь
registry-group-compaction = Сжатие
registry-group-idle-cache = Кэш при простое
registry-group-cost-formula = Формула стоимости
registry-group-size-caps = Лимиты размера
registry-group-instructions = Инструкции
registry-group-memory = Память
registry-group-session = Сессия
registry-group-analyze = Анализ
registry-group-reading = Чтение
registry-group-folders = Папки
registry-group-execution = Выполнение
registry-group-output = Вывод
registry-group-memory-ceiling = Лимит памяти
registry-group-resource-guard = Защита ресурсов
registry-group-daemon = Daemon
registry-group-mode = Режим
registry-group-toolchains = Toolchains
registry-group-credentials = Учётные данные
registry-group-directories = Каталоги
registry-group-allowed-hosts = Разрешённые хосты
registry-group-built-in-tools = Встроенные инструменты
registry-group-permissions = Разрешения
registry-group-subagents = Субагенты
registry-group-web = Веб
registry-group-mcp = MCP
registry-group-subscriptions-via-cli = Подписки через CLI
registry-group-requests = Запросы
registry-group-concurrency = Параллельные запросы
registry-group-catalog = Каталог моделей
registry-group-chatgpt-saved-resets = Сохранённые сбросы ChatGPT
registry-group-privacy = Приватность
registry-group-dns = DNS
registry-group-connections = Соединения
registry-group-remote-control = Remote
registry-group-updates = Обновления
registry-group-anonymous-usage-stats = Анонимная статистика
registry-group-free-space = Свободное место
registry-group-plugins = Плагины
registry-group-marketplace = Маркетплейс
registry-group-skills = Skills

registry-apply-immediate = сразу
registry-apply-next-turn = со следующего запроса
registry-apply-restart = после перезапуска
registry-apply-restart-client = после перезапуска клиента

# ui-language
registry-ui-language-label = Язык
registry-ui-language-desc = Язык интерфейса: auto (как в системе), en, ru или <код> файла ~/.config/pled/locales/<код>.ftl

# theme-name
registry-theme-name-label = Тема
registry-theme-name-desc = Название текущей цветовой темы (выбрать или создать: /theme)

# theme-overrides
registry-theme-overrides-label = Свои цвета темы
registry-theme-overrides-desc = Заменять цвета отдельных ролей в теме (настраиваются через /theme)

# ui-color
registry-ui-color-label = Режим цвета
registry-ui-color-desc = Какие цвета поддерживает терминал: auto, truecolor или ansi

# ui-ascii-only
registry-ui-ascii-only-label = Только ASCII
registry-ui-ascii-only-desc = Рисовать рамки и значки обычными ASCII-символами

# font-family
registry-font-family-label = Шрифт
registry-font-family-desc = Шрифт, запрашиваемый у терминала; применяется после перезапуска клиента

# font-size
registry-font-size-label = Размер шрифта
registry-font-size-desc = Размер шрифта терминала в пунктах; применится после перезапуска клиента

# font-weight
registry-font-weight-label = Начертание шрифта
registry-font-weight-desc = Начертание шрифта терминала: normal или bold

# ui-show-thinking
registry-ui-show-thinking-label = Показывать рассуждения
registry-ui-show-thinking-desc = GUI: рассуждения раскрываются по мере поступления (выкл: остаются свёрнутыми, раскрываются по нажатию). TUI: текст рассуждений сворачивается до 6 строк (ctrl+o раскрывает); если выкл, видна только обновляемая строка «Thinking»

# ui-agent-view
registry-ui-agent-view-label = Где открывать субагента
registry-ui-agent-view-desc = Где открывается чат выбранного субагента: вместо основного чата или рядом с ним

# ui-transcript-cells
registry-ui-transcript-cells-label = Число блоков ленты в памяти
registry-ui-transcript-cells-desc = Сколько блоков ленты держать в памяти, прежде чем выгружать старые

# ui-images
registry-ui-images-label = Изображения в ленте
registry-ui-images-desc = Как рисовать изображения в чате. auto при запуске проверяет терминал: графика kitty → sixel → полублоки.

# ui-image-max-width
registry-ui-image-max-width-label = Макс. ширина
registry-ui-image-max-width-desc = Максимальная ширина изображения в ленте, в колонках терминала

# ui-image-max-height
registry-ui-image-max-height-label = Макс. высота
registry-ui-image-max-height-desc = Максимальная высота изображения в ленте, в строках терминала

# ui-images-live
registry-ui-images-live-label = Число изображений без упрощения
registry-ui-images-live-desc = Сколько последних изображений показывать графикой терминала; более старые рисуются полублоками

# ui-image-thumbnails
registry-ui-image-thumbnails-label = Миниатюры при вставке
registry-ui-image-thumbnails-desc = Показывать миниатюры вставленных изображений над полем ввода

# ui-image-show-path
registry-ui-image-show-path-label = Путь к файлу в сообщении
registry-ui-image-show-path-desc = Оставлять @путь вставленного изображения в тексте сообщения рядом с его значком

# ui-image-halfblocks
registry-ui-image-halfblocks-label = Полублоки как запасной вариант
registry-ui-image-halfblocks-desc = Рисовать полублоки там, где графика терминала недоступна; если выкл, место остаётся пустым

# ui-animation
registry-ui-animation-label = Режим анимации
registry-ui-animation-desc = Готовый режим частоты анимации: smooth, balanced или eco

# ui-shimmer
registry-ui-shimmer-label = Бегущий блик
registry-ui-shimmer-desc = Световая полоса, пробегающая по тексту по мере его появления: classic, kitt или off

# ui-ups
registry-ui-ups-label = Обновлений в секунду
registry-ui-ups-desc = Частота перерисовки: auto, dynamic или число от 1 до 240

# ui-easter-eggs
registry-ui-easter-eggs-label = Пасхалки
registry-ui-easter-eggs-desc = Редкие маленькие сюрпризы в окне; если выкл, всё строго

# ui-notify
registry-ui-notify-label = Уведомления
registry-ui-notify-desc =
    Сообщать о выполненном запросе, запросе разрешения или вопросе, пока терминал не в фокусе
    auto выбирает OSC 777, OSC 9 или OSC 99 (kitty) по терминалу; любой режим, кроме off, ещё и подаёт звуковой сигнал. В tmux нужен allow-passthrough.

# ui-notify-after-secs
registry-ui-notify-after-secs-label = Уведомлять через, сек
registry-ui-notify-after-secs-desc = Уведомлять о выполненном запросе, только если его выполнение заняло не меньше этого времени

# ui-terminal-title
registry-ui-terminal-title-label = Заголовок окна
registry-ui-terminal-title-desc = Показывать в заголовке терминала сессию и её состояние (работает, ждёт ввода, простаивает)

## Модель

# provider-default
registry-provider-default-label = Маршрут по умолчанию
registry-provider-default-desc = Маршрут provider/model по умолчанию (например, openrouter/openai/gpt-5.5)

# provider-effort
registry-provider-effort-label = Уровень рассуждений
registry-provider-effort-desc = Уровень рассуждений новой сессии; пусто — уровень по умолчанию из профиля класса модели

# provider-allowed-models
registry-provider-allowed-models-label = Разрешённые модели
registry-provider-allowed-models-desc =
    Разрешённые маршруты provider/model или provider/* через запятую (пусто = разрешены все модели)
    Если список задан, все остальные модели, включая бесплатные модели OpenCode Zen, скрыты из выбора и отклоняются, если их выбрать.

# ui-fusion
registry-ui-fusion-label = Fusion
registry-ui-fusion-desc =
    Модель с рассуждениями планирует, а недорогая пишет код: planner/model -> implementer/model
    Пустое значение выключает Fusion. Сохраняется как planner и implementer в [ui.fusion].

# roles-subagent
registry-roles-subagent-label = Класс модели субагента
registry-roles-subagent-desc = Класс модели для субагента, у которого модель не указана (frontier, standard, flash, nano; session = модель самой сессии). Выбирается среди моделей провайдера сессии; модель, указанная при запуске, имеет приоритет

# roles-title
registry-roles-title-label = Класс модели для заголовков
registry-roles-title-desc = Класс модели для названий сессий и других мелких служебных вызовов, если session.title_model пуст

# roles-compaction
registry-roles-compaction-label = Класс модели для сжатия
registry-roles-compaction-desc = Класс модели для сводки при сжатии, если context.compaction_model пуст; используется класс выше, если контекстное окно модели не вмещает историю

# roles-sidekick
registry-roles-sidekick-label = Класс модели-напарника
registry-roles-sidekick-desc = Класс модели-напарника в Devin Fusion, если вы не выбрали модель сами

# session-title-model
registry-session-title-model-label = Модель для заголовков сессий
registry-session-title-model-desc = Модель, которая придумывает название сессии после первого ответа

# context-compaction-model
registry-context-compaction-model-label = Модель для сжатия
registry-context-compaction-model-desc = Модель, которая сжимает контекст (по умолчанию: модель сессии)

# permissions-explain-model
registry-permissions-explain-model-label = Модель для пояснений
registry-permissions-explain-model-desc = Модель, которая поясняет запросы разрешений (по умолчанию: модель сессии)

## Ввод

# keys
registry-keys-label = Горячие клавиши
registry-keys-desc = Клавиши для действий (настраиваются через /keys)

# keys-double-shift
registry-keys-double-shift-label = Меню по двойному Shift
registry-keys-double-shift-desc = Двойное нажатие Shift открывает главное меню

# keys-double-shift-ms
registry-keys-double-shift-ms-label = Интервал двойного Shift
registry-keys-double-shift-ms-desc = Максимум миллисекунд между двумя нажатиями Shift

# ui-vim
registry-ui-vim-label = Клавиши Vim
registry-ui-vim-desc = Модальное редактирование в стиле Vim в поле ввода

# ui-mouse
registry-ui-mouse-label = Мышь
registry-ui-mouse-desc = Отслеживание мыши и прокрутка в терминале; применяется к уже открытому терминалу

# ui-auto-copy
registry-ui-auto-copy-label = Автокопирование
registry-ui-auto-copy-desc = Сразу копировать выделенный мышью текст в буфер обмена (и в primary selection на Linux)

## Контекст

# context-compaction-threshold
registry-context-compaction-threshold-label = Порог сжатия
registry-context-compaction-threshold-desc = Доля заполнения контекстного окна, при которой запускается сжатие для всех моделей; пусто — «сжимать при» из профиля класса модели

# context-compaction-target-ratio
registry-context-compaction-target-ratio-label = Размер после сжатия
registry-context-compaction-target-ratio-desc = До какой доли контекстного окна нужно сократить историю при сжатии

# context-keep-recent-messages
registry-context-keep-recent-messages-label = Сохранять последние сообщения
registry-context-keep-recent-messages-desc = Сколько последних сообщений сохранять без изменений после сжатия

# context-keep-recent-turns
registry-context-keep-recent-turns-label = Сохранять последние запросы
registry-context-keep-recent-turns-desc = Последние N запросов пользователя, для которых результаты инструментов никогда не сокращаются

# context-default-context-window
registry-context-default-context-window-label = Контекстное окно по умолчанию
registry-context-default-context-window-desc = Контекстное окно модели, если оно не указано ни в providers.toml, ни в /models, ни в справочном каталоге, ни в общем context_window провайдера

# context-idle-mode
registry-context-idle-mode-label = Кэш при простое
registry-context-idle-mode-desc = Пока основной агент простаивает: повторно отправлять закэшированный prompt до истечения срока кэша провайдера (warm), сжимать, пока кэш ещё действует (compact; сводка использует кэш, только если compaction_model не задан или совпадает с моделью сессии), или сначала warm, потом compact; off отключает таймер

# context-idle-warm-for
registry-context-idle-warm-for-label = Время поддержания кэша
registry-context-idle-warm-for-desc = Как долго после последнего запроса продлевать срок действия кэша (90s, 30m, 2h)

# context-idle-compact-min-tokens
registry-context-idle-compact-min-tokens-label = Мин. число tokens для сжатия при простое
registry-context-idle-compact-min-tokens-desc = Сжатие при простое запускается, только если контекст не меньше этого размера (0 = половина контекстного окна)

# context-idle-ttl
registry-context-idle-ttl-label = TTL кэша при простое
registry-context-idle-ttl-desc = Свой срок действия кэша prompt (5m, 1h; минимум 1m); пусто = значение из документации провайдера для модели (OpenAI: 30m, 5m для моделей с in-memory кэшем; для организаций с zero-data-retention кэш хранится только в памяти, нужно указать 5m); если значение не документировано, режим простоя не работает

# context-economy-enabled
registry-context-economy-enabled-label = Управление контекстом по стоимости
registry-context-economy-enabled-desc = Удалять старые фрагменты истории и сжимать её с учётом ожидаемой стоимости оставшейся работы; off = сжимать только при достижении порога для класса модели

# context-economy-time-weight
registry-context-economy-time-weight-label = Цена ожидания
registry-context-economy-time-weight-desc = USD за секунду ожидания обработки prompt без кэша

# context-economy-quota-weight
registry-context-economy-quota-weight-label = Стоимость квоты тарифа
registry-context-economy-quota-weight-desc = Вес одной единицы квоты тарифа (запрос или tokens по справочной цене)

# context-economy-delegation
registry-context-economy-delegation-label = Сжимать при ожидании субагентов
registry-context-economy-delegation-desc = Удалять старые фрагменты истории и сжимать её, пока кэш действует, если основной агент ждёт субагентов дольше срока действия кэша

# context-tool-output-cap-chars
registry-context-tool-output-cap-chars-label = Лимит вывода инструмента, симв.
registry-context-tool-output-cap-chars-desc = Сколько символов максимум сохраняется из вывода одного вызова инструмента

# context-injection-cap-chars
registry-context-injection-cap-chars-label = Лимит вставки, симв.
registry-context-injection-cap-chars-desc = Сколько символов максимум в одном вставляемом фрагменте (уведомление, отчёт завершившегося субагента)

# context-injection-budget-chars
registry-context-injection-budget-chars-label = Общий лимит вставок, симв.
registry-context-injection-budget-chars-desc = Сколько символов всего отводится на одну группу вставляемых отчётов агентов

# context.instruction_files
registry-context-instruction-files-label = Файлы инструкций
registry-context-instruction-files-desc =
    Имена файлов через запятую, которые читаются как инструкции проекта: из каталога настроек, рабочего каталога и всех его родительских каталогов
    Добавьте CLAUDE.md или GEMINI.md, чтобы подключить правила, написанные для этих агентов. Инструкции отправляются с каждым запросом, поэтому каждый файл расходует tokens при каждом запросе.

# context-discover-foreign-instructions
registry-context-discover-foreign-instructions-label = Инструкции других агентов
registry-context-discover-foreign-instructions-desc = Читать также файлы инструкций для других агентов (.cursor/rules, .clinerules, Copilot, Windsurf, Gemini, Codex)

# context-instructions-cap-chars
registry-context-instructions-cap-chars-label = Лимит инструкций, симв.
registry-context-instructions-cap-chars-desc = Лимит для всех файлов инструкций вместе в system prompt

# memory-enabled
registry-memory-enabled-label = Память в prompt
registry-memory-enabled-desc = Добавлять закреплённые записи памяти и список недавних записей в system prompt

# memory.embedder
registry-memory-embedder-label = Эмбеддинги памяти
registry-memory-embedder-desc =
    Семантический поиск по памяти в дополнение к поиску по словам: выключен, модель эмбеддингов провайдера или локальная модель
    off ничего не отправляет и не скачивает. provider получает эмбеддинги текста памяти и запросов от модели из настройки «Модель эмбеддингов»; local вычисляет их в текущем процессе с помощью модели из настройки «Локальная модель». Её нужно сначала скачать: кнопкой «Скачать локальную модель» в GUI или командой pled memory download. При смене настройки индекс перестраивается.

# memory.embedding_model
registry-memory-embedding-model-label = Модель эмбеддингов
registry-memory-embedding-model-desc =
    Модель эмбеддингов провайдера для памяти в виде provider/model (например, opencode-go/text-embedding-3-small)
    Используется, когда «Эмбеддинги памяти» = provider. Экран настроек показывает модели каталога вида embedding; действует privacy.zdr_only.

# memory.local_model
registry-memory-local-model-label = Локальная модель
registry-memory-local-model-desc =
    Локальная модель эмбеддингов памяти (пусто = potion-base-8M, английская, 30 МБ, MIT)
    Используется, когда «Эмбеддинги памяти» = local. Скачивается только по запросу: кнопкой «Скачать локальную модель» в GUI или командой pled memory download.

# context-memory-cap-chars
registry-context-memory-cap-chars-label = Лимит памяти, симв.
registry-context-memory-cap-chars-desc = Сколько символов максимум отводится на память сессии

# session-history-page
registry-session-history-page-label = Размер страницы истории
registry-session-history-page-desc = Сколько элементов ленты подгружать из истории за раз

# session-plan-reminders
registry-session-plan-reminders-label = Напоминания о плане
registry-session-plan-reminders-desc = Напоминать агенту продолжить, если он остановился, а в плане остались незакрытые пункты

# session-plan-reminders-max
registry-session-plan-reminders-max-label = Макс. напоминаний о плане
registry-session-plan-reminders-max-desc = Сколько раз максимум напоминать о плане на одно сообщение пользователя

# ui-analyze-checkpoint-every
registry-ui-analyze-checkpoint-every-label = Интервал проверок для анализа
registry-ui-analyze-checkpoint-every-desc = Сколько действий между проверками качества контекста; работает с --analyze-mode (0 — выключено)

## Файлы

# read-outline-threshold
registry-read-outline-threshold-label = Порог чтения структуры
registry-read-outline-threshold-desc = Для файлов длиннее этого числа строк читать только структуру (0 = не переключаться автоматически)

# ui-folder-picker
registry-ui-folder-picker-label = Выбор папки
registry-ui-folder-picker-desc = Что показывает «Открыть папку» (Ctrl+O): встроенный выбор пути или системный диалог

## Shell

# exec-yield-after-secs
registry-exec-yield-after-secs-label = Переводить в фон через, сек
registry-exec-yield-after-secs-desc = Сколько секунд ждать завершения команды, прежде чем перевести её в фон

# exec-default-timeout-secs
registry-exec-default-timeout-secs-label = Тайм-аут по умолчанию, сек
registry-exec-default-timeout-secs-desc = Жёсткий тайм-аут в секундах для команды на переднем плане

# exec-stall-secs
registry-exec-stall-secs-label = Считать зависшей через, сек
registry-exec-stall-secs-desc = Сколько секунд команда может молчать, прежде чем придёт уведомление о зависании

# exec-kill-grace-secs
registry-exec-kill-grace-secs-label = Пауза перед SIGKILL, сек
registry-exec-kill-grace-secs-desc = Сколько секунд ждать между SIGTERM и SIGKILL

# exec-max-tasks
registry-exec-max-tasks-label = Макс. задач
registry-exec-max-tasks-desc = Сколько фоновых задач может выполняться одновременно

# exec-intercept-commands
registry-exec-intercept-commands-label = Перехватывать простые команды
registry-exec-intercept-commands-desc = Выполнять одиночный cat FILE в bash через инструмент read, а к одиночным head/tail/sed -n, grep/rg или find/ls -R добавлять подсказку про read, grep или glob; команды с конвейерами, цепочками или перенаправлениями выполняются без изменений

# exec-strip-co-authored-by
registry-exec-strip-co-authored-by-label = Убирать Co-Authored-By
registry-exec-strip-co-authored-by-desc = Без уведомления убирать строки Co-Authored-By: (в любом регистре) из сообщений commit, созданных агентом в bash; hooks репозитория работают как обычно. Нужен git 2.54+

# exec-max-spool-bytes
registry-exec-max-spool-bytes-label = Макс. размер файла вывода, байт
registry-exec-max-spool-bytes-desc = Максимальный размер файла с выводом одной задачи, в байтах

# exec-tail-bytes
registry-exec-tail-bytes-label = Конец вывода в памяти, байт
registry-exec-tail-bytes-desc = Сколько байт последнего вывода каждой задачи держать в памяти

# ui-tool-memory-percent
registry-ui-tool-memory-percent-label = Лимит памяти инструмента
registry-ui-tool-memory-percent-desc = Лимит RAM на один процесс инструмента, в процентах от памяти компьютера; 0 отключает

# ui-tool-memory-split-sessions
registry-ui-tool-memory-split-sessions-label = Делить лимит между сессиями
registry-ui-tool-memory-split-sessions-desc = Делить лимит памяти между одновременно работающими сессиями, а не выделять его целиком каждой

# resources-enabled
registry-resources-enabled-label = Защита ресурсов
registry-resources-enabled-desc = Не запускать новые и мягко останавливать процессы, когда на машине кончается память или место на диске

# resources-min-free-percent
registry-resources-min-free-percent-label = Мин. свободной памяти, %
registry-resources-min-free-percent-desc = Сколько процентов всей памяти (или лимита cgroup) должно оставаться свободным

# resources-overshoot-mb
registry-resources-overshoot-mb-label = Допуск ниже резерва, МБ
registry-resources-overshoot-mb-desc = На сколько МБ можно опуститься ниже резерва, прежде чем это считается нарушением

# resources-grace-secs
registry-resources-grace-secs-label = Задержка остановки при нарушении, сек
registry-resources-grace-secs-desc = Сколько секунд нарушение может сохраняться, прежде чем дерево процессов остановят

# resources-term-wait-secs
registry-resources-term-wait-secs-label = Ожидание после SIGTERM, сек
registry-resources-term-wait-secs-desc = Сколько секунд ждать между SIGTERM и SIGKILL, когда защита ресурсов останавливает процесс

# resources-max-process-percent
registry-resources-max-process-percent-label = Макс. памяти на процесс, %
registry-resources-max-process-percent-desc = Жёсткий лимит на одно дерево процессов в процентах от всей памяти (0 = выкл)

# resources-nice
registry-resources-nice-label = Приоритет процессов (nice)
registry-resources-nice-desc = Значение nice для запускаемых процессов (0 = выкл)

# resources-sample-ms-idle-headroom
registry-resources-sample-ms-idle-headroom-label = Интервал замеров (памяти хватает), мс
registry-resources-sample-ms-idle-headroom-desc = Интервал замеров в миллисекундах, пока свободной памяти достаточно

# resources-sample-ms-pressure
registry-resources-sample-ms-pressure-label = Интервал замеров (памяти мало), мс
registry-resources-sample-ms-pressure-desc = Как часто замерять память у границы резерва или ниже неё, в мс

# daemon-idle-timeout-secs
registry-daemon-idle-timeout-secs-label = Остановка daemon при простое, сек
registry-daemon-idle-timeout-secs-desc = Через сколько секунд простоя daemon завершает работу (0 отключает)

# daemon-socket
registry-daemon-socket-label = Путь к сокету
registry-daemon-socket-desc = Свой путь к Unix-сокету для IPC с daemon

## Sandbox

# sandbox.mode
registry-sandbox-mode-label = Режим sandbox
registry-sandbox-mode-desc =
    Доступ команд и файловых инструментов: off, default (запись только в проект и кэши, секреты недоступны для чтения) или strict (видны только проект и системные файлы, домашний каталог скрыт)
    Действует для команд, запущенных после изменения. Файл проекта .pled/sandbox.toml может сузить доступ, а расширить — только после одобрения именно этой версии файла.

# sandbox.network
registry-sandbox-network-label = Сеть в режиме strict
registry-sandbox-network-desc =
    Сеть внутри режима strict: off или allowlist (только разрешённые хосты)
    В режиме default сеть есть всегда.

# sandbox.allow_read
registry-sandbox-allow-read-label = Дополнительные каталоги для чтения
registry-sandbox-allow-read-desc =
    Каталоги через запятую, видимые только для чтения в режиме strict (/usr, несколько файлов /etc и проект видны всегда)
    В режиме default уже доступно чтение всего, кроме секретов. Пути абсолютные, с ~/ или $VAR; доступ к секретам остаётся закрытым.

# sandbox.allow_write
registry-sandbox-allow-write-label = Дополнительные каталоги для записи
registry-sandbox-allow-write-desc =
    Каталоги через запятую, куда команды и файловые инструменты могут писать помимо проекта и отдельного временного каталога сессии
    Пути абсолютные, с ~/ или $VAR; доступ к секретам остаётся закрытым.

# sandbox.deny_read
registry-sandbox-deny-read-label = Дополнительные секретные пути
registry-sandbox-deny-read-desc =
    Дополнительные пути через запятую, недоступные для чтения и записи, в дополнение к встроенному списку секретов
    Встроены: ~/.ssh, ~/.gnupg, ~/.aws, ~/.azure, ~/.config/gcloud, ~/.kube, ~/.docker/config.json, ~/.netrc, ~/.git-credentials, хранилища паролей, связки ключей, профили браузеров и собственные учётные данные pled.

# sandbox.network_allow
registry-sandbox-network-allow-label = Разрешённые хосты
registry-sandbox-network-invalid-host = Недопустимый хост { $pattern }: укажите example.com или *.example.com без схемы, порта и пустых частей имени.
registry-sandbox-network-invalid-wildcard = Недопустимый шаблон { $pattern }: используйте *.example.com, а не публичный суффикс или IP-адрес.
registry-sandbox-list-limit = Максимальное число записей в списке: { $limit }.
registry-sandbox-network-allow-desc =
    Хосты через запятую, доступные в режиме strict при sandbox.network = "allowlist": example.com или *.example.com для поддоменов
    Только HTTP(S), через собственный прокси pled.

# sandbox.presets.rust
registry-sandbox-presets-rust-label = Rust toolchain
registry-sandbox-presets-rust-desc =
    Открывает доступ к toolchain Rust: ~/.rustup и ~/.cargo/bin только для чтения, кэши реестра cargo и git доступны для записи
    Работает в режимах default и strict; каталог, которого на машине нет, пропускается.

# sandbox.presets.node
registry-sandbox-presets-node-label = Node.js toolchain
registry-sandbox-presets-node-desc =
    Открывает доступ к toolchains Node.js: кэши npm, pnpm, yarn и bun доступны для записи, исполняемые файлы nvm, volta и bun — только для чтения
    Работает в режимах default и strict; каталог, которого на машине нет, пропускается.

# sandbox.presets.python
registry-sandbox-presets-python-label = Python toolchain
registry-sandbox-presets-python-desc =
    Открывает доступ к toolchains Python: кэши pip и uv доступны для записи, интерпретаторы pyenv и uv — только для чтения
    Работает в режимах default и strict; каталог, которого на машине нет, пропускается.

# sandbox.presets.go
registry-sandbox-presets-go-label = Go toolchain
registry-sandbox-presets-go-desc =
    Открывает доступ к Go: кэши модулей и сборки доступны для записи, ~/go/bin — только для чтения
    Работает в режимах default и strict; каталог, которого на машине нет, пропускается.

# sandbox.presets.java
registry-sandbox-presets-java-label = Java toolchain
registry-sandbox-presets-java-desc =
    Открывает доступ для сборки Java: кэши репозиториев gradle и maven доступны для записи, каталоги установок sdkman — только для чтения
    Работает в режимах default и strict; каталог, которого на машине нет, пропускается.

# sandbox.presets.github_cli
registry-sandbox-presets-github-cli-label = Вход GitHub CLI
registry-sandbox-presets-github-cli-desc =
    Разрешает командам и файловым инструментам читать и изменять ~/.config/gh, где хранится token для входа в gh
    Выключено по умолчанию: token — секрет. Включите, чтобы агент мог пользоваться gh.

# sandbox.presets.npm_auth
registry-sandbox-presets-npm-auth-label = Tokens npm / yarn / pnpm
registry-sandbox-presets-npm-auth-desc =
    Разрешает командам и файловым инструментам читать ~/.npmrc, ~/.yarnrc, ~/.yarnrc.yml и файл авторизации pnpm, где хранятся tokens реестров
    Выключено по умолчанию: tokens — секреты. Включите, чтобы агент мог устанавливать пакеты из приватного реестра или публиковать в него.

# sandbox.presets.docker
registry-sandbox-presets-docker-label = Сокеты Docker / Podman
registry-sandbox-presets-docker-desc =
    Разрешает командам доступ к сокетам docker, podman и containerd
    Выключено по умолчанию: доступ к этим сокетам равен правам root на машине (контейнер может смонтировать любой путь).

# sandbox.presets.ssh_agent
registry-sandbox-presets-ssh-agent-label = Агенты SSH и GPG
registry-sandbox-presets-ssh-agent-desc =
    Разрешает командам пользоваться запущенными ssh-agent, gpg-agent и сокетами связки ключей
    Выключено по умолчанию: команда с доступом к агенту может подписывать данные и проходить аутентификацию с вашими ключами, хотя ~/.ssh остаётся недоступным для чтения.

## Инструменты

# tools-read-enabled
registry-tools-read-enabled-label = Инструмент: read
registry-tools-read-enabled-desc = Включить инструмент `read`

# tools-write-enabled
registry-tools-write-enabled-label = Инструмент: write
registry-tools-write-enabled-desc = Включить инструмент `write`

# tools-edit-enabled
registry-tools-edit-enabled-label = Инструмент: edit
registry-tools-edit-enabled-desc = Включить инструмент `edit`

# tools-multi-edit-enabled
registry-tools-multi-edit-enabled-label = Инструмент: multi_edit
registry-tools-multi-edit-enabled-desc = Включить инструмент `multi_edit`

# tools-bash-enabled
registry-tools-bash-enabled-label = Инструмент: bash
registry-tools-bash-enabled-desc = Включить инструмент `bash`

# tools-batch-enabled
registry-tools-batch-enabled-label = Инструмент: batch
registry-tools-batch-enabled-desc = Включить инструмент `batch`

# tools-ask-question-enabled
registry-tools-ask-question-enabled-label = Инструмент: ask_question
registry-tools-ask-question-enabled-desc = Включить инструмент `ask_question`

# tools-bg-enabled
registry-tools-bg-enabled-label = Инструмент: bg
registry-tools-bg-enabled-desc = Включить инструмент `bg`

# tools-cron-enabled
registry-tools-cron-enabled-label = Инструмент: cron
registry-tools-cron-enabled-desc = Включить инструмент `cron`

# tools-monitor-enabled
registry-tools-monitor-enabled-label = Инструмент: monitor
registry-tools-monitor-enabled-desc = Включить инструмент `monitor`

# tools-grep-enabled
registry-tools-grep-enabled-label = Инструмент: grep
registry-tools-grep-enabled-desc = Включить инструмент `grep`

# tools-glob-enabled
registry-tools-glob-enabled-label = Инструмент: glob
registry-tools-glob-enabled-desc = Включить инструмент `glob`

# tools-ls-enabled
registry-tools-ls-enabled-label = Инструмент: ls
registry-tools-ls-enabled-desc = Включить инструмент `ls`

# tools-plan-enabled
registry-tools-plan-enabled-label = Инструмент: plan
registry-tools-plan-enabled-desc = Включить инструмент `plan`

# tools-agent-enabled
registry-tools-agent-enabled-label = Инструмент: agent
registry-tools-agent-enabled-desc = Включить инструмент `agent`

# tools-webfetch-enabled
registry-tools-webfetch-enabled-label = Инструмент: webfetch
registry-tools-webfetch-enabled-desc = Включить инструмент `webfetch`

# tools-websearch-enabled
registry-tools-websearch-enabled-label = Инструмент: websearch
registry-tools-websearch-enabled-desc = Включить инструмент `websearch`

# tools-report-status-enabled
registry-tools-report-status-enabled-label = Инструмент: report_status
registry-tools-report-status-enabled-desc = Включить инструмент `report_status`

# tools-memory-write-enabled
registry-tools-memory-write-enabled-label = Инструмент: memory_write
registry-tools-memory-write-enabled-desc = Включить инструмент `memory_write`

# tools-memory-read-enabled
registry-tools-memory-read-enabled-label = Инструмент: memory_read
registry-tools-memory-read-enabled-desc = Включить инструмент `memory_read`

# tools-skill-enabled
registry-tools-skill-enabled-label = Инструмент: skill
registry-tools-skill-enabled-desc = Включить инструмент `skill`

# tools-skill-search-enabled
registry-tools-skill-search-enabled-label = Инструмент: skill_search
registry-tools-skill-search-enabled-desc = Включить инструмент `skill_search`

# permissions-default-mode
registry-permissions-default-mode-label = Режим разрешений по умолчанию
registry-permissions-default-mode-desc = Режим по умолчанию: build, auto, plan или bypass

# permissions-allow-catastrophic
registry-permissions-allow-catastrophic-label = Разрешить катастрофические команды
registry-permissions-allow-catastrophic-desc = В режиме bypass выполнять разрушительные команды без подтверждения

# agents-max-live
registry-agents-max-live-label = Макс. одновременных субагентов
registry-agents-max-live-desc = Сколько субагентов может работать одновременно в одной сессии; запуск сверх лимита отклоняется

# agents-max-turns
registry-agents-max-turns-label = Макс. шагов субагента
registry-agents-max-turns-desc = Сколько шагов с вызовами инструментов может сделать субагент, прежде чем его остановят

# agents-allow-restricted
registry-agents-allow-restricted-label = Разрешить ограниченные модели
registry-agents-allow-restricted-desc = Разрешить запускать субагентов на ограниченных моделях (agents.restricted_models)

# agents-restricted-models
registry-agents-restricted-models-label = Ограниченные модели
registry-agents-restricted-models-desc = Подстроки ID моделей через запятую; такие модели нельзя запускать как субагентов, пока agents.allow_restricted не true

# web-default-num-results
registry-web-default-num-results-label = Результатов поиска по умолчанию
registry-web-default-num-results-desc = Сколько результатов поиска возвращать по умолчанию

# web-request-timeout-secs
registry-web-request-timeout-secs-label = Тайм-аут веб-запросов
registry-web-request-timeout-secs-desc = Тайм-аут запросов веб-инструментов в секундах

# mcp-servers
registry-mcp-servers-label = MCP-серверы
registry-mcp-servers-desc = Настроенные MCP-серверы (управление через /mcp или /import)

# mcp-sampling
registry-mcp-sampling-label = MCP sampling
registry-mcp-sampling-desc = Включить поддержку sampling в MCP-клиенте

# mcp-sampling-max-tokens
registry-mcp-sampling-max-tokens-label = Макс. число tokens для MCP sampling
registry-mcp-sampling-max-tokens-desc = Сколько tokens максимум отводится на один запрос MCP sampling

# mcp-idle-timeout-secs
registry-mcp-idle-timeout-secs-label = Сон MCP при простое, сек
registry-mcp-idle-timeout-secs-desc = Через сколько секунд простоя MCP-сервер засыпает (0 отключает)

# mcp.mode
registry-mcp-mode-label = Режим MCP
registry-mcp-mode-desc = Как модель получает инструменты MCP: tools — схемы инструментов в каждом запросе; cli — без схем, модель вызывает `pled mcp describe|call` через bash; auto — cli для сервера, чьи схемы превышают mcp.cli_threshold_tokens. Собственный `mode` сервера имеет приоритет

# mcp.cli_threshold_tokens
registry-mcp-cli-threshold-tokens-label = Порог CLI для MCP, tokens
registry-mcp-cli-threshold-tokens-desc = В режиме auto обращаться к серверу через bash, а не напрямую через инструменты, если оценка размера его схем инструментов превышает это число tokens

## Провайдеры

# transports-claude-command
registry-transports-claude-command-label = Команда Claude CLI
registry-transports-claude-command-desc = Имя исполняемого файла или путь к CLI подписки Claude Code

# transports-claude-max-live
registry-transports-claude-max-live-label = Макс. процессов Claude
registry-transports-claude-max-live-desc = Сколько подпроцессов Claude Code CLI держать готовыми к работе; при запуске ещё одного закрывается тот, который дольше всех простаивает

# transports-antigravity-command
registry-transports-antigravity-command-label = Команда Antigravity CLI
registry-transports-antigravity-command-desc = Имя исполняемого файла или путь к Antigravity CLI

# transports-antigravity-args
registry-transports-antigravity-args-label = Аргументы Antigravity CLI
registry-transports-antigravity-args-desc = Аргументы для Antigravity CLI через пробел (по умолчанию: acp)

# provider-stream-idle-secs
registry-provider-stream-idle-secs-label = Тайм-аут ожидания данных в потоке
registry-provider-stream-idle-secs-desc = Базовый тайм-аут в секундах, если в потоковом ответе долго ничего не приходит

# provider-max-retries
registry-provider-max-retries-label = Макс. повторов
registry-provider-max-retries-desc = Сколько раз максимум повторять запрос к провайдеру после ошибки

# limits-max-provider-concurrency
registry-limits-max-provider-concurrency-label = Параллельные запросы к провайдеру
registry-limits-max-provider-concurrency-desc = Лимит одновременных запросов на пару «провайдер + ключ»; runtime отклоняет значения вне 1..=1024

# provider-max-concurrent
registry-provider-max-concurrent-label = Макс. одновременных запросов
registry-provider-max-concurrent-desc = Устарело, используйте limits.max_provider_concurrency. Верхняя граница адаптивного лимита для провайдера (0 = без ограничений); если в файле задан только этот ключ, его значение используется и для ключа limits

# provider-catalog-ttl-secs
registry-provider-catalog-ttl-secs-label = TTL каталога моделей, сек
registry-provider-catalog-ttl-secs-desc = Через сколько секунд закэшированный каталог моделей считается устаревшим

# provider.codex.auto_redeem
registry-provider-codex-auto-redeem-label = Тратить сохранённые сбросы автоматически
registry-provider-codex-auto-redeem-desc = Автоматически использовать сохранённый сброс лимита ChatGPT, когда лимит блокирует запрос или срок действия сброса вот-вот истечёт. Если выкл, сброс используется только через /reset-usage

# provider.codex.min_blocked_minutes
registry-provider-codex-min-blocked-minutes-label = Мин. длительность блокировки для автосброса
registry-provider-codex-min-blocked-minutes-desc = Использовать сброс для заблокированного запроса, только если блокировка продлится хотя бы столько минут (короткое ожидание не стоит сброса); увеличьте значение, чтобы не сбрасывать лимит 5-часового окна

# provider.codex.keep_credits
registry-provider-codex-keep-credits-label = Резерв сбросов
registry-provider-codex-keep-credits-desc = Сколько сбросов оставлять в резерве при автоматическом использовании (0: можно использовать и последний); резерв не распространяется на сброс, срок действия которого вот-вот истечёт

# provider.codex.salvage_horizon_hours
registry-provider-codex-salvage-horizon-hours-label = Использовать истекающие сбросы за, ч
registry-provider-codex-salvage-horizon-hours-desc = Использовать сброс, срок действия которого истекает в течение этого числа часов, если израсходована хотя бы четверть лимита за окно; 0 = только сброс, истекающий в ближайшие 5 минут

# zdr
registry-zdr-label = Режим ZDR
registry-zdr-desc = Маршрутизация только через zero-data-retention: always, session (переключение по Alt+Z) или off

# privacy-zdr-only
registry-privacy-zdr-only-label = Только ZDR
registry-privacy-zdr-only-desc = Скрывать модели без zero-data-retention и отклонять запросы к ним. Модель с неизвестной политикой считается не-ZDR; локальные Ollama / LM Studio всегда считаются ZDR. Для OpenRouter запросы отправляются только на endpoint с ZDR. Подписки (Claude, вход через ChatGPT, Antigravity, Devin, coding и token plans) никогда не бывают ZDR

## Сеть

# network-dns-mode
registry-network-dns-mode-label = DNS-резолвер
registry-network-dns-mode-desc =
    Как Pled Harness определяет IP-адреса по именам хостов для своих соединений: auto (самый быстрый шифрованный резолвер), system или custom (только ваши резолверы)
    Команды агента в shell по-прежнему используют системный резолвер. Если все шифрованные резолверы недоступны, запросы отправляются системному резолверу и появляется предупреждение.

# network-dns-encrypted-only
registry-network-dns-encrypted-only-label = Только шифрованный DNS
registry-network-dns-encrypted-only-desc = Использовать только DNS over HTTPS и DNS over TLS; если выкл, также измерять скорость обычного DNS доверенных сервисов (порт 53) и разрешать свои резолверы без шифрования

# network-ip-family
registry-network-ip-family-label = Версия IP
registry-network-ip-family-desc = Какие адреса использует Pled Harness для соединений: auto пробует IPv6 и IPv4 параллельно (happy eyeballs), v4 или v6 разрешает только выбранную версию IP

# network-autotune-http1-fallback
registry-network-autotune-http1-fallback-label = Переход на HTTP/1.1
registry-network-autotune-http1-fallback-desc = Если поток HTTP/2 к хосту завис, запомнить хост как «только HTTP/1.1» на сутки и повторить запрос по HTTP/1.1

# network-autotune-prewarm
registry-network-autotune-prewarm-label = Заранее открывать соединение
registry-network-autotune-prewarm-desc = Открывать соединение с провайдером при открытии сессии, чтобы не ждать handshake при первом запросе

## Remote

# remote-enabled
registry-remote-enabled-label = Remote
registry-remote-enabled-desc =
    Поддерживать одно исходящее соединение с relay, чтобы привязанные устройства могли подключаться к этому Pled Harness
    Весь обмен между этим компьютером и устройством зашифрован end-to-end: relay пересылает байты, которые не может прочитать. Если выкл, соединения нет вообще.

# remote-relay-url
registry-remote-relay-url-label = URL relay
registry-remote-relay-url-desc =
    Адрес relay, к которому подключается daemon: wss://host[/path]
    Привязанные устройства находят этот компьютер через комнату на relay, поэтому после смены адреса нужен новый код привязки (уже привязанные устройства остаются на старом адресе).

## Обновления

# update-check
registry-update-check-label = Проверять обновления
registry-update-check-desc = Проверять наличие новой версии Pled Harness на сервере релизов при запуске daemon и не чаще раза в день после выполнения запроса (таймер между проверками не запускается)

# update-auto
registry-update-auto-label = Устанавливать обновления автоматически
registry-update-auto-desc = Скачивать, проверять и устанавливать новый релиз вместо текущего исполняемого файла, когда агент не выполняет запрос (только для опубликованных сборок в папке, доступной для записи). Запущенный Pled Harness остаётся на старой версии до перезапуска.

## Приватность

# telemetry-heartbeat
registry-telemetry-heartbeat-label = Счётчик активных установок
registry-telemetry-heartbeat-desc = Не чаще раза в час, пока вы работаете в Pled Harness, сообщать pled.sh, что установка активна: один случайный token, который меняется каждые сутки по UTC; ОС, версия приложения и тип клиента не передаются, адрес не сохраняется. Эти данные формируют счётчик «активны сегодня» на pled.sh. Включено по умолчанию; со статистикой ниже не связано.

# telemetry-enabled
registry-telemetry-enabled-label = Анонимная статистика
registry-telemetry-enabled-desc = Раз в день отправлять анонимный отчёт: какие модели и инструменты вы используете, насколько успешно они работают, сведения о сбоях и тип системы (ОС, ядро, CPU, RAM). Ваш код, prompt, пути и команды никогда не отправляются. Выключено по умолчанию; отчёт отправляется со случайным ID, на странице которого можно просмотреть и удалить все отправленные данные.

## Диск

# resources-min-free-disk-mb
registry-resources-min-free-disk-mb-label = Мин. свободное место на диске, МБ
registry-resources-min-free-disk-mb-desc = Сколько МБ должно оставаться свободными в папке с выводом задач

## Плагины

# plugins-enabled
registry-plugins-enabled-label = Плагины
registry-plugins-enabled-desc = Включить поддержку плагинов

# plugins-wasm-memory-mb
registry-plugins-wasm-memory-mb-label = Память WASM, МБ
registry-plugins-wasm-memory-mb-desc = Сколько МБ RAM максимум выделять одному WASM-плагину

# plugins-lua-memory-mb
registry-plugins-lua-memory-mb-label = Память Lua, МБ
registry-plugins-lua-memory-mb-desc = Сколько МБ RAM максимум выделять одному Lua-плагину

# plugins-hook-timeout-ms
registry-plugins-hook-timeout-ms-label = Тайм-аут hook, мс
registry-plugins-hook-timeout-ms-desc = Сколько миллисекунд максимум может выполняться hook плагина

# plugins-marketplace
registry-plugins-marketplace-label = Маркетплейс плагинов
registry-plugins-marketplace-desc = Маркетплейс, который открывает /plugins: owner/repo, owner/repo@ref или https-URL

# skills-enabled
registry-skills-enabled-label = Skills
registry-skills-enabled-desc = Включить поиск и вызов skills

# skills.pinned
registry-skills-pinned-label = Закреплённые skills
registry-skills-pinned-desc =
    Имена skills через запятую: они всегда включены в system prompt в пределах бюджета списка; остальные находятся через skill_search
    Дополнительные skills для проекта можно закрепить в .pled/skills.toml.

# skills.disabled
registry-skills-disabled-label = Отключённые skills
registry-skills-disabled-desc =
    Имена skills через запятую: они исключены из списков, поиска и загрузки во всех проектах
    Файл проекта .pled/skills.toml не может включить их обратно.

# skills-max-body-bytes
registry-skills-max-body-bytes-label = Макс. размер skill, байт
registry-skills-max-body-bytes-desc = Сколько байт максимум в одном загружаемом skill или его разделе

# skills-max-listed
registry-skills-max-listed-label = Макс. skills в списке
registry-skills-max-listed-desc = Сколько skills может быть в списке system prompt; остальные находятся через skill_search

# skills.inline_bytes
registry-skills-inline-bytes-label = Порог полной загрузки skill, байт
registry-skills-inline-bytes-desc = Skills до этого размера загружаются целиком; для более крупных загружаются метаданные и оглавление, затем модель выбирает раздел по заголовку

# skills.listing_budget_tokens
registry-skills-listing-budget-tokens-label = Бюджет списка skills
registry-skills-listing-budget-tokens-desc = Максимальный размер списка skills в system prompt, по оценке числа tokens

# skills.auto_pinned
registry-skills-auto-pinned-label = Часто используемые skills в списке
registry-skills-auto-pinned-desc = Сколько наиболее часто загружаемых skills показывать после закреплённых

# profiles.frontier.prompt
registry-profiles-frontier-prompt-label = Frontier: system prompt
registry-profiles-frontier-prompt-desc =
    System prompt для моделей класса frontier
    full — полный; standard — без длинных примеров; compact — короткий список правил; minimal — только основные правила.

# profiles.frontier.edit
registry-profiles-frontier-edit-label = Frontier: формат правок
registry-profiles-frontier-edit-desc =
    Как модели класса frontier меняют файлы
    str_replace — точная замена блоков; str_replace_then_whole_file — если не удалось найти точное совпадение, файл переписывается целиком; whole_file_under — файлы короче лимита строк переписываются целиком; whole_file — без частичных правок.

# profiles.frontier.whole_file_lines
registry-profiles-frontier-whole-file-lines-label = Frontier: лимит строк для перезаписи
registry-profiles-frontier-whole-file-lines-desc = Файлы короче этого лимита переписываются целиком (whole_file_under)

# profiles.frontier.pruning
registry-profiles-frontier-pruning-label = Frontier: очистка истории
registry-profiles-frontier-pruning-desc =
    Как сокращается история моделей класса frontier
    model_marks — модель помечает устаревший контекст; rules_with_hints — правила Pled Harness с подсказками модели; rules — правила Pled Harness; aggressive_rules — остаются только последние запросы.

# profiles.frontier.keep_turns
registry-profiles-frontier-keep-turns-label = Frontier: сколько запросов хранить
registry-profiles-frontier-keep-turns-desc = Сколько последних запросов aggressive_rules оставляет без изменений

# profiles.frontier.compact_ceiling
registry-profiles-frontier-compact-ceiling-label = Frontier: сжимать при
registry-profiles-frontier-compact-ceiling-desc =
    Предельная доля заполнения контекстного окна, при которой модели класса frontier запускают сжатие
    context.compaction_threshold, если задан, заменяет это значение для всех классов.

# profiles.frontier.default_effort
registry-profiles-frontier-default-effort-label = Frontier: уровень рассуждений
registry-profiles-frontier-default-effort-desc =
    Уровень рассуждений моделей класса frontier по умолчанию
    Применяется, если он не задан ни в provider.effort, ни при запуске субагента.

# profiles.frontier.counter_line
registry-profiles-frontier-counter-line-label = Frontier: строка счётчика контекста
registry-profiles-frontier-counter-line-desc = Добавлять к результатам инструментов строку со счётчиком контекста

# profiles.standard.prompt
registry-profiles-standard-prompt-label = Standard: system prompt
registry-profiles-standard-prompt-desc =
    System prompt для моделей класса standard
    full — полный; standard — без длинных примеров; compact — короткий список правил; minimal — только основные правила.

# profiles.standard.edit
registry-profiles-standard-edit-label = Standard: формат правок
registry-profiles-standard-edit-desc =
    Как модели класса standard меняют файлы
    str_replace — точная замена блоков; str_replace_then_whole_file — если не удалось найти точное совпадение, файл переписывается целиком; whole_file_under — файлы короче лимита строк переписываются целиком; whole_file — без частичных правок.

# profiles.standard.whole_file_lines
registry-profiles-standard-whole-file-lines-label = Standard: лимит строк для перезаписи
registry-profiles-standard-whole-file-lines-desc = Файлы короче этого лимита переписываются целиком (whole_file_under)

# profiles.standard.pruning
registry-profiles-standard-pruning-label = Standard: очистка истории
registry-profiles-standard-pruning-desc =
    Как сокращается история моделей класса standard
    model_marks — модель помечает устаревший контекст; rules_with_hints — правила Pled Harness с подсказками модели; rules — правила Pled Harness; aggressive_rules — остаются только последние запросы.

# profiles.standard.keep_turns
registry-profiles-standard-keep-turns-label = Standard: сколько запросов хранить
registry-profiles-standard-keep-turns-desc = Сколько последних запросов aggressive_rules оставляет без изменений

# profiles.standard.compact_ceiling
registry-profiles-standard-compact-ceiling-label = Standard: сжимать при
registry-profiles-standard-compact-ceiling-desc =
    Предельная доля заполнения контекстного окна, при которой модели класса standard запускают сжатие
    context.compaction_threshold, если задан, заменяет это значение для всех классов.

# profiles.standard.default_effort
registry-profiles-standard-default-effort-label = Standard: уровень рассуждений
registry-profiles-standard-default-effort-desc =
    Уровень рассуждений моделей класса standard по умолчанию
    Применяется, если он не задан ни в provider.effort, ни при запуске субагента.

# profiles.standard.counter_line
registry-profiles-standard-counter-line-label = Standard: строка счётчика контекста
registry-profiles-standard-counter-line-desc = Добавлять к результатам инструментов строку со счётчиком контекста

# profiles.flash.prompt
registry-profiles-flash-prompt-label = Flash: system prompt
registry-profiles-flash-prompt-desc =
    System prompt для моделей класса flash
    full — полный; standard — без длинных примеров; compact — короткий список правил; minimal — только основные правила.

# profiles.flash.edit
registry-profiles-flash-edit-label = Flash: формат правок
registry-profiles-flash-edit-desc =
    Как модели класса flash меняют файлы
    str_replace — точная замена блоков; str_replace_then_whole_file — если не удалось найти точное совпадение, файл переписывается целиком; whole_file_under — файлы короче лимита строк переписываются целиком; whole_file — без частичных правок.

# profiles.flash.whole_file_lines
registry-profiles-flash-whole-file-lines-label = Flash: лимит строк для перезаписи
registry-profiles-flash-whole-file-lines-desc = Файлы короче этого лимита переписываются целиком (whole_file_under)

# profiles.flash.pruning
registry-profiles-flash-pruning-label = Flash: очистка истории
registry-profiles-flash-pruning-desc =
    Как сокращается история моделей класса flash
    model_marks — модель помечает устаревший контекст; rules_with_hints — правила Pled Harness с подсказками модели; rules — правила Pled Harness; aggressive_rules — остаются только последние запросы.

# profiles.flash.keep_turns
registry-profiles-flash-keep-turns-label = Flash: сколько запросов хранить
registry-profiles-flash-keep-turns-desc = Сколько последних запросов aggressive_rules оставляет без изменений

# profiles.flash.compact_ceiling
registry-profiles-flash-compact-ceiling-label = Flash: сжимать при
registry-profiles-flash-compact-ceiling-desc =
    Предельная доля заполнения контекстного окна, при которой модели класса flash запускают сжатие
    context.compaction_threshold, если задан, заменяет это значение для всех классов.

# profiles.flash.default_effort
registry-profiles-flash-default-effort-label = Flash: уровень рассуждений
registry-profiles-flash-default-effort-desc =
    Уровень рассуждений моделей класса flash по умолчанию
    Применяется, если он не задан ни в provider.effort, ни при запуске субагента.

# profiles.flash.counter_line
registry-profiles-flash-counter-line-label = Flash: строка счётчика контекста
registry-profiles-flash-counter-line-desc = Добавлять к результатам инструментов строку со счётчиком контекста

# profiles.nano.prompt
registry-profiles-nano-prompt-label = Nano: system prompt
registry-profiles-nano-prompt-desc =
    System prompt для моделей класса nano
    full — полный; standard — без длинных примеров; compact — короткий список правил; minimal — только основные правила.

# profiles.nano.edit
registry-profiles-nano-edit-label = Nano: формат правок
registry-profiles-nano-edit-desc =
    Как модели класса nano меняют файлы
    str_replace — точная замена блоков; str_replace_then_whole_file — если не удалось найти точное совпадение, файл переписывается целиком; whole_file_under — файлы короче лимита строк переписываются целиком; whole_file — без частичных правок.

# profiles.nano.whole_file_lines
registry-profiles-nano-whole-file-lines-label = Nano: лимит строк для перезаписи
registry-profiles-nano-whole-file-lines-desc = Файлы короче этого лимита переписываются целиком (whole_file_under)

# profiles.nano.pruning
registry-profiles-nano-pruning-label = Nano: очистка истории
registry-profiles-nano-pruning-desc =
    Как сокращается история моделей класса nano
    model_marks — модель помечает устаревший контекст; rules_with_hints — правила Pled Harness с подсказками модели; rules — правила Pled Harness; aggressive_rules — остаются только последние запросы.

# profiles.nano.keep_turns
registry-profiles-nano-keep-turns-label = Nano: сколько запросов хранить
registry-profiles-nano-keep-turns-desc = Сколько последних запросов aggressive_rules оставляет без изменений

# profiles.nano.compact_ceiling
registry-profiles-nano-compact-ceiling-label = Nano: сжимать при
registry-profiles-nano-compact-ceiling-desc =
    Предельная доля заполнения контекстного окна, при которой модели класса nano запускают сжатие
    context.compaction_threshold, если задан, заменяет это значение для всех классов.

# profiles.nano.default_effort
registry-profiles-nano-default-effort-label = Nano: уровень рассуждений
registry-profiles-nano-default-effort-desc =
    Уровень рассуждений моделей класса nano по умолчанию
    Применяется, если он не задан ни в provider.effort, ни при запуске субагента.

# profiles.nano.counter_line
registry-profiles-nano-counter-line-label = Nano: строка счётчика контекста
registry-profiles-nano-counter-line-desc = Добавлять к результатам инструментов строку со счётчиком контекста

# Labels of the enum values of the profile rows, shared by the GUI and the TUI.
# registry-value-<registry key, tier dropped>-<value>
registry-value-profiles-default-effort-low = низкий
registry-value-profiles-default-effort-medium = средний
registry-value-profiles-default-effort-high = высокий
registry-value-profiles-default-effort-xhigh = очень высокий
registry-value-profiles-default-effort-max = максимальный
registry-value-profiles-prompt-full = полный
registry-value-profiles-prompt-standard = стандартный
registry-value-profiles-prompt-compact = компактный
registry-value-profiles-prompt-minimal = минимальный
registry-value-profiles-edit-str-replace = str_replace
registry-value-profiles-edit-str-replace-then-whole-file = str_replace, затем файл целиком
registry-value-profiles-edit-whole-file-under = короткие файлы целиком
registry-value-profiles-edit-whole-file = файл целиком
registry-value-profiles-pruning-model-marks = модель помечает, Pled Harness применяет
registry-value-profiles-pruning-rules-with-hints = правила Pled Harness, подсказки модели
registry-value-profiles-pruning-rules = правила Pled Harness
registry-value-profiles-pruning-aggressive-rules = строгое сокращение по правилам Pled Harness
