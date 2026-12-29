## Окно настроек GUI (crates/pled-harness-gui/src/views/settings*). Ключи начинаются с `settings-`.
## Названия записей реестра, вкладок и групп — в registry.ftl.

settings-title = Настройки
settings-unset = не задано
settings-search-placeholder = Поиск по настройкам
settings-search-clear = Очистить
settings-search-results = Результаты по запросу «{ $query }»
settings-search-none = Ничего не найдено. Введите ключ настройки, например `context.` или `mouse`, либо имя провайдера.
settings-search-clear-all = Сбросить поиск
settings-remote-note = Это окно управляет Pled Harness на { $host }. Здесь доступны только настройки этого компьютера. Модели, инструменты, провайдеры, обновления и остальные настройки { $host } задаются в config.toml на { $host }.

settings-row-default = по умолчанию { $value }

## Внешний вид
settings-appearance-theme-heading = Тема
settings-appearance-theme-title = Тема
settings-appearance-theme-desc = Быстрое переключение между встроенными тёмной и светлой темами
settings-appearance-theme-dark = Тёмная
settings-appearance-theme-light = Светлая
settings-appearance-themes-heading = Темы
settings-appearance-themes-open-folder = Открыть папку тем
settings-appearance-themes-export = Экспортировать текущую тему
settings-appearance-themes-import-zed = Импортировать тему Zed…
settings-appearance-themes-note = Темы хранятся в TOML-файлах в { $folder }. Изменения применяются при сохранении. Для создания своей темы экспортируйте текущую: в файле будут все параметры с описаниями.
settings-appearance-themes-kind-builtin = встроенная
settings-appearance-themes-kind-file = файл
settings-appearance-themes-mode-dark = тёмная
settings-appearance-themes-mode-light = светлая
settings-appearance-picker-heading = Выбор модели
settings-appearance-picker-title = Выбор модели
settings-appearance-picker-desc = Простой: короткий список по провайдерам. Расширенный: фильтры, сортировка, бенчмарки и подробности
settings-appearance-picker-simple = Простой
settings-appearance-picker-advanced = Расширенный
settings-language-auto = Как в системе
settings-voice-model-auto = Автоматически
settings-voice-device-default = Системный микрофон по умолчанию

## Динамические строки (поиск и раздел правил) и settings_logic.rs
settings-dynamic-theme-desc = Нейтральные серые тона, тёмный или светлый вариант
settings-dynamic-picker-desc = Простой: короткий список по провайдерам. Расширенный: фильтры, сортировка и подробности
settings-dynamic-provider-local = локальный endpoint
settings-dynamic-provider-signed-in = вход выполнен
settings-dynamic-provider-needs-attention = требует внимания
settings-dynamic-provider-signed-out = вход не выполнен
settings-dynamic-group-providers = Провайдеры
settings-dynamic-group-profiles = Профили
settings-dynamic-group-rules = Правила
# { $section } — название раздела горячих клавиш.
settings-dynamic-group-keybindings = Горячие клавиши · { $section }
settings-dynamic-group-daemon = Daemon
settings-dynamic-daemon-status = Статус daemon
settings-dynamic-mcp-server = MCP-сервер
settings-dynamic-mcp-configured = настроен
settings-dynamic-rules-heading = Запомненные решения
settings-dynamic-rules-empty = Правил allow/deny пока нет.
settings-dynamic-rule-remove = Удалить

## Значки и области правил разрешений
settings-rule-kind-allow = разрешить
settings-rule-kind-ask = спрашивать
settings-rule-kind-deny = запретить
settings-rule-scope-everywhere = везде
settings-rule-scope-project = этот проект
settings-rule-scope-session = эта сессия

## Почему настройка заблокирована
settings-lock-env-model = Переопределено через PLED_MODEL
settings-lock-env-effort = Переопределено через PLED_EFFORT
settings-lock-env-mode = Переопределено через PLED_MODE
settings-lock-env-generic = Переопределено через env

## Диск
settings-disk-heading = Сколько места занимает Pled Harness
settings-disk-scanning = Подсчёт…
settings-disk-label-total = Всего
settings-disk-label-free = Свободно
settings-disk-empty = На диске пока ничего нет.
settings-disk-parts-heading = Состав ({ $count })
settings-disk-sort-size = Размер
settings-disk-sort-files = Файлы
settings-disk-sort-name = Имя
settings-disk-button-refresh = Обновить
settings-disk-button-cancel = Отмена
settings-disk-button-clear-cache = Очистить кэш
settings-disk-button-clear-cache-size = Очистить кэш ({ $size })
settings-disk-button-delete-logs = Удалить старые логи
settings-disk-button-delete-logs-size = Удалить старые логи ({ $size })
settings-disk-confirm-clear-cache = Нажмите ещё раз, чтобы очистить кэш
settings-disk-confirm-delete-logs = Нажмите ещё раз, чтобы удалить старые логи
settings-disk-warning-clear-cache = Очищает папку кэша: списки моделей, кэши маркетплейса и MCP. Pled Harness скачает их заново, когда понадобится. Недоступно, пока агент работает или выполняется задача.
settings-disk-warning-delete-logs = Удаляет архивные логи (daemon.log.1, client.log.1, acp.log.1). Текущие логи не трогает.
settings-disk-category-program = Программа
settings-disk-category-sessions = Сессии и история
settings-disk-category-images = Изображения
settings-disk-category-memory = Память
settings-disk-category-plugins = Плагины
settings-disk-category-skills = Skills
settings-disk-category-cache = Кэш
settings-disk-category-logs = Логи
settings-disk-category-task-output = Вывод задач
settings-disk-category-providers = Данные провайдеров
settings-disk-category-state = Состояние
settings-disk-category-config = Конфигурация
settings-disk-category-other = Прочее
settings-disk-files-count = { $count ->
    [one] { $grouped } файл
    [few] { $grouped } файла
    [many] { $grouped } файлов
   *[other] { $grouped } файла
}
settings-disk-total-line = { $size }, { $files }
settings-disk-free-of-total = свободно { $free } из { $total } (занято { $percent }%)
settings-disk-free-only = свободно { $free }
settings-disk-partial-hint = Достигнут лимит объёма или времени подсчёта. Отмеченные значения могут быть меньше фактических.
settings-disk-scanned-line = Подсчитано { $when }

