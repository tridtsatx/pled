## Тексты, которые pled-harness-app собирает для всех клиентов: ошибки, уведомления, команды. Ключи начинаются с `app-`.

## Сводки ошибок и подсказки (`error_text.rs`)

app-error-region-proxy-hint = Укажите прокси для этого провайдера: Настройки → Провайдеры → Прокси
app-error-turn-failed = Запрос завершился ошибкой
app-error-turn-failed-region-blocked = ошибка запроса{ $sep }регион заблокирован
app-error-turn-failed-auth = ошибка запроса{ $sep }авторизация
app-error-turn-failed-rate-limit = ошибка запроса{ $sep }rate limit
app-error-turn-failed-network = ошибка запроса{ $sep }сеть
app-error-turn-failed-config = ошибка запроса{ $sep }конфигурация
app-error-turn-failed-content-policy = ошибка запроса{ $sep }провайдер заблокировал запрос по правилам контента
app-error-turn-failed-context-length = ошибка запроса{ $sep }превышен размер контекста
app-error-context-length-hint = Сократите запрос, начните новый сеанс или выберите модель с более широким окном контекста.
app-error-turn-failed-rejected = ошибка запроса{ $sep }провайдер отклонил запрос
app-error-turn-failed-malformed = ошибка запроса{ $sep }некорректный ответ
app-error-turn-failed-http = ошибка запроса{ $sep }HTTP { $code }
app-error-turn-failed-timeout = ошибка запроса{ $sep }тайм-аут

## Пауза уведомлений (`lock.rs`)

app-lock-badge-holding = ПАУЗА { $count }
app-lock-stats-off = пауза уведомлений: выкл
app-lock-stats-holding = пауза уведомлений: вкл, { $count ->
    [one] отложено { $count } уведомление
    [few] отложено { $count } уведомления
    [many] отложено { $count } уведомлений
   *[other] отложено { $count } уведомления
}
app-lock-stats-holding-dropped = пауза уведомлений: вкл, { $count ->
    [one] отложено { $count } уведомление
    [few] отложено { $count } уведомления
    [many] отложено { $count } уведомлений
   *[other] отложено { $count } уведомления
}, отброшено { $dropped }
app-lock-stats-draining = пауза уведомлений: выкл, { $count ->
    [one] показываем { $count } отложенное уведомление
    [few] показываем { $count } отложенных уведомления
    [many] показываем { $count } отложенных уведомлений
   *[other] показываем { $count } отложенных уведомления
}

## Отправка запроса, ограничения вставки и очереди (`app/prompt.rs`, `state/pasted_text.rs`, `state/barriers.rs`, `state/slots.rs`)

app-prompt-paste-truncated-title = Вставленный текст обрезан до { $cap } байт
app-prompt-paste-truncated-detail = { $bytes ->
    [one] получен { $bytes } байт
    [few] получено { $bytes } байта
    [many] получено { $bytes } байт
   *[other] получено { $bytes } байта
}
app-prompt-queue-full-title = Очередь prompts заполнена
app-prompt-queue-full-detail = В очереди может быть не больше { $max } prompts
app-prompt-request-queue-full = очередь prompts заполнена, не отправлено
app-prompt-not-sent-title = prompt не отправлен
app-prompt-not-sent-detail = нажмите Enter, чтобы повторить

app-paste-gone-title = Вставленный текст пропал
app-paste-gone-detail = У { $token } больше нет текста: удалите метку или вставьте заново
app-paste-too-large-title = Prompt слишком большой для отправки
app-paste-too-large-detail = { $bytes } байт с полным текстом вставок; лимит { $limit }

app-barriers-dropped-title = { $count ->
    [one] Из очереди убран { $count } prompt
    [few] Из очереди убрано { $count } prompts
    [many] Из очереди убрано { $count } prompts
   *[other] Из очереди убрано { $count } prompts
}
app-barriers-dropped-detail = они относились к очищенному диалогу

app-slots-dropped-queue-title = { $count ->
    [one] Из очереди убран { $count } prompt
    [few] Из очереди убрано { $count } prompts
    [many] Из очереди убрано { $count } prompts
   *[other] Из очереди убрано { $count } prompts
}
app-slots-dropped-queue-detail = слишком много сессий с prompts в очереди
app-slots-queue-full = Очередь prompts заполнена, один prompt из неё убран

