## Лента GUI: сообщения, карточки инструментов, markdown, diff. Ключи начинаются с `transcript-`.

## Ячейки ленты и запросы
transcript-turn = Запрос { $number }
transcript-turn-age = Запрос { $number } · { $age }
transcript-notice-hide-details = Скрыть подробности
transcript-notice-show-details = Показать подробности
transcript-notice-choose-model = Выбрать модель
transcript-history-loading = Загрузка предыдущих сообщений…
transcript-history-load = Загрузить предыдущие сообщения
transcript-new-output = Новые сообщения
transcript-find-placeholder = Поиск по диалогу…
transcript-find-no-match = нет совпадений

## Относительное время и компактные длительности
transcript-time-just-now = только что
transcript-time-seconds-ago = { $count } с назад
transcript-time-minutes-ago = { $count } мин назад
transcript-time-hours-ago = { $count } ч назад
transcript-time-days-ago = { $count } дн назад

transcript-duration-under-ms = <1 мс
transcript-duration-ms = { $ms } мс
transcript-duration-s = { $secs } с
transcript-duration-s-frac = { $whole }.{ $frac } с
transcript-duration-m = { $mins } мин
transcript-duration-m-s = { $mins } мин { $secs } с
transcript-duration-h = { $hours } ч
transcript-duration-h-m = { $hours } ч { $mins } мин

## Индикаторы рассуждений и работы
transcript-phase-thinking = Рассуждает…
transcript-phase-responding = Отвечает…
transcript-thinking-live = Рассуждает
transcript-thinking-thought-for = Рассуждал { $duration }
transcript-thinking-thought = Рассуждения
transcript-working-tokens = ↓ { $tokens } tokens
transcript-working-effort = рассуждения: { $effort }
transcript-working-waiting-approval = Ждёт разрешения
transcript-working-waiting-task = Ждёт фоновую задачу: { $label }
transcript-working-waiting-tasks = Ждёт фоновые задачи: { $count }

## Субагенты и вопросы
transcript-agent-to-subagent = Субагенту { $name }
transcript-agent-question = Вопрос от субагента { $name }
transcript-agent-replied = Ответ: { $text }
transcript-agent-unanswered = Без ответа
transcript-agent-delivery-failed = Не доставлено
transcript-agent-cancelled = Отменено
transcript-question-dismissed = Пропущено
transcript-question-answered = Ответ получен
transcript-question-waiting = ждём ответа…

## Строки инструментов и группы обзора
transcript-tool-title-read = Чтение
transcript-tool-title-search = Поиск
transcript-tool-title-symbols = Символы
transcript-tool-title-list = Список
transcript-tool-title-create = Создание
transcript-tool-title-edit = Правка
transcript-tool-title-web-search = Поиск в интернете
transcript-tool-title-web-fetch = Загрузка страницы
transcript-tool-title-web = Веб
transcript-tool-title-subagent = Субагент
transcript-tool-title-ask-parent = Вопрос основному агенту

transcript-group-title = Изучено
transcript-group-searches = { $count ->
    [one] { $count } поиск
    [few] { $count } поиска
    [many] { $count } поисков
   *[other] { $count } поиска
}
transcript-group-reads = { $count ->
    [one] { $count } чтение
    [few] { $count } чтения
    [many] { $count } чтений
   *[other] { $count } чтения
}
transcript-group-lists = { $count ->
    [one] { $count } список
    [few] { $count } списка
    [many] { $count } списков
   *[other] { $count } списка
}
transcript-group-omitted = { $count ->
    [one] … скрыт ещё { $count } вызов
    [few] … скрыто ещё { $count } вызова
    [many] … скрыто ещё { $count } вызовов
   *[other] … скрыто ещё { $count } вызова
}

transcript-tool-binary-file = бинарный файл
transcript-tool-chip-background = в фоне
transcript-tool-chip-denied = запрещено
transcript-tool-output-capped = Показано { $shown } из { $total } строк (лимит { $max_lines } строк / { $max_kb } КБ)
transcript-tool-output-truncated-daemon = Вывод обрезан на стороне daemon
transcript-tool-output-show-all = Показать весь вывод
transcript-tool-running = Выполняется…
transcript-tool-output-title = Вывод
transcript-tool-exit-label = код
transcript-tool-cwd = папка { $path }
transcript-tool-view-structured = Структурированный
transcript-tool-view-raw = Исходный
transcript-tool-open-file = Открыть
transcript-tool-images-more = ещё { $count }
transcript-chip-truncated = обрезано

