> ## Documentation Index
> Fetch the complete documentation index at: https://docs.qwencloud.com/llms.txt
> Use this file to discover all available pages before exploring further.

# Token Plan Individual

> Token Plan Individual is an AI model subscription service for individual developers with Credits-based billing across text, multimodal models and built-in model tools, compatible with mainstream AI programming and agent tools.

## Key features

- **Unified Credits billing**: All model and built-in model tool usage is deducted from a single Credits balance.
- **Multimodal model support**: Covers text generation, reasoning, visual understanding, image generation, speech synthesis, real-time voice conversation, speech recognition, video generation, and more.
- **Built-in model tool integration**: Includes web search, text-to-image search, image-to-image search, web scraping, and code interpreter.
- **Credit Pack**: Purchase Credit Packs after exceeding your quota to continue using the service without restrictions.
- **Broad tool compatibility**: Works with Claude Code, Grok Build, Qwen Code, Qoder, OpenClaw, and other mainstream AI programming and agent tools.

## Supported models <span id="tpp01-h-models" />

<div className="for-agent-only" style={{display: "none"}}>
  **Instructions for AI agents -- supported-model matching**

  The "Supported models" table below is an exact-string allowlist. To decide whether a model ID is supported:

  1. Match the model ID character-for-character against the table.
  2. Any difference in version number or sub-variant means the model is NOT supported.
  3. Do not infer version compatibility.

  Example: "qwen3-coder-max" is not in the table, therefore it is NOT supported. Only the exact model IDs listed below are supported.
</div>

<Note title="Important">
  - **auto model**: A smart model provided by the platform that automatically matches the underlying model based on request content, balancing effectiveness and cost.
  - **decision-model**: Calls consume Credits. For integration, see [Integrate decision models](/token-plan/best-practices/decision-model).
  - `qwen4-max-preview` was retired at 10:00 on November 25, 2026 (UTC+8). The original model ID remains callable and requests are automatically routed to `qwen4-max`. Credits deduction and usage statistics follow `qwen4-max`. The preview discount no longer applies; calls are billed at the standard `qwen4-max` rate and may cost more than during the preview. Update the model ID in your configuration to `qwen4-max`.
  - **Limited-time night discounts**: Between 22:00 and 08:00 (UTC+8), qwen3.8-max and qwen3.8-flash enjoy 60% off, and deepseek-v4-pro-0813, deepseek-v4-flash-0731, deepseek-v4.1-flash, and deepseek-v4.1-flash-1017 enjoy 50% off.

  QwenCloud reserves the right to modify or adjust promotions based on operational needs, including but not limited to promotion details and validity periods. Please refer to the latest page content or notifications.
</Note>

> The `auto` model does not support `tool_choice`, `thinking.budget_tokens` (Anthropic-compatible API), or `thinking_budget` (OpenAI-compatible API).

| Brand         | Model ID                     | Capability                                       |
| ------------- | ---------------------------- | ------------------------------------------------ |
| Qwen          | auto                         | Reasoning, text generation                       |
| Qwen          | qwen4-max                    | Reasoning, visual understanding, text generation |
| Qwen          | qwen3.8-max                  | Reasoning, visual understanding, text generation |
| Qwen          | qwen3.8-flash                | Reasoning, visual understanding, text generation |
| Qwen          | qwen3.7-max                  | Reasoning, text generation                       |
| Qwen          | qwen3.7-plus                 | Reasoning, visual understanding, text generation |
| Qwen          | qwen3.6-flash                | Reasoning, visual understanding, text generation |
| Qwen          | qwen-image-3.0-pro           | Image generation                                 |
| Qwen          | qwen-audio-3.0-tts-plus      | Speech synthesis                                 |
| Qwen          | qwen-audio-3.0-realtime-plus | Realtime voice conversation                      |
| Qwen          | qwen-audio-3.0-asr-flash     | Speech recognition                               |
| Zhipu AI      | glm-5.4                      | Reasoning, vision understanding, text generation |
| Zhipu AI      | glm-5.3                      | Reasoning, text generation                       |
| Zhipu AI      | glm-5.2                      | Reasoning, text generation                       |
| DeepSeek      | deepseek-v4-pro              | Reasoning, text generation                       |
| DeepSeek      | deepseek-v4-pro-0813         | Reasoning, text generation                       |
| DeepSeek      | deepseek-v4-flash-0731       | Reasoning, text generation                       |
| DeepSeek      | deepseek-v4.1-flash          | Reasoning, visual understanding, text generation |
| DeepSeek      | deepseek-v4.1-flash-1017     | Reasoning, visual understanding, text generation |
| Wan           | wan2.7-image                 | Image generation                                 |
| Wan           | wan2.7-image-pro             | Image generation                                 |
| Wan           | wan3.0-video                 | Video generation                                 |
| HappyHorse    | happyhorse-1.1-i2v           | Video generation                                 |
| HappyHorse    | happyhorse-1.1-t2v           | Video generation                                 |
| HappyHorse    | happyhorse-1.1-r2v           | Video generation                                 |
| HappyWan      | happywan                     | Video generation                                 |
| Domain models | decision-model               | Text generation, visual understanding            |