## Слэш-команды: описания в реестре (`commands/registry.rs`, `commands/templates.rs`)

app-cmd-model-help = выбор модели, уровня рассуждений и вход в аккаунт
app-cmd-effort-help = уровень рассуждений
app-cmd-mode-help = режим разрешений
app-cmd-theme-help = сменить цветовую тему
app-cmd-menu-help = открыть главное меню
app-cmd-config-help = настройки
app-cmd-settings-help = настройки, то же, что /config
app-cmd-remote-help = привязать телефон: код и QR для Remote
app-cmd-telemetry-help = анонимная статистика: статус, вкл или выкл
app-cmd-reset-usage-help = сохранённые сбросы лимита ChatGPT: показать или использовать один (confirm)
app-cmd-reset-usage-usage = Использование: /reset-usage [confirm]
app-cmd-reset-usage-no-model = Модель не выбрана: сначала выберите её, чтобы посмотреть сохранённые сбросы лимита у её провайдера.
app-cmd-reset-usage-unsupported = У { $provider } нет сохранённых сбросов лимита: они бывают только при входе через ChatGPT.
app-cmd-reset-usage-none = Сохранённых сбросов лимита сейчас нет.
app-cmd-reset-usage-list = Сохранённых сбросов лимита: { $count }, ближайший { $expiry }. Использовать один: /reset-usage confirm.
app-cmd-reset-usage-list-no-expiry = Сохранённых сбросов лимита: { $count }. Использовать один: /reset-usage confirm.
app-cmd-reset-usage-reset = Сохранённый сброс использован, период учёта лимита начался заново.
app-cmd-reset-usage-already = Этот сохранённый сброс уже использован.
app-cmd-reset-usage-no-credit = Нет сохранённых сбросов, которые можно использовать.
app-cmd-reset-usage-nothing = Сбрасывать нечего: лимит сейчас не исчерпан, сброс не использован.
app-cmd-reset-usage-busy = Сохранённый сброс уже применяется, попробуйте чуть позже.
app-cmd-reset-usage-failed = Сохранённый сброс не использован ({ $code }).
app-reset-expires-in = истекает через { $left }
app-reset-expired = истёк
app-duration-days-hours = { $days } д { $hours } ч
app-duration-hours-minutes = { $hours } ч { $minutes } мин
app-duration-minutes = { $minutes } мин
app-duration-under-a-minute = меньше минуты
app-cmd-sessions-help = выбрать сессию
app-cmd-login-help = войти в аккаунт провайдера моделей
app-cmd-mcp-help = управление серверами MCP
app-cmd-plugins-help = управление плагинами
app-cmd-keys-help = настроить горячие клавиши
app-cmd-editor-help = редактировать prompt в $EDITOR
app-cmd-import-help = импортировать серверы MCP и skills
app-cmd-analyze-help = на что потрачены tokens и как сохранялся контекст
app-cmd-compact-help = сжать контекст прямо сейчас
app-cmd-clear-help = забыть диалог, но оставить сессию
app-cmd-new-help = начать новую сессию; текущая останется в /sessions
app-cmd-export-help = сохранить диалог в Markdown
app-cmd-copy-help = скопировать последний ответ; /copy code: последний блок кода из него
app-cmd-help-help = показать клавиши и команды
app-cmd-quit-help = выйти из клиента
app-cmd-init-help = написать AGENTS.md для этого репозитория
app-cmd-skill-default = запустить skill { $name }
app-cmd-skill-desc = skill: { $description }
app-cmd-mcp-prompt = MCP prompt «{ $prompt }» от { $server }
app-cmd-plugin = запустить команду плагина «{ $name }»
app-cmd-template-default = шаблон prompt
app-cmd-template-read-failed = Не удалось прочитать шаблон { $path }: { $error }
app-cmd-template-too-large = Размер шаблона { $path } — { $bytes } байт; лимит { $limit }

## Слэш-команды: сообщения при выполнении (`commands/mod.rs`, `copy.rs`, `export.rs`, `model.rs`, `telemetry.rs`)