## Приватность
settings-privacy-about-heading = О статистике использования
settings-privacy-blurb = Отправлять анонимную статистику: какие модели и инструменты вы используете, насколько успешно они работают, сведения о сбоях и тип системы. Ваш код, prompt, пути и команды не отправляются никогда.
settings-privacy-button-hide-what = Скрыть подробности
settings-privacy-button-show-what = Что отправляется
settings-privacy-field-models = Использованные модели и провайдеры с числом запросов и ошибок (свои провайдеры, модели и нестандартные endpoint обозначаются как «custom»)
settings-privacy-field-tools = По каждому инструменту: число вызовов и ошибок (инструменты MCP и плагинов — только как «mcp» и «plugin»); аргументы не передаются
settings-privacy-field-bash = Bash: число запусков и ошибок; сами команды не передаются
settings-privacy-field-errors = Типы ошибок и число ошибок каждого типа; тексты ошибок не передаются
settings-privacy-field-crashes = Место сбоя в коде Pled Harness (файл и строка); сообщение panic не передаётся
settings-privacy-field-system = Система: ОС, версия ядра, дистрибутив, libc, графический сервер, уровень и возможности CPU, число ядер, объём RAM
settings-privacy-field-version = Версия Pled Harness, commit и вариант сборки
settings-privacy-field-frontends = Типы используемых клиентов (GUI, встроенная панель, CLI или удалённый клиент); только при включённой статистике использования
settings-privacy-id-heading = Ваш ID
settings-privacy-label-id = Ваш ID
settings-privacy-label-page = Ваша страница
settings-privacy-id-making = Создаём…
settings-privacy-id-none = Пока нет: появится, когда вы включите статистику
settings-privacy-last-sent = Последний отчёт: { $when }
settings-privacy-no-report-yet = Отчётов ещё не было; первый отправится через сутки
settings-privacy-nothing-sent = Ничего не собирается и не отправляется
settings-privacy-button-copy-id = Копировать ID
settings-privacy-button-copied-id = ID скопирован
settings-privacy-button-copy-page = Копировать ссылку
settings-privacy-button-copied-page = Ссылка скопирована
settings-cli-err-bad-utf8 = путь к приложению не является корректным UTF-8
settings-cli-err-no-home = домашний каталог не найден
settings-cli-err-links-unsupported = символические ссылки здесь не поддерживаются
settings-cli-err-macos-only = права администратора запрашиваются только на macOS
settings-cli-err-admin-required = Системная установка требует пароль администратора; используйте установку для пользователя ниже.
settings-privacy-button-open-page = Открыть страницу
settings-privacy-danger-hint = Кнопка «Удалить мои данные» удаляет все отчёты с этим ID. После смены ID статистика начинается заново, но старые отчёты остаются на сервере. Чтобы удалить их, сначала нажмите «Удалить мои данные», а затем смените ID.
settings-privacy-button-delete = Удалить мои данные
settings-privacy-confirm-delete = Нажмите ещё раз, чтобы удалить
settings-privacy-button-new-id = Новый ID
settings-privacy-confirm-new-id = Новый ID, старые данные не удалять

## Профили моделей
settings-profiles-match-tier = модели класса { $tier }
settings-profiles-label-edit-format = Формат правок
settings-profiles-label-system-prompt = Системный prompt
settings-profiles-label-history-pruning = Очистка истории
settings-profiles-label-compact-at = Сжимать при
settings-profiles-label-default-effort = Уровень рассуждений
settings-profiles-label-counter-line = Строка счётчика
settings-profiles-compact-value = { $percent }% окна
settings-profiles-compact-global-note = Общий порог для всех классов задаётся в context.compaction_threshold
settings-profiles-prompt-full-note = Полные инструкции по инструментам; редкие инструменты по запросу
settings-profiles-prompt-standard-note = Инструкции по инструментам без длинных примеров; карта кода тоже по запросу
settings-profiles-prompt-compact-note = Короткий список правил; полные инструкции только для основных инструментов
settings-profiles-prompt-minimal-note = Только базовые правила; полные инструкции только для чтения, поиска, записи и shell
settings-profiles-prompt-freehand-note = Для frontier-моделей: только shell и context, контекстом управляет модель, сжатие только при переполнении; правки через shell обходят проверку конфликтов и панель Changes
settings-profiles-edit-str-replace-note = Точные блоки old/new
settings-profiles-edit-str-replace-then-whole-note = Если совпадение не найдено, файл переписывается целиком
settings-profiles-edit-whole-file-under-value = файл целиком, если меньше { $lines } строк
settings-profiles-edit-whole-file-under-note = Меньше битых правок
settings-profiles-edit-whole-file-note = Без частичных правок
settings-profiles-pruning-model-marks-note = Применяется при холодном кэше или со следующим пакетом
settings-profiles-pruning-aggressive-rules-note = { $count ->
    [one] Последний { $count } ход сохраняется дословно
    [few] Последние { $count } хода сохраняются дословно
   *[many] Последние { $count } ходов сохраняются дословно
}
settings-profiles-pruning-note-old-reads = Старые результаты поиска и чтения файлов, которые с тех пор изменились
settings-profiles-customized = изменён
settings-profiles-editor-title = Профиль { $tier }
settings-profiles-editor-reset = Вернуть встроенный
settings-profiles-editor-done = Готово
settings-profiles-frontier-blurb = Крупные модели, которые хорошо планируют. Полный системный prompt, устаревшую историю модель помечает сама.
settings-profiles-standard-blurb = Универсальные модели для повседневной разработки. Сокращённый prompt, история чистится по правилам с подсказками модели.
settings-profiles-flash-blurb = Быстрые и дешёвые модели. Prompt короче, лимиты на вывод строже, история чистится по правилам.
settings-profiles-nano-blurb = Самые маленькие и дешёвые модели: для заголовков и простых запросов. Минимальный prompt, строгие лимиты, усиленная очистка истории.

