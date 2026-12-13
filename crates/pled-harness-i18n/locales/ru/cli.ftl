## Сообщения командной строки `pled` для человека (не справка clap и не логи).
## Ключи начинаются с `cli-<команда>-`.

cli-i18n-current = Язык интерфейса: { $code } ({ $name })
cli-i18n-setting = Задан через ui.language = "{ $value }"; "auto" означает язык системы.
cli-i18n-dir = Свои файлы перевода сохраняйте в { $dir }
cli-i18n-list-header = Доступные языки:
cli-i18n-list-row = { $code }  { $name } ({ $source })
cli-i18n-source-builtin = встроенный
cli-i18n-source-builtin-user = встроенный, переопределён вашим файлом
cli-i18n-source-user = ваш файл
cli-i18n-export-wrote = Шаблон записан в { $file }.
cli-i18n-export-exists = { $file } уже есть; чтобы перезаписать, добавьте --force.
cli-i18n-check-read-failed = Не удалось прочитать { $file }: { $reason }
cli-i18n-check-intro = { $file } в сравнении с английским ({ $total } сообщений):
cli-i18n-check-syntax = { $count ->
    [one] Не удалось разобрать { $count } строку.
    [few] Не удалось разобрать { $count } строки.
    [many] Не удалось разобрать { $count } строк.
   *[other] Не удалось разобрать { $count } строки.
}
cli-i18n-check-missing = { $count ->
    [one] Не хватает { $count } сообщения, оно будет показано по-английски:
    [few] Не хватает { $count } сообщений, они будут показаны по-английски:
    [many] Не хватает { $count } сообщений, они будут показаны по-английски:
   *[other] Не хватает { $count } сообщений, они будут показаны по-английски:
}
cli-i18n-check-unused = { $count ->
    [one] В английском нет { $count } сообщения (опечатка или сообщение удалено):
    [few] В английском нет { $count } сообщений (опечатки или сообщения удалены):
    [many] В английском нет { $count } сообщений (опечатки или сообщения удалены):
   *[other] В английском нет { $count } сообщений (опечатки или сообщения удалены):
}
cli-i18n-check-mismatch = { $count ->
    [one] В { $count } сообщении подстановки не совпадают с английскими:
    [few] В { $count } сообщениях подстановки не совпадают с английскими:
    [many] В { $count } сообщениях подстановки не совпадают с английскими:
   *[other] В { $count } сообщениях подстановки не совпадают с английскими:
}
cli-i18n-check-mismatch-row = { $id }: в английском { $english }, в файле { $found }
cli-i18n-check-none = нет
cli-i18n-check-ok = Файл согласован с английским.
cli-i18n-check-bad = В файле есть ошибки (отсутствие сообщений само по себе ошибкой не считается).

## pled daemon
cli-daemon-status = pid: { $pid }, версия: { $version }
cli-daemon-not-running = не запущен
cli-daemon-stop-failed = не удалось остановить daemon
cli-daemon-stopped = daemon остановлен
cli-daemon-stop-pending = daemon завершится, когда освободится ({ $work }); подключённые клиенты отключатся. Остановить сразу: --force

## pled serve
cli-serve-spawn-failed = не удалось запустить daemon в фоне
cli-serve-exe-failed = не удалось определить путь к исполняемому файлу
cli-serve-daemon-build-failed = не удалось собрать daemon
cli-serve-daemon-run-failed = daemon завершился с ошибкой

## pled sessions
cli-sessions-deleted = сессия { $id } удалена
cli-sessions-connect-failed = не удалось подключиться к daemon
cli-sessions-request-failed = запрос к daemon не выполнен
cli-sessions-daemon-error = ошибка daemon: { $message }
cli-sessions-col-updated = обновлена
cli-sessions-col-title = название
cli-sessions-just-now = только что
cli-sessions-minutes-ago = { $count } мин назад
cli-sessions-hours-ago = { $count } ч назад
cli-sessions-days-ago = { $count } дн назад

## pled update
cli-update-http-client-failed = не удалось создать HTTP-клиент
cli-update-listing-failed = не удалось получить список релизов
cli-update-current = текущая:   { $version } ({ $variant })
cli-update-no-release = последняя: релиза { $variant } нет
cli-update-dev-hint = эта сборка не из опубликованного релиза; чтобы получать обновления релизов, укажите --variant v3|v4|musl (Windows: windows-v3|windows-v2)
cli-update-latest = последняя: { $version }
cli-update-up-to-date = установлена последняя версия
cli-update-available = есть обновление: выполните `pled update`
cli-update-cannot-replace = этот исполняемый файл нельзя заменить при обновлении: { $reason }
cli-update-install-hint = обновите так: { $command }
cli-update-not-updated = не обновлено
cli-update-downloading = скачиваем { $name }…
cli-update-done = обновлено до { $version } ({ $path })
cli-update-restart-hint = перезапустите Pled Harness, чтобы перейти на новую версию; запущенный daemon остаётся на старой, пока не выполнить `pled daemon stop`
cli-update-install-failed = не удалось обновить: { $error }

