## Слова, общие для всех интерфейсов. Ключи начинаются с `common-`.

# Название языка на нём самом, показывается в списке языков.
lang-name = Русский

common-reset = Сбросить
common-apply = Применить
common-clear = Очистить
common-on = вкл
common-off = выкл
common-default = по умолчанию
common-ago-now = только что
common-ago-minutes = { $count } мин назад
common-ago-hours = { $count } ч назад
common-ago-days = { $count } дн назад

common-mcp-call-title = Вызов MCP: { $name }
common-mcp-call-detail =
    Сервер: { $server }
    Инструмент: { $tool }
    Аргументы: { $arguments }
common-subagent-route-title = Разрешить маршрут субагента { $route }?
common-subagent-route-detail = Маршрут субагента { $route } отличается от маршрута оркестратора { $from }
common-sandbox-windows-partial = В Windows доступ команд к файлам ограничен через ACL. Общие каталоги могут остаться доступны даже в режиме strict. ОС не изолирует сеть: ограничения действуют только для программ, которые учитывают настройки proxy и offline-режима.
common-sandbox-windows-failed = Не удалось проверить sandbox в Windows: { $error }. ОС не изолирует сеть
common-sandbox-windows-no-roots = Команда не запущена: не удалось определить разрешённые каталоги песочницы Windows.
common-sandbox-default-unavailable = Sandbox ОС недоступен: { $reason }. Команды выполняются без изоляции. Для файловых инструментов проверки по-прежнему действуют (sandbox.mode в разделе «Настройки → Sandbox»).
common-sandbox-strict-unavailable = Sandbox ОС недоступен: { $reason }. В режиме strict запуск команд без изоляции запрещён. Устраните причину или смените sandbox.mode на default либо off в разделе «Настройки → Sandbox».
common-sandbox-no-proxy = На этой платформе недоступен сетевой relay для sandbox. Команды, которым он нужен, не запускаются.