## Обновления
settings-update-heading = Версия
settings-update-label-running = Установлена
settings-update-label-latest = Последняя
settings-update-running-dev = { $version } (dev-сборка)
settings-update-running-dev-nightly = { $version } (dev-сборка, nightly)
settings-update-latest-unchecked = Ещё не проверяли
settings-update-latest-none = Для этой системы релиза пока нет
settings-update-latest-available = Доступна { $version }
settings-update-latest-switch-nightly = Доступна nightly { $version }
settings-update-latest-rollback-stable = Доступен откат на stable { $version }
settings-update-latest-up-to-date = { $version } (последняя)
settings-update-checked-at = Проверено { $when }
settings-update-checked-never = Ещё не проверяли
settings-update-phase-checking = Проверяем обновления…
settings-update-phase-installing = Скачиваем и проверяем обновление…
settings-update-phase-installed = Обновлено до { $version }. Перезапустите Pled Harness, чтобы перейти на новую версию.
settings-update-phase-failed = Ошибка: { $message }
settings-update-button-check = Проверить сейчас
settings-update-button-install = Обновить сейчас
settings-update-button-switch-nightly = Перейти на nightly
settings-update-button-rollback-stable = Откатиться на stable
settings-update-button-copied = Скопировано
settings-update-button-copy-command = Копировать команду
settings-update-manual-hint-dev = Это dev-сборка: обновите её, собрав из исходников, или через установщик:
settings-update-manual-hint-readonly = Здесь Pled Harness не может обновить себя сам. Обновите его через установщик:
settings-update-chip-restart = Перезапустить · { $version }
settings-update-chip-available = Обновить до { $version }
settings-update-chip-nightly = Nightly { $version }
settings-update-chip-rollback = Stable { $version }

## Приватность провайдера и настройки моделей
settings-provider-error-empty-key = API key не может быть пустым
settings-provider-error-multiline-key = API key должен занимать одну строку
settings-provider-error-missing-id = Укажите ID провайдера
settings-provider-error-long-id = ID провайдера не может быть длиннее { $max } символов
settings-provider-error-invalid-id = ID провайдера может содержать только латинские буквы, цифры, «-» и «_»
settings-provider-error-reserved-id = Этот ID зарезервирован для встроенного провайдера
settings-provider-error-changed-id = ID существующего провайдера нельзя изменить
settings-provider-error-existing-id = Этот провайдер уже существует; измените его карточку
settings-provider-error-missing-url = Укажите базовый URL
settings-provider-error-url-scheme = Базовый URL должен начинаться с http:// или https://
settings-provider-error-url-host = Базовый URL должен содержать допустимое имя хоста без пробелов
settings-provider-auth-field-api-key-unchanged = API key (оставьте поле пустым, чтобы сохранить текущий ключ)
settings-provider-overrides-open = Модель и приватность…
settings-provider-overrides-model-placeholder = Введите или выберите ID модели
settings-provider-overrides-auto = Авто
settings-provider-overrides-zdr-yes = Да
settings-provider-overrides-zdr-no = Нет
settings-provider-overrides-provider-zdr = ZDR провайдера вручную («Авто» = неизвестно)
settings-provider-overrides-model = ID модели (точный ID, не название)
settings-provider-overrides-tier = Класс модели вручную
settings-provider-overrides-model-zdr = ZDR модели («Авто» = политика провайдера/каталога)
settings-provider-overrides-policy-hint = ZDR зависит от канала: подписки и coding/token-планы не являются ZDR; у локальных серверов, OpenRouter и Go/Zen политика фиксирована или задана каталогом. Ручные флаги действуют только для обычных API с оплатой за использование.
settings-provider-overrides-save-hint = Сохраняются ZDR провайдера и настройки выбранной модели. При сбросе удаляются только эти настройки; другие модели не затрагиваются.
settings-provider-overrides-fixed-policy = Политику ZDR этого канала нельзя изменить вручную. Класс модели остаётся доступен для редактирования.
settings-provider-overrides-reset = Сбросить эти настройки

