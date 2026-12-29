## Оболочка GUI: рамка окна, боковая панель, вкладки, уведомления, удалённые окна. Ключи начинаются с `shell-`.

## Вход у провайдера и ошибки API key (показываются в уведомлении настроек).
shell-auth-error-not-connected = нет подключения к daemon
shell-auth-error-bridge-unavailable = bridge для связи с daemon недоступен
# { $host } — имя удалённого хоста.
shell-auth-error-custom-provider-remote = свои провайдеры настраиваются в config.toml на { $host }
shell-auth-error-config-write = не удалось записать настройки провайдера: { $error }
shell-auth-error-config-task = не удалось записать конфигурацию: { $error }

## Отправка запроса: предупреждения об изображениях и уведомления.
# { $max } — число.
shell-image-warn-too-many = В одном сообщении можно отправить не больше { $max } изображений, остальные пропущены
# { $index } — номер безымянного изображения, с единицы.
shell-image-default-label = изображение { $index }
shell-image-warn-too-large = { $label } пропущено: изображение больше { $mib } МиБ
shell-image-warn-total-too-large = { $label } пропущено: изображения в сумме больше { $mib } МиБ
shell-image-warn-empty = { $label } пропущено: у изображения нет ни данных, ни пути
# { $count } — число файлов, которые уходят на удалённый host до отправки сообщения.
shell-upload-title = { $count ->
    [one] Отправляем { $count } файл на { $host }
    [few] Отправляем { $count } файла на { $host }
    [many] Отправляем { $count } файлов на { $host }
   *[other] Отправляем { $count } файла на { $host }
}
shell-upload-body = Сообщение уйдёт, когда файлы будут на host.
# { $name } — файл, который не ушёл, { $host } — удалённый host.
shell-upload-failed-title = Не удалось отправить { $name } на { $host }
shell-upload-local-failed-title = Не удалось отправить { $name } в daemon
shell-upload-failed-body = Сообщение не отправлено: { $error }
shell-toast-needs-terminal-title = нужен терминал
# { $command } — команда shell.
shell-toast-needs-terminal-body = `{ $command }` — интерактивная команда, запустите её в отдельном терминале
shell-toast-no-model-title = Модель не выбрана
shell-toast-no-model-body = Подключите провайдера (Настройки → Провайдеры) и выберите модель, чтобы начать сессию.
shell-toast-command-cancelled = команда остановлена
shell-toast-no-effort-control = Для этой модели уровень рассуждений не настраивается

## Контекстное меню микрофона.
shell-voice-menu-devices = Устройство ввода
shell-voice-menu-live-mode = Live-режим (автоотправка после паузы)
shell-voice-menu-noise-suppression = Шумоподавление
shell-voice-menu-choose-model = Выбрать модель голоса…
shell-voice-menu-settings = Настройки голоса…

## Уведомление о приостановке сессии.
# { $cap } — число, { $label } — имя CLI (Claude Code, Antigravity).
shell-eviction-message = Pled Harness держит запущенными не больше { $cap } процессов { $label }. Сессия, которая дольше всех простаивала, приостановлена и продолжит работу со следующим сообщением. Лимит можно изменить в разделе Настройки › Провайдеры.

## Строки состояния просмотра файлов и вывода.
shell-viewer-loading = Загрузка…
shell-viewer-nothing = Ничего не загружено.
# { $count } — число записей, { $more } — «+», если список обрезан.
shell-viewer-items = { $count }{ $more } { $count ->
    [one] элемент
    [few] элемента
    [many] элементов
   *[other] элемента
}
# { $size } — размер, например «12.5 КиБ».
shell-viewer-binary = бинарный файл · { $size }
# { $from }, { $to } и { $total } — размеры, например «64.0 КиБ».
shell-viewer-range = { $from } – { $to } из { $total }
shell-viewer-range-stored = { $from } – { $to } из { $total } (сохранённый фрагмент, а не весь вывод команды)
shell-viewer-label-loading = { $label } · загрузка…
# { $value } — число.
shell-size-bytes = { $value } Б
shell-size-kib = { $value } КиБ
shell-size-mib = { $value } МиБ

## Ошибки приложения, подключение к daemon и уведомления о сбое запроса.
shell-toast-turn-failed = запрос завершился ошибкой
shell-toast-daemon-connect-failed = не удалось подключиться к daemon

