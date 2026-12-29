## Оверлеи и диалоги GUI: палитры, выбор модели, запросы, разрешения. Ключи начинаются с `overlay-<имя>-`.

## Оверлей выбора модели (crates/pled-harness-gui/src/overlays/models/*). Ключи начинаются с `overlay-models-`.

## Режимы отображения, поиск и пустые состояния
overlay-models-view-simple = Простой
overlay-models-view-advanced = Расширенный
overlay-models-search-placeholder = Поиск моделей, провайдеров, профилей
overlay-models-empty-no-match = Подходящих моделей нет. Сбросьте фильтр или поиск.
overlay-models-empty-loading = Загрузка моделей…
overlay-models-empty-no-models = Моделей нет. Чтобы начать, добавьте провайдера.
overlay-models-empty-failed = Не удалось загрузить список моделей.
overlay-models-retry = Повторить

## Разделы
overlay-models-scope-recent = Недавние
overlay-models-scope-favourites = Избранные
overlay-models-scope-all = Все модели
overlay-models-scope-all-short = Все
overlay-models-scope-providers-heading = Провайдеры
overlay-models-scope-add-provider = Добавить провайдера

## Фильтры и классы моделей (названия классов совпадают со значениями `tier` в конфиге)
overlay-models-tier-frontier = Frontier
overlay-models-tier-standard = Standard
overlay-models-tier-flash = Flash
overlay-models-tier-nano = Nano
overlay-models-tier-unrated = Без оценки
overlay-models-tier-frontier-summary = Высокий Intelligence Index · для сложных задач
overlay-models-tier-standard-summary = Универсальная · повседневная разработка
overlay-models-tier-flash-summary = Быстрая и дешёвая · субагенты и сжатие
overlay-models-tier-nano-summary = Самая маленькая и дешёвая · заголовки и простые запросы
overlay-models-tier-unrated-summary = Каталоги не оценивают эту модель
overlay-models-filter-vision = Vision
overlay-models-filter-fits-context = Вмещает контекст
# { $used } — компактный размер текущего контекста (например, «182K»).
overlay-models-filter-fits-tokens = Вмещает { $used }

## Типы моделей (вкладки и заголовки секций)
overlay-models-kind-heading = Тип
overlay-models-kind-all = все
overlay-models-kind-chat = чат
overlay-models-kind-image = изображения
overlay-models-kind-embedding = embedding
overlay-models-kind-rerank = rerank
overlay-models-kind-video = видео
overlay-models-kind-other = прочее
overlay-models-kind-section-chat = Чат
overlay-models-kind-section-image = Изображения
overlay-models-kind-section-embedding = Embedding
overlay-models-kind-section-rerank = Rerank
overlay-models-kind-section-video = Видео
overlay-models-kind-section-other = Прочее

## Сортировка
overlay-models-sort-heading = Сортировка
overlay-models-sort-provider = Провайдер
overlay-models-sort-coding = Код
overlay-models-sort-intelligence = Интеллект
overlay-models-sort-speed = Скорость
overlay-models-sort-price = Цена

## Подсказки клавиш внизу
overlay-models-kbd-move = выбор
overlay-models-kbd-scope = раздел
overlay-models-kbd-effort = рассуждения
overlay-models-kbd-effort-or-group = рассуждения / раскрыть группу
overlay-models-kbd-fusion-roles = ведущая / напарник
overlay-models-kbd-pick-model = выбор модели
overlay-models-kbd-favourite = в избранное
overlay-models-kbd-apply = применить
overlay-models-kbd-close = закрыть

## Метрики строк, чипы и цены
overlay-models-metric-intel = интел.
overlay-models-metric-tps = tok/s
overlay-models-metric-coding = код
overlay-models-chip-current = текущая
overlay-models-chip-via-cli = через CLI
overlay-models-chip-reasoning = рассуждения
overlay-models-chip-vision = vision
overlay-models-chip-audio = аудио
overlay-models-chip-live-stt = потоковое STT
overlay-models-chip-trains-on-data = обучается на ваших данных
overlay-models-chip-limited-regions = не во всех регионах
overlay-models-price-local = локально
overlay-models-price-free = бесплатно
# { $value } — отформатированная скорость вывода (например, «62» или «7.2»).
overlay-models-unit-tps = { $value } tok/s
# { $value } — отформатированная задержка в секундах (например, «1.9»).
overlay-models-unit-seconds = { $value } с

