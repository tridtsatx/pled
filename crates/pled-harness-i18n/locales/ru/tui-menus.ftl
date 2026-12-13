## Меню TUI, экран настроек, панели выбора, поиск, поиск по истории и оверлеи.
## Ключи начинаются с `tui-`.

## Относительное время и размеры

tui-age-just-now = только что
tui-age-minutes = { $count } мин назад
tui-age-hours = { $count } ч назад
tui-age-days = { $count } дн назад
tui-duration-ago = { $duration } назад

tui-size-b = { $count } Б
tui-size-kb = { $value } КБ

## Оверлеи и индикатор прокрутки диалога

tui-overlay-title-loading = { $title }: загрузка…
tui-overlay-title-offline = { $title }: локальная копия
tui-rail-overlay-title = План и агенты
tui-rail-overlay-hint = esc закрыть

tui-dialog-more-below = { $count ->
    [one] ↓ ниже ещё { $count } строка
    [few] ↓ ниже ещё { $count } строки
    [many] ↓ ниже ещё { $count } строк
   *[other] ↓ ниже ещё { $count } строки
}

tui-popup-queued = в очереди #{ $index }

## Панели выбора (уровень рассуждений, режим, тема, вопрос)

tui-picker-effort-title = Уровень рассуждений
tui-picker-effort-faster = Быстрее
tui-picker-effort-smarter = Умнее
tui-picker-effort-desc-low = low: быстрее всего, минимум рассуждений
tui-picker-effort-desc-medium = medium: баланс скорости и глубины рассуждений
tui-picker-effort-desc-high = high: глубокие рассуждения для сложных задач
tui-picker-effort-desc-xhigh = xhigh: ещё больше рассуждений; передаётся как `high`, если провайдер не задал другое соответствие
tui-picker-effort-desc-max = max: максимум рассуждений, медленно и дорого
tui-picker-effort-unsupported = текущая модель не поддерживает

tui-picker-mode-title = Режим
tui-picker-mode-safer = Строже
tui-picker-mode-freer = Свободнее
tui-picker-mode-desc-build = спрашивать перед правками и командами
tui-picker-mode-desc-auto = правки в проекте без вопросов, команды с подтверждением
tui-picker-mode-desc-plan = только чтение, планирование
tui-picker-mode-desc-bypass = проверки разрешений отключены

tui-picker-hint = { $arrows } выбрать{ $sep }enter подтвердить{ $sep }esc отмена

tui-theme-picker-title-select = Цветовая тема
tui-theme-picker-title-base = Базовая тема
tui-theme-picker-tag-builtin-light = встроенная · светлая
tui-theme-picker-tag-builtin = встроенная
tui-theme-picker-tag-user = своя
tui-theme-picker-tag-light = светлая
tui-theme-picker-create = Создать новую{ $ellipsis }
tui-theme-picker-hint = { $arrows } выбрать{ $sep }enter подтвердить{ $sep }esc отмена

tui-question-recommended = рекомендуется
tui-question-type-something = { $num }. Свой вариант.
tui-question-placeholder = введите ответ
tui-question-hint-typing = введите ответ{ $sep }enter отправить{ $sep }esc назад
tui-question-hint-select = { $arrows } выбор
tui-question-hint-pick = 1-{ $max } вариант
tui-question-hint-toggle = space отметить
tui-question-hint-question = { $side } вопрос
tui-question-hint-type = t свой ответ
tui-question-hint-dismiss = esc пропустить

## Поиск и поиск по истории

tui-search-title = Поиск
tui-search-no-matches = нет совпадений
tui-search-results = { $count ->
    [one] { $count } результат
    [few] { $count } результата
    [many] { $count } результатов
   *[other] { $count } результата
}
tui-search-chip-all = все
tui-search-current = текущая
tui-search-hint = { $arrows } выбор   enter открыть   tab раздел   ctrl+u очистить   esc закрыть

tui-search-cat-command = команда
tui-search-cat-commands = команды
tui-search-cat-setting = настройка
tui-search-cat-settings = настройки
tui-search-cat-theme = тема
tui-search-cat-themes = темы
tui-search-cat-model = модель
tui-search-cat-models = модели
tui-search-cat-session = сессия
tui-search-cat-sessions = сессии
tui-search-cat-file = файл
tui-search-cat-files = файлы
tui-search-cat-key = клавиша
tui-search-cat-keys = клавиши
tui-search-cat-menu = меню