## Удалённый хост: ошибки, список сессий и диалог подключения.
# { $host } — имя удалённого хоста.
shell-remote-no-sessions-title = На { $host } пока нет сессий
shell-remote-no-sessions-body = Укажите папку на { $host }, чтобы начать первую
shell-remote-list-failed-title = Не удалось получить список сессий с { $host }
shell-remote-setting-unchanged-title = Настройка не изменена
shell-remote-setting-unchanged-body = { $key } задаётся на { $host }: поменяйте значение в config.toml на { $host }
shell-remote-pairing-unusable = Сохранённая привязка повреждена: { $error }
# { $name } — недопустимое имя удалённого хоста в кавычках.
shell-remote-error-invalid-name = недопустимое имя удалённого хоста { $name }: можно использовать буквы, цифры, «.», «-» и «_» (не больше 64 символов, без «.» в начале)
# { $names } — список имён привязанных хостов через запятую.
shell-remote-error-ambiguous = привязано несколько удалённых хостов ({ $names }); укажите нужный: pled --remote <name>
shell-remote-error-list = не удалось прочитать список привязанных хостов из { $path }: { $error }
shell-remote-dialog-title = Подключение к удалённому Pled Harness
shell-remote-field-code-placeholder = Код привязки
shell-remote-field-name-placeholder = например, vps
shell-remote-field-device-placeholder = Этот компьютер
shell-remote-error-empty-code = Вставьте код привязки, который показал хост
shell-remote-error-empty-device = Назовите этот компьютер: под этим именем он появится на хосте
shell-remote-error-already-paired = { $name } уже привязан: подключитесь к нему выше или выберите другое имя
shell-remote-error-pair-task = не удалось выполнить привязку: { $error }
shell-remote-button-connect = Подключиться
shell-remote-dialog-intro = Это окно будет управлять daemon Pled Harness на другом компьютере через relay. Здесь работает только GUI.
shell-remote-paired-hosts = Привязанные хосты
shell-remote-pair-new-host = Привязать новый хост
shell-remote-pair-instructions = На хосте выполните `pled remote pair` (или откройте там Настройки › Remote) и вставьте код, который он выведет.
shell-remote-label-code = Код привязки
shell-remote-label-host-name = Имя хоста
shell-remote-label-device-name = Имя этого компьютера на хосте
shell-remote-button-pairing = Привязка…
shell-remote-button-pair = Привязать и подключиться

## Действия с файлами тем и предупреждения горячей перезагрузки.
shell-theme-dir-create-error = не удалось создать { $path }: { $error }
shell-theme-dir-toast-title = папка тем
shell-theme-exported-title = тема экспортирована
shell-theme-exported-body =
    { $path }
    Отредактируйте её или добавьте `extends` и оставьте только отличия.
shell-theme-export-failed-title = не удалось экспортировать тему
shell-theme-import-prompt = Импорт темы Zed
shell-theme-import-failed-title = не удалось импортировать тему
shell-theme-file-dialog-error = ошибка диалога выбора файла: { $error }
shell-theme-imported-title = { $count ->
    [one] импортирована { $count } тема
    [few] импортированы { $count } темы
    [many] импортировано { $count } тем
   *[other] импортировано { $count } темы
}
shell-theme-file-too-large = файл больше 2 МиБ
shell-theme-warnings-more = и ещё { $count }
shell-theme-warnings-title = предупреждения темы
shell-theme-not-applied = тема { $name } не применена

## Заголовки окон.
shell-window-title-remote = { $name } (удалённый) · { $product }
shell-settings-window-title = Настройки { $product }
shell-window-title = { $product }: { $line }
# Шутливая строка после названия продукта в заголовке окна.
shell-window-line-0 = Защищайте своё дело, а не кошелёк
shell-window-line-1 = Протестую! Тесты проходят
shell-window-line-2 = Защите больше нечего добавить, а daemon всё работает
shell-window-line-3 = Тепло, уютно, типы проверены
shell-window-line-4 = Вяжем diff петелька за петелькой
shell-window-line-5 = Ваша честь, я могу объяснить эту регулярку
shell-window-line-6 = Отказываюсь отвечать без рефакторинга
shell-window-line-7 = Ноль таймеров, пока вы спите
shell-window-line-8 = Ни один token не пострадал
shell-window-line-9 = Дело закрыто, ветка смержена
shell-window-line-10 = Укрыты свежим контекстным окном
shell-window-line-11 = Оно скомпилировалось, честно
shell-window-line-12 = Тот же агент, одеяло помягче
shell-window-line-13 = Оплачиваемых часов: ноль
shell-window-line-14 = Ходатайство об отклонении нестабильного теста
shell-window-line-15 = Соткано из Rust, а не из шерсти