## Интерактивный запуск
cli-interactive-chdir-failed = не удалось перейти в папку { $dir }
cli-interactive-resume-hint = Продолжить эту сессию:
cli-interactive-gui-fallback = pled: { $error }; запускаем TUI
cli-interactive-no-display-fallback = pled: нет графического дисплея (WAYLAND_DISPLAY и DISPLAY не заданы); запускаем TUI

## pled remote connect
cli-remote-connect-bad-code = код привязки
cli-remote-connect-pair-failed = не удалось выполнить привязку
cli-remote-connect-paired = привязано как «{ $name }»; данные для входа сохранены в { $path }
cli-remote-connect-no-identity = в { $path } нет данных для входа; сначала выполните привязку, указав код
cli-remote-connect-host-failed = не удалось подключиться к хосту
cli-remote-connect-host-closed = хост закрыл сессию
cli-remote-connect-connected = подключено к Pled Harness { $version }
cli-remote-connect-hello-refused = daemon отклонил подключение: { $message }
cli-remote-connect-sessions-count = { $count ->
    [one] { $count } сессия
    [few] { $count } сессии
    [many] { $count } сессий
   *[other] { $count } сессии
}
cli-remote-connect-list-failed = не удалось получить список сессий: { $message }
cli-remote-connect-listening = ждём события { $seconds } с
cli-remote-tui-pair-prompt = Вставьте код привязки, который показала команда `pled remote pair` на хосте:
cli-remote-tui-pair-read-failed = не удалось прочитать код привязки
cli-remote-tui-folder-read-failed = не удалось прочитать папку
cli-remote-tui-pair-no-terminal = чтобы ввести код привязки, нужен терминал (или сначала выполните привязку через `pled remote connect`)
cli-remote-tui-pair-empty = код привязки не введён
cli-remote-tui-folder-prompt = Папка на хосте для первой сессии:
cli-remote-tui-folder-no-terminal = на хосте ещё нет сессий, а чтобы выбрать папку для первой, нужен терминал
cli-remote-tui-folder-empty = папка не введена

## pled remote (хост)
cli-remote-connect-daemon-failed = не удалось подключиться к daemon
cli-remote-daemon-no-answer = daemon не ответил
cli-remote-enable-failed = не удалось включить Remote
cli-remote-turned-on = Remote включён.
cli-remote-no-offer = daemon не выдал код привязки
cli-remote-pair-cancelled = Отменено, код больше не действует.
cli-remote-paired = Устройство «{ $name }» ({ $id }) привязано.
cli-remote-no-detail = без подробностей
cli-remote-relay-connecting = Подключаемся к relay { $url }…
cli-remote-relay-unreachable = Relay недоступен ({ $detail }), пробуем снова…
cli-remote-daemon-closed = daemon закрыл соединение
cli-remote-relay-off-timeout = daemon не включил Remote за { $wait } с; проверьте `remote.relay_url` в config.toml (и лог daemon) и запустите команду ещё раз
cli-remote-relay-unreachable-timeout = не удалось связаться с relay { $url } за { $wait } с ({ $detail }); проверьте сеть на этом компьютере и запустите команду ещё раз
cli-remote-relay-timeout = relay { $url } не ответил за { $wait } с; запустите команду ещё раз
cli-remote-code-closed = срок действия кода истёк или код был отменён до привязки устройства
cli-remote-code-expired = срок действия кода истёк до привязки устройства
cli-remote-revoked = Доступ устройства «{ $name }» ({ $id }) отозван.
cli-remote-expiry-minutes = { $count } мин
cli-remote-expiry-seconds = { $count } с
cli-remote-scan-qr = Отсканируйте код в приложении Pled Harness на телефоне:
cli-remote-qr-too-narrow = Ширина терминала { $have } колонок, а QR-коду нужно { $need }: расширьте окно и запустите команду ещё раз или вставьте код ниже в приложение.
cli-remote-pairing-code = Код привязки (вставьте его в приложение Pled Harness):
cli-remote-offer-valid = Действует { $expiry }, на одно устройство, один раз.
cli-remote-offer-waiting = Ждём устройство… (Ctrl-C отменит)
cli-remote-devices-none = Привязанных устройств нет. Выполните `pled remote pair`.
cli-remote-devices-col-id = id
cli-remote-devices-col-name = имя
cli-remote-devices-col-paired = привязано
cli-remote-devices-col-state = статус
cli-remote-device-connected = в сети
cli-remote-device-last-seen = было в сети { $ago }
cli-remote-device-never-connected = ни разу не подключалось
cli-remote-name-a-device = укажите устройство: список покажет `pled remote devices`
cli-remote-no-device-match = привязанного устройства «{ $query }» нет; список покажет `pled remote devices`
cli-remote-device-ambiguous = запросу «{ $query }» соответствует несколько устройств ({ $count }: { $ids }); укажите id

