## Лента TUI, карточки инструментов, описания клавиш, выбор модели, анализ, панель, боковая панель, вставка и буфер обмена.
## Ключи начинаются с `tui-`.

## Описания действий для привязки клавиш

tui-key-follow-agent = Следить за агентом (автопрокрутка)
tui-key-files-overlay = Показать файлы, с которыми работал агент
tui-key-next-agent = Следующий агент или задача
tui-key-prev-agent = Предыдущий агент или задача
tui-key-session-picker = Открыть выбор сессии
tui-key-bg-list = Открыть список фоновых задач
tui-key-scroll-up = Прокрутить ленту вверх
tui-key-scroll-down = Прокрутить ленту вниз
tui-key-scroll-top = Прокрутить ленту в начало
tui-key-scroll-bottom = Прокрутить ленту в конец
tui-key-cancel = Отмена, закрыть окно, перестать следить; дважды: остановить запрос
tui-key-submit = Отправить prompt или открыть панель
tui-key-newline = Новая строка в поле ввода
tui-key-clear-input = Очистить поле ввода
tui-key-delete-word-forward = Удалить слово справа
tui-key-delete-word-back = Удалить слово слева
tui-key-stop-agent = Остановить агента
tui-key-kill-task = Завершить фоновую задачу
tui-key-cycle-mode = Следующий режим разрешений
tui-key-copy-selection = Копировать выделенный текст
tui-key-select-agent-main = Выбрать агента 1 (основной)
tui-key-select-agent-n = Выбрать агента { $n }
tui-key-select-session-n = Выбрать сессию { $n }
tui-key-submit-now = Отправить prompt сразу (запрос в фоне)
tui-key-remove-queued = Убрать последний prompt из очереди
tui-key-clear-queue = Очистить очередь prompts
tui-key-paste-image = Вставить изображение из буфера обмена
tui-key-paste-clipboard = Вставить из буфера обмена (картинку или текст)
tui-key-rail-overlay = Показать план и агентов
tui-key-toggle-zdr = Включить или выключить режим ZDR
tui-key-toggle-lock = Пауза уведомлений (вкл/выкл)
tui-key-menu = Открыть поиск
tui-key-help = Открыть справку
tui-key-model-picker = Открыть выбор модели
tui-key-model-picker-favorite = Выбор модели: добавить в избранное
tui-key-model-picker-zdr = Выбор модели: отметить поддержку ZDR
tui-key-model-picker-refresh = Выбор модели: принудительно обновить каталог
tui-key-model-picker-kind = Выбор модели: следующий фильтр по возможностям
tui-key-model-picker-account = Выбор модели: сменить аккаунт провайдера
tui-key-model-picker-logout = Выбор модели: выйти из аккаунта провайдера
tui-key-model-picker-compaction = Выбор модели: использовать для сжатия
tui-key-expand-output = Развернуть или свернуть последний вывод инструмента
tui-key-move-word-left = Курсор на слово влево
tui-key-move-word-right = Курсор на слово вправо
tui-key-move-start = Курсор в начало ввода
tui-key-move-end = Курсор в конец ввода
tui-key-delete-line = Удалить текущую строку ввода
tui-key-history-search = Поиск по истории prompts

## Уведомления слэш-команд

tui-cmd-unknown-theme = Темы «{ $name }» нет. Выберите тему через /theme.
tui-cmd-theme-set = Тема: { $name }

## Карточки вызовов инструментов