## Фоновые задачи
transcript-task-id = задача { $id }
transcript-task-running = выполняется
transcript-task-killed = остановлена
transcript-task-timed-out = время ожидания истекло
transcript-task-exit = код { $code }
transcript-task-done = готово
transcript-task-failed = ошибка
transcript-task-open-log = Открыть лог
transcript-task-live-headline = Выполняется в фоне ({ $task }). По завершении придёт уведомление с результатом.
transcript-task-ended-headline = Выполнена в фоне ({ $task }): { $outcome }.
transcript-task-output-loading = Загрузка вывода…
transcript-task-output-empty = Вывода нет.
transcript-task-output-unavailable = Вывод больше недоступен.
transcript-task-output-cut = Это последние строки вывода, остальное откройте через «Открыть лог».

## Структурированный вывод команд: диагностика, git, тесты
transcript-diagnostics-checked-crates = { $count ->
    [one] проверен { $count } крейт
    [few] проверено { $count } крейта
    [many] проверено { $count } крейтов
   *[other] проверено { $count } крейта
}
transcript-diagnostics-errors = { $count ->
    [one] { $count } ошибка
    [few] { $count } ошибки
    [many] { $count } ошибок
   *[other] { $count } ошибки
}
transcript-diagnostics-warnings = { $count ->
    [one] { $count } предупреждение
    [few] { $count } предупреждения
    [many] { $count } предупреждений
   *[other] { $count } предупреждения
}
transcript-diagnostics-clean = без замечаний
transcript-diagnostics-omitted = { $count ->
    [one] … скрыто ещё { $count } сообщение диагностики (лимит вывода)
    [few] … скрыто ещё { $count } сообщения диагностики (лимит вывода)
    [many] … скрыто ещё { $count } сообщений диагностики (лимит вывода)
   *[other] … скрыто ещё { $count } сообщения диагностики (лимит вывода)
}
transcript-diagnostics-level-error = ошибка
transcript-diagnostics-level-warning = предупреждение
transcript-diagnostics-level-note = примечание
transcript-diagnostics-level-help = подсказка
transcript-diagnostics-note = примечание: { $note }

transcript-git-ahead = опережает { $upstream } на { $count }
transcript-git-behind = отстаёт от { $upstream } на { $count }
transcript-git-paths = { $count ->
    [one] { $count } путь
    [few] { $count } пути
    [many] { $count } путей
   *[other] { $count } пути
}
transcript-git-section-staged = В индексе
transcript-git-section-unstaged = Не в индексе
transcript-git-section-untracked = Неотслеживаемые
transcript-git-clean = В worktree нет изменений
transcript-git-log-omitted = { $count ->
    [one] … скрыт ещё { $count } commit (лимит вывода)
    [few] … скрыто ещё commits: { $count } (лимит вывода)
    [many] … скрыто ещё commits: { $count } (лимит вывода)
   *[other] … скрыто ещё commits: { $count } (лимит вывода)
}
transcript-git-log-truncated = … вывод git log обрезан
transcript-git-binary-changed = бинарный файл изменён
transcript-git-diff-omitted = { $count ->
    [one] … скрыт ещё { $count } изменённый файл (лимит вывода)
    [few] … скрыто ещё { $count } изменённых файла (лимит вывода)
    [many] … скрыто ещё { $count } изменённых файлов (лимит вывода)
   *[other] … скрыто ещё { $count } изменённых файла (лимит вывода)
}
transcript-git-diff-truncated = … вывод git diff обрезан

transcript-tests-passed = { $count } успешно
transcript-tests-failed = { $count } с ошибкой
transcript-tests-ignored = { $count } пропущено
transcript-tests-groups-omitted = { $count ->
    [one] … скрыта ещё { $count } группа тестов (лимит вывода)
    [few] … скрыто ещё { $count } группы тестов (лимит вывода)
    [many] … скрыто ещё { $count } групп тестов (лимит вывода)
   *[other] … скрыто ещё { $count } группы тестов (лимит вывода)
}
transcript-tests-expected = ожидалось
transcript-tests-received = получено
transcript-tests-group-counts = { $failed } с ошибкой · { $passed } успешно