## pled import
cli-import-none-found = Нет серверов MCP и skills для импорта.
cli-import-col-source = ИСТОЧНИК
cli-import-col-type = ТИП
cli-import-col-name = ИМЯ
cli-import-col-status = СТАТУС
cli-import-col-detail = ПОДРОБНОСТИ
cli-import-warnings = Предупреждения:
cli-import-rerun-hint = Чтобы импортировать, запустите ещё раз с --apply.
cli-import-item-imported = Импортировано ({ $kind }): «{ $name }»
cli-import-item-conflict = Пропущено ({ $kind }): «{ $name }» (конфликт; перезаписать: --force)
cli-import-item-same = Пропущено ({ $kind }): «{ $name }» (уже импортировано)
cli-import-item-failed = Не удалось импортировать ({ $kind }) «{ $name }»: { $error }
cli-import-summary =
    Импортировано: { $servers ->
        [one] { $servers } сервер
        [few] { $servers } сервера
        [many] { $servers } серверов
       *[other] { $servers } сервера
    }, skills: { $skills }.
cli-import-unknown-source = неизвестный источник импорта «{ $source }»; допустимые: claude, codex, opencode, cursor, gemini, vscode, all
cli-import-no-sources = не указано ни одного допустимого источника импорта

## pled login
cli-login-connect-failed = не удалось подключиться к daemon
cli-login-no-providers = Нет доступных провайдеров
cli-login-select-prompt = Выберите провайдера для входа:
cli-login-enter-number = Введите номер (1–{ $max }):
cli-login-invalid-selection = неверный выбор: { $input }
cli-login-request-failed = не удалось отправить запрос на вход
cli-login-daemon-error = ошибка daemon: { $message }
cli-login-opened-browser = Открыт браузер: { $url }
cli-login-open-url = Чтобы войти, откройте ссылку в браузере:
cli-login-waiting = Ждём подтверждения входа…
cli-login-exchanging = Обмениваем код авторизации на доступ…
cli-login-done = Вход в { $provider } выполнен ({ $label })
cli-login-failed = Не удалось войти в { $provider }: { $message }
cli-login-disconnected = Связь с daemon потеряна: { $reason }
cli-login-connection-closed = Соединение с daemon неожиданно закрылось
cli-login-list-failed = не удалось получить список провайдеров
cli-login-col-name = имя
cli-login-col-kind = тип
cli-login-col-status = статус
cli-login-status-active = { $status } (активный: { $active })
cli-login-status-configured = настроен
cli-login-status-needs-attention = требует внимания ({ $reason })
cli-login-status-not-configured = не настроен

## pled plugins
cli-plugins-load-failed = не удалось загрузить один или несколько плагинов
cli-plugins-col-name = ИМЯ
cli-plugins-col-version = ВЕРСИЯ
cli-plugins-col-kind = ТИП
cli-plugins-col-tools = ИНСТРУМЕНТЫ
cli-plugins-col-commands = КОМАНДЫ
cli-plugins-col-error = ОШИБКА

## pled mcp
cli-mcp-load-config-failed = не удалось загрузить конфиг
cli-mcp-session-missing = Переменная PLED_SESSION не задана. Запустите команду через инструмент bash в сессии Pled.
cli-mcp-socket-missing = Переменная PLED_SOCKET не задана. Запустите команду через инструмент bash в сессии Pled.
cli-mcp-json-invalid = аргументы содержат некорректный JSON
cli-mcp-json-object = аргументы должны быть переданы как JSON-объект
cli-mcp-args-too-large = размер аргументов превышает { $limit } байт
cli-mcp-stdin-failed = не удалось прочитать аргументы из стандартного ввода
cli-mcp-connect-failed = не удалось подключиться к daemon Pled этой сессии
cli-mcp-col-name = ИМЯ
cli-mcp-col-transport = ТРАНСПОРТ
cli-mcp-col-command = КОМАНДА/URL
cli-mcp-col-enabled = ВКЛЮЧЁН
cli-mcp-col-lazy = ПО ЗАПРОСУ
cli-mcp-need-cmd-or-url = укажите --cmd или --url
cli-mcp-cmd-url-exclusive = --cmd и --url нельзя указывать вместе
cli-mcp-invalid-header = некорректный --header
cli-mcp-invalid-env = некорректный --env
cli-mcp-read-failed = не удалось прочитать { $path }
cli-mcp-parse-failed = не удалось разобрать { $path }
cli-mcp-mkdir-failed = не удалось создать папку { $path }
cli-mcp-write-failed = не удалось записать { $path }
cli-mcp-not-table = [mcp] в конфиге не таблица
cli-mcp-servers-not-table = [mcp.servers] в конфиге не таблица
cli-mcp-server-not-table = [mcp.servers.{ $name }] не таблица
cli-mcp-parse-cmd-failed = не удалось разобрать --cmd
cli-mcp-empty-cmd = --cmd не может быть пустым
cli-mcp-updated = Сервер MCP «{ $name }» обновлён
cli-mcp-added = Сервер MCP «{ $name }» добавлен
cli-mcp-not-found = Сервер MCP «{ $name }» не найден
cli-mcp-removed = Сервер MCP «{ $name }» удалён
cli-mcp-invalid-kv = некорректная пара «{ $pair }», ожидается K=V
cli-mcp-empty-kv-key = пустой ключ в паре «{ $pair }»

