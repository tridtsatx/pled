## Поле ввода GUI: само поле, подвал, вложения. Ключи начинаются с `composer-`.

## Подсказки поля ввода и начальные подписи
composer-placeholder-idle = Спросите Pled Harness
composer-placeholder-busy = Уточните запрос
composer-model-select = Выбрать модель
composer-effort-default = Средний
# { $model } — полный маршрут ведущей модели, `provider/model`; подсказка чипа Fusion.
composer-fusion-tip-lead = Ведущая: { $model } (планирует, делегирует, проверяет)
# { $model } — полный маршрут напарника.
composer-fusion-tip-sidekick = Напарник: { $model } (читает код, правит, запускает тесты)

## Очередь сообщений и вложения
# { $count } — количество изображений в сообщении без текста.
composer-steer-images = { $count ->
    [one] { $count } изображение
    [few] { $count } изображения
    [many] { $count } изображений
   *[other] { $count } изображения
}
# { $count } — количество изображений и файлов в сообщении без текста.
composer-steer-attachments = { $count ->
    [one] { $count } вложение
    [few] { $count } вложения
    [many] { $count } вложений
   *[other] { $count } вложения
}
# { $preview } — сокращённый текст сообщения в очереди.
composer-steer-queued = в очереди: { $preview }
composer-steer-delivered-hint = агент получит на следующем шаге
# { $index } — порядковый номер вставленного изображения без имени.
composer-attach-image-name = Изображение { $index }
composer-attach-file = файл
# { $size } — отформатированный размер файла, например «14 КБ».
composer-attach-file-sized = { $size } · файл
# { $value } — числовой размер.
composer-size-bytes = { $value } Б
composer-size-kb = { $value } КБ
composer-size-mb = { $value } МБ
composer-size-gb = { $value } ГБ

## Прикреплённые файлы и папки (чипы над черновиком и в отправленном сообщении)
# { $size } — отформатированный размер, например «2.1 МБ»; { $kind } — тип файла ниже.
composer-attach-meta = { $size } · { $kind }
composer-kind-text = текст
composer-kind-image = изображение
composer-kind-video = видео
composer-kind-audio = аудио
composer-kind-archive = архив
composer-kind-binary = бинарный
composer-kind-dir = папка
# { $name } — имя файла или папки.
composer-attach-rejected-folder = В окне удалённого host нельзя прикрепить папку: { $name }
# { $mib } — лимит в МиБ.
composer-attach-rejected-large = { $name } больше лимита в { $mib } МиБ для файлов, отправляемых на host
# { $mib } — лимит на все файлы одного сообщения, в МиБ.
composer-attach-rejected-total = С { $name } файлы этого сообщения превысят { $mib } МиБ — столько host принимает за раз: прикрепите меньше файлов или файлы поменьше
composer-attach-rejected-missing = Не удалось прикрепить { $name }: файл не читается

## Подвал, режимы разрешений и подсказки. Названия режимов (Build, Auto, Plan, Bypass) не переводятся.
composer-mode-shell-aria = Режим shell
composer-mode-build = Build
composer-mode-auto = Auto
composer-mode-plan = Plan
composer-mode-bypass = Bypass
composer-mode-build-desc = спрашивать перед правками и командами
composer-mode-auto-desc = правки и безопасные команды без вопросов
composer-mode-plan-desc = только чтение, планирование
composer-mode-bypass-desc = проверки разрешений отключены
# { $mode } — название режима разрешений.
composer-mode-aria = Режим разрешений: { $mode }
composer-scroll-to-change = Прокрутите для выбора
composer-shell-hint = запуск в папке проекта · Enter: выполнить, Backspace: выйти
# { $effort } — выбранный уровень рассуждений.
composer-effort-aria = Уровень рассуждений: { $effort }
composer-effort-tooltip-title = Уровень рассуждений
composer-esc-stop-hint = ещё раз: остановить запрос
composer-action-queue = В очередь

## Голосовой ввод
composer-voice-tooltip-title = Голосовой ввод
composer-voice-tooltip-desc = Нажмите или коснитесь Alt+V для переключения; удерживайте Alt+V для записи при удержании
composer-voice-connecting = Запуск…
composer-voice-live = Поток
composer-voice-cancel = Отмена
composer-voice-done = Готово
composer-voice-transcribing = Распознавание…

## Всплывающие списки дополнения (команды / и файлы @)
composer-menu-chip-skill = skill
composer-menu-commands-title = Команды
composer-menu-commands-hint = Enter: запустить · Tab: дополнить
composer-menu-commands-empty = Подходящих команд нет. Esc: закрыть.
composer-menu-chip-changed = изменён
composer-menu-files-title = Файлы
composer-menu-files-hint = с учётом .gitignore · Enter: вставить путь
composer-menu-files-indexing = Индексация файлов проекта…
composer-menu-files-empty = Подходящих файлов нет. Продолжайте вводить путь или нажмите Esc.

## Мгновенная отправка / вмешательство
composer-action-send-now = Отправить сейчас
composer-action-send-now-tooltip = Передать на следующем шаге без ожидания конца хода; двойное Ctrl+Enter прервёт текущий ход и запустит сразу
composer-ctrl-enter-interrupt-hint = нажмите ещё раз, чтобы прервать ход и выполнить сразу

## Вложения вставленного текста
composer-attach-pasted-meta = { $lines } строк · { $size }
composer-attach-pasted-tooltip = Нажмите, чтобы просмотреть или изменить вставленный текст