tui-toolcell-timed-out = Тайм-аут
tui-toolcell-exited-code = Код выхода: { $code }
tui-toolcell-output-truncated = [вывод обрезан]
tui-toolcell-running = выполняется
tui-toolcell-denied = запрещено
tui-toolcell-explore = изучение
tui-toolcell-more-calls = { $count ->
    [one] ещё { $count } вызов
    [few] ещё { $count } вызова
    [many] ещё { $count } вызовов
   *[other] ещё { $count } вызова
}
tui-toolcell-outcome-lines = { $count ->
    [one] { $count }{ $plus } строка
    [few] { $count }{ $plus } строки
    [many] { $count }{ $plus } строк
   *[other] { $count }{ $plus } строки
}
tui-toolcell-outcome-matches = { $count ->
    [one] { $count }{ $plus } совпадение
    [few] { $count }{ $plus } совпадения
    [many] { $count }{ $plus } совпадений
   *[other] { $count }{ $plus } совпадения
}
tui-toolcell-outcome-files = { $count ->
    [one] { $count }{ $plus } файл
    [few] { $count }{ $plus } файла
    [many] { $count }{ $plus } файлов
   *[other] { $count }{ $plus } файла
}
tui-toolcell-outcome-entries = { $count ->
    [one] { $count }{ $plus } элемент
    [few] { $count }{ $plus } элемента
    [many] { $count }{ $plus } элементов
   *[other] { $count }{ $plus } элемента
}
tui-toolcell-outcome-rows = { $count ->
    [one] { $count }{ $plus } строка
    [few] { $count }{ $plus } строки
    [many] { $count }{ $plus } строк
   *[other] { $count }{ $plus } строки
}
tui-toolcell-stream-cap = ещё { $dropped } симв. не показано: лимит потока { $cap } симв.
tui-toolcell-earlier-output-cut = [начало вывода обрезано]
tui-toolcell-task-running = задача { $id } выполняется
tui-toolcell-task-killed = задача { $id } остановлена
tui-toolcell-task-timed-out = задача { $id }: тайм-аут
tui-toolcell-task-exit = задача { $id }: код { $code }
tui-toolcell-task-done = задача { $id } готова
tui-toolcell-task-failed = задача { $id }: ошибка

## Ячейки ленты

tui-cells-bg-task = Фон
tui-cells-bg-agent = Агент
tui-cells-bg-done = готово за { $duration }
tui-cells-bg-failed = ошибка через { $duration }
tui-cells-bg-killed = остановлено через { $duration }
tui-cells-bg-exit = код { $code }
tui-cells-reasoning-more = { $count ->
    [one] +{ $count } строка
    [few] +{ $count } строки
    [many] +{ $count } строк
   *[other] +{ $count } строки
}
tui-cells-permission = разрешение:
tui-cells-permission-keys = y разрешить · a до конца сессии · n запретить · e пояснить
tui-cells-risk = риск: { $level }
tui-cells-risk-safe = безопасно
tui-cells-risk-low = низкий
tui-cells-risk-confirm = нужно подтверждение
tui-cells-risk-catastrophic = критический
tui-cells-explain-requested = запрашиваем пояснение…
tui-cells-explain-label = пояснение
tui-cells-explain-none = нет
tui-cells-explain-low = низкий
tui-cells-explain-medium = средний
tui-cells-explain-high = высокий
tui-cells-explain-catastrophic = критический
tui-cells-explain-more = { $count ->
    [one] ещё { $count } строка
    [few] ещё { $count } строки
    [many] ещё { $count } строк
   *[other] ещё { $count } строки
}
tui-cells-question-waiting = ждёт вашего ответа
tui-cells-question-dismissed = пропущено
tui-cells-question-recommended = (рекомендуется)
tui-cells-output-truncated = вывод обрезан

## Сообщения агентов

tui-agent-msg-asks = спрашивает:
tui-agent-msg-waiting = ждёт ответа
tui-agent-msg-unanswered = ответа нет: действует на своё усмотрение
tui-agent-msg-failed = ответа нет: запрос основного агента завершился ошибкой
tui-agent-msg-cancelled = отменено
tui-agent-msg-answer = ответ:

## Фразы дня

tui-phrase-0 = ешь точки, уворачивайся от призраков
tui-phrase-1 = вака-вака, катим в прод
tui-phrase-2 = ещё один запрос, и скомпилируется
tui-phrase-3 = призраки — это тесты, которые ты пропустил
tui-phrase-4 = энерджайзер: cargo clippy
tui-phrase-5 = ни один unwrap не переживёт встречи с продом
tui-phrase-6 = предупреждение сегодня, паника завтра
tui-phrase-7 = diff поменьше, сон покрепче
tui-phrase-8 = сначала замерь, потом оптимизируй
tui-phrase-9 = из лабиринта всегда есть выход
tui-phrase-10 = заимствуй, а не клонируй
tui-phrase-11 = во время простоя — никаких таймеров
tui-phrase-12 = прочитай ошибку, она всё объясняет
tui-phrase-13 = скорость — это фича
tui-phrase-14 = удаляй больше, чем добавляешь
tui-phrase-15 = у каждого кэша должен быть владелец
tui-phrase-16 = тесты зелёные, на душе спокойно
tui-phrase-17 = баг всегда там, где ищешь в последнюю очередь
tui-phrase-18 = назови толково, и код объяснит себя сам
tui-phrase-19 = сначала выпусти простую версию
tui-phrase-20 = контекст дорогой, трать его с умом
tui-phrase-21 = хак сегодня — десять патчей завтра
tui-phrase-22 = терминал — лучший UI
tui-phrase-23 = держи лабиринт в чистоте

