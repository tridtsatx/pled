## Pled Setup (pled-installer.exe): окно установщика и удаления для Windows.

installer-window-title = Установка Pled
installer-brand = УСТАНОВКА PLED
installer-title-install = Pled Harness { $version }
installer-title-uninstall = Удаление Pled Harness
installer-uninstall-intro = Pled будет остановлен. Удалятся программа, ярлык в меню «Пуск», запись в PATH, обработчик ссылок pled:// и запись в «Установленных приложениях».
installer-dir-label = Папка установки
installer-dir-label-uninstall = Установлено в
installer-dir-change = Изменить…
installer-dir-pick = Выберите, куда установить Pled Harness
installer-option-shortcut = Ярлык в меню «Пуск»
installer-option-path = Добавить pled в PATH (для терминалов)
installer-option-links = Открывать ссылки pled:// в Pled Harness
installer-option-purge = Также удалить мои настройки, данные для входа и сессии Pled Harness
installer-button-install = Установить
installer-button-uninstall = Удалить
installer-button-cancel = Отмена
installer-button-close = Закрыть
installer-button-retry = Повторить
installer-button-launch = Запустить Pled
installer-progress-listing = Ищу последнюю версию на { $base }…
installer-progress-download = Загрузка  { $done } / { $total }
installer-progress-download-unknown = Загрузка  { $done }
installer-progress-verify = Проверяю sha256 и запуск на этом компьютере…
installer-progress-place = Устанавливаю pled.exe…
installer-progress-integrate = Добавляю ярлык, запись в PATH и обработчик ссылок…
installer-progress-remove = Удаляю Pled Harness…
installer-done-install = Pled Harness установлен.
installer-done-uninstall = Pled Harness удалён.
installer-error-no-build = Сборка { $variant } не опубликована на { $base }.
installer-error-base = PLED_INSTALL_BASE должен начинаться с https:// или http:// (сейчас { $base }).
installer-error-client = Не удалось настроить соединение: { $error }
installer-error-write = Не удалось записать { $path }: { $error }
installer-error-no-home = Папка локальных данных приложений неизвестна; задайте PLED_INSTALL_DIR.
installer-error-task = Установщик неожиданно остановился: { $error }
installer-error-unsupported = Pled Setup — для Windows. В Linux и macOS выполните: curl -fsSL https://pled.sh | sh
installer-done-path = Откройте новый терминал, чтобы пользоваться командой pled.
installer-silent-installed = Pled Harness установлен: { $path }
installer-error-run = Не удалось запустить { $path }: { $error }
installer-error-integration = pled.exe завершился с ошибкой ({ $status }): { $output }
installer-error-not-installed = В { $dir } Pled Harness не установлен.
installer-error-foreign-exe = Файл { $path } не распознан как Pled Harness. Установщик не станет заменять или удалять его. Выберите другую папку установки.
installer-error-inspect = Не удалось проверить, принадлежит ли файл { $path } Pled Harness: { $error }
installer-error-unsafe-uninstall = Обновите Pled Harness перед удалением. Эта версия может удалить общие данные Pled IDE.
installer-help =
    Pled Setup: устанавливает Pled Harness для текущего пользователя Windows, права администратора не нужны.

    Использование: { $program } [--uninstall] [--silent]

      без аргументов   открыть окно установки
      --uninstall      открыть окно удаления
      --silent         установить (или удалить) с настройками по умолчанию, без окна;
                       результат — в коде выхода
      -h, --help       показать эту справку

    Переменные env: PLED_INSTALL_BASE (сервер релизов, по умолчанию https://pled.sh),
    PLED_INSTALL_DIR (папка, по умолчанию %LOCALAPPDATA%\Programs\Pled).