## Значок акции модели и подсказка.
shell-promo-tooltip = Скидка { $percent }% каждый день с { $from_local } до { $until_local } по вашему времени ({ $from_provider }–{ $to_provider } { $utc } по времени провайдера).
shell-promo-chip-until = −{ $percent }% до { $until }

## Подписи к лимитам подписок.
shell-rate-5h = 5ч
shell-rate-1d = 1д
shell-rate-7d = 7д
shell-rate-monthly = месяц
shell-rate-5h-named = 5ч { $name }
shell-rate-7d-named = 7д { $name }
shell-rate-quota = квота
shell-rate-value-resets = { $pct }% · сброс в { $time }

## Всплывающее окно контекста и снимок контекста.
shell-context-no-model = Нет модели
shell-context-popover-title = Контекст и расход токенов
shell-context-window = Окно
shell-context-io = Вход / выход
shell-context-cache-hit = Попадания в кэш
shell-context-turns-cost = Запросы / стоимость
shell-context-subscription-quota = Квота подписки
shell-context-view-button = Обзор контекста
shell-context-compact-button = Сжать сейчас
shell-context-reset-title = Сохранённые сбросы
shell-context-reset-available = Доступно
shell-context-reset-button = Сбросить лимит
shell-context-reset-cancel = Отмена
shell-context-reset-confirm-prompt = Использовать один сохранённый сброс? Период действия лимита Codex начнётся заново.
shell-context-pruned-earlier = { $count ->
    [one] { $count } результат уже заменён заглушкой
    [few] { $count } результата уже заменены заглушками
    [many] { $count } результатов уже заменены заглушками
   *[other] { $count } результата уже заменены заглушками
}

## Всплывающее окно уровня рассуждений.
shell-effort-popover-title = Уровень рассуждений
shell-effort-mode-manual = Вручную
shell-effort-mode-decider = Авто (решатель)
shell-effort-mode-tool = Авто (инструмент)
shell-effort-auto-unsupported = Авто-уровень требует модель с поддержкой смены уровня рассуждений без сброса кэша.
shell-effort-auto-decider-hint = Быстрая модель подбирает уровень рассуждений перед каждым запросом без сброса кэша.
shell-effort-auto-tool-hint = Текущая модель сама меняет уровень рассуждений в ходе диалога через инструмент set_effort.
shell-effort-live-cache-hint = Смена уровня рассуждений в ходе диалога сохраняет кэш промпта на этой модели.

## Диалог приостановки неактивной CLI-сессии.
shell-eviction-dont-show = Больше не показывать
shell-eviction-title = CLI-сессия приостановлена из-за простоя
shell-eviction-open-settings = Открыть настройки
shell-eviction-ok = ОК