## Экран /analyze

tui-analyze-title = анализ
tui-analyze-hint = ↑/↓ прокрутка · esc закрыть
tui-analyze-spend-title = Расход tokens
tui-analyze-spend-caveat = оценка: число символов / 4, без токенизатора; данные провайдера есть только для ответа
tui-analyze-provider-reported = по данным провайдера
tui-analyze-provider-counts = вход { $input } · выход { $output } · из кэша { $cache }
tui-analyze-no-requests = запросов пока не было
tui-analyze-cat-instructions = инструкции
tui-analyze-cat-tool-defs = описания инструментов
tui-analyze-cat-history = история
tui-analyze-cat-tool-results = результаты инструментов
tui-analyze-cat-reply = ответ
tui-analyze-total = итого
tui-analyze-over-requests = { $count ->
    [one] за { $count } запрос
    [few] за { $count } запроса
    [many] за { $count } запросов
   *[other] за { $count } запроса
}
tui-analyze-tools-title = Результаты по инструментам
tui-analyze-no-tools = результатов инструментов пока нет
tui-analyze-tool-calls = { $count ->
    [one] { $count } вызов
    [few] { $count } вызова
    [many] { $count } вызовов
   *[other] { $count } вызова
}
tui-analyze-more-tools = { $count ->
    [one] ниже ещё { $count } инструмент
    [few] ниже ещё { $count } инструмента
    [many] ниже ещё { $count } инструментов
   *[other] ниже ещё { $count } инструмента
}
tui-analyze-tools-total = { $count ->
    [one] всего { $tokens } на { $count } инструмент
    [few] всего { $tokens } на { $count } инструмента
    [many] всего { $tokens } на { $count } инструментов
   *[other] всего { $tokens } на { $count } инструмента
}
tui-analyze-latency-title = Задержка запросов
tui-analyze-latency-note = гистограмма в шкале log2; квантили те же, что в pled stats
tui-analyze-no-latency = завершённых запросов пока нет
tui-analyze-latency-ttft = до первого token
tui-analyze-latency-total = всего
tui-analyze-quality-title = Качество контекста
tui-analyze-no-checkpoints = проверок контекста пока не было
tui-analyze-checkpoints = { $count ->
    [one] { $count } проверка
    [few] { $count } проверки
    [many] { $count } проверок
   *[other] { $count } проверки
}
tui-analyze-passed = { $count } пройдено
tui-analyze-ignored-wrong = { $ignored } проигнорировано · { $wrong } неверно
tui-analyze-lost-compaction = { $count } потеряно при сжатии
tui-analyze-unscored = оценки нет: все проверки уже исключены из контекста
tui-analyze-score-label = оценка
tui-analyze-score-detail = ({ $passed } верно из { $asked }; −2 за пропуск, −1 за ошибку)
tui-analyze-coverage-title = Охват
tui-analyze-coverage-detailed = { $seen ->
    [one] подробно: { $detailed } из { $seen } запроса
    [few] подробно: { $detailed } из { $seen } запросов
    [many] подробно: { $detailed } из { $seen } запросов
   *[other] подробно: { $detailed } из { $seen } запросов
}
tui-analyze-coverage-dropped = отброшено записей статистики: { $dropped }; лимит: { $cap }
tui-analyze-coverage-totals = в итогах сессии выше учтены все запросы
tui-analyze-coverage-all = { $count ->
    [one] подробно по { $count } запросу
    [few] подробно по всем { $count } запросам
    [many] подробно по всем { $count } запросам
   *[other] подробно по всем { $count } запросам
}
tui-analyze-coverage-folded = { $count ->
    [one] { $count } вызов инструмента свёрнут в одну строку: лимит { $cap } имён
    [few] { $count } вызова инструментов свёрнуты в одну строку: лимит { $cap } имён
    [many] { $count } вызовов инструментов свёрнуты в одну строку: лимит { $cap } имён
   *[other] { $count } вызова инструментов свёрнуты в одну строку: лимит { $cap } имён
}