tui-search-cmd-insert = enter вставит /{ $name } в поле ввода { $args }
tui-search-cmd-run = enter запустит · { $help }
tui-search-theme-apply = enter применит тему
tui-search-model-detail = контекст { $ctx } · enter выберет эту модель для сессии
tui-search-session-detail = { $place } · enter откроет сессию
tui-search-session-message-detail = { $path } · найдено в сообщениях · enter откроет сессию
tui-search-file-detail = enter вставит @{ $path } в поле ввода
tui-search-key-detail = область { $scope } · enter откроет в меню «Клавиши»
tui-search-menu-detail = enter откроет «{ $title }»

tui-history-title = История
tui-history-no-matches = нет совпадений
tui-history-empty = история пока пуста
tui-history-kind-prompt = prompt
tui-history-kind-prompts = prompts
tui-history-detail = { $count ->
    [one] enter вставит в поле ввода
    [few] { $count } строки · enter вставит в поле ввода
    [many] { $count } строк · enter вставит в поле ввода
   *[other] { $count } строки · enter вставит в поле ввода
}
tui-history-hint = { $arrows } выбор   enter вставить   tab тип   ctrl+u очистить   esc закрыть
tui-history-hint-with-key = { $arrows } выбор   enter вставить   tab тип   { $key } раньше   ctrl+u очистить   esc закрыть

## Экран настроек

tui-settings-title = Настройки
tui-settings-no-match-hint = ничего не найдено: backspace изменить поиск, esc сбросить
tui-settings-hint-editing = enter сохранить   esc отмена   ctrl+u очистить
tui-settings-hint-searching = enter изменить   { $vertical } выбор   { $horizontal } вкладки   tab группы   esc сбросить поиск
tui-settings-hint-normal = enter/space изменить   { $horizontal } вкладки   tab группы   печатайте для поиска   esc закрыть
tui-settings-match-none = нет совпадений
tui-settings-match-count = { $count ->
    [one] { $count } совпадение
    [few] { $count } совпадения
    [many] { $count } совпадений
   *[other] { $count } совпадения
}
tui-settings-row-default = (по умолчанию: { $value })
tui-settings-unset = не задано
tui-settings-kind-bool = вкл или выкл
tui-settings-kind-integer = целое число от { $min } до { $max }
tui-settings-kind-float = число от { $min } до { $max }
tui-settings-kind-string = текст
tui-settings-kind-enum = одно из: { $options }
tui-settings-kind-action = enter откроет { $command }
tui-settings-footer-default = по умолчанию: { $value }
tui-settings-footer-key = ключ конфига: { $key }
tui-settings-apply-next-turn = применится со следующего запроса
tui-settings-apply-restart = применится после перезапуска daemon
tui-settings-apply-restart-client = применится после перезапуска Pled Harness
tui-settings-origin-env = задано через env

## Общие элементы меню, заголовки и поля карточки подробностей

tui-key-unbound = не назначено

tui-menu-title-root = Меню
tui-menu-title-plugins = Плагины
tui-menu-title-keys = Клавиши
tui-menu-title-files = Файлы
tui-menu-title-sessions = Сессии
tui-menu-title-import = Импорт
tui-menu-title-help = Справка
tui-menu-title-background = Фоновые задачи
tui-menu-title-git-branches = Ветки
tui-menu-title-skills = Skills

tui-menu-status-loading = загрузка
tui-menu-status-loading-more = загружаем ещё
tui-menu-status-offline-copy = локальная копия
tui-menu-empty-loading = загрузка…

tui-menu-esc-back = esc назад
tui-menu-enter-import = enter импорт
tui-menu-enter-output = enter вывод
tui-menu-enter-diff = enter diff
tui-menu-filter-count = { $shown } из { $total }
tui-menu-capture-prompt = Нажмите клавишу для
tui-menu-capture-cancel = esc: отмена
tui-menu-hint-edit = enter подтвердить{ $sep }esc отмена
tui-menu-hint-capture = нажмите клавишу{ $sep }esc отмена

