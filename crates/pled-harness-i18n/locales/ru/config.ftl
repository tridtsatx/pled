## Проверка конфига. Перед сообщением выводится ключ.
config-unknown = неизвестный ключ, игнорируется
config-unknown-provider-dialect = неизвестный диалект, провайдер пропущен
config-unknown-suggestion = неизвестный ключ, игнорируется; вы имели в виду { $key }?
config-agent-deprecated = ключ устарел и игнорируется: субагенты наследуют модель и уровень рассуждений родительского агента
config-ceiling-set = ключ устарел; действует ограничение limits.max_provider_concurrency
config-ceiling-migrated = ключ устарел; вместо него используется limits.max_provider_concurrency = { $ceiling }
config-thinking-overridden = ключ переименован в ui.show_thinking; новый ключ уже задан и имеет приоритет, удалите ui.thinking
config-thinking-renamed = значение сохранено; переименуйте ключ в ui.show_thinking
config-dead-limit = ключ игнорируется: Pled Harness не применяет это ограничение
config-repaired = { $reason }; пока вы не исправите файл, используется { $chosen }
config-split-migrated = разделы [providers] и [keys] перенесены в providers.toml и keybindings.toml; оригинал сохранён в config.toml.bak

## Проверка настроек
config-setting-unknown = неизвестная настройка: { $key }
config-invalid-setting = ошибка в настройке { $key }: { $reason }
config-invalid-bool = неверное логическое значение «{ $value }»: укажите true или false
config-invalid-integer = «{ $value }» — не целое число
config-integer-range = целое число { $value } вне диапазона { $min }..={ $max }
config-invalid-float = «{ $value }» — не число
config-float-range = число { $value } вне диапазона { $min }..={ $max }
config-invalid-option = недопустимое значение «{ $value }»: выберите одно из следующих значений: { $options }
config-invalid-ups = неверное количество обновлений в секунду «{ $value }»: укажите auto, dynamic или число в диапазоне { $range }
config-invalid-fusion = неверная пара моделей Fusion «{ $value }»: ожидается planner/model -> implementer/model
config-not-editable = настройку «{ $key }» нельзя изменить напрямую; используйте { $command }
config-invalid-duration = неверная длительность «{ $value }»: укажите число с суффиксом s, m, h или d (90s, 30m, 2h)
config-invalid-model = неверная запись allowed_models «{ $value }»: укажите provider/model или provider/*, не более { $max } символов без пробелов и управляющих символов
config-invalid-relay = неверный адрес ретранслятора «{ $value }»: укажите wss://host[/path] (ws:// только для локального адреса), не более { $max } символов без пробелов, учётных данных, строки запроса и фрагмента
config-invalid-instruction = неверное имя файла инструкций «{ $value }»: укажите только имя файла без пути
config-invalid-sandbox-path = Недопустимый путь { $value }: укажите непустой абсолютный путь, ~/ или $VAR, не более { $max } символов, без управляющих символов и ~user.
config-skill-list-limit = Максимальное число имён в списке skills: { $limit }.
config-skill-name-long = Имя skill «{ $value }» длиннее { $max } символов.
config-exceeds = значение { $value } превышает ограничение { $key }={ $ceiling }

## Файлы, переменные окружения и правки конфига
config-read = не удалось прочитать { $path }: { $error }
config-write = не удалось записать { $path }: { $error }
config-parse = ошибка в конфиге { $path }: { $error }
config-env = неверное значение переменной окружения { $var }={ $value }
config-socket-length = длина пути к сокету { $path } — { $len } байт, на этой платформе допустимо не более { $max }
config-provider-edit = ошибка в конфиге { $path }: providers.{ $id }: { $reason }
config-provider-exists = такой провайдер уже есть
config-provider-gone = провайдер больше не существует
config-providers-table = ожидается таблица providers
config-provider-table = ожидается таблица провайдера
config-models-array = ожидается массив моделей
config-empty-item = нельзя записать пустой элемент

## Предупреждения о теме терминала
config-theme-parse = не удалось разобрать файл темы { $path }: { $error }
config-theme-read = не удалось прочитать файл темы { $path }: { $error }
config-theme-unknown = неизвестная тема «{ $name }», используется «{ $fallback }»
config-theme-color = некорректный цвет «{ $value }» для параметра «{ $key }»