## Справочник горячих клавиш.
shell-shortcut-section-navigation = Навигация
shell-shortcut-section-model-turn = Модель и запрос
shell-shortcut-section-transcript = Диалог
shell-shortcut-section-composer = Поле ввода
shell-shortcut-section-application = Приложение
shell-shortcut-command-palette = Палитра команд
shell-shortcut-switch-session = Переключить сессию
shell-shortcut-new-session = Новая сессия
shell-shortcut-new-session-folder = Новая сессия в папке…
shell-shortcut-toggle-sidebar = Показать или скрыть боковую панель
shell-shortcut-toggle-rail = Показать или скрыть панель активности
shell-shortcut-context-view = Обзор контекста
shell-shortcut-settings = Настройки
shell-shortcut-shortcuts = Горячие клавиши
shell-shortcut-model-picker = Выбор модели
shell-shortcut-cycle-effort = Следующий уровень рассуждений
shell-shortcut-cycle-mode = Следующий режим разрешений
shell-shortcut-stop-turn = Остановить запрос
shell-shortcut-toggle-last-tool = Свернуть или развернуть вывод последнего инструмента
shell-shortcut-next-session = Следующая сессия
shell-shortcut-prev-session = Предыдущая сессия
shell-shortcut-session-slot = Сессия по номеру
shell-shortcut-note-session-slot = Нумерация сверху вниз по боковой панели.
shell-shortcut-zoom-in = Увеличить масштаб
shell-shortcut-zoom-out = Уменьшить масштаб
shell-shortcut-zoom-reset = Сбросить масштаб
shell-shortcut-retry = Повторить последнее сообщение
shell-shortcut-note-retry = Только когда агент не работает и очередь пуста.
shell-shortcut-clear-chat = Очистить чат
shell-shortcut-note-clear-chat = То же, что /clear.
shell-shortcut-find = Поиск в диалоге
shell-shortcut-note-find = Enter: следующее совпадение. Esc: закрыть.
shell-shortcut-jump-message = Перейти к своему сообщению
shell-shortcut-prev-own-message = Предыдущее своё сообщение
shell-shortcut-next-own-message = Следующее своё сообщение
shell-shortcut-transcript-top = В начало диалога
shell-shortcut-transcript-bottom = В конец диалога
shell-shortcut-note-empty-composer = Когда поле ввода пустое.
shell-shortcut-copy-selection = Копировать выделенное
shell-shortcut-copy-last-reply = Копировать последний ответ
shell-shortcut-note-copy-last-reply = Когда поле ввода пустое. В меню выделения: копировать как Markdown.
shell-shortcut-send-steer = Отправить / уточнить запрос
shell-shortcut-recall-history = Листать отправленные сообщения
shell-shortcut-note-recall-history = Когда поле ввода пустое. Down возвращает к черновику. Если в очереди есть сообщения, Up открывает их для правки.
shell-shortcut-undo = Отменить
shell-shortcut-redo = Повторить
shell-shortcut-paste-plain = Вставить без форматирования
shell-shortcut-slash-commands = Команды /
shell-shortcut-mention-files = Упомянуть файлы проекта
shell-shortcut-voice-input = Голосовой ввод
shell-shortcut-note-voice-input = Короткое нажатие переключает запись, удержание пишет пока зажата клавиша.
shell-shortcut-quit = Выйти из Pled Harness

## Модальное окно перехода к сообщению.
shell-jump-placeholder = Перейти к своему сообщению…
shell-jump-no-matches = Подходящих сообщений нет.
shell-jump-attachment = (вложение)

## Панель активности: обзор и карточки.
shell-rail-title = Активность
shell-rail-empty = Здесь появятся план, субагенты, фоновые задачи и изменения, пока агент работает.
shell-rail-card-changes = Изменения
shell-rail-cache-percent = кэш { $pct }%
shell-rail-no-cache = кэша пока нет
shell-rail-card-context = Контекст
shell-rail-card-plan = План
shell-rail-agents-active = { $count } в работе
shell-rail-card-agents = Агенты
shell-rail-more-agents = Загрузить ещё агентов
shell-rail-card-background = Фоновые задачи
# Карточка напарника в панели активности (Devin Fusion).
shell-sidekick-status-asking = спрашивает ведущую модель
shell-sidekick-status-working = работает