## Статус авторизации провайдера
overlay-models-auth-no-key = ключ не нужен
overlay-models-auth-configured = настроен
# { $detail } — активный аккаунт или способ входа.
overlay-models-auth-signed-in = вход выполнен · { $detail }
overlay-models-auth-needs-sign-in = нужно войти
overlay-models-auth-signed-out = вход не выполнен

## Панель подробностей: шапка, рассуждения, назначение
overlay-models-detail-empty = Выберите модель, чтобы посмотреть подробности
# { $model } — отображаемое имя модели.
overlay-models-detail-use-model = Использовать { $model }

## Строка Devin Fusion: панель ведущей модели и напарника
overlay-models-fusion-intro = Ведущая модель планирует, делегирует и проверяет; один постоянный напарник читает код, правит и запускает тесты.
overlay-models-fusion-apply = Применить пару Fusion
overlay-models-fusion-use = Включить Fusion
overlay-models-fusion-turn-off = Выключить Fusion
overlay-models-detail-subscription-quota = Квота подписки
# { $provider } — имя провайдера; { $auth } — текст статуса авторизации.
overlay-models-detail-provider-subtitle-recent = { $provider } · { $auth } · недавняя
overlay-models-detail-effort = Рассуждения
overlay-models-detail-effort-not-configurable = Для этой модели не настраивается
overlay-models-detail-effort-scale = Быстрее · Умнее
overlay-models-effort-low = Низкий
overlay-models-effort-medium = Средний
overlay-models-effort-high = Высокий
overlay-models-effort-xhigh = Очень высокий
overlay-models-effort-max = Максимум
overlay-models-effort-short-low = низк.
overlay-models-effort-short-medium = сред.
overlay-models-effort-short-high = выс.
overlay-models-effort-short-xhigh = оч. выс.
overlay-models-effort-short-max = макс.
overlay-models-effort-low-desc = Краткие рассуждения для обычных правок
overlay-models-effort-medium-desc = Золотая середина
overlay-models-effort-high-desc = Подробные рассуждения; по умолчанию для Frontier
overlay-models-effort-xhigh-desc = Долгие рассуждения для поиска сложных ошибок
overlay-models-effort-max-desc = Самые долгие и подробные рассуждения
overlay-models-detail-use-for = Использовать для
overlay-models-use-for-session = Эта сессия
overlay-models-use-for-subagents = Субагенты
overlay-models-use-for-compaction = Сжатие
overlay-models-use-for-voice = Голос
overlay-models-use-for-session-hint = Начиная со следующего запроса
overlay-models-use-for-subagents-hint = По умолчанию для новых агентов
overlay-models-use-for-compaction-hint = Пишет сводки истории
overlay-models-use-for-voice-hint = Расшифровывает голосовой ввод

## Панель подробностей: характеристики и профиль
overlay-models-stats-context-window = Контекстное окно
# { $used } — компактный размер текущего контекста (например, «182K»).
overlay-models-stats-context-in-use = занято { $used }
overlay-models-stats-context-overflow = Меньше текущего контекста. Перед следующим запросом Pled Harness сожмёт историю, чтобы она поместилась.
overlay-models-stats-max-output = Макс. вывод
overlay-models-stats-price = Цена за 1M tokens, вход / выход
overlay-models-stats-plan-usage = Лимит тарифа
# { $plan } — название тарифа (например, «Go»); { $amount } — месячный лимит.
overlay-models-stats-plan-per-month = { $plan } { $amount }/мес
# { $name } — название класса модели (например, «Frontier»).
overlay-models-profile-heading = Профиль { $name }
# { $name } — название класса модели (например, «Frontier»).
overlay-models-profile-heading-estimated = Профиль { $name } · оценка
# { $summary } — краткое описание класса модели.
overlay-models-profile-summary-estimated = { $summary } · каталоги не оценивают эту модель; класс определён по цене, названию и размеру контекстного окна
overlay-models-profile-edit = Изменить
overlay-models-detail-back = К моделям
overlay-models-details-btn = Подробнее

