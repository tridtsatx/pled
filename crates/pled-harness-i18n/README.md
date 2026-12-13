# pled-harness-i18n

Everything a person reads in Pled Harness (GUI, TUI, human CLI messages) comes from here, as
[Fluent](https://projectfluent.org) messages. English and Russian are embedded in the binary;
the user can add a language or override single messages.

## Never translated

- What goes to the model: system prompts, tool descriptions, tool results.
- Logs (`log::...`), tracing, panic messages.
- Command names (`/config`, `pled i18n`), config keys (`ui.language`), flag names, protocol fields.
- Product names (Pled Harness, Zed, GPUI), model and provider names.
- `clap` help text of the CLI stays English for now.

## Using a message

```rust
use pled_harness_i18n::t;

let title = t!("settings-title");                       // String
let found = t!("files-found", count = n, dir = &name);  // placeables
```

- `t!` takes a **string literal** key. A test scans every crate's production sources for
  `t!("...")`, `key!("...")`, `tr("...")` and fails when the key is not in `locales/en/`, or when the
  arguments given differ from the `{ $placeables }` of the English text. Tests (`*_tests.rs`,
  `tests/`) are not scanned and may use any key.
- A key kept as data (a table of labels, an enum method) goes through `key!("...")` and is resolved
  later with `pled_harness_i18n::tr(key)`, so the scan still sees it.
- A key built at run time (`tr_or(&format!("registry-{slug}-label"), english)`) is invisible to the
  scan; give it its own test (see `settings_catalog_tests.rs`).
- Lookups are cheap enough for a render path (a lock-free load and the formatting). They return
  `String`; do not cache the result across a language change. A cache of translated text should
  remember `pled_harness_i18n::generation()` and rebuild when it moves (the TUI's `RenderContext` does).
- A message missing from the language falls back to English **per message**; one missing from
  English shows its key (never a panic, and the test above catches it).

## Adding a string

1. Pick the area file (below) and add the English message to `locales/en/<area>.ftl`.
2. Add the Russian one to `locales/ru/<area>.ftl` (same id, same placeables). A new `.ftl` file is
   embedded automatically (`build.rs`), no list to edit. Never put a message in two files.
3. Use it with `t!("id", ...)`.
4. `cargo test -p pled-harness-i18n` checks: every English id exists in Russian, Russian has no extra id,
   the placeables match, every id used in code exists, no Cyrillic in English files.

## Files and ids

One file per area and language, so parallel work does not collide. An id starts with its area prefix:

| file | prefix | what |
|---|---|---|
| `common.ftl` | `common-`, `lang-name` | words every frontend shares (reset, apply, on, off) |
| `registry.ftl` | `registry-` | tab, group and entry names of the settings registry |
| `app.ftl` | `app-` | texts built in pled-harness-app for all clients (errors, toasts, commands) |
| `cli.ftl` | `cli-<command>-` | human messages of the `pled` command line |
| `tui.ftl` | `tui-<screen>-` | the terminal UI (footer, status, menus, dialogs) |
| `gui-settings.ftl` | `settings-` | the GUI Settings view |
| `gui-transcript.ftl` | `transcript-` | transcript, tool cards, markdown, diffs |
| `gui-shell.ftl` | `shell-` | window chrome, sidebar, tabs, toasts, remote windows |
| `gui-overlays.ftl` | `overlay-<name>-` | palettes, model picker, prompts, permissions |
| `gui-composer.ftl` | `composer-` | the input box, its footer, attachments |
| `installer.ftl` | `installer-` | Pled Setup, the Windows installer window |

A big area may split into more files (`tui-menus.ftl`, ...): create the file in `en/` and `ru/`.

Id shape: lowercase words joined by hyphens, `area-screen-thing[-detail]`
(`settings-appearance-theme-dark`). Say what the text *is*, not what it says (`-title`, `-hint`,
`-placeholder`, `-button-apply`), so a rewording does not rename it.

## Placeables and plurals

```ftl
files-found = { $count ->
    [one] { $count } file in { $dir }
   *[other] { $count } files in { $dir }
}
```

```ftl
files-found = { $count ->
    [one] { $count } файл в { $dir }
    [few] { $count } файла в { $dir }
    [many] { $count } файлов в { $dir }
   *[other] { $count } файла в { $dir }
}
```

- Pass the number as a number (`count = items.len()`), never `.to_string()`: the plural category
  comes from it. English needs `one` and `other`; Russian needs `one`, `few`, `many` and `other`.
- The same `{ $names }` in every language. Word order moves with the placeable; do not build a
  sentence from pieces in Rust (`t!("a") + " " + t!("b")`) when the order may differ: one message.
- Terms (`-brand`) are not used: write the product name into the text.
- Isolation marks are off, so a placeable adds no invisible characters.
- Text that starts with a space, `[`, `*` or `.` on a continuation line, and a literal `{`/`}`, need
  Fluent escaping: `{ "{" }`. Keep leading and trailing spaces in Rust, around the call.
- A comment `# ...` right above a message is a note for translators (where it is shown, what a
  placeable is). `## ...` is a section comment.

## Style of the Russian text

Natural interface Russian. Use the common Russian word where there is one («настройки», «вкладка»,
«поиск», «вставить»); keep product names, key chords (`ctrl+c`), config keys and code identifiers
as they are. Short words in narrow places (the TUI footer, buttons): «ток.», «конт.» are fine there.

## Settings registry text

`crates/pled-harness-config/src/registry.rs` keeps the English `label` and `description` of every setting
(they are also the fallback). A translation entry is `registry-<dotted-key-with-dashes>-label` /
`-desc` in `registry.ftl` (`ui.show_thinking` → `registry-ui-show-thinking-label`); a `\n` in a
description is a line break. A test keeps the English file equal to the registry for the tabs listed
in `TRANSLATED_TABS` (`crates/pled-harness-app/src/settings_catalog_tests.rs`): add a tab there when you
translate it. Read them through `pled_harness_app::settings_catalog::{entry_label, entry_summary,
entry_detail, tab_label, group_name, apply_label}`.

## Languages and the user's files

- Language: `[ui] language = "auto" | "en" | "ru" | "<code of a user file>"`, Settings → Appearance →
  Language, applied live. `auto` follows the OS (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG` on Linux,
  the preferred languages on macOS). A requested `ru-RU` is served by `ru`, `pt` by `pt-BR`.
- `<config dir>/locales/<code>.ftl` adds the language `<code>` or overrides single messages of an
  embedded one, on top of it. A message the file lacks is shown in English. The file may define
  `lang-name = ...` to name itself in the picker.
- `pled i18n` lists the languages, `pled i18n export [LANG] [-o FILE]` writes the template,
  `pled i18n check FILE` lists missing messages, unknown ids and changed placeables.

## Tests and global state

`pled_harness_i18n::set_language` swaps the process-wide language. A test in another crate must not call
it (tests run in parallel in one process): build a `Localizer` instead
(`Localizer::load("ru", &UserFiles::default())`) and call `.get(key, &args)`. The tests of this
crate that touch the global take a lock.