tui-menu-field-args = аргументы
tui-menu-field-author = автор
tui-menu-field-binding = клавиша
tui-menu-field-branch = ветка
tui-menu-field-capabilities = возможности
tui-menu-field-category = категория
tui-menu-field-command = команда
tui-menu-field-contents = содержимое
tui-menu-field-current = текущее
tui-menu-field-cwd = папка
tui-menu-field-date = дата
tui-menu-field-default = по умолчанию
tui-menu-field-description = описание
tui-menu-field-diff = diff
tui-menu-field-duration = длительность
tui-menu-field-error = ошибка
tui-menu-field-exit-code = код выхода
tui-menu-field-first-prompt = первый prompt
tui-menu-field-from = откуда
tui-menu-field-id = ID
tui-menu-field-installed = установлен
tui-menu-field-key = ключ
tui-menu-field-kind = тип
tui-menu-field-last-touch = последнее обращение
tui-menu-field-log = лог
tui-menu-field-marketplace = маркетплейс
tui-menu-field-match = совпадение
tui-menu-field-mode = режим
tui-menu-field-model = модель
tui-menu-field-ops = операции
tui-menu-field-output = вывод
tui-menu-field-path = путь
tui-menu-field-progress = прогресс
tui-menu-field-prompts = prompts
tui-menu-field-scope = область
tui-menu-field-source = источник
tui-menu-field-status = статус
tui-menu-field-target = куда
tui-menu-field-tip = последний commit
tui-menu-field-touches = обращений
tui-menu-field-transport = транспорт
tui-menu-field-url = URL
tui-menu-field-version = версия
tui-menu-field-where = где

## Главное меню (корень)

tui-menu-root-settings = Настройки
tui-menu-root-settings-hint = открывает экран настроек
tui-menu-root-plugins = Плагины
tui-menu-root-skills = Skills
tui-menu-root-keys = Клавиши
tui-menu-root-theme = Тема
tui-menu-root-theme-hint = открывает выбор темы
tui-menu-root-model = Модель
tui-menu-root-model-hint = открывает выбор модели
tui-menu-root-sessions = Сессии
tui-menu-root-files = Файлы
tui-menu-root-background = Фоновые задачи
tui-menu-root-import = Импорт
tui-menu-root-help = Справка

tui-menu-root-settings-summary = { $total ->
    [one] { $total } параметр
    [few] { $total } параметра
    [many] { $total } параметров
   *[other] { $total } параметра
}
tui-menu-root-settings-summary-changed = { $total ->
    [one] { $total } параметр
    [few] { $total } параметра
    [many] { $total } параметров
   *[other] { $total } параметра
} · изменено { $changed }
tui-menu-root-plugins-installed = установлено { $count }
tui-menu-root-plugins-available = установлено { $installed } · доступно { $available }
tui-menu-root-mcp-failed = { $total } · с ошибкой { $failed }
tui-menu-root-skills-summary = { $count ->
    [one] { $count } папка skill
    [few] { $count } папки skill
    [many] { $count } папок skill
   *[other] { $count } папки skill
}
tui-menu-root-keys-summary = изменено { $count }
tui-menu-root-sessions-summary = сохранено { $count }
tui-menu-root-files-summary = { $count ->
    [one] { $count } файл
    [few] { $count } файла
    [many] { $count } файлов
   *[other] { $count } файла
}
tui-menu-root-files-summary-diff = { $count ->
    [one] { $count } файл
    [few] { $count } файла
    [many] { $count } файлов
   *[other] { $count } файла
} · +{ $added } −{ $removed }
tui-menu-root-background-summary = { $count } в работе
tui-menu-root-git-summary = commits: { $count }
tui-menu-root-git-summary-branch = commits: { $count } · { $branch }

## Меню фоновых задач

tui-menu-background-action-kill = завершить
tui-menu-background-empty = фоновых задач нет
tui-menu-background-empty-hint = здесь появятся задачи, которые агент запускает в фоне
tui-menu-background-status-running = выполняется
tui-menu-background-status-done = готово
tui-menu-background-status-failed = ошибка
tui-menu-background-status-killed = остановлена
tui-menu-background-err = { $count } ош.
tui-menu-background-exit = код { $code }
tui-menu-background-log-counts = предупреждений: { $warnings } · ошибок: { $errors }
tui-menu-background-no-output = (вывода нет)
tui-menu-background-tail-cut = … вывод обрезан, показаны последние { $kb } КБ
tui-menu-background-more-above = … выше ещё { $count ->
    [one] { $count } строка
    [few] { $count } строки
    [many] { $count } строк
   *[other] { $count } строки
}
tui-menu-background-unreadable = (не удалось прочитать вывод)
tui-menu-background-loading-output = загрузка вывода…

## Меню файлов

