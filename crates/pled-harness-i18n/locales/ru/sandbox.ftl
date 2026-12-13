## Sandbox: команда, запрос доступа и настройки
app-cmd-sandbox-help = посмотреть права sandbox, разрешить или отклонить запрос проекта, отозвать разрешение
sandbox-usage = Использование: /sandbox status | show | approve [код] | deny | revoke
sandbox-refreshing = Запросили статус sandbox у daemon. Чтобы увидеть ответ, введите /sandbox show.
sandbox-no-pending = Проект не запрашивает дополнительных прав.
sandbox-denied = Запрос проекта отклонён. Дополнительные права не предоставлены.
sandbox-nothing-to-deny = Нет запросов, которые можно отклонить.
sandbox-nothing-to-revoke = У проекта нет разрешений, которые можно отозвать.
sandbox-unavailable = В этой сессии sandbox недоступен.
sandbox-changed = Файл проекта или запрошенные права изменились. Проверьте их ещё раз: /sandbox status.
sandbox-approve-failed = Не удалось разрешить доступ: { $reason }
sandbox-revoke-failed = Не удалось отозвать разрешение: { $reason }
sandbox-network-on = сеть доступна
sandbox-network-off = сеть отключена
sandbox-network-limited = { $count ->
    [one] доступен только { $count } хост
    [few] доступны только { $count } хоста
   *[other] доступно только { $count } хостов
    }
sandbox-status = sandbox { $mode } · { $network } · проект { $root }
sandbox-degraded-strict = OS sandbox недоступен: { $reason }. Запуск команд запрещён.
sandbox-degraded-default = OS sandbox недоступен: { $reason }. Команды выполняются без изоляции. Файловые инструменты по-прежнему проверяют права доступа.
sandbox-probe-bwrap-missing = утилита bwrap не найдена. Установите пакет `bubblewrap`
sandbox-probe-seatbelt-missing = в этой версии macOS нет утилиты { $tool } для запуска Seatbelt
sandbox-probe-unsupported = на этой платформе пока нет поддержки OS sandbox
sandbox-probe-spawn = не удалось запустить { $tool }: { $error }
sandbox-probe-timeout = время самопроверки { $tool } истекло
sandbox-probe-wait = не удалось дождаться завершения { $tool }: { $error }
sandbox-probe-nested-proc = pled запущен внутри другого sandbox или контейнера, где запрещено повторно монтировать /proc
sandbox-probe-namespaces = в системе запрещено или ограничено создание пространств имён непривилегированными пользователями
sandbox-probe-bwrap-failed = в этой системе bubblewrap не может создать sandbox
sandbox-probe-nested-seatbelt = pled уже запущен в sandbox Seatbelt, а macOS не допускает вложенных sandbox
sandbox-probe-seatbelt-failed = в этой системе Seatbelt не может создать sandbox
sandbox-consent-notice = sandbox: проверьте запрос проекта — /sandbox approve | /sandbox deny
sandbox-warning-notice = { $count ->
    [one] sandbox: { $count } предупреждение — /sandbox status
    [few] sandbox: { $count } предупреждения — /sandbox status
   *[other] sandbox: { $count } предупреждений — /sandbox status
    }
sandbox-warning = Предупреждение: { $warning }
sandbox-tmp-failed = Не удалось создать временный каталог сессии { $path }: { $error }
sandbox-policy-retained = Не удалось обновить правила sandbox. Действуют прежние правила. Причина
sandbox-policy-failed = Не удалось определить правила sandbox: { $reason }
sandbox-policy-blocked = Не удалось определить правила sandbox: { $reason }. До устранения ошибки чтение и запись запрещены.
sandbox-proxy-failed = Не удалось запустить прокси sandbox: { $error }. Команды, которым нужен доступ к разрешённым хостам, не запускаются.
sandbox-proxy-missing = Для доступа к разрешённым хостам нужен прокси сессии, но он не запущен.
sandbox-setup-failed = Не удалось настроить sandbox: { $error }
sandbox-pending = В файле { $file } проект запрашивает дополнительные права:
sandbox-read = Чтение
sandbox-write = Запись
sandbox-hosts = Доступ к хостам
sandbox-confirm = Чтобы предоставить эти права, введите /sandbox approve { $sha }
sandbox-approved = Запрос проекта одобрен. Чтобы отозвать разрешение, введите /sandbox revoke.
sandbox-incomplete = Не удалось показать список целиком. Одобрить такой запрос нельзя.
sandbox-builtin = встроенный список
sandbox-bad-entry = { $origin }: запись «{ $entry }» в списке { $list } пропущена: { $reason }
sandbox-list-limit = { $origin }: в списке { $list } учитываются только первые { $limit } записей. Остальные пропущены.
sandbox-file-ignored = Файл sandbox проекта не применяется: { $reason }
sandbox-root-denied = Проект { $root } находится в каталоге { $rule }, доступ к которому запрещён.
sandbox-worktree-unverified = Не удалось проверить ссылку на Git worktree в { $file }: { $reason }. Чтобы Git мог записывать данные в репозиторий, добавьте его каталог в sandbox.allow_write.
sandbox-more-warnings = Ещё предупреждений: { $count }
settings-sandbox-project = Файл sandbox проекта
settings-sandbox-scope = Разрешение действует только для перечисленных прав в проекте { $project }. Если изменится файл или цель символьной ссылки, потребуется новое разрешение.
settings-sandbox-session = Текущая сессия
settings-sandbox-waiting = Ждём ответа daemon…
settings-sandbox-approve = Разрешить
settings-sandbox-deny = Отклонить
settings-sandbox-approved = Права из файла sandbox проекта предоставлены
settings-sandbox-revoke = Отозвать разрешение
settings-sandbox-warnings = Предупреждения
