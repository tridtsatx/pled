## Config checks. The caller prefixes each issue with its dotted key.
config-unknown = unknown key, ignored
config-unknown-provider-dialect = unknown dialect, provider skipped
config-unknown-suggestion = unknown key, ignored; did you mean { $key }?
config-agent-deprecated = deprecated, ignored: subagents inherit the parent model and effort
config-ceiling-set = deprecated; limits.max_provider_concurrency is in force
config-ceiling-migrated = deprecated; using it as limits.max_provider_concurrency = { $ceiling }
config-thinking-overridden = renamed to ui.show_thinking, which is also set and takes precedence; remove ui.thinking
config-thinking-renamed = renamed to ui.show_thinking; the value was kept, rename the key
config-dead-limit = ignored: Pled Harness does not enforce this limit
config-repaired = { $reason }; using { $chosen } until you edit the file
config-split-migrated = moved [providers] and [keys] to providers.toml and keybindings.toml; original kept as config.toml.bak

## Setting validation. Keep TOML values, keys and commands verbatim.
config-setting-unknown = unknown setting: { $key }
config-invalid-setting = invalid { $key }: { $reason }
config-invalid-bool = invalid boolean '{ $value }': expected 'true' or 'false'
config-invalid-integer = invalid integer '{ $value }'
config-integer-range = integer { $value } out of range ({ $min }..={ $max })
config-invalid-float = invalid float '{ $value }'
config-float-range = float { $value } out of range ({ $min }..={ $max })
config-invalid-option = invalid option '{ $value }': expected one of { $options }
config-invalid-ups = invalid updates per second '{ $value }': expected 'auto', 'dynamic', or { $range }
config-invalid-fusion = invalid fusion pair '{ $value }': expected 'planner/model -> implementer/model'
config-not-editable = setting '{ $key }' cannot be edited directly; use { $command }
config-invalid-duration = invalid duration '{ $value }': expected a number with s, m, h or d (90s, 30m, 2h)
config-invalid-model = invalid allowed_models entry '{ $value }': use provider/model or provider/*, up to { $max } characters without spaces or control characters
config-invalid-relay = invalid relay URL '{ $value }': use wss://host[/path] (ws:// only for loopback), up to { $max } characters without spaces, credentials, query or fragment
config-invalid-instruction = invalid instruction file '{ $value }': expected a bare file name, not a path
config-invalid-sandbox-path = Invalid path { $value }: use a nonempty absolute, ~/ or $VAR path up to { $max } characters, without control characters or ~user.
config-skill-list-limit = A skill list can contain at most { $limit } names.
config-skill-name-long = Skill name '{ $value }' is longer than { $max } characters.
config-exceeds = { $value } exceeds { $key }={ $ceiling }

## Files, environment and config edits
config-read = cannot read { $path }: { $error }
config-write = cannot write { $path }: { $error }
config-parse = invalid config { $path }: { $error }
config-env = invalid environment override { $var }={ $value }
config-socket-length = socket path { $path } is { $len } bytes, this platform allows at most { $max }
config-provider-edit = invalid config { $path }: providers.{ $id }: { $reason }
config-provider-exists = provider already exists
config-provider-gone = provider no longer exists
config-providers-table = expected a providers table
config-provider-table = expected a provider table
config-models-array = expected an array of models
config-empty-item = an empty item cannot be written

## Terminal theme warnings
config-theme-parse = failed to parse theme file { $path }: { $error }
config-theme-read = failed to read theme file { $path }: { $error }
config-theme-unknown = unknown theme '{ $name }', falling back to '{ $fallback }'
config-theme-color = unparsable colour '{ $value }' for override '{ $key }'