app-cmd-effort-no-control = Для этой модели уровень рассуждений не настраивается
app-cmd-effort-unsupported = текущая модель не поддерживает уровень рассуждений { $effort }
app-cmd-effort-invalid = Неверный уровень рассуждений «{ $arg }». Допустимые: { $valid }
app-cmd-mode-invalid = Неверный режим «{ $arg }». Допустимые: build, auto, plan, bypass
app-cmd-analyze-needs-flag = /analyze работает, только если запустить с флагом --analyze-mode
app-cmd-mcp-invalid-format = Неверный формат MCP prompt: /{ $cmd }. Ожидается /mcp:<server>:<prompt>
app-cmd-unknown = Неизвестная команда: /{ $name }. Список команд: /help. Чтобы отправить строку как сообщение, начните её с пробела.

app-cmd-copy-empty = Пока нечего копировать
app-cmd-copy-no-code = В последнем ответе нет блока кода
app-cmd-copy-usage = Использование: /copy [code]

app-cmd-export-partial = { $count ->
    [one] В { $path } экспортирован { $count } загруженный элемент; более ранняя история не загружена (прокрутите вверх, чтобы подгрузить её, и экспортируйте ещё раз)
    [few] В { $path } экспортировано { $count } загруженных элемента; более ранняя история не загружена (прокрутите вверх, чтобы подгрузить её, и экспортируйте ещё раз)
    [many] В { $path } экспортировано { $count } загруженных элементов; более ранняя история не загружена (прокрутите вверх, чтобы подгрузить её, и экспортируйте ещё раз)
   *[other] В { $path } экспортировано { $count } загруженного элемента; более ранняя история не загружена (прокрутите вверх, чтобы подгрузить её, и экспортируйте ещё раз)
}
app-cmd-export-ok = { $count ->
    [one] В { $path } экспортирован { $count } элемент
    [few] В { $path } экспортировано { $count } элемента
    [many] В { $path } экспортировано { $count } элементов
   *[other] В { $path } экспортировано { $count } элемента
}
app-cmd-export-failed = Не удалось экспортировать в { $path }: { $error }

app-cmd-model-no-match = Модель «{ $query }» не найдена. Ближе всего: { $closest }. Весь список: /model.
app-cmd-model-not-chat = { $route } не чат-модель ({ $kind })

app-cmd-telemetry-usage = Использование: /telemetry [on|off|status]
app-cmd-telemetry-off = Анонимная статистика выключена: ничего не собирается и не отправляется. Включить: /telemetry on.
app-cmd-telemetry-on = Анонимная статистика включена. Выключить: /telemetry off.
app-cmd-telemetry-id = Ваш ID: { $id }
app-cmd-telemetry-page = Ваша страница (там можно посмотреть и удалить всё отправленное): { $url }
app-cmd-telemetry-last-sent = Последний отчёт: { $hours } ч назад
app-cmd-telemetry-never-sent = Отчётов ещё не было; первый уйдёт через сутки.

## Экспорт в Markdown (`commands/export.rs`)

app-export-bg-task-completed = Задача завершена: { $label }
app-export-bg-task-failed = Задача завершилась ошибкой: { $label }
app-export-bg-task-killed = Задача остановлена: { $label }
app-export-bg-agent-completed = Агент завершил работу: { $label }
app-export-bg-agent-failed = Агент завершился ошибкой: { $label }
app-export-bg-agent-killed = Агент остановлен: { $label }
app-export-warning = Предупреждение: { $text }
app-export-user = Пользователь
app-export-images = { $count ->
    [one] { $count } изображение
    [few] { $count } изображения
    [many] { $count } изображений
   *[other] { $count } изображения
}
app-export-assistant = Ассистент
app-export-reasoning = Рассуждения
app-export-tool = Инструмент: { $name } — { $title }
app-export-notice-info = Инфо: { $text }
app-export-notice-success = Готово: { $text }
app-export-notice-warn = Предупреждение: { $text }
app-export-notice-error = Ошибка: { $text }
app-export-permission = Разрешение: { $title }
app-export-question = Вопрос
app-export-answer-label = Ответ:
app-export-exit-code = код выхода { $code }
app-export-output-truncated = вывод обрезан
app-export-agent-to = Агенту { $name }:
app-export-agent-asks = { $name } спрашивает:
app-export-agent-no-answer = Ответа нет.
app-export-agent-failed = Ответа нет: запрос основного агента завершился ошибкой.
app-export-agent-cancelled = Отменено.