## Палитра моделей

tui-models-role-session = эта сессия
tui-models-role-default = по умолчанию
tui-models-role-compaction = сжатие
tui-models-role-title = заголовки
tui-models-role-explain = пояснения
tui-models-role-planner = планировщик
tui-models-role-implementer = исполнитель
tui-models-role-session-purpose = модель, с которой работает эта сессия
tui-models-role-default-purpose = с неё начинаются новые сессии
tui-models-role-compaction-purpose = сжимает контекст
tui-models-role-title-purpose = придумывает названия сессий
tui-models-role-explain-purpose = поясняет запросы разрешений
tui-models-role-planner-purpose = Fusion: планирует изменения
tui-models-role-implementer-purpose = Fusion: пишет код
tui-models-role-session-unset = нет сессии
tui-models-role-default-unset = модель провайдера по умолчанию
tui-models-role-fallback-unset = модель сессии
tui-models-role-fusion-unset = Fusion выключен (задайте ui.fusion)
tui-models-fusion-unset-notice = Fusion выключен: задайте обе роли в /settings (ui.fusion)
tui-models-fusion-off = Fusion выключен
tui-models-zdr-unmark-active = нельзя снять отметку с активного маршрута, пока включён ZDR
tui-models-role-cleared = { $role }: снова { $fallback }
tui-models-scope-roles = Роли
tui-models-scope-all = Все модели
tui-models-scope-favourites = Избранные
tui-models-title = Модели
tui-models-title-pick-zdr = выберите модель с поддержкой ZDR
tui-models-title-zdr-only = только ZDR
tui-models-cap-reasoning = рассуждения
tui-models-cap-vision = vision
tui-models-assigning = Назначение: { $role }{ $sep }{ $enter } назначить, { $esc } отмена
tui-models-count = { $count ->
    [one] { $count } модель
    [few] { $count } модели
    [many] { $count } моделей
   *[other] { $count } модели
}
tui-models-scope-roles-desc = Роли{ $sep }какая модель за что отвечает{ $sep }{ $enter } выбрать модель для роли
tui-models-needs-signin = нужно войти
tui-models-kind-label = Тип:
tui-models-kind-all = все
tui-models-kind-chat = чат
tui-models-kind-image = картинки
tui-models-kind-embedding = embedding
tui-models-kind-rerank = rerank
tui-models-kind-video = видео
tui-models-kind-other = прочее
tui-models-kind-tts = синтез речи
tui-models-kind-stt = распознавание речи
tui-models-search-placeholder = печатайте для поиска
tui-models-more-plain = ещё
tui-models-more-count = ещё { $count }
tui-models-provider-needs-signin = { $name }: нужно войти
tui-models-action-signin = войти
tui-models-catalog-count = { $count ->
    [one] в каталоге { $count } модель:
    [few] в каталоге { $count } модели:
    [many] в каталоге { $count } моделей:
   *[other] в каталоге { $count } модели:
}
tui-models-load-failed = не удалось загрузить список моделей
tui-models-retry = F5: повторить
tui-models-loading = загрузка
tui-models-no-matches = ничего не найдено
tui-models-widen-search = backspace: расширить поиск
tui-models-no-favourites = избранных пока нет{ $sep }{ $key } добавить
tui-models-nothing-filtered = под эти фильтры ничего не подходит
tui-models-auth-api-key = API key
tui-models-auth-local = локальный
tui-models-auth-signin = вход
tui-models-context-overflow = контекст > { $window }
tui-models-role-hint-session = сессия переключится сразу, уровень рассуждений сохранится
tui-models-role-hint-fusion = обе роли задаются в ui.fusion; если сбросить одну, Fusion выключится
tui-models-role-hint-config = записывается в конфиг, как через /settings
tui-models-chip-current = текущая
tui-models-chip-favourite = избранная
tui-models-chip-trains = обучается на ваших данных
tui-models-chip-limited-regions = не во всех регионах
tui-models-chip-recent = недавняя
tui-models-chip-thinking = рассуждения: { $levels }
tui-models-hint-assigning = { $enter } назначить { $role }{ $sep }{ $ud } модели{ $sep }{ $left } провайдеры{ $sep }печатайте для поиска{ $sep }{ $kind } тип{ $sep }{ $esc } отмена
tui-models-hint-locked = { $enter } войти{ $sep }{ $ud } провайдеры{ $sep }печатайте для поиска{ $sep }{ $esc } закрыть
tui-models-hint-sidebar = { $ud } провайдеры{ $sep }{ $right } модели{ $sep }печатайте для поиска{ $sep }{ $kind } тип{ $sep }F5 обновить{ $sep }{ $esc } закрыть
tui-models-hint-roles = { $enter } выбрать модель{ $sep }{ $backspace } сбросить{ $sep }{ $ud } роли{ $sep }{ $left } провайдеры{ $sep }{ $esc } закрыть
tui-models-hint-list = { $enter } выбрать или назначить{ $sep }{ $ud } модели{ $sep }{ $left } провайдеры{ $sep }печатайте для поиска{ $sep }{ $kind } тип{ $sep }F5 обновить{ $sep }{ $esc } закрыть
tui-models-confirm-logout = { $key } ещё раз: выйти из { $provider }
tui-models-chord-favourite = в избранное
tui-models-chord-capabilities = рассуждения/vision
tui-models-chord-compaction = сжатие
tui-models-chord-account = аккаунт
tui-models-chord-logout = выйти
tui-models-chord-refresh = обновить
tui-models-strip-use-for = назначить
tui-models-strip-hints = { $lr } выбор{ $sep }{ $ud } строка{ $sep }{ $enter } применить{ $sep }{ $esc } оставить как есть
tui-models-strip-thinking = рассуждения
tui-models-strip-not-adjustable = не настраивается
tui-models-strip-session-only = только для этой сессии
tui-models-fusion-hints = { $lr } модель{ $sep }{ $ud } роль{ $sep }{ $enter } применить{ $sep }{ $esc } оставить как есть
tui-models-fusion-hints-off = { $lr } модель{ $sep }{ $ud } роль{ $sep }{ $enter } применить{ $sep }{ $backspace } выключить{ $sep }{ $esc } оставить как есть
tui-models-fusion-not-a-role = Fusion — это ведущая модель и напарник, а не одна модель: на роль её не назначить
tui-models-fact-ctx = контекст: { $size }
tui-models-fact-out = вывод: { $size }
tui-models-fact-cache = кэш prompt
tui-models-fact-kind = модель: { $kind }

