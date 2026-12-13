# `pled windows-integration install|uninstall`: то, что запускают install.ps1 и запись
# «Установленные приложения» в Windows. Каждый шаг печатается как "  + <строка>".

win-integration-shortcut-description = Pled Harness: агент для программирования
win-integration-no-exe = { $path } не файл
win-integration-registry-failed = не удалось записать раздел реестра HKCU\{ $key }: { $error }
win-integration-shortcut-failed = не удалось создать ярлык в меню «Пуск»: { $error }
win-integration-remove-failed = не удалось удалить { $path }: { $error }
win-integration-path-added = { $dir } добавлен в пользовательский PATH (изменение действует в новых терминалах)
win-integration-path-present = { $dir } уже есть в пользовательском PATH
win-integration-path-removed = { $dir } убран из пользовательского PATH
win-integration-shortcut = ярлык в меню «Пуск»: { $path }
win-integration-shortcut-removed = ярлык в меню «Пуск» удалён: { $path }
win-integration-links = ссылки pled:// открываются в Pled Harness
win-integration-links-removed = обработчик ссылок pled:// удалён
win-integration-entry = Pled Harness добавлен в «Параметры > Приложения > Установленные приложения», оттуда его можно удалить
win-integration-entry-removed = запись Pled Harness удалена из «Установленных приложений»
win-integration-daemon-stopped = daemon остановлен
win-integration-daemon-stopped-busy = daemon остановлен до завершения работы ({ $work })
win-integration-daemon-stop-failed = не удалось остановить daemon ({ $error }); pled.exe может остаться, пока daemon не завершится
win-integration-data-kept = папка { $path } сохранена (настройки, данные для входа и сессии); чтобы удалить её, добавьте --purge
win-integration-data-removed = папка { $path } удалена
win-integration-program-removed = { $path } удалится сразу после выхода из этой программы
win-integration-program-removed-restart = { $path } удалится при следующей перезагрузке
win-integration-program-remove-by-hand = не удалось удалить { $path } ({ $error }); удалите вручную
