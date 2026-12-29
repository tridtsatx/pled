//! Builtin pay-per-token providers beyond the core table: model vendors' own APIs
//! and inference gateways. Ids follow models.dev, so the reference catalog's prices
//! and limits attach ([`crate::reference::enrich`]). Fallback models are shown only
//! when `/models` is unreachable. URLs and key variables are from each vendor's
//! docs, cross-checked against models.dev; a region whose keys differ is its own id
//! with its own variable.

use crate::builtin::{BuiltinProvider, model};
use crate::builtin_compat::{DASHSCOPE_COMPAT, DEEPSEEK_COMPAT, MISTRAL_COMPAT};
use crate::compat::{Compat, ReasoningHistory};
use crate::limits::QuotaKind;
use pled_harness_types::ProviderDialect;

pub(crate) static GATEWAY_PROVIDERS: &[BuiltinProvider] = &[
    BuiltinProvider::api(
        "deepseek",
        "DeepSeek",
        "https://api.deepseek.com",
        "DEEPSEEK_API_KEY",
        &[
            model("deepseek-v4-pro", "DeepSeek V4 Pro", Some(1_048_576)),
            model("deepseek-v4-flash", "DeepSeek V4 Flash", Some(1_048_576)),
        ],
        DEEPSEEK_COMPAT,
    )
    .hosts(&["api.deepseek.com"]),
    BuiltinProvider::api(
        "xai",
        "xAI (Grok)",
        "https://api.x.ai/v1",
        "XAI_API_KEY",
        &[
            model("grok-4.7", "Grok 4.7", Some(500_000)),
            model("grok-4.3", "Grok 4.3", Some(1_000_000)),
        ],
        Compat::DEFAULT,
    )
    .image_models(&[model(
        "grok-imagine-image-2.0",
        "Grok Imagine Image 2.0",
        None,
    )])
    .video_models(&[model("grok-imagine-video", "Grok Imagine Video", None)]),
    BuiltinProvider::api(
        "groq",
        "Groq",
        "https://api.groq.com/openai/v1",
        "GROQ_API_KEY",
        &[
            model("openai/gpt-oss-120b", "GPT-OSS 120B", Some(131_072)),
            model("llama-3.3-70b-versatile", "Llama 3.3 70B", Some(131_072)),
        ],
        Compat::DEFAULT,
    )
    .stt_models(&[
        model("whisper-large-v3-turbo", "Whisper Large v3 Turbo", None),
        model("whisper-large-v3", "Whisper Large v3", None),
    ]),
    BuiltinProvider::api(
        "cerebras",
        "Cerebras",
        "https://api.cerebras.ai/v1",
        "CEREBRAS_API_KEY",
        &[model("gpt-oss-120b", "GPT-OSS 120B", Some(131_072))],
        Compat {
            reasoning_history: ReasoningHistory::Cerebras,
            ..Compat::DEFAULT
        },
    )
    .hosts(&["api.cerebras.ai"]),
    BuiltinProvider::api(
        "mistral",
        "Mistral",
        "https://api.mistral.ai/v1",
        "MISTRAL_API_KEY",
        &[
            model("mistral-large-latest", "Mistral Large", Some(1_048_576)),
            model("codestral-latest", "Codestral", Some(256_000)),
        ],
        MISTRAL_COMPAT,
    )
    .hosts(&["api.mistral.ai"])
    .stt_models(&[model("voxtral-mini-latest", "Voxtral Mini", None)]),
    BuiltinProvider::api(
        "togetherai",
        "Together AI",
        "https://api.together.xyz/v1",
        "TOGETHER_API_KEY",
        &[
            model("moonshotai/Kimi-K3", "Kimi K3", Some(1_048_576)),
            model("openai/gpt-oss-120b", "GPT-OSS 120B", Some(131_072)),
        ],
        Compat::DEFAULT,
    )
    .stt_models(&[model("openai/whisper-large-v3", "Whisper Large v3", None)]),
    BuiltinProvider::api(
        "fireworks-ai",
        "Fireworks AI",
        "https://api.fireworks.ai/inference/v1",
        "FIREWORKS_API_KEY",
        &[
            model(
                "accounts/fireworks/models/kimi-k3",
                "Kimi K3",
                Some(1_048_576),
            ),
            model(
                "accounts/fireworks/models/glm-5p3",
                "GLM-5.3",
                Some(1_048_573),
            ),
        ],
        Compat {
            reasoning_history: ReasoningHistory::Fireworks,
            ..Compat::DEFAULT
        },
    )
    .hosts(&["api.fireworks.ai"])
    .stt_url("https://audio-turbo.api.fireworks.ai/v1/audio/transcriptions")
    .stt_models(&[model("whisper-v3-turbo", "Whisper v3 Turbo", None)]),
    BuiltinProvider::api(
        "deepinfra",
        "DeepInfra",
        "https://api.deepinfra.com/v1/openai",
        "DEEPINFRA_API_KEY",
        &[
            model(
                "deepseek-ai/DeepSeek-V4-Pro",
                "DeepSeek V4 Pro",
                Some(1_048_576),
            ),
            model("openai/gpt-oss-120b", "GPT-OSS 120B", Some(131_072)),
        ],
        Compat::DEFAULT,
    )
    .stt_models(&[
        model(
            "openai/whisper-large-v3-turbo",
            "Whisper Large v3 Turbo",
            None,
        ),
        model("openai/whisper-large-v3", "Whisper Large v3", None),
    ]),
    BuiltinProvider::api(
        "nebius",
        "Nebius Token Factory",
        "https://api.tokenfactory.nebius.com/v1",
        "NEBIUS_API_KEY",
        &[
            model("moonshotai/Kimi-K3", "Kimi K3", Some(1_024_000)),
            model("zai-org/GLM-5.3", "GLM-5.3", Some(1_048_576)),
        ],
        Compat::DEFAULT,
    ),
    BuiltinProvider::api(
        "chutes",
        "Chutes",
        "https://llm.chutes.ai/v1",
        "CHUTES_API_KEY",
        &[
            model("moonshotai/Kimi-K3-TEE", "Kimi K3 (TEE)", Some(1_048_576)),
            model("zai-org/GLM-5.3", "GLM-5.3", Some(1_048_576)),
        ],
        Compat::DEFAULT,
    ),
    BuiltinProvider::api(
        "synthetic",
        "Synthetic",
        "https://api.synthetic.new/openai/v1",
        "SYNTHETIC_API_KEY",
        &[
            model(
                "hf:moonshotai/Kimi-K3.1-Pro",
                "Kimi K3.1 Pro",
                Some(524_288),
            ),
            model("hf:zai-org/GLM-5.3", "GLM-5.3", Some(524_288)),
        ],
        Compat::DEFAULT,
    )
    .quota(QuotaKind::Synthetic),
    BuiltinProvider::api(
        "huggingface",
        "Hugging Face (router)",
        "https://router.huggingface.co/v1",
        "HF_TOKEN",
        &[model(
            "deepseek-ai/DeepSeek-V4-Pro",
            "DeepSeek V4 Pro",
            Some(1_048_576),
        )],
        Compat::DEFAULT,
    ),
    BuiltinProvider::api(
        "nvidia",
        "NVIDIA NIM",
        "https://integrate.api.nvidia.com/v1",
        "NVIDIA_API_KEY",
        &[
            model("moonshotai/kimi-k3.1-pro", "Kimi K3.1 Pro", Some(1_048_576)),
            model(
                "nvidia/nemotron-3-ultra-550b-a55b",
                "Nemotron 3 Ultra",
                Some(1_000_000),
            ),
        ],
        Compat::DEFAULT,
    ),
    BuiltinProvider::api(
        "siliconflow",
        "SiliconFlow (intl)",
        "https://api.siliconflow.com/v1",
        "SILICONFLOW_API_KEY",
        &[
            model("moonshotai/Kimi-K3", "Kimi K3", Some(1_048_576)),
            model(
                "deepseek-ai/DeepSeek-V4-Pro",
                "DeepSeek V4 Pro",
                Some(1_000_000),
            ),
        ],
        Compat::DEFAULT,
    )
    .stt_models(&[model(
        "FunAudioLLM/SenseVoiceSmall",
        "SenseVoice Small",
        None,
    )]),
    BuiltinProvider::api(
        "siliconflow-cn",
        "SiliconFlow (CN)",
        "https://api.siliconflow.cn/v1",
        "SILICONFLOW_CN_API_KEY",
        &[
            model("zai-org/GLM-5.3", "GLM-5.3", Some(1_048_576)),
            model(
                "deepseek-ai/DeepSeek-V4-Pro",
                "DeepSeek V4 Pro",
                Some(1_049_000),
            ),
        ],
        Compat::DEFAULT,
    )
    .stt_models(&[model(
        "FunAudioLLM/SenseVoiceSmall",
        "SenseVoice Small",
        None,
    )]),
    BuiltinProvider::api(
        "ollama-cloud",
        "Ollama Cloud",
        "https://ollama.com/v1",
        "OLLAMA_API_KEY",
        &[
            model("kimi-k3", "Kimi K3", Some(1_048_576)),
            model("glm-5.3", "GLM-5.3", Some(1_048_576)),
            model("gpt-oss:120b", "GPT-OSS 120B", Some(131_072)),
        ],
        Compat::DEFAULT,
    ),
    // MiniMax's OpenAI route. Its Anthropic-compatible route (the one MiniMax
    // recommends) is a custom entry with `dialect = "anthropic"`.
    BuiltinProvider::api(
        "minimax",
        "MiniMax",
        "https://api.minimax.io/v1",
        "MINIMAX_API_KEY",
        &[
            model("MiniMax-M4", "MiniMax M4", Some(1_000_000)),
            model("MiniMax-M3", "MiniMax M3", Some(1_000_000)),
        ],
        Compat::DEFAULT,
    )
    .hosts(&["api.minimax.io"]),
    BuiltinProvider::api(
        "minimax-cn",
        "MiniMax (CN)",
        "https://api.minimaxi.com/v1",
        "MINIMAX_CN_API_KEY",
        &[
            model("MiniMax-M4", "MiniMax M4", Some(1_000_000)),
            model("MiniMax-M3", "MiniMax M3", Some(1_000_000)),
        ],
        Compat::DEFAULT,
    )
    .hosts(&["api.minimaxi.com"]),
    // Alibaba DashScope (Qwen pay-as-you-go); a key is bound to its region.
    BuiltinProvider::api(
        "alibaba",
        "Alibaba DashScope (intl)",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "DASHSCOPE_API_KEY",
        &[
            model("qwen3.8-max", "Qwen3.8 Max", Some(1_000_000)),
            model("qwen3.7-plus", "Qwen3.7 Plus", Some(1_000_000)),
            model("qwen3-coder-flash", "Qwen3 Coder Flash", Some(1_000_000)),
        ],
        DASHSCOPE_COMPAT,
    )
    .hosts(&["dashscope-intl.aliyuncs.com", "dashscope-us.aliyuncs.com"])
    .stt_models(&[model("qwen3-asr-flash", "Qwen3 ASR Flash", None)]),
    BuiltinProvider::api(
        "alibaba-cn",
        "Alibaba DashScope (CN)",
        "https://dashscope.aliyuncs.com/compatible-mode/v1",
        "DASHSCOPE_CN_API_KEY",
        &[
            model("qwen3.8-max", "Qwen3.8 Max", Some(1_000_000)),
            model("qwen3.7-plus", "Qwen3.7 Plus", Some(1_000_000)),
            model("qwen3-coder-flash", "Qwen3 Coder Flash", Some(1_000_000)),
        ],
        DASHSCOPE_COMPAT,
    )
    .hosts(&["dashscope.aliyuncs.com"])
    .stt_models(&[model("qwen3-asr-flash", "Qwen3 ASR Flash", None)]),
    BuiltinProvider::api(
        "zhipuai",
        "Zhipu GLM (CN)",
        "https://open.bigmodel.cn/api/paas/v4",
        "ZHIPU_API_KEY",
        &[
            model("glm-5.4", "GLM-5.4", Some(1_000_000)),
            model("glm-5.3", "GLM-5.3", Some(1_000_000)),
        ],
        crate::builtin::ZAI_COMPAT,
    )
    .stt_models(&[model("glm-asr-2512", "GLM-ASR 2512", None)]),
    BuiltinProvider::api(
        "deepgram",
        "Deepgram",
        "https://api.deepgram.com/v1",
        "DEEPGRAM_API_KEY",
        &[
            model("nova-3", "Nova 3", None),
            model("nova-2", "Nova 2", None),
            model("flux-general-en", "Flux General EN", None),
        ],
        Compat::DEFAULT,
    )
    .dialect(ProviderDialect::Deepgram)
    .stt_models(&[
        model("nova-3", "Nova 3", None),
        model("nova-2", "Nova 2", None),
        model("flux-general-en", "Flux General EN", None),
    ]),
    BuiltinProvider::api(
        "elevenlabs",
        "ElevenLabs",
        "https://api.elevenlabs.io/v1",
        "ELEVENLABS_API_KEY",
        &[
            model("scribe_v2", "Scribe v2", None),
            model("scribe_v2_realtime", "Scribe v2 Realtime", None),
            model("scribe_v1", "Scribe v1", None),
        ],
        Compat::DEFAULT,
    )
    .dialect(ProviderDialect::ElevenLabs)
    .stt_models(&[
        model("scribe_v2", "Scribe v2", None),
        model("scribe_v2_realtime", "Scribe v2 Realtime", None),
        model("scribe_v1", "Scribe v1", None),
    ]),
];