## Прокси провайдеров
settings-proxy-mode-inherit = Наследовать
settings-proxy-mode-direct = Напрямую
settings-proxy-mode-custom = Свой
settings-proxy-error-url-required = укажите URL прокси (http, https, socks5 или socks5h)
settings-proxy-summary-direct = Прокси: напрямую
settings-proxy-summary-custom = Прокси: { $proxy }
settings-proxy-summary-inherit-env = Прокси: наследовать (env)
settings-proxy-summary-inherit-direct = Прокси: наследовать (напрямую)
settings-proxy-summary-inherit-proxy = Прокси: наследовать ({ $proxy })
settings-proxy-invalid = некорректный
settings-proxy-button-edit = Прокси…
settings-proxy-button-save = Сохранить
settings-proxy-button-cancel = Отмена

## Сеть
settings-network-field-name-placeholder = Название (например, Дом)
settings-network-field-url-placeholder = Например, https://dns.example/dns-query · tls://host · udp://ip
settings-network-field-ips-placeholder = Bootstrap IP через запятую (необязательно)
settings-network-status-not-loaded = Статус не загружен
settings-network-resolver-title = Текущий резолвер
settings-network-button-retest = Проверить снова
settings-network-measurement-title = Последний замер
settings-network-trusted-title = Доверенные резолверы
settings-network-trusted-hint-auto = В режиме auto запросы отправляются одновременно; используется первый успешный ответ.
settings-network-trusted-hint-other = Используются только в режиме auto.
settings-network-custom-title = Свои резолверы
settings-network-custom-empty = Своих резолверов нет.
settings-network-custom-skipped = пропущен: разрешены только шифрованные
settings-network-measuring = Замеряем…
settings-network-measured = Замерено { $ago }
settings-network-not-measured = Ещё не замеряли
settings-network-detail-failed = ошибка · { $error }
settings-network-detail-intercepted = перехвачен · { $reason }
settings-network-system-resolver = Системный резолвер
settings-network-validate-max-resolvers = не больше { $max } своих резолверов
settings-network-validate-name-required = укажите название
settings-network-validate-name-exists = резолвер «{ $name }» уже есть
settings-network-validate-plain-refused = обычный DNS недоступен, пока включён режим «Только шифрованный»
settings-network-validate-bad-ip = это не IP-адрес: { $ip }
settings-network-validate-max-ips = не больше { $max } bootstrap-адресов
settings-network-button-remove = Удалить
settings-network-button-add-resolver = Добавить резолвер
settings-network-button-add = Добавить
settings-network-button-cancel = Отмена
settings-network-http1-title = Хосты только с HTTP/1.1
settings-network-http1-hint = На этих хостах HTTP/2 зависал, поэтому 24 ч запросы к ним идут по HTTP/1.1.

## Remote
settings-remote-device-name-placeholder = Имя устройства
settings-remote-pair-title = Привязать устройство
settings-remote-button-pair = Привязать устройство
settings-remote-offer-hint = Отсканируйте код в приложении Pled Harness или вставьте его туда. Код одноразовый, на одно устройство.
settings-remote-button-copied = Скопировано
settings-remote-button-copy = Копировать код
settings-remote-button-cancel = Отмена
settings-remote-button-save = Сохранить
settings-remote-button-rename = Переименовать
settings-remote-button-revoke-confirm = Да, отозвать
settings-remote-button-revoke = Отозвать
settings-remote-devices-title = Привязанные устройства
settings-remote-devices-empty = Привязанных устройств нет.
settings-remote-revoke-hint = Отзыв сразу завершает сессию устройства; его придётся привязать заново.
settings-remote-link-starting = Запуск…
settings-remote-link-off = Выкл
settings-remote-connecting = Подключение к relay…
settings-remote-link-connected = Подключено к relay
settings-remote-link-retrying-detail = Relay недоступен ({ $detail }), пробуем снова
settings-remote-link-retrying = Relay недоступен, пробуем снова
settings-remote-not-loaded = Ждём daemon…
settings-remote-expires-minutes = Действует ещё { $count } мин
settings-remote-expires-seconds = Действует ещё { $count } с
settings-remote-device-connected = привязано { $paired } · сейчас в сети
settings-remote-device-seen = привязано { $paired } · было в сети { $seen }
settings-remote-device-never = привязано { $paired } · ещё не подключалось
settings-remote-pair-unreachable-detail = Не удалось связаться с relay ({ $detail }). Проверьте подключение и попробуйте ещё раз.
settings-remote-pair-unreachable = Не удалось связаться с relay. Проверьте подключение и попробуйте ещё раз.
settings-remote-pair-hint-enabled = Привяжите приложение Pled Harness на телефоне.
settings-remote-pair-hint-disabled = При привязке включается Remote: Pled Harness подключается к relay и показывает код для приложения Pled Harness на телефоне.

## Формы авторизации провайдеров (Настройки и первый запуск)
settings-provider-auth-api-key-placeholder = Вставьте API key…
settings-provider-auth-custom-id-placeholder = например, my-gateway
settings-provider-auth-custom-url-placeholder = Например, https://api.example.com/v1
settings-provider-auth-custom-model-placeholder = Модель по умолчанию (необязательно, например gpt-4o)
settings-provider-auth-button-save = Сохранить
settings-provider-auth-button-validating = Проверяем…
settings-provider-auth-button-cancel = Отмена
settings-provider-auth-custom-edit-title = Изменить провайдера · { $id }
settings-provider-auth-custom-add-title = Добавить OpenAI-совместимого провайдера
settings-provider-auth-field-provider-id = ID провайдера
settings-provider-auth-field-base-url = Базовый URL
settings-provider-auth-field-api-key = API key
settings-provider-auth-field-default-model = Модель по умолчанию (необязательно)
settings-provider-auth-local-no-sign-in = Локальный · без входа
settings-provider-auth-button-edit = Изменить
settings-provider-auth-button-sign-out = Выйти
settings-provider-auth-button-add-api-key = Добавить API key
settings-provider-auth-button-sign-in = Войти