## Панель подробностей: карточка бенчмарков
overlay-models-bench-title = Бенчмарки
overlay-models-bench-coding = Coding Index
overlay-models-bench-intelligence = Intelligence Index
overlay-models-bench-agentic = Agentic Index
overlay-models-bench-output-speed = Скорость
overlay-models-bench-first-token = Первый токен
overlay-models-bench-blended-price = Цена / 1M

## Палитра команд

overlay-palette-search-placeholder = Поиск команд, skills и действий…
overlay-palette-result-count = { $count ->
    [one] { $count } результат
    [few] { $count } результата
    [many] { $count } результатов
   *[other] { $count } результата
}
overlay-palette-empty = Команд нет.
overlay-palette-no-matches = Ничего не найдено по запросу «{ $query }».

overlay-palette-category-all = Все
overlay-palette-category-actions = Действия
overlay-palette-category-commands = Команды
overlay-palette-category-skills = Skills
overlay-palette-category-settings = Настройки
overlay-palette-category-models = Модели
overlay-palette-category-sessions = Сессии
overlay-palette-category-files = Файлы
overlay-palette-category-keys = Клавиши

overlay-palette-badge-action = действие
overlay-palette-badge-command = команда
overlay-palette-badge-skill = skill
overlay-palette-badge-setting = настройка
overlay-palette-badge-model = модель
overlay-palette-badge-session = сессия
overlay-palette-badge-file = файл
overlay-palette-badge-key = клавиша

overlay-palette-footer-move = выбор
overlay-palette-footer-run = запустить
overlay-palette-footer-category = категория
overlay-palette-footer-close = закрыть

overlay-palette-action-new-session = Новая сессия
overlay-palette-action-new-session-desc = Начать новый диалог в текущей папке
overlay-palette-action-sessions = Переключить сессию
overlay-palette-action-sessions-desc = Найти и открыть одну из недавних сессий
overlay-palette-action-model-picker = Выбрать модель
overlay-palette-action-model-picker-desc = Сменить модель сессии или уровень рассуждений
overlay-palette-action-cycle-mode = Следующий режим разрешений
overlay-palette-action-cycle-mode-desc = Переключение между Build, Auto, Plan и Bypass
overlay-palette-action-cycle-effort = Следующий уровень рассуждений
overlay-palette-action-cycle-effort-desc = Перейти к следующему уровню, который поддерживает модель
overlay-palette-action-voice = Голосовой ввод
overlay-palette-action-voice-desc = Записать речь и расшифровать её в поле ввода
overlay-palette-action-context = Открыть обзор контекста
overlay-palette-action-context-desc = Посмотреть расход tokens и сжать контекст
overlay-palette-action-compact = Сжать диалог
overlay-palette-action-compact-desc = Заменить раннюю историю сводкой, чтобы освободить место в контексте
overlay-palette-action-clear = Очистить контекст
overlay-palette-action-clear-desc = Очистить ленту текущей сессии
overlay-palette-action-settings = Открыть настройки
overlay-palette-action-settings-desc = Внешний вид, модели, провайдеры и daemon
overlay-palette-action-shortcuts = Горячие клавиши
overlay-palette-action-shortcuts-desc = Показать все горячие клавиши
overlay-palette-action-toggle-sidebar = Показать или скрыть боковую панель
overlay-palette-action-toggle-rail = Показать или скрыть панель активности
overlay-palette-action-stop = Остановить запрос
overlay-palette-action-stop-desc = Прервать основного агента
overlay-palette-action-switch-theme = Сменить тему
overlay-palette-action-switch-theme-desc = Тёмная или светлая тема

overlay-palette-session-current = текущая · { $path }
overlay-palette-settings-tab-title = Настройки › { $tab }
overlay-palette-settings-tab-desc = Перейти к разделу настроек