## Боковая панель (panel)

tui-panel-agent = агент
tui-panel-idle = простаивает
tui-panel-follow = СЛЕЖЕНИЕ
tui-panel-paused = пауза
tui-panel-mcp-ready = готов
tui-panel-mcp-failed = ошибка
tui-panel-mcp-disabled = отключён
tui-panel-mcp-starting = запускается
tui-panel-mcp-stopped = остановлен
tui-panel-log-lines = { $count ->
    [one] { $count } строка лога
    [few] { $count } строки лога
    [many] { $count } строк лога
   *[other] { $count } строки лога
}
tui-panel-file-new = новый файл
tui-panel-file-deleted = удалён
tui-panel-file-renamed = переименован
tui-panel-file-worktree = worktree
tui-panel-truncated = обрезано
tui-panel-no-worktree-changes = в worktree нет изменений
tui-panel-loading-diff = загрузка diff…
tui-panel-commit = commit
tui-panel-no-commit-changes = в этом commit нет изменений
tui-panel-task = задача

## Правая панель (rail)

tui-rail-plan = ПЛАН
tui-rail-agents = АГЕНТЫ
tui-rail-agents-compact = { $count ->
    [one] { $count } агент
    [few] { $count } агента
    [many] { $count } агентов
   *[other] { $count } агента
}
tui-rail-agents-more = и ещё { $count } { $key }
tui-rail-agent-main = основной
tui-rail-agent-active = работает
tui-rail-session = СЕССИЯ
tui-rail-session-tokens = tokens
tui-rail-session-cost = стоимость
tui-rail-session-time = время
tui-rail-session-model = модель
tui-rail-session-tokens-val = { $in_tok } вх.{ $sep }{ $out_tok } вых.
tui-rail-session-cost-warm = { $cost }{ $sep }прогревов: { $count }
tui-rail-background = ФОН
tui-rail-and-more = и ещё { $count }
tui-rail-schedule = РАСПИСАНИЕ
tui-rail-schedule-paused = пауза
tui-rail-schedule-watching = следит
tui-rail-schedule-at-time = в { $time }
tui-rail-task-ok = ок
tui-rail-task-err = { $count } ош.
tui-rail-task-failed = ошибка
tui-rail-task-killed = остановлена

