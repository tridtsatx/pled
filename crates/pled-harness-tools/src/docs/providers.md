# Providers

Routes, providers, login, ZDR, context windows.

## Routes
A model is addressed as a `provider/model` route. The split is at the first `/`
when the prefix is a provider id: `openrouter/openai/gpt-5.5` is model
`openai/gpt-5.5` on `openrouter`. A bare name goes to the provider that declares
it as `default_model` (highest `priority`, then id), else the default
route's provider, else the first one. The default
route is `provider.default`, else a provider's `default_model`.

`agent models` lists chat models (`query` filters). The user switches with
`/model` and `/effort`; you cannot. Subagents: pled://docs/subagents.

## Built-in providers
Usable once the key variable is set or `/login <id>` done. Plans, `-cn`, `-intl` have own ids and keys:
- `openai` (ChatGPT login), `openai-api`, `openrouter`, `gemini`, `devin`
- `anthropic`: Claude API, key only; a Claude subscription is `claude-sub`
  (user's `claude` CLI)
- `moonshot`, `kimi-code[-global]`, `zai`, `zai-coding`, `zhipuai[-coding-plan]`,
  `opencode-zen`, `opencode-go`; `opencode` free tier, always present; local
  `ollama`, `lmstudio` (after `/login`)
- Pay-per-token: `deepseek`, `xai`, `groq`, `cerebras`, `mistral`, `togetherai`,
  `fireworks-ai`, `deepinfra`, `nebius`, `chutes`, `synthetic`, `huggingface`,
  `nvidia`, `siliconflow`, `ollama-cloud`, `minimax`, `alibaba`
- Plans: `minimax-coding-plan`, `alibaba-coding-plan`, `alibaba-token-plan`,
  `volcengine-coding-plan`, `tencent-token-plan`, `stepfun-step-plan`

`/login [provider]` signs in by OAuth or a pasted key (kept in `auth.json`). A
key comes from `api_key`, then `api_key_env`, then `auth.json`.

## Custom providers
`[providers.<id>]` in `providers.toml` next to `config.toml`; the same id
replaces a built-in. Every field is optional:
- `dialect` — `openai_compatible` (default), `anthropic`, `codex`, `devin`,
  `opencode_zen`.
- `base_url`, `path` (appended; `{model}` is filled in).
- `api_key_env` (variable name), `api_key` (inline), `headers`, `extra_body`.
- `catalog = true` — list models via `GET /models`.
- `default_model`, `priority` (higher wins a bare name), `fallbacks` (ids tried
  in order when this provider cannot serve a route; no loops).
- `[[providers.<id>.models]]`: `id`, `display_name`, `context_window`,
  `reasoning`, `efforts`, `max_output_tokens`, `vision`, `supports_tools`, `tier`, `zdr`;
  provider-wide `context_window`, `reasoning`, `effort_map`, `timeouts`.
- `[providers.<id>.compat]`: `thinking_mode` (auto|never|always),
  `apply_patch_tool_type`, `web_search_tool_type`, `tool_result_mode`,
  `image_transport`, `omit_max_output_tokens`; unknown keys fail the load.
- `proxy` — also under `[provider]`: an `http`, `https`, `socks5(h)` URL, or
  `"none"` for direct; else the `*_PROXY` variables apply.

A built-in id's table without `base_url` overrides only the keys it sets.

## Network
`[network]`: resolver (`dns.*`, DoH/DoT), `ip_family`, `autotune`.

## Context window
First known wins: the model entry's `context_window`, the provider's `/models`,
the reference catalog, the provider's `context_window`,
`context.default_context_window`.

## Zero-data-retention
`zdr` is `always`, `session` (`alt+z` toggles per session) or
`off`. While active, only routes the user flagged `zdr_capable` in the `/model`
picker carry conversation content; MCP sampling
is refused. Network tools, MCP tools, subagents: denied, `zdr_blocked: …`.
ZDR also comes from the catalog (opencode Go), `zdr = true` on a model or
provider, or a local provider; `privacy.zdr_only`: pled://docs/settings/privacy.
Model tiers and `[roles]`: pled://docs/settings/roles.

## Your rules
- Never read `providers.toml`, `auth.json` or a key variable's value; never
  print or ask for a key (reading asks the user; values are redacted too,
  pled://docs/permissions).
- To add a provider, give the user TOML with `api_key_env` naming a
  variable they set; they edit the file or use `/login`.