## Сборка данных оверлеев оболочки

overlay-shell-daemon-not-connected = нет подключения
overlay-shell-daemon-memory-summary = { $count ->
    [one] { $count } сессия в памяти · { $bytes }
    [few] { $count } сессии в памяти · { $bytes }
    [many] { $count } сессий в памяти · { $bytes }
   *[other] { $count } сессии в памяти · { $bytes }
}
overlay-shell-daemon-idle-shutdown = { $minutes } мин
overlay-shell-context-no-model = Модель не выбрана
overlay-shell-context-main-agent = основной агент

## Контекстное меню выделенного текста

overlay-context-menu-copy = Копировать
overlay-context-menu-copy-markdown = Копировать как Markdown
overlay-context-menu-quote = Процитировать в ответе
overlay-context-menu-ask = Спросить об этом
overlay-context-menu-explain = Объяснить
overlay-context-menu-search-project = Найти в проекте

## Справка по горячим клавишам

overlay-shortcuts-title = Горячие клавиши
overlay-shortcuts-rebind-hint = Для переназначения откройте Настройки › Ввод
overlay-shortcuts-filter-placeholder = Фильтр по действию или клавише…
overlay-shortcuts-chord-or = или
overlay-shortcuts-count = { $count ->
    [one] { $count } сочетание
    [few] { $count } сочетания
    [many] { $count } сочетаний
   *[other] { $count } сочетания
}
overlay-shortcuts-empty = Горячие клавиши не настроены.
overlay-shortcuts-no-matches = Ничего не найдено по запросу «{ $query }».
overlay-shortcuts-footer-clear-filter = сбросить фильтр
overlay-shortcuts-footer-close = закрыть

## Выбор папки

overlay-folder-picker-placeholder-local = Путь
overlay-folder-picker-placeholder-remote = Папка на { $host }, например /home/you/project
overlay-folder-picker-no-such-dir = Такой папки нет: { $path }
overlay-folder-picker-truncated = { $count ->
    [one] Показана первая { $count } запись
    [few] Показаны первые { $count } записи
    [many] Показаны первые { $count } записей
   *[other] Показаны первые { $count } записи
}
overlay-folder-picker-open-local = открыть эту папку
overlay-folder-picker-open-remote = открыть на { $host }
overlay-folder-picker-type-remote = введите полный путь на { $host }
overlay-folder-picker-footer-select = выбор
overlay-folder-picker-footer-complete = дополнить
overlay-folder-picker-footer-open = открыть
overlay-folder-picker-footer-open-or-enter = открыть / перейти в папку
overlay-folder-picker-footer-close = закрыть

## Относительное время, общее для оверлеев.

overlay-time-now = сейчас
overlay-time-minutes-short = { $count } мин
overlay-time-hours-short = { $count } ч
overlay-time-yesterday = вчера
overlay-time-days-short = { $count } д
overlay-time-months-short = { $count } мес
overlay-time-years-short = { $count } г

## Оверлей переключения сессий.

overlay-sessions-search-placeholder = Поиск сессий по названию, проекту, ветке или модели…
overlay-sessions-rename-placeholder = Название сессии…
overlay-sessions-count = { $count ->
    [one] { $count } сессия
    [few] { $count } сессии
    [many] { $count } сессий
   *[other] { $count } сессии
}
overlay-sessions-button-new = Новая
overlay-sessions-empty = Сессий пока нет.
# { $query } — введённый пользователем поисковый запрос.
overlay-sessions-no-match = Ничего не найдено по запросу «{ $query }».
overlay-sessions-turns = { $count ->
    [one] { $count } запрос
    [few] { $count } запроса
    [many] { $count } запросов
   *[other] { $count } запроса
}
overlay-sessions-chip-current = текущая
overlay-sessions-chip-confirm-delete = удалить?

overlay-sessions-status-running = агент работает
overlay-sessions-status-waiting = ждёт ввода
overlay-sessions-status-failed = последний запрос завершился ошибкой
overlay-sessions-status-idle = простаивает
overlay-sessions-status-running-short = работает
overlay-sessions-status-waiting-short = ждёт ввода
overlay-sessions-status-failed-short = ошибка

