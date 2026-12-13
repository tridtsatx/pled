## Терминальный интерфейс. Ключи начинаются с `tui-<экран>-`.

## Подвал, строка 2: подсказки клавиш и слова-статусы рядом с ними.

tui-footer-hint-search = { $key } поиск
tui-footer-hint-models = { $key } модели
tui-footer-stop-all = остановить всё
tui-footer-ctrl-c-twice = ctrl+c ещё раз: выход · ctrl+d: выход
tui-footer-esc-turn = ещё раз: остановить запрос
tui-footer-esc-all = ещё раз: остановить всё
tui-footer-connecting = подключение
tui-footer-reconnecting = переподключение
tui-footer-attempt = (попытка { $attempt })
tui-footer-disconnected = нет связи: { $reason }
tui-footer-permission = разрешение:
tui-footer-permission-keys = y разрешить · a до конца сессии · n запретить · e пояснить
tui-footer-follow = СЛЕЖЕНИЕ
tui-footer-name-main = основной
tui-footer-name-agent = агент
tui-footer-name-task = задача
tui-footer-cycle = ({ $key }: следующий)
tui-footer-verb-open = открыть
tui-footer-verb-follow = следить
tui-footer-verb-clear = снять выбор
tui-footer-verb-pause = пауза
tui-footer-verb-release = не следить
tui-footer-verb-back = назад
tui-footer-verb-stop = стоп
tui-footer-verb-scroll = прокрутить
tui-footer-verb-kill = завершить
tui-footer-agents-done = { $count ->
    [one] { $count } агент закончил
    [few] { $count } агента закончили
    [many] { $count } агентов закончили
   *[other] { $count } агента закончили
}
tui-footer-agents-running = { $count ->
    [one] ← { $count } агент
    [few] ← { $count } агента
    [many] ← { $count } агентов
   *[other] ← { $count } агента
}
tui-footer-background = { $count } в фоне

# Что режим разрешает агенту, строка 2 подвала. Названия режимов (Build, Auto, Plan, Bypass) не переводятся.
tui-mode-build = спрашивать перед правками и командами
tui-mode-auto = правки и безопасные команды без вопросов
tui-mode-plan = только чтение, планирование
tui-mode-bypass = проверки разрешений отключены
tui-mode-name-build = Build
tui-mode-name-auto = Auto
tui-mode-name-plan = Plan
tui-mode-name-bypass = Bypass

## Подвал, строка 1: статусная строка сессии.

tui-status-no-session = нет сессии
tui-status-context = ctx
tui-status-context-of = { $percent }% из { $window }
tui-status-tokens = tok