## Карточки провайдеров через внешний CLI
settings-external-cli-via-claude-code = через Claude Code CLI
settings-external-cli-via-agy = через agy CLI
settings-external-cli-via-generic = через внешний CLI
settings-external-cli-login-hint-generic = войдите через внешний CLI
settings-external-cli-install-hint-claude = Установите Claude Code CLI (`claude`) и выполните `claude auth login`
settings-external-cli-install-hint-agy = Установите Antigravity CLI (`agy`) и выполните `agy acp --login`
settings-external-cli-install-hint-generic = Установите внешний CLI и войдите в него
settings-external-cli-status-signed-in = вход выполнен
settings-external-cli-status-not-signed-in = вход не выполнен
settings-external-cli-status-not-installed = CLI не установлен
settings-external-cli-button-check-again = Проверить ещё раз
settings-external-cli-button-copied = Скопировано
settings-external-cli-button-copy = Копировать

## Встроенная форма авторизации при первом запуске
settings-first-run-auth-api-key-heading = API key для { $provider }

## Первый запуск, шаг 1: подключение провайдера моделей
settings-first-run-provider-fewer-button = Свернуть список провайдеров
settings-first-run-provider-more-button = Другие провайдеры ({ $count })…
settings-first-run-provider-title = Подключите провайдера моделей (необязательно)
settings-first-run-provider-models-available = { $count ->
    [one] Доступна { $count } модель.
    [few] Доступно { $count } модели.
    [many] Доступно { $count } моделей.
   *[other] Доступно { $count } модели.
}
settings-first-run-provider-status-using = Используется { $provider }.
settings-first-run-provider-status-external-cli = Используется { $provider } ({ $via }) · { $status }.
settings-first-run-provider-status-signed-in = Вы вошли в { $provider }.
settings-first-run-provider-add-button = Добавить провайдера
settings-first-run-provider-hide-button = Скрыть провайдеров
settings-first-run-provider-change-button = Изменить
settings-first-run-provider-privacy-note = Pled Harness обращается к провайдерам напрямую; ключи хранятся в его файле авторизации (права 0600).

## Первый запуск: экран приветствия (crates/pled-harness-gui/src/views/first_run.rs)
settings-first-run-welcome-tagline = Агент для программирования, который работает в фоне. Сессиями управляет локальный daemon: они продолжают работать, даже если закрыть окно.
settings-first-run-welcome-status-skipped = Без провайдера можно всё осмотреть, но запустить агента не получится.
settings-first-run-welcome-status-ready = Всё это можно поменять потом в настройках.
settings-first-run-welcome-status-incomplete = Выберите папку для работы. Провайдера можно подключить сейчас или позже: Настройки → Провайдеры.
settings-first-run-welcome-start-without-provider-button = Продолжить без провайдера
settings-first-run-welcome-start-button = Начать сессию
settings-first-run-welcome-commands-label = команды
settings-first-run-welcome-shortcuts-label = горячие клавиши
settings-first-run-welcome-palette-hint = Двойной Shift тоже открывает палитру команд

## Первый запуск: выбор провайдера (crates/pled-harness-gui/src/views/first_run_input.rs)
settings-first-run-input-provider-free-button = Использовать бесплатные модели
# { $provider } — отображаемое имя провайдера (например, OpenRouter).
settings-first-run-input-provider-api-key-button = Добавить API key · { $provider }
# { $provider } — отображаемое имя провайдера (например, OpenAI).
settings-first-run-input-provider-sign-in-button = Войти через { $provider }
settings-first-run-input-provider-custom-endpoint-button = OpenAI-совместимый endpoint…

## Первый запуск: выбор папки и импорт (crates/pled-harness-gui/src/views/first_run_steps.rs)
settings-first-run-steps-folder-title = Откройте папку проекта
settings-first-run-steps-folder-change-button = Изменить
settings-first-run-steps-folder-browse-row = Выбрать другую папку…
settings-first-run-steps-folder-hint = Агент работает внутри этой папки. В Git-репозиториях на каждый запрос создаётся контрольная точка.
settings-first-run-steps-import-title = Перенести настройки из другого агента
settings-first-run-steps-optional-hint = (необязательно)
settings-first-run-steps-import-button = Импорт…
settings-first-run-steps-import-none-hint = Настроек других агентов не нашлось. MCP-серверы и skills можно импортировать в любой момент командой /import.
settings-first-run-steps-import-done-label = Импортировано
settings-first-run-steps-import-review-button = Посмотреть импорт
# { $name } — имя найденного агента, { $summary } — описание найденных данных.
settings-first-run-steps-import-found-hint = Найден { $name }: { $summary }. Данные копируются, ссылки на оригиналы не создаются.