overlay-sessions-preview-none = Сессия не выбрана.
overlay-sessions-preview-last-messages = Последние сообщения
overlay-sessions-preview-no-messages = Сообщений пока нет.
overlay-sessions-preview-model = Модель
overlay-sessions-preview-turns = Запросы
overlay-sessions-preview-spent = Потрачено
overlay-sessions-preview-state = Статус
overlay-sessions-button-switch = Перейти
overlay-sessions-button-rename = Переименовать
overlay-sessions-button-delete = Удалить
overlay-sessions-button-confirm-delete = Да, удалить

overlay-sessions-hint-move = выбор
overlay-sessions-hint-switch = перейти
overlay-sessions-hint-new = новая
overlay-sessions-hint-rename = переименовать
overlay-sessions-hint-delete = удалить
overlay-sessions-hint-close = закрыть

## Всплывающее окно просмотра субагента.

overlay-peek-steer-placeholder = Уточнить задачу субагенту…

overlay-peek-status-idle = простаивает
overlay-peek-status-thinking = думает
overlay-peek-status-running = работает
overlay-peek-status-waiting-approval = ждёт разрешения
overlay-peek-status-waiting-parent = ждёт основного агента
overlay-peek-status-finished = готово
overlay-peek-status-failed = ошибка
overlay-peek-status-stopped = остановлен

# { $prompt } — текст вопроса, заданного агентом.
overlay-peek-question-answered = Спросил: { $prompt } (ответ получен)
# { $prompt } — текст вопроса, заданного агентом.
overlay-peek-question-asking = Спрашивает: { $prompt }
overlay-peek-images = { $count ->
    [one] [{ $count } изображение]
    [few] [{ $count } изображения]
    [many] [{ $count } изображений]
   *[other] [{ $count } изображения]
}
# { $tokens } — отформатированное число tokens, например «16k».
overlay-peek-tokens = { $tokens } tok
# { $task } — текст задачи, назначенной субагенту.
overlay-peek-task = Задача: { $task }
overlay-peek-earlier-rows = { $count ->
    [one] … ещё { $count } строка выше
    [few] … ещё { $count } строки выше
    [many] … ещё { $count } строк выше
   *[other] … ещё { $count } строки выше
}
overlay-peek-empty = Записей пока нет.
overlay-peek-working = Работает
# { $summary } — итоговая сводка завершённого субагента.
overlay-peek-result = Результат: { $summary }
# { $error } — сообщение об ошибке завершившегося с ошибкой субагента.
overlay-peek-error = Ошибка: { $error }

overlay-peek-button-send = Отправить
overlay-peek-button-cancel = Отмена
overlay-peek-status-live = В работе
overlay-peek-status-readonly = Только чтение
overlay-peek-button-steer = Уточнить
overlay-peek-button-stop = Остановить
overlay-peek-button-open = Открыть

## Карточки запросов: метки риска, запросы разрешений и вопросы модели (crates/pled-harness-gui/src/prompts/*).

## Метки уровня риска
overlay-prompts-risk-safe = Безопасно
overlay-prompts-risk-low = Низкий риск
overlay-prompts-risk-caution = Осторожно
overlay-prompts-risk-dangerous = Опасно

## Варианты и действия запроса разрешения
overlay-permission-option-reject = Отклонить
overlay-permission-option-deny = Запретить
overlay-permission-option-apply = Применить
overlay-permission-option-apply-anyway = Всё равно применить
overlay-permission-option-allow-once = Разрешить один раз
overlay-permission-option-apply-session = Применять правки до конца сессии
overlay-permission-option-allow-session = Разрешить до конца сессии
# { $rule } — шаблон правила разрешения для проекта.
overlay-permission-option-allow-project = Разрешить в проекте ({ $rule })
overlay-permission-note-placeholder = Напишите Pled Harness, что сделать вместо этого
overlay-permission-note-send = Отправить
overlay-permission-note-back = Назад
overlay-permission-note-open-reject = Отклонить с комментарием…
overlay-permission-note-open-deny = Запретить с комментарием…
overlay-permission-footer-dangerous = Разрешения на опасные команды не сохраняются даже до конца сессии.
# { $max } — наибольшая цифра горячей клавиши (1..=4).
overlay-permission-footer-hints = Enter: по умолчанию · 1-{ $max }: варианты · E: пояснить · Esc: запретить
overlay-permission-explain = Пояснить
# { $agent } — имя агента, запросившего разрешение.
overlay-permission-requested-by = запрашивает { $agent }