tui-menu-files-action-editor = редактор
tui-menu-files-empty = агент ещё не трогал файлы
tui-menu-files-empty-hint = здесь появятся файлы, которые агент читает или меняет
tui-menu-files-status-new = новый
tui-menu-files-status-deleted = удалён
tui-menu-files-status-renamed = переименован
tui-menu-files-status-modified = изменён
tui-menu-files-status-touched = затронут
tui-menu-files-op-read = чтение
tui-menu-files-op-write = запись
tui-menu-files-op-edit = правка
tui-menu-files-op-search = поиск
tui-menu-files-preview-empty = (пустой файл)
tui-menu-files-preview-truncated = … обрезано
tui-menu-files-preview-unavailable = нет предпросмотра: изображение, двоичный или нечитаемый файл
tui-menu-files-preview-loading = загрузка предпросмотра…

## Меню Git и веток

tui-menu-git-action-branches = ветки
tui-menu-git-stat-unavailable = статистика недоступна: { $error }
tui-menu-git-stat-none = файлы не менялись
tui-menu-git-stat-loading = загрузка статистики…
tui-menu-git-empty-filtered = нет совпадений
tui-menu-git-empty-filtered-hint = фильтр скрывает все загруженные commits
tui-menu-git-not-repo = не git-репозиторий
tui-menu-git-not-repo-hint = рабочая папка сессии не git-репозиторий
tui-menu-git-missing = git не установлен
tui-menu-git-missing-hint = не удалось запустить git
tui-menu-git-loading-hint = загружаем первую страницу истории
tui-menu-git-empty = commits пока нет
tui-menu-git-empty-hint = история появится после первого commit

tui-menu-branches-empty = в загруженной истории нет веток
tui-menu-branches-empty-hint = ветки и метки origin/… появятся, когда загрузятся commits с ними
tui-menu-branches-empty-filtered = нет совпадений
tui-menu-branches-empty-filtered-hint = фильтр скрывает все ветки
tui-menu-branches-local = локальная
tui-menu-branches-remote = удалённая
tui-menu-branches-readonly = только просмотр: переключать ветки в этой версии нельзя

## Меню справки

tui-menu-help-desc-plugins = установленные плагины и маркетплейс
tui-menu-help-desc-mcp = MCP-серверы, prompts и логи
tui-menu-help-desc-keys = действия, которым можно переназначить клавиши
tui-menu-help-desc-files = файлы, с которыми агент работал в этом запросе
tui-menu-help-desc-sessions = сохранённые сессии, к которым можно вернуться
tui-menu-help-desc-import = импорт MCP-серверов и skills
tui-menu-help-desc-background = запущенные фоновые задачи
tui-menu-help-desc-git = последние commits
tui-menu-help-desc-skills = папки skills из плагинов
tui-menu-help-desc-remote = Remote: привязка устройства, статус relay и привязанные устройства

tui-menu-help-empty = ничего не найдено
tui-menu-help-empty-hint = поиск идёт по командам, меню, настройкам и клавишам
tui-menu-help-kind-command = команда
tui-menu-help-kind-menu = меню
tui-menu-help-prefix-menu = меню
tui-menu-help-prefix-set = настр.
tui-menu-help-prefix-key = клав.
tui-menu-help-section-commands = Команды
tui-menu-help-section-menus = Меню
tui-menu-help-section-settings = Настройки
tui-menu-help-section-keys = Клавиши

## Меню импорта

tui-menu-import-empty = импортировать нечего
tui-menu-import-empty-hint = в конфигах поддерживаемых агентов нет MCP-серверов и skills
tui-menu-import-no-config = нет конфига
tui-menu-import-nothing-selected = ничего не выбрано: space отмечает строку, a отмечает группу
tui-menu-import-toast-ok = импортировано: { $servers ->
    [one] { $servers } сервер
    [few] { $servers } сервера
    [many] { $servers } серверов
   *[other] { $servers } сервера
}, skills: { $skills }
tui-menu-import-toast-err = импортировано: { $servers ->
    [one] { $servers } сервер
    [few] { $servers } сервера
    [many] { $servers } серверов
   *[other] { $servers } сервера
}, skills: { $skills } · ошибок: { $failed }
tui-menu-import-warn-same = уже импортировано
tui-menu-import-warn-conflict = уже есть
tui-menu-import-target-mcp = [mcp.servers] в { $path }
tui-menu-import-status-new = новый, в Pled Harness его ещё нет
tui-menu-import-status-same = такая же запись уже настроена: импорт перезапишет её без изменений
tui-menu-import-status-conflict = отличается от настроенной записи: импорт её перезапишет
tui-menu-import-kind-mcp = MCP-сервер
tui-menu-import-kind-skill = skill
tui-menu-import-status-empty = импортировать нечего
tui-menu-import-status-selected = выбрано { $marked } из { $total }
tui-menu-import-status-unreadable = { $count ->
    [one] { $count } файл не читается
    [few] { $count } файла не читаются
    [many] { $count } файлов не читаются
   *[other] { $count } файла не читаются
}
tui-menu-import-action-mark = отметить
tui-menu-import-action-group = группа