## Панель активности: подробности агента, файла, вывода, фоновой задачи и diff.
shell-rail-detail-output = Вывод
shell-rail-kv-status = Статус
shell-rail-kv-model = Модель
shell-rail-kv-effort = Рассуждения
shell-rail-kv-tokens = Токены
shell-rail-tokens-in-out = { $input } вх. · { $output } вых.
shell-rail-kv-duration = Длительность
shell-rail-earlier-items = { $count ->
    [one] Ещё { $count } запись выше
    [few] Ещё { $count } записи выше
    [many] Ещё { $count } записей выше
   *[other] Ещё { $count } записи выше
}
shell-rail-no-transcript-items = Записи диалога ещё не загружены.
shell-rail-agent-stop = Остановить
shell-rail-agent-steer = Уточнить
shell-rail-file-remote-open-off = Файл на { $host }: открытие на этом компьютере отключено.
shell-rail-file-open-folder = Открыть папку
shell-rail-file-open-browser = Открыть в браузере
shell-rail-file-preview = Предпросмотр
shell-rail-file-open-editor = Открыть в редакторе
shell-rail-webview-back = Назад
shell-rail-webview-forward = Вперёд
shell-rail-webview-reload = Обновить
shell-rail-webview-devtools = Инспектор
shell-rail-webview-source = Код
shell-rail-webview-open-browser = Открыть в браузере
shell-rail-webview-loading = Загрузка…
shell-rail-webview-fallback-feature = Интерактивный WebView не включён в эту сборку (пересоберите с --features webview после установки webkit2gtk-4.1). Показан статичный предпросмотр.
shell-rail-webview-fallback-wayland = Интерактивному WebView нужен оконный handle X11/XWayland; нативный Wayland не поддерживает встраивание WebKitGTK. Показан статичный предпросмотр.
shell-rail-file-empty-folder = Папка пуста.
shell-rail-file-not-text = { $name } не текстовый файл.
shell-rail-file-empty-file = Файл пуст.
shell-rail-file-copy = Копировать
shell-rail-file-copy-page = Копировать страницу
shell-rail-file-copied = Скопировано
shell-rail-file-copy-path = Копировать путь
shell-rail-file-path-copied = Путь скопирован
shell-rail-file-reload = Обновить
shell-rail-file-mode-rendered = Просмотр
shell-rail-file-mode-source = Исходник
shell-rail-file-lines = { $count ->
    [one] { $count } строка
    [few] { $count } строки
    [many] { $count } строк
   *[other] { $count } строки
}
shell-rail-output-nav-first = В начало
shell-rail-output-nav-prev = Назад
shell-rail-output-nav-next = Дальше
shell-rail-output-nav-last = В конец
shell-rail-output-copy-page = Копировать страницу
shell-rail-output-empty = Вывода нет.
shell-rail-output-range-loading = { $range } · загрузка…
shell-rail-output-loading = Загрузка вывода…
shell-rail-output-no-page = Страница не загружена.
shell-rail-task-status-running = выполняется
shell-rail-task-status-completed = завершена
shell-rail-task-status-failed = ошибка
shell-rail-task-status-killed = остановлена
shell-rail-kv-progress = Ход выполнения
shell-rail-kv-errors-warnings = Ошибки / предупреждения
shell-rail-task-filter-all = Все
shell-rail-task-filter-problems = Проблемы
shell-rail-task-kill = Завершить
shell-rail-task-ack = Понятно
shell-rail-task-no-output = Вывода нет.
shell-rail-task-exit-code = код выхода { $code }
shell-rail-diff-touched = Изменено
shell-rail-diff-ops = { $count } изм. (+{ $added } -{ $removed })
shell-rail-diff-loading = Diff загружается…
shell-rail-diff-empty = Нет изменений относительно последнего commit.

## Оболочка: действия, папки, встраивание в хост и уведомления горячих клавиш.
shell-rail-steer-placeholder = Уточнить задачу субагенту…
shell-toast-bridge-startup-failed = не удалось запустить bridge
shell-queued-image-attachment = (изображение)
shell-toast-not-a-folder = это не папка
shell-folder-dialog-prompt = Открыть папку
shell-toast-folder-dialog-failed = не удалось открыть диалог выбора папки
shell-remote-link-not-opened = Здесь не открыть
shell-remote-link-on-host = { $target } находится на { $host }
shell-attach-failed = не удалось прикрепить
shell-attach-choose-model = сначала выберите модель
shell-attach-not-connected = Pled Harness не подключён
shell-attach-not-sent = не отправлено
shell-toast-no-own-messages = Здесь пока нет ваших сообщений
shell-toast-retry-wait-turn = Повторить можно, когда агент закончит текущий запрос
shell-toast-retry-queued = Повтор недоступен, пока в очереди есть сообщения
shell-toast-nothing-to-retry = Повторять пока нечего
shell-toast-copied-last-reply = Последний ответ скопирован
shell-toast-no-reply-to-copy = Копировать пока нечего
shell-palette-connect-remote-title = Подключиться к удалённому Pled Harness…
shell-palette-connect-remote-desc = Управлять агентом на другой машине (VPS) в новом окне
shell-toast-cannot-delete-busy-session = Нельзя удалить открытую или работающую сессию
shell-toast-too-many-pinned-projects = Закреплено слишком много проектов: сначала открепите какой-нибудь