## Первый запуск: телеметрия (crates/pled-harness-gui/src/views/first_run_telemetry.rs)
settings-first-run-telemetry-title = Помогите улучшить Pled Harness
settings-first-run-telemetry-optional-hint = (необязательно)
settings-first-run-telemetry-blurb = Отправлять анонимную статистику: какие модели и инструменты вы используете, насколько успешно они работают, сведения о сбоях и тип системы. Ваш код, prompt, пути и команды не отправляются никогда.
settings-first-run-telemetry-switch-label = Отправлять анонимную статистику
settings-first-run-telemetry-details-show-button = Что отправляется
settings-first-run-telemetry-details-hide-button = Скрыть подробности
settings-first-run-telemetry-field-models = Использованные модели и провайдеры с числом запросов и ошибок (свои провайдеры, модели и нестандартные endpoint обозначаются как «custom»)
settings-first-run-telemetry-field-tools = По каждому инструменту: число вызовов и ошибок (инструменты MCP и плагинов — только как «mcp» и «plugin»); аргументы не передаются
settings-first-run-telemetry-field-bash = Bash: число запусков и ошибок; сами команды не передаются
settings-first-run-telemetry-field-errors = Типы ошибок и число ошибок каждого типа; тексты ошибок не передаются
settings-first-run-telemetry-field-crashes = Место сбоя в коде Pled Harness (файл и строка); сообщение panic не передаётся
settings-first-run-telemetry-field-system = Система: ОС, версия ядра, дистрибутив, libc, графический сервер, уровень и возможности CPU, число ядер, объём RAM
settings-first-run-telemetry-field-version = Версия Pled Harness, commit и вариант сборки
settings-first-run-telemetry-field-frontends = Типы используемых клиентов (GUI, встроенная панель, CLI или удалённый клиент); только при включённой статистике использования
settings-first-run-telemetry-open-page = Открыть вашу личную страницу отчётов
settings-first-run-heartbeat-switch-label = Считать эту установку активной
settings-first-run-heartbeat-blurb = Не чаще раза в час, пока вы работаете в Pled Harness, он сообщает pled.sh «установка активна»: один случайный идентификатор, который меняется каждые сутки по UTC. ОС, версия приложения и тип клиента не передаются. Так pled.sh считает активные установки за день. Это не связано со статистикой выше. Отключить отправку можно в разделе Настройки › Приватность.
settings-first-run-telemetry-details-hint = Статистика отправляется раз в день со случайным ID. Включите её, чтобы открыть личную страницу отчётов ниже: там всё можно посмотреть и удалить. Ссылка также есть в разделе Настройки › Приватность.

## Экран пустой сессии (crates/pled-harness-gui/src/views/empty_session*.rs)
# { $project } — имя каталога проекта.
settings-empty-session-title = Новая сессия в { $project }
settings-empty-session-project-default = проект
settings-empty-session-model-none = Модель не выбрана
settings-empty-session-git-dirty = есть изменения
settings-empty-session-git-clean = без изменений
# { $model } — имя модели, { $effort } — уровень рассуждений.
settings-empty-session-subtitle-model-effort = { $model }, рассуждения: { $effort }
settings-empty-session-age-now = сейчас
# Краткое относительное время в минутах (например, «5 мин»).
settings-empty-session-age-minutes = { $count } мин
# Краткое относительное время в часах (например, «3 ч»).
settings-empty-session-age-hours = { $count } ч
settings-empty-session-age-yesterday = вчера
# Краткое относительное время в днях (например, «4 д»).
settings-empty-session-age-days = { $count } д
# Краткое относительное время в месяцах (например, «2 мес»).
settings-empty-session-age-months = { $count } мес
settings-empty-session-shortcut-commands = команды
settings-empty-session-shortcut-files = файлы
settings-empty-session-shortcut-model = модель
settings-empty-session-shortcut-effort = рассуждения
settings-empty-session-shortcut-mode = режим
settings-empty-session-shortcut-palette = палитра
settings-empty-session-shortcut-shortcuts = горячие клавиши
settings-empty-session-context-heading = Агент сразу получает
settings-empty-session-context-none-hint = Файлов AGENTS.md, PLED.md и памяти пока нет.
settings-empty-session-recent-heading = Недавние сессии проекта
settings-empty-session-recent-all-button = Все сессии
settings-empty-session-shortcuts-heading = Горячие клавиши

## Разделы настроек: провайдеры, MCP, профили, горячие клавиши, daemon
settings-sections-button-edit = Изменить

settings-sections-providers-heading = Провайдеры
settings-sections-providers-empty = Провайдеров пока нет.
settings-sections-providers-button-add-endpoint = Добавить OpenAI-совместимый endpoint
settings-sections-providers-button-share = Поделиться настройками…
settings-providers-group-connected = подключено { $connected } из { $total }
settings-sections-provider-local-endpoint = локальный endpoint
settings-sections-provider-signed-in-active = вход выполнен · { $kind } · { $active }
settings-sections-provider-signed-in = вход выполнен · { $kind }
settings-sections-provider-signed-out = вход не выполнен
settings-sections-provider-configured = настроен
settings-sections-provider-needs-attention = требует внимания

settings-sections-mcp-heading = Настроенные MCP-серверы
settings-sections-mcp-hint = Для MCP-серверов в режиме CLI агент использует `pled mcp call <server> <tool>` в bash: схемы инструментов не попадают в промпт, пока не понадобятся. Инструменты остальных серверов доступны напрямую.
settings-sections-mcp-configured-server = настроенный сервер
settings-sections-mcp-tools = { $count ->
    [one] { $count } инструмент
    [few] { $count } инструмента
    [many] { $count } инструментов
   *[other] { $count } инструмента
}
settings-sections-mcp-state-lazy = по запросу, { $status }
settings-sections-mcp-state-disabled = отключён
settings-sections-mcp-state-lazy-not-started = по запросу, не запущен
settings-sections-mcp-state-stopped = остановлен
settings-sections-mcp-button-add = Добавить сервер
settings-sections-mcp-button-import = Импортировать из Claude Code