## Меню клавиш

tui-menu-keys-scope-global = глобальные
tui-keymap-invalid-binding = некорректная клавиша для «{ $action }»: «{ $binding }» ({ $error })
tui-keymap-unknown-action = неизвестное действие: «{ $action }»
tui-menu-keys-scope-prompt = поле ввода
tui-menu-keys-scope-menu = меню
tui-menu-keys-scope-rail = боковая панель
tui-menu-keys-scope-panel = панель
tui-menu-keys-scope-picker = выбор

tui-menu-keys-action-reset = сбросить
tui-menu-keys-empty = подходящих клавиш нет
tui-menu-keys-empty-hint = сбросьте фильтр, чтобы увидеть все действия
tui-menu-keys-custom = изменено { $count }
tui-menu-keys-claim-fallback = { $sign } { $binding } { $reason }; { $fallback } по-прежнему работает
tui-menu-keys-claim-no-fallback = { $sign } { $binding } { $reason }; запасной клавиши нет
tui-menu-keys-capture-invalid = эту клавишу назначить нельзя: нажмите другую, esc отмена
tui-menu-keys-capture-conflict = { $binding } уже занята действием { $owner }: нажмите ещё раз, чтобы забрать её, esc отмена
tui-menu-keys-capture-bound = { $binding } назначена на { $action }
tui-menu-keys-none = нет

tui-menu-keys-claim-alt-arrows = терминал может перехватывать её для перехода по словам или между панелями
tui-menu-keys-claim-sigint = прерывает текущий процесс (SIGINT)
tui-menu-keys-claim-copy-paste = в большинстве терминалов это копирование и вставка
tui-menu-keys-claim-tabs-windows = управляет вкладками и окнами терминала
tui-menu-keys-claim-ctrl-tab = переключает вкладки терминала
tui-menu-keys-claim-fullscreen = переключает полноэкранный режим терминала
tui-menu-keys-claim-super = обычно её перехватывает ОС

## Меню MCP

tui-menu-mcp-action-restart = перезапустить
tui-menu-mcp-action-log = лог
tui-menu-mcp-loading-hint = загружаем список серверов
tui-menu-mcp-empty = MCP-серверов нет
tui-menu-mcp-empty-hint = добавьте mcp.servers в конфиг или найдите их через /import
tui-menu-mcp-status-ready = готов
tui-menu-mcp-status-failed = ошибка
tui-menu-mcp-status-disabled = отключён
tui-menu-mcp-status-starting = запускается
tui-menu-mcp-status-stopped = остановлен
tui-menu-mcp-ready-tail = инстр.: { $tools } · рес.: { $resources } · prompts: { $prompts }
tui-menu-mcp-failed-reason = ошибка: { $reason }
tui-menu-mcp-source-plugin = плагин { $plugin }
tui-menu-mcp-source-external = внешний
tui-menu-mcp-capabilities = инструменты: { $tools } · ресурсы: { $resources } · prompts: { $prompts }
tui-menu-mcp-reenable = enter снова включит сервер
tui-menu-mcp-error-cut = … ошибка обрезана: показано { $shown } из { $total } байт (l открывает лог)
tui-menu-mcp-log-not-found = лог daemon не найден: { $path }
tui-menu-mcp-log-unreadable = не удалось прочитать лог daemon
tui-menu-mcp-log-cut = … старые строки обрезаны, показаны последние { $count }
tui-menu-mcp-log-empty = в логе daemon нет строк для «{ $name }»
tui-menu-mcp-log-debug-hint = stderr сервера пишется в лог на уровне debug (PLED_LOG=debug)

## Меню плагинов