## Боковая панель и контекстные меню сессий.
shell-menu-rename-placeholder = Название сессии…
shell-menu-cancel = Отмена
shell-menu-delete-confirm = Удалить
shell-menu-rename = Переименовать
shell-menu-pin = Закрепить
shell-menu-unpin = Открепить
shell-menu-archive = В архив
shell-menu-delete = Удалить…
shell-menu-copy-id = Копировать ID сессии
shell-menu-open-folder = Открыть папку
shell-menu-delete-empty = Удалить пустые сессии
shell-menu-pin-project = Закрепить проект
shell-menu-unpin-project = Открепить проект
shell-menu-spoiler = Скрыть под спойлер
shell-menu-reveal = Раскрыть
shell-menu-spoiler-all = Скрыть все сессии
shell-menu-reveal-all = Раскрыть все сессии
shell-menu-spoiler-count = Под спойлер: { $count }
shell-menu-reveal-count = Раскрыть: { $count }
shell-spoiler-hidden-title = Скрытая сессия
shell-menu-confirm-delete-one = Удалить «{ $title }»? История сессии будет удалена безвозвратно.
shell-menu-confirm-delete-many = { $count ->
    [one] Удалить { $count } сессию? Её история будет удалена безвозвратно.
    [few] Удалить { $count } сессии? Их история будет удалена безвозвратно.
    [many] Удалить { $count } сессий? Их история будет удалена безвозвратно.
   *[other] Удалить { $count } сессии? Их история будет удалена безвозвратно.
}
shell-menu-confirm-delete-empty = { $count ->
    [one] Удалить { $count } пустую сессию? Это нельзя отменить.
    [few] Удалить { $count } пустые сессии? Это нельзя отменить.
    [many] Удалить { $count } пустых сессий? Это нельзя отменить.
   *[other] Удалить { $count } пустые сессии? Это нельзя отменить.
}
shell-menu-archive-count = В архив: { $count }
shell-menu-delete-count = Удалить: { $count }…
shell-sidebar-daemon-version = { $version }
shell-sidebar-daemon-connected = daemon подключён
shell-sidebar-connecting = подключение…
shell-sidebar-reconnecting = переподключение, попытка { $attempt }
shell-sidebar-disconnected = нет связи
shell-sidebar-remote-state = удалённый { $host } · { $state }
shell-sidebar-new-session = Новая сессия
shell-sidebar-find-session = Найти сессию
shell-sidebar-no-sessions = Сессий пока нет
shell-sidebar-group-pinned = Закреплённые
shell-sidebar-needs-you = ждёт вас

## Всплывающие уведомления.
shell-toast-turn-failed-detail = запрос завершился ошибкой: { $detail }
shell-toast-cancel = Отмена
shell-toast-choose-model = Выбрать модель

## Ошибки просмотра вывода daemon, конфигурации и входа.
shell-error-not-connected-daemon = нет подключения к daemon
shell-error-unexpected-reply = неожиданный ответ от daemon
shell-error-unexpected-daemon-reply = неожиданный ответ daemon
shell-toast-tool-details-failed = не удалось загрузить подробности вызова инструмента
shell-toast-signed-in = Вход выполнен
shell-config-save-failed = не удалось сохранить { $key }: { $error }
shell-config-reset-failed = не удалось сбросить { $key }: { $error }
shell-diff-remote-note = worktree находится на { $host }: в удалённом окне diff файлов не показывается

## Ошибки запуска GUI.
shell-gui-display-libraries = GUI не запускается: { $error }; установите недостающие библиотеки

## ссылки pled:// (pled open-url, открытие ссылки системой)
remote-url-not-pled = это не ссылка pled://
# { $kind } — то, что идёт после pled:// в ссылке, в сокращённом виде.
remote-url-unsupported = ссылки pled://{ $kind } здесь не открываются: поддерживаются только ссылки привязки (pled://pair/1/…)
remote-url-bad-pair = ссылка привязки повреждена или обрезана: скопируйте её заново с устройства, где она показана

## Команда `pled` для Terminal (приложение macOS: предложение при первом запуске, а также Настройки › Shell)
shell-cli-title = Запускать Pled из Terminal?
shell-cli-offer = Установите команду pled, чтобы запускать Pled из Terminal. В /usr/local/bin появится ссылка; пароль от Mac спросим один раз.
shell-cli-hint-settings = Позже её можно установить или удалить в Настройки › Shell.
shell-cli-not-now = Не сейчас
shell-cli-install = Установить
shell-cli-working = Ждём ввода пароля…
shell-cli-done = Готово. Откройте новое окно Terminal и введите pled.
shell-cli-cancelled = Окно ввода пароля закрыто, ничего не изменилось. Команду можно установить только для вашей учётной записи: пароль для этого не нужен.
# { $error } — сообщение шага, который не удался.
shell-cli-failed = Не удалось установить команду: { $error }
shell-cli-install-user = Только для моей учётной записи
# { $path } — новая ссылка в домашней папке.
shell-cli-user-done = Установлено в { $path }. Если Terminal не находит pled, добавьте эту строку в ~/.zshrc и откройте новое окно:
shell-cli-copy-line = Скопировать строку
shell-cli-ok = ОК