settings-sections-profiles-hint = Профиль задаёт размер промпта, формат правок и очистку истории для класса моделей. Демон определяет класс каждой модели автоматически. Чтобы задать его вручную, укажите `tier = "…"` в записи модели `[[providers.<id>.models]]`.
settings-sections-profiles-applies-to = применяется к { $pattern }

settings-sections-keys-heading = Горячие клавиши
settings-sections-keys-empty = Горячие клавиши настраиваются через /keys или keybindings.toml.
settings-sections-keys-or = или

settings-sections-daemon-heading = Статус daemon
settings-sections-daemon-idle-disabled = отключено
settings-sections-daemon-idle-after = через { $secs } с, если нет клиентов и ничего не запущено
settings-sections-daemon-version-protocol = { $version } · протокол { $protocol }
settings-sections-daemon-not-connected = нет подключения
settings-sections-daemon-label-version = Версия
settings-sections-daemon-label-socket = Сокет
settings-sections-daemon-label-memory = Память
settings-sections-daemon-label-idle = Остановка при простое
settings-sections-daemon-label-log = Лог
settings-sections-daemon-button-restart = Перезапустить, когда освободится
settings-sections-daemon-button-log = Открыть лог

## Настройки: диалог «Поделиться настройками»
settings-share-title = Поделиться настройками
settings-share-intro = С файлом pled-setup.toml и этими API-ключами можно сразу начать работу: получателю достаточно выполнить `pled setup <файл или https-ссылка>`. Данные входа через OAuth и CLI не передаются.
settings-share-no-providers = Нет провайдеров с API key; сначала добавьте ключ выше.
settings-share-include-defaults = Добавить модель по умолчанию · { $model }
settings-share-include-defaults-effort = Добавить модель по умолчанию · { $model } · { $effort }
settings-share-passphrase-label = Пароль (необязательно)
settings-share-passphrase-placeholder = Пароль не короче 8 символов (необязательно)
settings-share-hint-encrypted = Файл шифруется паролем (age). Пароль передайте отдельно.
settings-share-hint-plain = Без пароля в файле будут рабочие API keys открытым текстом.
settings-share-err-no-provider = Выберите хотя бы одного провайдера.
settings-share-err-passphrase-short = { $min ->
    [one] Пароль должен быть не короче { $min } символа.
    [few] Пароль должен быть не короче { $min } символов.
    [many] Пароль должен быть не короче { $min } символов.
   *[other] Пароль должен быть не короче { $min } символов.
}
settings-share-err-save-dialog = Ошибка диалога сохранения: { $err }
settings-share-status-saved-encrypted = Сохранено в { $path }. Файл зашифрован: пароль передайте отдельно.
settings-share-status-saved-plain = Сохранено в { $path }. В файле рабочие API keys открытым текстом: передавайте его только по защищённому каналу.
settings-share-status-copied-encrypted = Скопировано в буфер обмена. Данные зашифрованы: пароль передайте отдельно.
settings-share-status-copied-plain = Скопировано в буфер обмена. Там рабочие API keys открытым текстом: передавайте только по защищённому каналу.
settings-share-button-working = Подождите…
settings-share-button-save = Сохранить в файл…
settings-share-button-copy = Копировать
settings-share-button-close = Закрыть

## Панель настроек
settings-pane-toast-edit-config = Расширенные параметры правьте прямо в config.toml

## Вид «Контекст» (views/context*.rs)

settings-context-title = Контекст
settings-context-default-agent = основной агент
settings-context-default-model = модель сессии

## Виды сегментов (легенда)
settings-context-kind-system = Системный prompt
settings-context-kind-tools = Инструменты
settings-context-kind-files = Файлы проекта и память
settings-context-kind-summary = Сводка после сжатия
settings-context-kind-history = История
settings-context-kind-user = Ваши сообщения
settings-context-kind-assistant = Ответы
settings-context-kind-tool-outputs = Вывод инструментов
settings-context-kind-agent = Результаты субагентов

## Сортировка фрагментов
settings-context-sort-conversation = По порядку
settings-context-sort-largest = Сначала крупные
settings-context-sort-marked = Помеченные

## Заголовок и шкала
# { $percent } — число, например 75.
settings-context-cache-percent = { $percent }% из кэша
settings-context-cache-unknown = — из кэша
settings-context-button-compact = Сжать сейчас
settings-context-window-heading = Окно
# { $percent } — число; { $tokens } — краткое число tokens, например 850K.
settings-context-window-auto-compact = автосжатие при { $percent }% · { $tokens }

## Полоса состава и легенда
settings-context-bar-empty = Активного контекста пока нет
settings-context-legend-active = Активный контекст
settings-context-legend-cached = Из кэша
settings-context-legend-marked = Помечено для очистки
settings-context-legend-cache-breakpoint = Граница кэша
# Краткая форма «Cache breakpoint» в подписи над меткой границы кэша, например «кэш 1 · 42K».
settings-context-cache-breakpoint-short = кэш