## Статистика сеанса и запроса (`state/stats.rs`)

app-stats-cost-unpriced = нет цены
app-stats-cost-partial = часть: { $cost }

app-stats-verb-munched = Схрумкал
app-stats-verb-chomped = Сжевал
app-stats-verb-nibbled = Погрыз
app-stats-verb-crunched = Схрустел
app-stats-verb-gobbled = Проглотил
app-stats-verb-devoured = Умял
app-stats-verb-snacked = Перекусил
app-stats-verb-feasted = Попировал
app-stats-verb-dotted = Собрал точки
app-stats-verb-waka = Вака-вакал
app-stats-verb-chewed = Пожевал
app-stats-verb-gnawed = Сгрыз
# Формат времени завершения: 12h или 24h.
app-stats-clock = 24h
app-stats-line = { $verb } за { $duration } · закончил в { $done }

## Оповещения и уведомления входа (`state/notices.rs`)

app-update-installed = Обновлено до { $version }. Перезапустите Pled Harness, чтобы перейти на новую версию.
app-update-available = Доступно обновление { $version } — { $hint }
app-update-self = выполните `pled update`
app-update-managed = Обновите Pled Harness через { $owner }.
app-update-package-manager = Обновите Pled Harness через менеджер пакетов.

app-notice-turn-finished = Запрос выполнен
app-notice-turn-failed = Запрос завершился ошибкой: { $message }

app-login-title = Вход
app-login-opened-browser = Для входа в { $provider } открыт браузер: { $url }
app-login-open-url = Чтобы войти в { $provider }, откройте ссылку в браузере:
    { $url }
app-login-waiting = Ждём подтверждения входа в { $provider }…
app-login-exchanging = Обмениваем код авторизации на доступ к { $provider }…
app-login-signed-in = Вход выполнен
app-login-cancelled = Вход отменён: { $provider }
app-login-failed = Не удалось войти: { $provider }

## Remote (`state/remote.rs`)

app-remote-turned-on = Remote включён. Подключаемся к relay…
app-remote-enable-failed = Не удалось включить Remote: { $error }
app-remote-relay-unreachable = Не удалось связаться с relay. Проверьте подключение и выполните /remote ещё раз.
app-remote-relay-unreachable-detail = Не удалось связаться с relay ({ $detail }). Проверьте подключение и выполните /remote ещё раз.
app-remote-pairing-header = Remote: отсканируйте код в приложении Pled Harness (действует 10 минут, на одно устройство)
app-remote-pairing-code-prompt = или вставьте этот код:

## События daemon (`state/events.rs`, `state/client_events.rs`, `state/transcript_cell.rs`, `state/activity.rs`)

app-events-turn-failed = запрос завершился ошибкой
app-events-permission-needed = Нужно разрешение: { $title }
app-events-permission-allowed = Разрешено: { $title }
app-events-permission-allowed-session = Разрешено до конца сессии: { $title }
app-events-permission-allowed-project = Разрешено в проекте: { $title }
app-events-permission-denied = Запрещено: { $title }
app-events-permission-denied-reason = Запрещено: { $title } ({ $reason })
app-events-explain-notice = пояснение · { $level }: { $text }
app-events-question-needed = Вопрос: { $question }
app-events-daemon-shutting-down = Daemon завершает работу
app-events-stopped = Остановлено
app-events-stopped-duration = Остановлено · { $duration }

app-explain-level-none = нет
app-explain-level-low = низкий
app-explain-level-medium = средний
app-explain-level-high = высокий
app-explain-level-catastrophic = критический

app-daemon-restarted = daemon работал на старой сборке · перезапустили, сессия подключена заново
    { $versions }
app-daemon-kept-busy = daemon работает на старой сборке · не трогаем, одна из сессий занята
    { $versions }
    когда он освободится, выполните `pled daemon stop`, чтобы перейти на эту сборку

app-activity-thinking = Рассуждает…
app-activity-thinking-ascii = Рассуждает...
app-activity-responding = отвечает…
app-activity-responding-ascii = отвечает...
app-activity-thinking-tokens = { $arrow } { $tokens } tokens

## Сессии, подключение, первый запуск, выбор (`state/session_list.rs`, `state/attach.rs`, `state/onboarding.rs`, `state/pickers.rs`)