tui-menu-plugins-tab-installed = Установленные
tui-menu-plugins-tab-discover = Каталог
tui-menu-plugins-action-uninstall = удалить
tui-menu-plugins-empty-installed = плагинов не установлено
tui-menu-plugins-empty-installed-hint = tab «Каталог»: посмотреть маркетплейс
tui-menu-plugins-no-marketplace = маркетплейс не настроен
tui-menu-plugins-no-marketplace-hint = /plugins owner/repo, чтобы открыть маркетплейс
tui-menu-plugins-marketplace-empty = в этом маркетплейсе нет плагинов
tui-menu-plugins-marketplace-empty-hint = попробуйте другой источник: /plugins owner/repo
tui-menu-plugins-no-matches = ничего не найдено
tui-menu-plugins-no-matches-hint = backspace сбрасывает фильтр
tui-menu-plugins-tools = инстр.: { $count }
tui-menu-plugins-commands = команд: { $count }
tui-menu-plugins-skills = skills: { $count }
tui-menu-plugins-source-local = локальный (папка плагинов)
tui-menu-plugins-unsupported = ! { $items }: объявлено, но не применено
tui-menu-plugins-update = обновить
tui-menu-plugins-installed-ver = установлен { $version }
tui-menu-plugins-status-installed = установлен
tui-menu-plugins-update-available = есть обновление
tui-menu-plugins-enter-install = enter: установить

## Меню сессий и skills

tui-menu-sessions-name-too-long = название сессии не длиннее { $max } символов
tui-menu-sessions-group-today = сегодня
tui-menu-sessions-group-week = на этой неделе
tui-menu-sessions-group-earlier = раньше
tui-menu-sessions-tab-project = этот проект
tui-menu-sessions-tab-all = все
tui-menu-sessions-in-messages = в сообщениях
tui-menu-sessions-search-error = поиск по сообщениям: { $reason }
tui-menu-sessions-loading-hint = загружаем список сессий
tui-menu-sessions-empty-filtered = подходящих сессий нет
tui-menu-sessions-empty-filtered-hint = backspace сбрасывает фильтр
tui-menu-sessions-empty-project = в этом проекте сессий нет
tui-menu-sessions-empty-project-hint = tab покажет все проекты
tui-menu-sessions-empty = сессий пока нет
tui-menu-sessions-empty-hint = это первая
tui-menu-sessions-action-rename = переименовать
tui-menu-sessions-action-delete = удалить
tui-menu-sessions-confirm-delete = { $key } ещё раз: удалить «{ $title }» вместе с историей безвозвратно
tui-menu-sessions-more = более старые сессии
tui-menu-sessions-more-hint = enter загрузит ещё { $count }

tui-menu-skills-dirs = { $count ->
    [one] { $count } папка skill
    [few] { $count } папки skill
    [many] { $count } папок skill
   *[other] { $count } папки skill
}
tui-menu-skills-empty = skills не установлены
tui-menu-skills-empty-hint = skills ставятся вместе с плагинами: /plugins откроет маркетплейс
tui-menu-skills-unavailable = в этой сессии нет доступных skills
tui-menu-skills-unavailable-hint = проверьте настройки skills и каталог .pled/skills в проекте

## Меню Remote

tui-menu-title-remote = Remote
tui-menu-root-remote = Remote
tui-menu-remote-status = { $link } · устройств: { $devices }
tui-menu-remote-status-unloaded = ждём daemon…
tui-menu-remote-link-off = выключен
tui-menu-remote-link-connecting = подключение к relay
tui-menu-remote-link-connected = подключено к relay
tui-menu-remote-link-retrying = relay недоступен, пробуем снова
tui-menu-remote-action-pair = привязать устройство
tui-menu-remote-offer-title = Код привязки
tui-menu-remote-offer-hint = отсканируйте его в приложении Pled Harness или вставьте в `pled --remote` на другой машине
tui-menu-remote-offer-wait = ждём устройство… esc отменит код
tui-menu-remote-devices = Привязанные устройства
tui-menu-remote-devices-empty = привязанных устройств нет
tui-menu-remote-device-connected = сейчас в сети
tui-menu-remote-device-seen = в последний раз в сети: { $ago }
tui-menu-remote-device-revoke = отозвать
tui-menu-remote-confirm-revoke = enter ещё раз: отозвать «{ $name }»
tui-menu-remote-enable = Remote выключен: enter включит
tui-menu-remote-enable-failed = не удалось включить Remote: { $error }
tui-menu-remote-host-hint = Remote этого daemon; `pled --remote` на другой машине позволяет привязаться к нему
