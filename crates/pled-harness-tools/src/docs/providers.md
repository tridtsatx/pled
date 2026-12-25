# Providers

## Routes
Models use `provider/model`. Split at the first `/` when the prefix is a provider id (`openrouter/openai/gpt-5.5` -> `openai/gpt-5.5` on `openrouter`). Bare names pick the provider declaring `default_model` (highest `priority`, then id), else the default route's provider, else the first. Default route: `provider.default`, else a provider's `default_model`.
`agent models` lists chat models (`query` filters). Only the user switches via `/model` and `/effort`. Subagents: pled://docs/subagents.

## Built-in providers
Usable with the key env var set or `/login <id>`. Plans, `-cn`, `-intl` have separate ids/keys:
- `openai` (ChatGPT login), `openai-api`, `openrouter`, `gemini`, `devin`
- `anthropic` (API key; subscription is `claude-sub` via `claude` CLI)
- `moonshot`, `kimi-code[-global]`, `zai`, `zai-coding`, `zhipuai[-coding-plan]`, `opencode-zen`, `opencode-go`, `opencode` (free tier), `ollama`, `lmstudio` (after `/login`)
- Pay-per-token: `deepseek`, `xai`, `groq`, `cerebras`, `mistral`, `togetherai`, `fireworks-ai`, `deepinfra`, `nebius`, `chutes`, `synthetic`, `huggingface`, `nvidia`, `siliconflow`, `ollama-cloud`, `minimax`, `alibaba`
- STT: `deepgram`, `elevenlabs`, OpenAI-compatible on `openai-api`, `groq`, `mistral`, `togetherai`, `fireworks-ai`, `deepinfra`, `siliconflow`, `siliconflow-cn`, `zai`, `zhipuai`, `alibaba`, `alibaba-cn`, and audio chat models (`gemini`, `openrouter`, `qwen3-asr-flash`)
- Plans: `minimax-coding-plan`, `alibaba-coding-plan`, `alibaba-token-plan`, `volcengine-coding-plan`, `tencent-token-plan`, `stepfun-step-plan`

`/login [provider]` signs in via OAuth or pasted key (`auth.json`). Keys resolve: `api_key`, `api_key_env`, `auth.json`.

## Custom providers
`[providers.<id>]` in `providers.toml` next to `config.toml`; matching id overrides a built-in (omitting `base_url` overrides only given keys):
- `dialect`: `openai_compatible` (default), `anthropic`, `codex`, `devin`, `opencode_zen`, `deepgram`, `elevenlabs`.
- `base_url`, `path` (`{model}` substituted), `stt_path`, `stt_url`.
- `api_key_env`, `api_key`, `headers`, `extra_body`, `catalog = true` (`GET /models`).
- `default_model`, `priority`, `fallbacks` (no loops).
- `[[providers.<id>.models]]`: `id`, `display_name`, `context_window`, `reasoning`, `efforts`, `max_output_tokens`, `vision`, `audio`, `kind` (`chat`, `stt`, ...), `supports_tools`, `tier`, `zdr`; provider-wide `context_window`, `reasoning`, `effort_map`, `timeouts`.
- `[providers.<id>.compat]`: `thinking_mode` (`auto|never|always`), `apply_patch_tool_type`, `web_search_tool_type`, `tool_result_mode`, `image_transport`, `omit_max_output_tokens` (unknown keys fail load).
- `proxy` (also `[provider]`): `http`/`https`/`socks5(h)` URL, `"none"`, or `*_PROXY`.

## Network & voice
`[network]`: resolver (`dns.*`, DoH/DoT), `ip_family`, `autotune`.
`[voice]`: `model`, `language`, `input_mode` (`both|toggle|hold`), `transport` (`auto|streaming|batch`), `auto_send`, `max_duration_secs` (`5..=300`), `device`.

## Context window
First known wins: model `context_window`, `/models`, reference catalog, provider `context_window`, `context.default_context_window`.

## Zero-data-retention
`zdr`: `always`, `session` (`alt+z`), `off`. Active ZDR allows only `zdr_capable` routes in `/model`; MCP sampling is refused; network, MCP and subagent tools deny with `zdr_blocked: …`. ZDR also derives from catalog (`opencode-go`), `zdr = true`, or local providers. See pled://docs/settings/privacy and pled://docs/settings/roles.

## Rules
- Never read `providers.toml`, `auth.json` or key env vars; never print or ask for keys (redacted; pled://docs/permissions).
- For new providers, output TOML using `api_key_env`; the user edits the file or runs `/login`.