## Вставка и буфер обмена

tui-paste-cannot-image = Не удалось вставить изображение
tui-paste-close-overlay = Закройте открытое окно, прежде чем вставлять изображение
tui-paste-clipboard-empty = Буфер обмена пуст
tui-paste-truncated = Вставленный текст обрезан до { $limit } байт
tui-paste-original-size = Исходный размер: { $size } байт
tui-paste-not-added = Вставка не добавлена
tui-paste-prompt-full = В prompt достигнут лимит вставленного текста
tui-paste-no-image = В буфере обмена нет изображения
tui-paste-helper-missing = Нет утилиты для работы с буфером обмена
tui-paste-image-too-large = Вставленное изображение слишком большое
tui-paste-image-max-size = Максимальный размер изображения: { $limit } байт
tui-paste-image-pasted = Изображение вставлено как { $token }
tui-paste-image-hint = Будет отправлено вложением вместе с prompt; чтобы отменить, удалите метку.
tui-paste-image-save-failed = Не удалось сохранить вставленное изображение
tui-clipboard-remote-hint = Скопировано через OSC52. В tmux выполните: set -g set-clipboard on. По ssh терминал должен разрешать OSC52.
tui-clipboard-helper-linux = Нет утилиты для работы с буфером обмена. Чтобы вставлять изображения, установите wl-paste (wl-clipboard) для Wayland или xclip для X11.
tui-clipboard-helper-macos = Нет утилиты для работы с буфером обмена. Чтобы вставлять изображения, установите pngpaste (brew install pngpaste).
tui-clipboard-helper-unsupported = На этой платформе вставка изображений не поддерживается.
tui-clipboard-image-too-large = размер изображения: { $size } байт, лимит: 20 МиБ
tui-clipboard-storage-cap = { $files ->
    [one] хранилище вставленных изображений заполнено ({ $files } файл, { $bytes } байт; отправленные изображения не удаляются)
    [few] хранилище вставленных изображений заполнено ({ $files } файла, { $bytes } байт; отправленные изображения не удаляются)
    [many] хранилище вставленных изображений заполнено ({ $files } файлов, { $bytes } байт; отправленные изображения не удаляются)
   *[other] хранилище вставленных изображений заполнено ({ $files } файла, { $bytes } байт; отправленные изображения не удаляются)
}

## Уведомления состояния и вход

tui-login-starting = запуск
tui-login-finish-browser = завершите вход в браузере
tui-login-open-url = откройте ссылку из уведомления
tui-login-waiting = ждём авторизацию
tui-login-exchanging = обмениваем код на token
tui-copy-disable-autocopy = автокопирование отключается в /config
tui-copy-done = { $count ->
    [one] скопирован { $count } символ
    [few] скопировано { $count } символа
    [many] скопировано { $count } символов
   *[other] скопировано { $count } символа
}
tui-toast-remote-clipboard-title = удалённый буфер обмена
tui-toast-font-unsupported = шрифт: этот терминал не умеет менять { $items }
tui-toast-editor-error-title = Ошибка редактора
tui-toast-theme-created-title = Тема «{ $name }» создана
tui-toast-theme-created-detail = Отредактируйте { $path }
tui-toast-theme-create-failed-title = Не удалось создать тему
tui-toast-config-failed-title = Не удалось обновить конфиг
tui-toast-images-downgraded-title = Картинки в ленте: { $protocol } не проходит через tmux/screen/zellij
tui-toast-images-downgraded-detail = Показываем символами полублоков
tui-panel-banner-main-chat = esc: к основному чату
tui-header-byline = от tridtsat