app-sessions-search-too-long = { $max ->
    [one] запросы длиннее { $max } символа не ищутся
    [few] запросы длиннее { $max } символов не ищутся
    [many] запросы длиннее { $max } символов не ищутся
   *[other] запросы длиннее { $max } символов не ищутся
}
app-sessions-bulk-archive-ok = { $done ->
    [one] { $done } сессия перенесена в архив
    [few] { $done } сессии перенесены в архив
    [many] { $done } сессий перенесено в архив
   *[other] { $done } сессии перенесены в архив
}
app-sessions-bulk-delete-ok = { $done ->
    [one] удалена { $done } сессия
    [few] удалены { $done } сессии
    [many] удалено { $done } сессий
   *[other] удалены { $done } сессии
}
app-sessions-bulk-archive-failed = не удалось перенести в архив { $failed ->
    [one] { $failed } сессию
    [few] { $failed } сессии
    [many] { $failed } сессий
   *[other] { $failed } сессии
}: { $reason }
app-sessions-bulk-delete-failed = не удалось удалить { $failed ->
    [one] { $failed } сессию
    [few] { $failed } сессии
    [many] { $failed } сессий
   *[other] { $failed } сессии
}: { $reason }
app-sessions-bulk-archive-mixed = { $done ->
    [one] { $done } сессия перенесена в архив
    [few] { $done } сессии перенесены в архив
    [many] { $done } сессий перенесено в архив
   *[other] { $done } сессии перенесены в архив
}, не удалось: { $failed } ({ $reason })
app-sessions-bulk-delete-mixed = { $done ->
    [one] удалена { $done } сессия
    [few] удалены { $done } сессии
    [many] удалено { $done } сессий
   *[other] удалены { $done } сессии
}, не удалось: { $failed } ({ $reason })
app-session-archived = сессия перенесена в архив
app-context-prune-nothing = очищать нечего
app-context-prune-done = убрано результатов: { $items }, ~{ $tokens } tokens
app-panel-load-error-title = Не удалось загрузить панель

app-attach-missing-session-title = Предыдущей сессии больше нет
app-attach-missing-session-detail = Вместо неё открыта новая.
app-attach-failed = не удалось подключиться к сессии: { $reason }

app-onboarding-no-model = модель не выбрана · выберите её, чтобы начать
    войдите в аккаунт провайдера (enter на его заголовке) и выберите модель; /model снова откроет список
app-onboarding-no-model-key = модель не выбрана · выберите её, чтобы начать
    войдите в аккаунт провайдера (enter на его заголовке) и выберите модель; { $key } или /model снова откроет список
app-onboarding-config-load-failed = конфиг не загружен · { $error }
app-onboarding-config-issues = конфиг: { $count ->
    [one] { $count } проблема
    [few] { $count } проблемы
    [many] { $count } проблем
   *[other] { $count } проблемы
} · пропущено или исправлено
app-onboarding-config-more = { $count ->
    [one] и ещё { $count } не показана
    [few] и ещё { $count } не показаны
    [many] и ещё { $count } не показаны
   *[other] и ещё { $count } не показаны
}

app-pickers-effort-clamped = { $route } не поддерживает уровень рассуждений { $current }; запрашиваем { $next }
app-pickers-effort-clamped-switch = { $route } не поддерживает уровень рассуждений { $current }; при переключении запрашиваем { $next }

## Цены моделей (`model_catalog.rs`)

app-price-step = → { $prices } при размере prompt больше { $size }

## Devin Fusion: the Lead and Sidekick selectors shared by the GUI picker and the TUI palette (`state/fusion_selectors.rs`)

app-fusion-lead = Ведущая
app-fusion-sidekick = Напарник
app-fusion-lead-hint = Планирует, делегирует, проверяет
app-fusion-sidekick-hint = Читает код, правит, запускает тесты
app-fusion-no-model = Авто
app-fusion-error-zdr = Для Fusion нужен субагент. В режиме ZDR субагенты недоступны.
app-fusion-error-provider = Fusion работает только с провайдерами Devin. «{ $provider }» к ним не относится.
app-fusion-error-lead = В каталоге «{ $provider }» пока нет моделей уровня Frontier. Выберите ведущую модель вручную.
app-fusion-error-mixed = Обе модели Fusion должны быть у одного провайдера. Модель { $route } не относится к «{ $provider }».
app-fusion-error-recursive = Нельзя назначить саму Fusion ведущей моделью или напарником.
app-fusion-error-restricted = Модель { $route } запрещена для субагентов. Выберите другого напарника или задайте agents.allow_restricted = true.

