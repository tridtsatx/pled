//! Builtin subscription plans: coding / token plans that bill a fixed fee for a
//! quota instead of per token. Each is a separate id from its pay-per-token sibling
//! because the endpoint, the key, or both differ (a plan key sent to the pay-per-token
//! host bills the wrong account, and the other way round). Region variants are
//! separate ids only where the host and the key differ. Fallback models are shown
//! when `/models` is unreachable. URLs and key variables are from each vendor's
//! docs, cross-checked against models.dev.

use crate::builtin::{BuiltinModel, BuiltinProvider, model};
use crate::builtin_compat::{DASHSCOPE_COMPAT, QWEN_TOKEN_PLAN_COMPAT};
use crate::compat::Compat;
use crate::limits::QuotaKind;

/// What the Qwen Token Plan's "Supported models" page lists for chat (docs.qwencloud.com
/// token-plan personal overview, 2026-12-09; the image, audio, video and decision
/// models are other products). The page states no windows: they are the reference
/// catalog's (models.dev `alibaba-token-plan`), and `auto` has none because the
/// platform picks the model behind it.
const QWEN_TOKEN_PLAN_MODELS: &[BuiltinModel] = &[
    model("auto", "Auto", None),
    model("qwen4-max", "Qwen4 Max", Some(1_000_000)),
    model("qwen3.8-max", "Qwen3.8 Max", Some(1_000_000)),
    model("qwen3.8-flash", "Qwen3.8 Flash", Some(1_000_000)),
    model("qwen3.7-max", "Qwen3.7 Max", Some(1_000_000)),
    model("qwen3.7-plus", "Qwen3.7 Plus", Some(1_000_000)),
    model("qwen3.6-flash", "Qwen3.6 Flash", Some(1_000_000)),
    model("glm-5.4", "GLM-5.4", Some(1_048_576)),
    model("glm-5.3", "GLM-5.3", Some(1_000_000)),
    model("glm-5.2", "GLM-5.2", Some(1_000_000)),
    model("deepseek-v4-pro", "DeepSeek V4 Pro", Some(1_000_000)),
    model(
        "deepseek-v4-pro-0813",
        "DeepSeek V4 Pro 0813",
        Some(1_000_000),
    ),
    model(
        "deepseek-v4-flash-0731",
        "DeepSeek V4 Flash 0731",
        Some(1_000_000),
    ),
    model(
        "deepseek-v4.1-flash",
        "DeepSeek V4.1 Flash",
        Some(1_000_000),
    ),
    model(
        "deepseek-v4.1-flash-1017",
        "DeepSeek V4.1 Flash 1017",
        Some(1_000_000),
    ),
];

const QWEN_TOKEN_PLAN_IMAGE_MODELS: &[BuiltinModel] = &[
    model("qwen-image-3.0-pro", "Qwen Image 3.0 Pro", None),
    model("wan2.7-image", "Wan 2.7 Image", None),
    model("wan2.7-image-pro", "Wan 2.7 Image Pro", None),
];

const QWEN_TOKEN_PLAN_VIDEO_MODELS: &[BuiltinModel] = &[
    model("wan3.0-video", "Wan 3.0 Video", None),
    model("happywan", "HappyWan", None),
    model("happyhorse-1.1-r2v", "HappyHorse 1.1 R2V", None),
    model("happyhorse-1.1-t2v", "HappyHorse 1.1 T2V", None),
    model("happyhorse-1.1-i2v", "HappyHorse 1.1 I2V", None),
];