## pled setup
cli-setup-missing-arg = укажите файл или URL с настройками либо выполните `pled setup create`
cli-setup-custom-renamed = примечание: { $custom } попадёт в файл как { $builtin }, встроенный провайдер для того же endpoint
cli-setup-output-exists = { $file } уже есть; удалите его или укажите -o <file>
cli-setup-read-creds-failed = не удалось прочитать учётные данные
cli-setup-wrote = Записано в { $file } (читать можете только вы).
cli-setup-devin-warning = внимание: { $file } содержит данные вашего аккаунта и сессии Devin. Любой, у кого есть этот файл, сможет пользоваться вашим аккаунтом Devin, пока вы не выйдете или не отзовёте сессию.
cli-setup-encrypted-note = Файл зашифрован: пароль передайте отдельно (не вместе с файлом).
cli-setup-plaintext-warning = внимание: в { $file } действующие учётные данные открытым текстом. Передайте файл приватно (секретный gist, личное сообщение), затем удалите его или создайте заново с --password.
cli-setup-next-machine-hint = На другом компьютере:  pled setup { $file }   (или ссылка на него с https://)
cli-setup-file-will = Что сделает этот файл:
cli-setup-summary-heading = Что сделает эта настройка:
cli-setup-summary-add-key = добавить API key
cli-setup-summary-add-account = добавить аккаунт
cli-setup-summary-provider = { $action }  { $name } ({ $id })  { $masked }  (добавится как новый аккаунт и станет активным)
cli-setup-summary-default-model = модель по умолчанию  { $model }
cli-setup-summary-default-model-replaces = модель по умолчанию  { $model }  (вместо { $current })
cli-setup-summary-default-effort = уровень рассуждений  { $effort }
cli-setup-summary-allowed-models = разрешённые модели   { $models }
cli-setup-summary-allowed-models-replaces = разрешённые модели   { $models }  (вместо { $current })
cli-setup-summary-theme = тема                 { $theme }
cli-setup-summary-show-thinking = показ рассуждений    { $value }
cli-setup-summary-vim = клавиши vim          { $value }
cli-setup-outcome-applied = применено
cli-setup-outcome-skipped = пропущено
cli-setup-outcome-failed = ошибка
cli-setup-item-devin-account = Аккаунт Devin
cli-setup-item-api-key = API key { $name }
cli-setup-item-allowed-models = разрешённые модели
cli-setup-item-default-model = модель по умолчанию
cli-setup-item-default-effort = уровень рассуждений
cli-setup-item-theme = тема
cli-setup-item-show-thinking = показ рассуждений
cli-setup-item-vim-keys = клавиши vim
cli-setup-detail-active-account = активный аккаунт { $label }
cli-setup-detail-active-account-reason = активный аккаунт { $label } ({ $reason })
cli-setup-detail-stored = сохранено
cli-setup-detail-kept-allowlist = текущий список разрешённых моделей сохранён без изменений
cli-setup-detail-key-not-stored = { $route }: API key не сохранён
cli-setup-detail-kept-default = текущая модель по умолчанию сохранена без изменений
cli-setup-detail-kept-effort = оставлен вместе с текущей моделью по умолчанию
cli-setup-detail-save-prefs-failed = не удалось сохранить настройки: { $error }
cli-setup-detail-unexpected-reply = неожиданный ответ daemon
cli-setup-downloading = Скачиваем { $url }
cli-setup-passphrase-prompt = Пароль:
cli-setup-confirm-apply = Применить? [y/N]
cli-setup-nothing-changed = Ничего не изменено.
cli-setup-confirm-replace-model = Заменить вашу модель по умолчанию { $model }? [y/N]
cli-setup-confirm-replace-allowlist = Заменить список разрешённых моделей ({ $models })? [y/N]
cli-setup-daemon-unreachable = нет связи с daemon Pled Harness: { $error }
cli-setup-items-failed = { $count ->
    [one] Не удалось применить { $count } пункт, остальное применено
    [few] Не удалось применить { $count } пункта, остальное применено
    [many] Не удалось применить { $count } пунктов, остальное применено
   *[other] Не удалось применить { $count } пункта, остальное применено
}
cli-setup-done = Готово. Запустите pled и начинайте работать.
cli-setup-new-passphrase-prompt = Пароль для файла:
cli-setup-passphrase-too-short = пароль должен быть не короче { $min } символов
cli-setup-repeat-passphrase-prompt = Повторите пароль:
cli-setup-passphrase-mismatch = пароли не совпадают
cli-setup-cancelled = отменено
cli-io-flush-stdout = не удалось сбросить буфер stdout
cli-io-flush-stderr = не удалось сбросить буфер stderr
cli-io-read-stdin = не удалось прочитать stdin

## pled service
cli-service-no-home = не удалось найти домашнюю папку (HOME не задан)
cli-service-systemctl-run-failed = не удалось выполнить systemctl { $args }
cli-service-systemctl-failed = `systemctl --user { $args }` завершилась с ошибкой
cli-service-cannot-install = на этом компьютере службу установить нельзя
cli-service-mkdir-failed = не удалось создать { $path }
cli-service-write-failed = не удалось записать { $path }
cli-service-wrote-unit = Записано: { $file }
cli-service-unchanged-unit = Без изменений: { $file }
cli-service-foreign-daemon = daemon уже запущен в обход службы (pid { $pid }); служба включена и запустится при следующем входе в систему или перезагрузке.
cli-service-foreign-daemon-switch = Переключиться сейчас: pled daemon stop && systemctl --user start { $unit }
cli-service-enabled-started = Служба { $unit } включена и запущена.
cli-service-daemon-log = Лог daemon: { $path }
cli-service-check-hint = Проверить: pled service status
cli-service-idle-note = Пока Remote включён, daemon работает постоянно; если Remote выключен, daemon завершается при простое и не перезапускается.
cli-service-linger-enabled = Linger включён: служба продолжит работать после выхода из системы.
cli-service-linger-manual-intro = Чтобы служба работала после выхода из системы и переживала перезагрузки, выполните один раз:
cli-service-linger-manual-root = (от root: `sudo loginctl enable-linger { $user }`)
cli-service-remove-failed = не удалось удалить { $path }
cli-service-removed-unit = Удалено: { $file }
cli-service-not-installed-uninstall = Служба не установлена.
cli-service-uninstalled-note = Служба удалена; daemon, остановленный вместе с ней, снова запустится при следующем вызове `pled`.
cli-service-status-unavailable = служба:  пользовательский менеджер systemd здесь недоступен
cli-service-status-not-installed = служба:  не установлена (`pled service install`)
cli-service-status-unit = служба:  { $unit } { $active }, { $enabled } ({ $file })
cli-service-status-daemon-managed = daemon:  работает, pid { $pid }, v{ $version } (запущен службой)
cli-service-status-daemon-foreign = daemon:  работает, pid { $pid }, v{ $version } (запущен в обход службы)
cli-service-status-daemon-stopped = daemon:  не запущен
cli-service-status-linger-on = linger:  вкл (служба работает и после выхода из системы)
cli-service-status-linger-off = linger:  выкл (служба останавливается при выходе из системы; `loginctl enable-linger`)
cli-service-status-remote = Remote:  { $detail }
cli-service-remote-unknown = неизвестно (daemon не запущен)
cli-service-remote-off = выкл (включится по `pled remote pair`)
cli-service-remote-connected = подключён
cli-service-remote-connecting = подключается
cli-service-remote-unreachable = relay недоступен ({ $detail })
cli-service-remote-on = { $count ->
    [one] вкл, { $link }; relay { $url }; привязано { $count } устройство
    [few] вкл, { $link }; relay { $url }; привязано { $count } устройства
    [many] вкл, { $link }; relay { $url }; привязано { $count } устройств
   *[other] вкл, { $link }; relay { $url }; привязано { $count } устройства
}
cli-service-task-no-user = не удалось определить текущего пользователя
cli-service-task-run-failed = не удалось выполнить schtasks { $args }
cli-service-task-failed = `schtasks { $args }` завершилась с ошибкой: { $detail }
cli-service-task-installed = Зарегистрирована задача «{ $task }» для запуска при входе: Планировщик заданий запускает daemon (`pled serve --detach`) при входе в систему, с обычными правами.
cli-service-task-start-hint = Задача сработает при следующем входе; до тех пор daemon запустит любая команда `pled`, когда он понадобится.
cli-service-task-removed = Задача «{ $task }» для запуска при входе удалена.
cli-service-task-uninstalled-note = Уже запущенный daemon работает, пока не освободится или пока его не остановят через `pled daemon stop`.
cli-service-status-task = служба:  задача «{ $task }» для запуска при входе установлена
cli-service-status-daemon-running = daemon:  работает, pid { $pid }, v{ $version }

## pled stats
cli-stats-connect-failed = не удалось подключиться к daemon
cli-stats-read-failed = не удалось получить статистику runtime
cli-stats-daemon-error = ошибка daemon: { $message }
cli-stats-resident-header = в памяти
cli-stats-resident-summary = сессий { $sessions }   агентов { $agents } ({ $running } работают)   история { $bytes } в { $items } записях
cli-stats-store-header = хранилище (single writer, group commit)
cli-stats-store-calls = вызовы: выполнено { $completed }, отклонено { $refused }, сбоев { $faults }   очередь: сейчас { $depth }, пик { $peak }
cli-stats-store-commits = commits: { $batches } на { $completed } вызовов, средний пакет { $batch }
cli-stats-store-wait = ожидание (в очереди за другими вызовами)
cli-stats-store-exec = выполнение (собственные запросы вызова)
cli-stats-store-commit = commit (один на пакет, общий для всех его вызовов)
cli-stats-providers-header = провайдеры (ограничителей: { $count })
cli-stats-providers-ceiling = лимит достигнут: пик { $in_flight } в работе, пик { $queued_peak } в очереди   допущено { $admitted }, ждали { $queued }, отклонено { $refused }
cli-stats-providers-wait-none = ожидание слота: нет, лимит не мешает
cli-stats-providers-wait = ожидание слота: { $count } из { $queued } ожидавших в очереди, максимум { $max } мкс, среднее { $mean } мкс
cli-stats-providers-cooldowns = всего пауз: { $count }
cli-stats-opens-header = открытия сессий
cli-stats-opens-none = пока не было
cli-stats-opens-hist = открытие (включая возобновление)
cli-stats-history-pages = отдано страниц истории: { $count }
cli-stats-render-no-client = Отрисовка { $surface } (нет замеров)
cli-stats-render-no-client-hint = запустите { $surface } с PLED_FRAME_METRICS=1 и закройте клиент, чтобы сохранить замеры
cli-stats-render-no-frames = Отрисовка { $surface } (нет записанных кадров)
cli-stats-render-header = Отрисовка { $surface } (замер { $age })
cli-stats-gui-frame = панель GPUI (CPU, без вывода кадра на GPU)
cli-stats-gui-layout = построение, вёрстка и подготовка к отрисовке
cli-stats-gui-paint = отрисовка сцены
cli-stats-render-draws = отрисовок { $draws }: контент { $content }, анимация { $anim }, отсечено ограничителем { $dropped }
cli-stats-render-frame = кадр    (весь кадр, включая маркеры синхронизации)
cli-stats-render-layout = вёрстка (prepare_frame + виджеты + шрифт)
cli-stats-render-backend = вывод   (ratatui diff + write + flush)
cli-stats-render-resize = в { $count } из этих кадров ещё и перевыделялись буферы (resize);
cli-stats-render-resize-note = это время входит в кадр и вёрстку, отделить его нельзя.
cli-stats-render-backlog-none = нет
cli-stats-render-cadence = интервал между кадрами x{ $cadence }   пик очереди потока { $peak } симв., на последнем кадре { $last }
cli-stats-explain-render-no-frames = отрисовка: кадров нет
cli-stats-explain-render-stretched = интервал между кадрами увеличен до x{ $cadence }: отрисовка занимает много времени, поэтому частота снижена
cli-stats-explain-render-nominal = обычный интервал между кадрами
cli-stats-explain-render-resize = { $cadence }; большинство кадров вызвано resize, так что время уходит на перевёрстку, а не на обычную отрисовку
cli-stats-explain-render-backend = { $cadence }; больше всего времени уходит на вывод (p50 { $backend } мкс против вёрстки { $layout } мкс): терминал не успевает обрабатывать вывод, дело не в виджетах этого крейта
cli-stats-explain-render-layout = { $cadence }; больше всего времени уходит на вёрстку (p50 { $layout } мкс, вывод { $backend } мкс): смотреть надо в ленту и виджеты
cli-stats-explain-render-dropped = { $cadence }; отсечено больше кадров, чем отрисовано, узкое место в ограничителе (p50 { $p50 } мкс, p99 { $p99 } мкс)
cli-stats-explain-render-healthy = { $cadence }; в норме (p50 { $p50 } мкс, p99 { $p99 } мкс)
cli-stats-age-secs = { $count } с назад
cli-stats-age-mins = { $count } мин назад
cli-stats-age-hours = { $count } ч назад
cli-stats-age-days = { $count } дн назад
cli-stats-age-future = (время замера позже текущего)
cli-stats-launch-header = запуск субагентов (4 этапа, один и тот же запуск замеряется дважды)
cli-stats-launch-none = субагенты ещё не запускались
cli-stats-launch-counts = запущено { $spawned }, отклонено { $refused }
cli-stats-launch-resolve = 1 разбор        (поиск типа, выбор инструментов)
cli-stats-launch-open = 2 открытие      (запись в хранилище, регистрация)
cli-stats-launch-ready = 3 готовность    (весь вызов агента)
cli-stats-launch-first = 4 первое событие  (запуск -> провайдер)
cli-stats-launch-idle = запуск: простой
cli-stats-launch-provider-bound = запуск: задержка у провайдера: { $first } мкс до первого token против { $ready } мкс на передачу задачи. Основное время занимают ответ модели и ожидание в очереди; сокращайте схемы инструментов или распределяйте нагрузку между несколькими ключами провайдера, а не меняйте хранилище
cli-stats-launch-local = запуск: локальная задержка: { $local } мкс из { $ready } мкс занимает локальная обработка, и сам вызов медленный. Проверьте поиск типа, выбор инструментов и запись в хранилище
cli-stats-launch-healthy = запуск: в норме, { $ready } мкс на передачу задачи, { $first } мкс до первого token
cli-stats-hist-no-samples = { $label }: замеров нет
cli-stats-hist-row = { $label }: n={ $count } среднее={ $mean } мкс p50={ $p50 } мкс p99={ $p99 } мкс макс={ $max } мкс
cli-stats-bytes-mib = { $value } МиБ
cli-stats-bytes-kib = { $value } КиБ
cli-stats-bytes-b = { $value } Б
cli-stats-na = н/д
cli-stats-store-idle = хранилище: простой
cli-stats-store-writer-bound = хранилище: задержка в writer: вызовы ждут { $wait } мкс ради { $exec } мкс работы; объединяйте commits в пакеты или увеличивайте пропускную способность writer, не снижая надёжность записи
cli-stats-store-commit-bound = хранилище: задержка в commit: { $per_call } мкс на commit на один вызов при пакетах по { $batch }; synchronous=NORMAL уже включён, поэтому менять имеет смысл размер пакета или checkpoint WAL
cli-stats-store-healthy = хранилище: в норме, { $exec } мкс работы на вызов, { $wait } мкс в очереди, { $per_call } мкс commit при пакетах по { $batch }

## Ошибки аргументов и запросов CLI
cli-run-no-prompt = нет prompt: передайте его аргументом или через stdin
cli-run-stdin-read-failed = не удалось прочитать prompt из stdin
cli-run-stdin-too-large = размер prompt из stdin больше { $max } байт
cli-run-stdin-invalid-utf8 = prompt из stdin не в UTF-8
cli-run-stdin-empty = prompt из stdin пуст
cli-invalid-model = некорректная модель: { $value }
cli-invalid-effort = некорректный уровень рассуждений: { $value } (ожидается low, medium, high, max)
cli-invalid-mode = некорректный режим: { $value } (ожидается build, auto, plan, bypass)
cli-remote-no-subcommand = у --remote нет подкоманд; для TUI используйте `pled tui --remote`
cli-runtime-create-failed = не удалось создать async runtime
cli-client-logger-failed = не удалось инициализировать лог клиента
cli-daemon-logger-failed = не удалось инициализировать лог daemon
cli-config-load-failed = не удалось загрузить конфиг
cli-dirs-create-failed = не удалось создать папки Pled Harness
cli-cwd-failed = не удалось определить текущую папку
cli-tui-failed = сбой TUI
cli-unexpected-reply = неожиданный ответ daemon: { $reply }

## pled run
cli-run-main-agent-failed = сбой основного агента
cli-run-send-error = ошибка отправки сообщения: { $error }
cli-run-auto-deny-permission = запрос разрешения автоматически отклонён: { $title } ({ $tool })
cli-run-permission-reply-failed = не удалось ответить на запрос разрешения: { $error }
cli-run-question-cancel-failed = не удалось отменить вопрос: { $error }
cli-run-turn-interrupted = запрос прерван
cli-run-turn-failed = запрос завершился ошибкой: { $message }
cli-run-stream-closed-attach = поток событий закрылся раньше, чем удалось подключиться к сессии
cli-run-attach-failed = не удалось подключиться к сессии ({ $attach }): { $reason }
cli-run-tool-running = выполняется
cli-run-tool-ok = готово
cli-run-tool-error = ошибка
cli-run-tool-backgrounded = в фоне
cli-run-tool-denied = запрещено
cli-run-tool-line = [инструмент] { $title } … { $status }
cli-run-wait-queued = [ожидание] в очереди на слот провайдера
cli-run-wait-retrying = [ожидание] повтор через { $seconds } с · попытка { $attempt }/{ $max } ({ $reason })
cli-run-timeout = не дождались завершения запроса (лимит { $seconds } с)
cli-run-connection-error = ошибка подключения: { $error }
cli-run-attach-error = ошибка подключения к сессии: { $error }
cli-run-override-failed = ошибка { $name }: { $error }
cli-run-stream-closed = поток событий закрылся до завершения запроса
cli-run-stream-closed-after-disconnect = после разрыва связи поток событий закрылся до завершения запроса
cli-run-snapshot-recovery-error = ошибка восстановления из снимка: { $error }

cli-sandbox-bridge-error = sandbox pled: не удалось запустить сетевой relay на 127.0.0.1:{ $port }: { $error }
## pled memory
cli-memory-help-status = Показать настройку embedder, локальные модели и индекс памяти текущей папки (действие по умолчанию).
cli-memory-help-download = Скачать локальную модель эмбеддингов по явному запросу. Сначала показать размер и лицензию, перед установкой проверить контрольную сумму. Недоступно при memory.embedder = "off".
cli-memory-help-model = Идентификатор модели; по умолчанию — local_model из секции [memory], а если не задан — potion-base-8M.
cli-memory-help-reindex = Перестроить общий индекс памяти и индекс текущей папки: удалить все векторы, включая актуальные, и заново обработать каждую запись.
cli-memory-runtime-failed = не удалось создать runtime для команды памяти
cli-memory-cwd-failed = не удалось определить текущую папку
cli-memory-status-failed = не удалось получить статус памяти
cli-memory-reindex-failed = не удалось перестроить индекс памяти
cli-memory-embedder-off = выключен
cli-memory-embedder-local = локальный
cli-memory-embedder-provider = через провайдера
cli-memory-status-embedder = embedder       { $setting }
cli-memory-status-model = модель         { $model }
cli-memory-status-local = локальная модель   { $model } ({ $size }, { $license }, { $state })
cli-memory-installed = установлена
cli-memory-not-downloaded = не скачана
cli-memory-unavailable = недоступен   { $error }
cli-memory-scope-global = общая память
cli-memory-scope-project = память проекта
cli-memory-status-scope = { $scope }: записей: { $entries }, векторов: { $vectors }{ $stale }
cli-memory-status-stale = , устаревших: { $count } (выполните `pled memory reindex`)
cli-memory-unknown-model = неизвестная локальная модель «{ $model }» (доступны: { $known })
cli-memory-download-off = memory.embedder выключен: скачивание отключено (сначала задайте local или provider)
cli-memory-already-installed = Модель { $model } уже установлена
cli-memory-downloading = Скачиваем { $model } ({ $size }, лицензия { $license }) из { $url }
cli-memory-progress = Скачано: { $percent }%  { $file }
cli-memory-install-done = Модель { $model } установлена в { $dir }
cli-memory-enable-hint = Включите её: memory.embedder = "local" (в настройках или секции [memory] файла config.toml)
cli-memory-reindex-off = memory.embedder выключен: нечего индексировать (задайте provider или local)
cli-memory-reindex-scope = { $scope }: обработано: { $embedded }, удалено векторов: { $purged }, без вектора: { $unindexed }
cli-memory-reindex-done = Индекс построен для { $model }
cli-memory-size-mb = { $size } МБ
cli-memory-size-kb = { $size } КБ
cli-memory-no-model = memory.embedding_model не задан: укажите модель эмбеддингов в формате provider/model
cli-memory-unknown-route = неизвестный маршрут модели эмбеддингов «{ $route }»
cli-memory-not-embedding = «{ $route }» не является embedding-моделью
cli-memory-io-error = ошибка работы с файлами памяти: { $error }
cli-memory-http-error = не удалось скачать модель: { $error }
cli-memory-size-mismatch = { $file }: ожидаемый размер — { $expected } байт, получено — { $got }; ничего не установлено
cli-memory-checksum-mismatch = { $file }: контрольная сумма не совпадает (ожидалась { $expected }, получена { $got }); ничего не установлено
cli-memory-model-error = не удалось загрузить локальную модель: { $error }
cli-memory-unknown-local = неизвестная локальная модель «{ $model }»
cli-memory-model-not-downloaded = локальная модель «{ $model }» не скачана; выполните `pled memory download`
cli-memory-provider-config = ошибка настройки провайдера эмбеддингов: { $error }
cli-memory-provider-auth = не удалось пройти аутентификацию у провайдера эмбеддингов: { $error }
cli-memory-provider-rate-limit = провайдер эмбеддингов ограничил частоту запросов: { $error }
cli-memory-provider-usage-limit = лимит использования провайдера эмбеддингов исчерпан: { $error }
cli-memory-provider-http = запрос эмбеддингов не выполнен ({ $status }): { $error }
cli-memory-provider-transport = ошибка подключения к провайдеру эмбеддингов: { $error }
cli-memory-provider-idle = провайдер эмбеддингов не передаёт данные { $seconds } с
cli-memory-provider-content-policy = запрос эмбеддингов заблокирован по правилам контента: { $error }
cli-memory-provider-context-length = превышен допустимый для эмбеддингов размер контекста: { $error }
cli-memory-provider-rejected = запрос эмбеддингов отклонён: { $error }
cli-memory-provider-malformed = некорректный ответ с эмбеддингами: { $error }
cli-memory-cancelled = отменено
cli-memory-provider-region = провайдер эмбеддингов { $provider } недоступен в вашей сети; настройте его прокси в разделе «Настройки → Провайдеры»
cli-memory-response-headers = заголовки ответа
cli-memory-response-first-byte = первый байт
cli-memory-provider-no-response = провайдер эмбеддингов { $provider } не ответил: не получены { $stage } за { $seconds } с
cli-memory-db-error = ошибка базы данных памяти: { $error }
cli-memory-invalid = некорректные данные памяти: { $error }
cli-memory-not-found = записи памяти с id «{ $id }» нет
cli-memory-embedding-error = не удалось получить эмбеддинги: { $error }