## Уведомления голосового ввода
shell-voice-start-failed = Не удалось запустить голосовой ввод
shell-voice-mic-failed = Не удалось открыть микрофон
shell-voice-error = Ошибка голосового ввода
shell-voice-too-short = Запись слишком короткая
shell-voice-empty = Речь не распознана

## Горячие клавиши и импорт файла настройки
shell-shortcut-send-now = Отправить сейчас (на следующем шаге; дважды — прервать и выполнить)
shell-setup-import-dialog-title = Выберите файл настройки Pled (.toml)
shell-setup-import-remote = Файлы настройки можно импортировать только локально
shell-setup-import-not-setup = Этот файл не является файлом настройки Pled
shell-setup-import-failed = Не удалось прочитать файл настройки
shell-setup-import-applied = Настройка применена (пунктов: { $count })
shell-setup-import-partial = Настройка применена: успешно { $applied }, ошибок { $failed }
shell-setup-passphrase-title = Зашифрованный файл настройки
shell-setup-passphrase-desc = Введите парольную фразу, чтобы расшифровать и применить этот файл.
shell-setup-passphrase-placeholder = Парольная фраза
shell-setup-passphrase-apply = Расшифровать и применить

## Анонимные баг-репорты и обратная связь
shell-report-bug-title = Сообщить о баге
shell-report-bug-subtitle = Отправляется анонимно. Промпты, файлы, пути и секреты из сессии никогда не уходят.
shell-report-feedback-title = Отправить отзыв
shell-report-feedback-subtitle = Анонимно поделитесь идеей или улучшением.
shell-report-category-label = Категория
shell-report-title-label = Заголовок
shell-report-title-placeholder = Коротко о проблеме
shell-report-desc-label = Описание
shell-report-desc-placeholder = Что произошло и как воспроизвести
shell-report-msg-label = Предложение
shell-report-msg-placeholder = Что стоит добавить или улучшить?
shell-report-include-diag = Прикрепить анонимную диагностику (тулы, ОС, очищенные логи)
shell-report-privacy-pending = Проверяем отсутствие утечек…
shell-report-privacy-passed = Проверка приватности пройдена ({ $bytes } Б, строк лога: { $kept }, отброшено: { $dropped })
shell-report-privacy-blocked = Проверка приватности заблокировала отправку: { $reason }
shell-report-preview-show = Посмотреть точный JSON отправки
shell-report-preview-hide = Скрыть JSON отправки
shell-report-preview-empty = Предпросмотр пока недоступен.
shell-report-feedback-note = Уйдут только текст, категория, версия приложения и ОС. Перед отправкой всё проверяется локально.
shell-report-submit = Отправить анонимно
shell-report-submitting = Отправка…
shell-report-submitted = Анонимный отчёт #{ $id } отправлен
shell-report-remote-unsupported = Отправлять отчёты можно только с локального компьютера
shell-report-daemon-unavailable = Локальный демон не подключён
shell-report-cat-general = Общее
shell-report-cat-crash = Сбой
shell-report-cat-ui = Интерфейс
shell-report-cat-tools = Тулы
shell-report-cat-provider = Провайдер
shell-report-cat-remote = Удалённое управление
shell-report-cat-performance = Скорость
shell-report-cat-other = Другое
shell-report-fb-cat-feature = Новая функция
shell-report-fb-cat-improvement = Улучшение
shell-report-fb-cat-ux = Интерфейс (UX)
shell-report-fb-cat-performance = Скорость
shell-report-fb-cat-other = Другое