## Плашка очистки
# { $tokens } — краткое число tokens, например 24K.
settings-context-callout-flagged = Помечено { $tokens }: скорее всего, это уже не нужно.
settings-context-callout-heuristic = Эти фрагменты выбраны по простым правилам, а не по решению модели: результаты чтения файлов, которые с тех пор изменились; результаты поиска, после которого файлы прочитаны целиком; длинные логи успешных тестов. Ничего не удаляется, пока вы не нажмёте «Очистить сейчас».
# { $tokens } — краткое число tokens, например 24K.
settings-context-callout-heuristic-rewrite = Эти фрагменты выбраны по простым правилам, а не по решению модели: результаты чтения файлов, которые с тех пор изменились; результаты поиска, после которого файлы прочитаны целиком; длинные логи успешных тестов. Ничего не удаляется, пока вы не нажмёте «Очистить сейчас». При очистке кэш prompt перезапишется (~{ $tokens } tokens).
settings-context-callout-all-kept = Вы решили оставить все помеченные фрагменты. Чтобы разрешить очистку, измените выбор в нужной строке ниже.
settings-context-callout-nothing-flagged = Ничего не помечено. Pled Harness помечает результаты, похожие на устаревшие, по простым правилам (без вызова модели); любой из них можно оставить.
settings-context-callout-empty = Здесь показаны размер контекста сессии и доля попаданий в кэш. Список фрагментов и выборочная очистка появятся, когда диалог станет длиннее.
settings-context-callout-pruned-earlier = Уже очищено в этой сессии: { $note }
settings-context-button-prune-now = Очистить сейчас
settings-context-button-keep-all = Оставить все
settings-context-button-allow-all-pruning = Разрешить очистку всего

## Таблица фрагментов
settings-context-chunks-empty = В этой сессии пока нет отдельных элементов контекста.
# { $count } — число фрагментов.
settings-context-chunks-heading = Фрагменты контекста ({ $count })
settings-context-breakpoint-latest-hint = всё выше берётся из кэша
settings-context-chunk-not-cached = ещё не в кэше
settings-context-chunk-flagged-kept = Помечено для очистки, но оставлено по вашему выбору: { $reason }
settings-context-chunk-flagged-heuristic = Помечено автоматически: { $reason }
settings-context-button-allow-pruning = Разрешить очистку
settings-context-button-keep = Оставить

## Команда для терминала (только приложение macOS: команда pled для Terminal)
settings-cli-heading = Команда pled для терминала
settings-cli-checking = Проверяем…
# { $path } — где лежит ссылка pled.
settings-cli-state-installed = Установлена: { $path }
settings-cli-state-missing = Не установлена. После установки команда pled заработает в терминале.
# { $path } — другая pled, которая уже есть.
settings-cli-state-other = Другая pled уже лежит в { $path }, её не трогаем.
settings-cli-button-install = Установить
settings-cli-button-remove = Удалить
settings-cli-removed = Удалено.

## Режим новичка и импорт настройки
settings-beginner-exit-button = Полный режим
settings-empty-session-beginner-hint = Напишите задачу ниже или нажмите на микрофон, чтобы продиктовать голосом.
settings-first-run-beginner-title = Режим интерфейса
settings-first-run-beginner-desc = Режим новичка скрывает технические панели и сложные настройки, а усилие рассуждений фиксирует на xhigh.
settings-first-run-mode-standard = Обычный
settings-first-run-mode-beginner = Новичок
settings-first-run-setup-hint = Есть файл настройки .toml? Перетащите его в любое место окна, чтобы применить автоматически.
settings-first-run-setup-import-button = Импорт настройки…
settings-sections-providers-button-import = Импорт настройки…
settings-share-include-beginner = Включить режим новичка

## Навигация, OAuth для MCP, память агента и правила разрешений
settings-nav-memory = Память

settings-mcp-auth-in-progress = Выполняется вход…
settings-mcp-auth-required = Требуется вход
settings-mcp-auth-signed-in = Вход выполнен

settings-memory-button-delete-confirm = Удалить?
settings-memory-button-new = Новая заметка
settings-memory-button-pin = Закрепить
settings-memory-button-unpin = Открепить
settings-memory-empty = Заметки по текущему фильтру не найдены.
settings-memory-error-empty = Введите заголовок или текст заметки.
settings-memory-filter-all = Все
settings-memory-heading = Память агента
settings-memory-hint = Закреплённые заметки добавляются в каждый запрос; остальные подтягиваются по мере необходимости. Область новых заметок берётся из настроек.
settings-memory-kind-decision = Решение
settings-memory-kind-fact = Факт
settings-memory-kind-gotcha = Подвох
settings-memory-kind-lesson = Вывод
settings-memory-kind-preference = Предпочтение
settings-memory-label-pinned = Закреплено
settings-memory-loading = Загрузка заметок…
settings-memory-meta = вызовов: { $recalls } · обновлено { $updated }
settings-memory-scope-global = Глобальная
settings-memory-scope-project = Проект
settings-memory-search-placeholder = Поиск по заметкам…
settings-memory-tags-placeholder = Теги (через запятую)
settings-memory-text-placeholder = Текст заметки
settings-memory-title-placeholder = Заголовок
settings-memory-untitled = Без заголовка

settings-rules-button-add = Добавить правило
settings-rules-clear-session = Сбросить права сессии
settings-rules-clear-session-count = Сбросить права сессии ({ $count })
settings-rules-error-empty = Введите шаблон правила (например, bash:cargo test *).
settings-rules-group-global-allow = Глобальные: разрешить
settings-rules-group-global-deny = Глобальные: запретить
settings-rules-group-other = Прочие правила
settings-rules-group-project-allow = Проект: разрешить
settings-rules-group-project-deny = Проект: запретить
settings-rules-group-session-allow = Выдано на сессию
settings-rules-pattern-placeholder = инструмент или инструмент:шаблон