## Изображения, просмотрщик, ссылки и превью страниц
transcript-image-default-name = изображение { $number }
transcript-image-loading = загрузка…
transcript-lightbox-unavailable = Предпросмотр недоступен
transcript-lightbox-esc-closes = Esc: закрыть

transcript-link-open = Открыть
transcript-link-preview = Предпросмотр
transcript-link-on-host = на хосте
transcript-preview-shooting = Делаем скриншот…
transcript-preview-open-browser = Открыть { $url } в браузере
transcript-preview-failed = Не удалось создать предпросмотр: { $error }
transcript-preview-decode-failed = не удалось декодировать скриншот
transcript-preview-blocked-not-web = предпросмотр доступен только для веб-страниц и HTML-файлов
transcript-preview-blocked-remote-file = файл лежит на хосте, браузер этого компьютера его не откроет
transcript-preview-blocked-remote-loopback = это локальный адрес хоста, с этого компьютера он недоступен
transcript-preview-error-no-browser = не найден браузер для предпросмотра: установите Chromium, Chrome, Brave, Edge или Firefox
transcript-preview-error-timeout = браузер не уложился в { $secs } с
transcript-preview-error-no-screenshot = браузер не сохранил скриншот

transcript-file-dir-items = { $count ->
    [one] { $count } элемент
    [few] { $count } элемента
    [many] { $count } элементов
   *[other] { $count } элемента
}
transcript-file-dir-items-capped = { $count }+ элементов

## Markdown, блоки кода, diff и виджеты
transcript-code-plain-text = текст
transcript-code-copy = Копировать
transcript-code-copied = Скопировано
transcript-diff-title = Diff
transcript-diff-mode-unified = Одной колонкой
transcript-diff-mode-split = Две колонки
transcript-diff-hidden-lines = { $count ->
    [one] { $count } строка
    [few] { $count } строки
    [many] { $count } строк
   *[other] { $count } строки
}

transcript-effort-off = Выкл
transcript-effort-minimal = Минимальный
transcript-effort-low = Низкий
transcript-effort-medium = Средний
transcript-effort-high = Высокий
transcript-effort-xhigh = Очень высокий
transcript-effort-max = Максимум

transcript-error-unknown = Неизвестная ошибка
transcript-error-hide-details = Скрыть подробности ▾
transcript-error-show-details = Подробности ▸

## Форматирование и описания слэш-команд
transcript-select-model = Выбрать модель
transcript-slash-model = Сменить модель в этой сессии
transcript-slash-effort = Выбрать уровень рассуждений
transcript-slash-mode = Build, Auto, Plan или Bypass
transcript-slash-theme = Тёмная или светлая тема
transcript-slash-compact = Сжать раннюю историю прямо сейчас
transcript-slash-prune = Убрать устаревшие фрагменты контекста
transcript-slash-undo = Вернуть файлы к состоянию до последнего запроса
transcript-slash-review = Посмотреть изменения и контрольные точки
transcript-slash-context = Открыть обзор контекста
transcript-slash-sessions = Переключить сессию
transcript-slash-new = Новая сессия в этом проекте
transcript-slash-export = Сохранить диалог в Markdown-файл
transcript-slash-import = Импортировать MCP-серверы и skills из других агентов
transcript-slash-settings = Открыть настройки
transcript-slash-help = Горячие клавиши
transcript-slash-remote = Привязать телефон для удалённого управления
transcript-slash-bug = Отправить анонимный баг-репорт с проверкой приватности
transcript-slash-feedback = Отправить анонимное предложение или идею улучшения
transcript-slash-clear = Очистить историю диалога
transcript-slash-login = Войти в аккаунт провайдера моделей
transcript-slash-mcp = Настроить MCP-серверы
transcript-slash-plugins = Управлять плагинами
transcript-slash-init = Написать AGENTS.md для этого репозитория
transcript-slash-quit = Закрыть клиент

## Ветвление и генерация медиа
transcript-branch-from-here = Ответвить отсюда
transcript-branch-before-edit = Ответвить до и изменить
transcript-tool-title-generate-image = Создать изображение
transcript-tool-title-generate-video = Создать видео
transcript-media-generating-image = Генерация изображения…
transcript-media-generating-video = Генерация видео…
transcript-media-revised-prompt = Уточнённый запрос: { $prompt }