## Файлы инструкций проекта (`state/instructions.rs`, `/instructions`)

app-instructions-found = В проекте есть файлы инструкций для других агентов, но они не загружены (по умолчанию читаются только AGENTS.md и PLED.md):
app-instructions-foreign-label = правила других агентов (.cursor/rules, .clinerules, Copilot, Windsurf, Codex)
app-instructions-more = ещё { $count }
app-instructions-found-hint = Чтобы загрузить их, выполните { $command }. Инструкции отправляются с каждым запросом, поэтому включайте только нужное.
app-instructions-large = Инструкции проекта занимают много места: с каждым запросом отправляется около { $tokens } tokens ({ $reasons }).
app-instructions-reason-file-cut = { $file } обрезан до { $cap } символов
app-instructions-reason-total-cut = все файлы вместе обрезаны до { $cap } символов
app-instructions-reason-over = больше { $limit } tokens
app-instructions-cost-cache = С учётом цены чтения из кэша это около { $cost } за запрос. Если данных нет в кэше, дороже.
app-instructions-cost-input = С учётом цены входных tokens это около { $cost } за запрос.
app-instructions-large-hint = Сократите файлы или уберите часть из [context] instruction_files.
app-instructions-none = Файлы инструкций в этом проекте не читаются (по умолчанию ищутся AGENTS.md и PLED.md).
app-instructions-status = Файлы инструкций этой сессии, около { $tokens } tokens:
app-instructions-file = { $path } ({ $tokens } tokens)
app-instructions-file-cut = { $path } ({ $tokens } tokens, обрезан)
app-cmd-instructions-help = используемые файлы инструкций; включить CLAUDE.md, GEMINI.md или правила других агентов
app-cmd-instructions-usage = Использование: /instructions [enable <имя файла>|foreign ...]
app-cmd-instructions-bad-name = «{ $name }» — не имя файла; укажите только имя, например CLAUDE.md, или foreign.
app-cmd-instructions-saved = Сохранено. Новые сессии будут читать: { $targets }.
app-cmd-instructions-failed = Не удалось сохранить настройку: { $error }

## Операции с памятью на стороне daemon
app-memory-no-model = Укажите провайдера и модель в memory.embedding_model в формате provider/model.
app-memory-unknown-route = Неизвестный маршрут для эмбеддингов: { $route }
app-memory-wrong-kind = Модель { $route } не поддерживает эмбеддинги.
app-memory-provider-error = Провайдер эмбеддингов недоступен: { $error }
app-memory-unknown-local = Неизвестная локальная модель «{ $model }».
app-memory-missing = Локальная модель «{ $model }» не скачана. Выполните `pled memory download`.
app-memory-size = { $file }: ожидаемый размер — { $expected } байт, получено — { $got }.
app-memory-checksum = { $file }: контрольная сумма не совпадает. Ожидалась { $expected }, получена { $got }. Модель не установлена.
app-memory-no-job = Эта операция с памятью уже завершилась.
app-memory-off = Эмбеддинги для памяти отключены. Сначала задайте для memory.embedder значение local или provider.
app-memory-shutdown = daemon завершает работу.
app-memory-busy = Уже выполняется другая операция с памятью.
app-memory-changed = Настройки памяти или состояние задачи изменились. Повторите попытку.
app-memory-download-cancelled = Загрузка отменена.
app-memory-installed = Модель { $model } установлена ({ $size }). Чтобы её использовать, задайте memory.embedder = "local".
app-memory-download-failed = Не удалось скачать { $model }: { $error }
app-memory-global = Общая память
app-memory-project = Память проекта
app-memory-report = { $scope }: создано векторов: { $embedded }, удалено векторов: { $purged }, записей без вектора: { $unindexed }
app-memory-rebuilt = Индекс для { $model } перестроен. { $report }
app-memory-reindex-cancelled = Перестройка индекса отменена. Часть записей могла остаться без векторов.
app-memory-reindex-failed = Не удалось перестроить индекс: { $error }
app-memory-reindex-stopped = Перестройка индекса прервана: { $error }