## Экран использования и квот
usage-balance-available = Доступно { $amount }
usage-balance-label = Баланс
usage-balance-total = Всего { $amount }
usage-balance-used = Израсходовано { $amount }
usage-col-cache = Кэш Ч/З
usage-col-cost = Стоимость
usage-col-input = Вход
usage-col-model = Модель
usage-col-output = Выход
usage-col-project = Проект
usage-col-provider = Провайдер
usage-col-requests = Запр.
usage-col-sessions = Сессии
usage-col-tokens = Токены
usage-daily-scale-cost = Расход по дням · пик { $max }
usage-daily-scale-tokens = Токены по дням · пик { $max }
usage-daily-tooltip-tokens = { $tokens } токенов · запросов: { $requests }
usage-empty-hint = За этот период данные об использовании ещё не записаны.
usage-empty-loading-hint = Загрузка локальной статистики расходов и текущих квот провайдеров.
usage-empty-title = Нет данных об использовании
usage-period-30d = 30 д
usage-period-7d = 7 д
usage-period-all = Всё
usage-period-today = Сегодня
usage-quota-used-left = израсходовано { $used }% · осталось { $left }%
usage-quotas-empty = Данные о квотах, балансах и кредитах сброса пока не получены.
usage-reset-available = доступно: { $count }
usage-reset-confirm = Подтвердить сброс
usage-reset-credits-label = Кредиты сброса
usage-reset-now = сброс сейчас
usage-reset-redeem = Сбросить лимит
usage-reset-redeeming = Сброс…
usage-resets-in = сброс через { $left }
usage-section-by-model = По моделям
usage-section-by-project = По проектам
usage-section-by-provider = По провайдерам
usage-section-daily = Динамика по дням
usage-section-quotas = Текущие квоты и балансы
usage-status-loading = Загрузка…
usage-summary-cache = Попадания в кэш
usage-summary-cache-detail = чтение { $read } · запись { $write }
usage-summary-cost = Локальные расходы
usage-summary-cost-note = Оценка по тарифицированным запросам
usage-summary-requests = Запросы
usage-summary-requests-note = Записано в локальной базе SQLite
usage-summary-tokens = Всего токенов
usage-summary-tokens-detail = вх { $input } · вых { $output } · рассужд { $reasoning }
usage-title = Использование и квоты
usage-unpriced-count = запросов без тарифа: { $count }
usage-updated-ago = обновлено { $ago }
usage-cost-about-api = ~{ $cost } по API
usage-cost-about-api-compact = ~{ $cost } по API
usage-summary-api-note = Оценка по тарифам API
usage-summary-api-mixed-note = { $billed } списано · ~{ $api } по API
usage-summary-api-with-unpriced = Оценка по API · без цены: { $count }
usage-summary-cache-saved = ~{ $saved } экон. · { $read } / { $write }
usage-section-activity = Активность
usage-activity-subtitle = { $tokens } токенов · последние { $weeks } нед.
usage-stat-current-streak = Текущая серия
usage-stat-longest-streak = Лучшая серия
usage-stat-active-days = Активных дней
usage-stat-peak-day = Пиковый день
usage-stat-daily-avg = В среднем в день
usage-stat-streak-days = { $days } дн.
usage-stat-active-ratio = { $active } / { $total }
usage-stat-avg-tokens = { $tokens } / дн.
usage-heatmap-less = Меньше
usage-heatmap-more = Больше
usage-heatmap-weekday-mon = Пн
usage-heatmap-weekday-wed = Ср
usage-heatmap-weekday-fri = Пт
usage-heatmap-tooltip-empty = Нет активности
usage-trend-tokens = Токены
usage-trend-cost = Стоимость
usage-token-mix-title = Состав токенов
usage-token-mix-input = Вход
usage-token-mix-cache-read = Чтение кэша
usage-token-mix-cache-write = Запись кэша
usage-token-mix-output = Выход
usage-token-mix-reasoning = Рассуждения

## Панель предпросмотра, поиск и история агента
shell-rail-file-doc-preview = Предпросмотр
shell-rail-file-open-viewer = Открыть в программе
shell-rail-file-doc-empty = Не удалось извлечь текст для предпросмотра из { $name }.
shell-rail-find-prev = Предыдущее совпадение
shell-rail-find-next = Следующее совпадение
shell-rail-find-close = Закрыть поиск
shell-rail-find-placeholder = Поиск в панели…
shell-rail-agent-load-older = Загрузить ранние
shell-rail-agent-loading-older = Загрузка…

## Уведомления, заголовок окна, меню сессий и боковая панель
shell-notify-turn-finished-title = Готово: { $session }
shell-notify-turn-finished-body = Агент завершил ход.
shell-notify-needs-attention-title = Требуется внимание: { $session }
shell-notify-needs-attention-body = Агент ждёт вашего ответа.
shell-notify-turn-failed-title = Ошибка: { $session }
shell-notify-turn-failed-body = Ход завершился с ошибкой.
shell-window-title-live = { $session } — { $product }
shell-window-title-live-remote = { $name } (удалённый) · { $session } — { $product }
shell-menu-clone = Клонировать
shell-menu-open-in-new-window = Открыть в новом окне
shell-sidebar-branched-from = Ответвлено от «{ $parent }»
shell-sidebar-cloned-from = Клонировано из «{ $parent }»
shell-sidebar-usage = Использование
shell-copy-copied = Скопировано в буфер обмена.
shell-palette-prompt-history = Поиск по истории запросов