## Пояснение разрешения и итоговая строка
overlay-permission-explain-requested = Запрашиваем пояснение…
overlay-permission-explain-heading = Пояснение
overlay-permission-explain-level-none = Нет риска
overlay-permission-explain-level-low = Низкий
overlay-permission-explain-level-medium = Средний
overlay-permission-explain-level-high = Высокий
overlay-permission-explain-level-catastrophic = Критический
overlay-permission-resolved-allow-once = Разрешено один раз
overlay-permission-resolved-allow-session = Разрешено до конца сессии
overlay-permission-resolved-allow-project = Разрешено в проекте
overlay-permission-resolved-deny = Запрещено
# { $note } — необязательный комментарий пользователя к отказу.
overlay-permission-resolved-note = · «{ $note }»

## Карточка вопроса модели
overlay-question-free-text-placeholder = Свой вариант…
# { $max } — наибольшая цифра горячей клавиши (1..=9).
overlay-question-hint-multi-submit = 1-{ $max } или Space: отметить · Enter: отправить
# { $max } — наибольшая цифра горячей клавиши (1..=9).
overlay-question-hint-multi-continue = 1-{ $max } или Space: отметить · Enter: далее
# { $max } — наибольшая цифра горячей клавиши (1..=9).
overlay-question-hint-single-submit = 1-{ $max }: выбрать · Enter: отправить
# { $max } — наибольшая цифра горячей клавиши (1..=9).
overlay-question-hint-single-continue = 1-{ $max }: выбрать · Enter: далее
# { $agent } — имя агента, задающего вопрос.
overlay-question-asks = { $agent } спрашивает
overlay-question-chip-multi-select = можно несколько
overlay-question-button-submit = Отправить
overlay-question-button-next = Далее
overlay-question-button-back = Назад
overlay-question-button-skip = Пропустить
# { $current } — номер текущего шага (с 1), { $total } — всего вопросов.
overlay-question-progress = { $current } из { $total }
overlay-question-chip-suggested = рекомендуется
overlay-question-dismissed = Пропущено

## Переключение режима новичка
overlay-palette-action-toggle-beginner = Переключить режим новичка
overlay-palette-action-toggle-beginner-desc = Переключиться между упрощённым режимом новичка и полным интерфейсом

## Баг-репорты и обратная связь
overlay-palette-action-report-bug = Сообщить о баге
overlay-palette-action-report-bug-desc = Отправить анонимный баг-репорт с проверкой приватности
overlay-palette-action-send-feedback = Отправить отзыв
overlay-palette-action-send-feedback-desc = Анонимно предложить функцию или улучшение

## Редактор вставки, история запросов и роли медиа-моделей
overlay-paste-editor-placeholder = Вставленный текст…
overlay-paste-editor-title = Вставка: { $name }
overlay-paste-editor-remove = Удалить
overlay-paste-editor-unwrap = Вставить в текст
overlay-paste-editor-cancel = Отмена
overlay-paste-editor-save = Сохранить

overlay-history-search-placeholder = Поиск по истории запросов…
overlay-history-empty = История запросов пока пуста
overlay-history-no-match = Совпадений не найдено
overlay-history-preview-heading = Предпросмотр
overlay-history-kbd-move = выбор
overlay-history-kbd-insert = вставить
overlay-history-kbd-close = закрыть

overlay-models-use-for-image = Изображения
overlay-models-use-for-image-hint = По умолчанию для генерации изображений
overlay-models-use-for-video = Видео
overlay-models-use-for-video-hint = По умолчанию для генерации видео