pub(crate) static PLAN_PROVIDERS: &[BuiltinProvider] = &[
    // Kimi's global host; `kimi-code` is the China one (kimi.com/code/docs).
    BuiltinProvider::api(
        "kimi-code-global",
        "Kimi Code (global)",
        "https://api.kimi.ai/coding/v1",
        "KIMI_GLOBAL_API_KEY",
        &[model("kimi-for-coding", "Kimi for Coding", None)],
        crate::builtin::KIMI_COMPAT,
    )
    .hosts(&["api.kimi.ai"])
    .quota(QuotaKind::Kimi),
    // open.bigmodel.cn is Zhipu's China platform (docs.bigmodel.cn/cn/coding-plan).
    BuiltinProvider::api(
        "zhipuai-coding-plan",
        "Zhipu GLM Coding Plan (CN)",
        "https://open.bigmodel.cn/api/coding/paas/v4",
        "ZHIPU_API_KEY",
        &[
            model("glm-5.4", "GLM-5.4", Some(1_000_000)),
            model("glm-5.3", "GLM-5.3", Some(1_000_000)),
            model("glm-5.3-flash", "GLM-5.3 Flash", Some(1_000_000)),
        ],
        crate::builtin::ZAI_COMPAT,
    )
    .quota(QuotaKind::Zai),
    // MiniMax's OpenAI route (platform.minimax.io/docs/guides/text-generation); the
    // plan key (`sk-cp-...`) is not the pay-per-token one.
    BuiltinProvider::api(
        "minimax-coding-plan",
        "MiniMax Token Plan",
        "https://api.minimax.io/v1",
        "MINIMAX_CODING_PLAN_API_KEY",
        &[
            model("MiniMax-M4", "MiniMax M4", Some(1_000_000)),
            model("MiniMax-M3", "MiniMax M3", Some(1_000_000)),
            model("MiniMax-M2.7", "MiniMax M2.7", Some(204_800)),
        ],
        Compat::DEFAULT,
    )
    .hosts(&["api.minimax.io"])
    .quota(QuotaKind::Minimax),
    BuiltinProvider::api(
        "minimax-coding-plan-cn",
        "MiniMax Token Plan (CN)",
        "https://api.minimaxi.com/v1",
        "MINIMAX_CODING_PLAN_CN_API_KEY",
        &[
            model("MiniMax-M4", "MiniMax M4", Some(1_000_000)),
            model("MiniMax-M3", "MiniMax M3", Some(1_000_000)),
            model("MiniMax-M2.7", "MiniMax M2.7", Some(204_800)),
        ],
        Compat::DEFAULT,
    )
    .hosts(&["api.minimaxi.com"])
    .quota(QuotaKind::Minimax),
    // Alibaba Coding Plan: `sk-sp-` keys; only the `coding` hosts count against the
    // plan (alibabacloud.com/help/en/model-studio/coding-plan).
    BuiltinProvider::api(
        "alibaba-coding-plan",
        "Alibaba Coding Plan (intl)",
        "https://coding-intl.dashscope.aliyuncs.com/v1",
        "ALIBABA_CODING_PLAN_API_KEY",
        &[
            model("qwen3.7-plus", "Qwen3.7 Plus", Some(1_000_000)),
            model("qwen3.6-plus", "Qwen3.6 Plus", Some(1_000_000)),
            model("glm-5", "GLM-5", Some(202_752)),
            model("kimi-k2.5", "Kimi K2.5", Some(262_144)),
            model("MiniMax-M2.5", "MiniMax M2.5", Some(196_608)),
        ],
        DASHSCOPE_COMPAT,
    )
    .hosts(&["coding-intl.dashscope.aliyuncs.com"]),
    BuiltinProvider::api(
        "alibaba-coding-plan-cn",
        "Alibaba Coding Plan (CN)",
        "https://coding.dashscope.aliyuncs.com/v1",
        "ALIBABA_CODING_PLAN_CN_API_KEY",
        &[
            model("qwen3.7-plus", "Qwen3.7 Plus", Some(1_000_000)),
            model("qwen3.6-plus", "Qwen3.6 Plus", Some(1_000_000)),
            model("glm-5", "GLM-5", Some(202_752)),
            model("kimi-k2.5", "Kimi K2.5", Some(262_144)),
            model("MiniMax-M2.5", "MiniMax M2.5", Some(196_608)),
        ],
        DASHSCOPE_COMPAT,
    )
    .hosts(&["coding.dashscope.aliyuncs.com"]),
    // Qwen Token Plan. Its usage page needs a console session, not the API key, so
    // there is no quota card.
    BuiltinProvider::api(
        "alibaba-token-plan",
        "Qwen Token Plan (intl)",
        "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
        "ALIBABA_TOKEN_PLAN_API_KEY",
        QWEN_TOKEN_PLAN_MODELS,
        QWEN_TOKEN_PLAN_COMPAT,
    )
    .hosts(&[
        "token-plan.maas.qwencloudapi.com",
        "token-plan.ap-southeast-1.maas.aliyuncs.com",
    ])
    .stt_models(&[model(
        "qwen-audio-3.0-asr-flash",
        "Qwen Audio 3.0 ASR Flash",
        None,
    )])
    .image_models(QWEN_TOKEN_PLAN_IMAGE_MODELS)
    .video_models(QWEN_TOKEN_PLAN_VIDEO_MODELS),
    BuiltinProvider::api(
        "alibaba-token-plan-cn",
        "Qwen Token Plan (CN)",
        "https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1",
        "ALIBABA_TOKEN_PLAN_CN_API_KEY",
        QWEN_TOKEN_PLAN_MODELS,
        QWEN_TOKEN_PLAN_COMPAT,
    )
    .hosts(&[
        "token-plan.maas.qianwenaiapi.com",
        "token-plan.cn-beijing.maas.aliyuncs.com",
    ])
    .stt_models(&[model(
        "qwen-audio-3.0-asr-flash",
        "Qwen Audio 3.0 ASR Flash",
        None,
    )])
    .image_models(QWEN_TOKEN_PLAN_IMAGE_MODELS)
    .video_models(QWEN_TOKEN_PLAN_VIDEO_MODELS),
    // Volcengine Ark Coding Plan: the `/api/coding/v3` route; the standard
    // `/api/v3` route bills pay-per-token.
    BuiltinProvider::api(
        "volcengine-coding-plan",
        "Volcengine Coding Plan",
        "https://ark.cn-beijing.volces.com/api/coding/v3",
        "ARK_CODING_PLAN_API_KEY",
        &[
            model("ark-code-latest", "Ark Code (latest)", None),
            model(
                "doubao-seed-2.1-pro",
                "Doubao Seed 2.1 Pro",
                Some(1_048_576),
            ),
            model("glm-5.4", "GLM-5.4", Some(1_000_000)),
            model("kimi-k3", "Kimi K3", Some(1_048_576)),
            model("deepseek-v4-pro", "DeepSeek V4 Pro", Some(1_000_000)),
        ],
        Compat::DEFAULT,
    ),
    // Tencent TokenHub Token Plan: `sk-tp-` keys, a site per region that the key
    // cannot cross (cloud.tencent.com/document/product/1823/130060).
    BuiltinProvider::api(
        "tencent-token-plan",
        "Tencent Token Plan (CN)",
        "https://tokenhub.tencentmaas.com/plan/v3",
        "TENCENT_TOKEN_PLAN_API_KEY",
        &[
            model("hy4", "Hunyuan 4", Some(1_048_576)),
            model("glm-5.4", "GLM-5.4", Some(1_000_000)),
            model("kimi-k3", "Kimi K3", Some(1_048_576)),
            model("minimax-m3", "MiniMax M3", Some(1_048_576)),
        ],
        Compat::DEFAULT,
    ),
    BuiltinProvider::api(
        "tencent-token-plan-intl",
        "Tencent Token Plan (intl)",
        "https://tokenhub-intl.tencentcloudmaas.com/plan/v3",
        "TENCENT_TOKEN_PLAN_INTL_API_KEY",
        &[
            model("hy4", "Hunyuan 4", Some(1_048_576)),
            model("glm-5.4", "GLM-5.4", Some(1_000_000)),
            model("kimi-k3", "Kimi K3", Some(1_048_576)),
            model("minimax-m3", "MiniMax M3", Some(1_048_576)),
        ],
        Compat::DEFAULT,
    ),
    // StepFun Step Plan: `/step_plan/v1`; `/v1` is pay-per-token
    // (platform.stepfun.ai/docs/en/step-plan/overview).
    BuiltinProvider::api(
        "stepfun-step-plan",
        "StepFun Step Plan",
        "https://api.stepfun.ai/step_plan/v1",
        "STEPFUN_API_KEY",
        &[
            model("step-5", "Step 5", Some(1_000_000)),
            model("step-3.7-flash", "Step 3.7 Flash", Some(256_000)),
            model("step-3.5-flash", "Step 3.5 Flash", Some(256_000)),
        ],
        Compat::DEFAULT,
    ),
];
