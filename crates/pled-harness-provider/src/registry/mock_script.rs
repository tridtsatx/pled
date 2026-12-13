//! TOML fixtures for the daemon's isolated mock registry. No transport or auth config.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pled_harness_types::{
    FUSION_MODEL_ID, ModelConfig, ModelInfo, ModelKind, ModelRoute, ModelTier,
};
use serde::Deserialize;
use serde_json::Value;

use super::ProviderRegistry;
use crate::mock::{MockProvider, MockResponse};
use crate::{CompletionRequest, EventStream, Provider, ProviderError};

#[cfg(test)]
#[path = "mock_script_tests.rs"]
mod mock_script_tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    #[serde(default)]
    models: Vec<Model>,
    #[serde(default)]
    responses: Vec<Response>,
    #[serde(default)]
    repeat: bool,
    long: Option<Long>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    id: String,
    provider: Option<String>,
    context_window: Option<NonZeroU32>,
    tier: Option<ModelTier>,
    responses: Option<Vec<Response>>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Response {
    Text {
        text: String,
    },
    ReasoningThenText {
        reasoning: String,
        text: String,
    },
    ToolCalls {
        text: Option<String>,
        calls: Vec<Call>,
    },
    Error {
        message: String,
        retry_ms: Option<u32>,
    },
    Slow {
        text: String,
        delay_ms: u32,
    },
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    name: String,
    #[serde(deserialize_with = "json_input")]
    input: Value,
}

fn json_input<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    let input = String::deserialize(deserializer)?;
    serde_json::from_str(&input)
        .map_err(|error| serde::de::Error::custom(format!("invalid JSON input: {error}")))
}

impl Response {
    fn into_mock(self) -> MockResponse {
        match self {
            Self::Text { text } => MockResponse::Text(text),
            Self::ReasoningThenText { reasoning, text } => {
                MockResponse::ReasoningThenText { reasoning, text }
            }
            Self::ToolCalls { text, calls } => MockResponse::ToolCalls {
                text,
                calls: calls
                    .into_iter()
                    .map(|call| (call.name, call.input))
                    .collect(),
            },
            Self::Error { message, .. } => MockResponse::Error(message),
            Self::Slow { text, delay_ms } => MockResponse::Slow {
                text,
                delay: Duration::from_millis(delay_ms.into()),
            },
        }
    }
}

type Responses = Box<dyn Iterator<Item = Response> + Send>;

struct Scripted {
    mock: MockProvider,
    catalog: Vec<ModelInfo>,
    queues: HashMap<String, Mutex<Responses>>,
}

impl ProviderRegistry {
    /// Parse and validate the entire script before the daemon accepts a client.
    pub fn from_mock_script(source: &str) -> Result<Self, ProviderError> {
        let Script {
            mut models,
            responses,
            repeat,
            long,
        } = toml::from_str(source)
            .map_err(|err| ProviderError::Config(format!("invalid mock script: {err}")))?;
        if long.is_some()
            && (repeat || !responses.is_empty() || models.iter().any(|m| m.responses.is_some()))
        {
            return Err(ProviderError::Config(
                "[long] cannot be combined with responses or repeat".into(),
            ));
        }
        if models.is_empty() {
            models.push(Model {
                id: "mock-model".into(),
                provider: None,
                context_window: None,
                tier: None,
                responses: None,
            });
        }
        for step in responses
            .iter()
            .chain(models.iter().filter_map(|m| m.responses.as_ref()).flatten())
        {
            if let Response::ToolCalls { calls, .. } = step
                && (calls.is_empty() || calls.iter().any(|c| c.name.trim().is_empty()))
            {
                return Err(ProviderError::Config(
                    "tool_calls requires nonempty named calls".into(),
                ));
            }
        }
        let defaults: Arc<[Response]> = responses.into();
        let mut providers = BTreeMap::new();
        let mut default = None;
        for model in models {
            let id = model.id;
            let provider = model.provider.unwrap_or_else(|| "mock".into());
            if provider.trim().is_empty()
                || provider.contains('/')
                || id.trim().is_empty()
                || id == FUSION_MODEL_ID
                || crate::model_meta::kind_from_id(&id) != ModelKind::Chat
            {
                return Err(ProviderError::Config(format!(
                    "invalid mock chat route {provider}/{id}"
                )));
            }
            let entry = providers
                .entry(provider.clone())
                .or_insert_with(|| Scripted {
                    mock: MockProvider::new(&provider).without_request_log(),
                    catalog: Vec::new(),
                    queues: HashMap::new(),
                });
            let mut info = entry.mock.model_info(&id);
            if let Some(window) = model.context_window {
                info.context_window = Some(window.get());
            } else if long.is_some() {
                info.context_window = Some(1_000_000);
            }
            info.tier = model.tier;
            let queue: Responses = if let Some(long) = &long {
                Box::new(long.responses()?)
            } else {
                let steps = model
                    .responses
                    .map(Arc::from)
                    .unwrap_or_else(|| defaults.clone());
                if steps.is_empty() {
                    return Err(ProviderError::Config(format!(
                        "no responses for {}",
                        info.route
                    )));
                }
                // Share the script, not its cursor: a sidekick cannot consume the lead's next step.
                let mut index = 0;
                Box::new(std::iter::from_fn(move || {
                    if repeat && index == steps.len() {
                        index = 0;
                    }
                    let step = steps.get(index)?.clone();
                    index += 1;
                    Some(step)
                }))
            };
            if entry.queues.insert(id, Mutex::new(queue)).is_some() {
                return Err(ProviderError::Config(format!(
                    "duplicate mock route {}",
                    info.route
                )));
            }
            default.get_or_insert_with(|| info.route.clone());
            entry.catalog.push(info);
        }
        let mut registry = Self::offline();
        for (id, mut provider) in providers {
            // Registry enrichment re-rates every row unless it has a config pin.
            let models = provider
                .catalog
                .iter()
                .map(|info| ModelConfig {
                    id: info.route.model.clone(),
                    tier: info.tier,
                    ..Default::default()
                })
                .collect();
            if provider.supports_fusion() {
                provider.catalog.push(ModelInfo {
                    route: ModelRoute::new(&id, FUSION_MODEL_ID),
                    display_name: "Fusion".into(),
                    ..Default::default()
                });
            }
            registry
                .configs
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .entry(id)
                .or_default()
                .models = models;
            registry.insert(Arc::new(provider));
        }
        registry.set_default_route(default);
        Ok(registry)
    }
}

#[async_trait]
impl Provider for Scripted {
    fn id(&self) -> &str {
        self.mock.id()
    }

    fn supports_fusion(&self) -> bool {
        self.queues.len() >= 2
    }

    fn model_info(&self, model: &str) -> ModelInfo {
        self.catalog
            .iter()
            .find(|info| info.route.model == model)
            .cloned()
            .unwrap_or_else(|| self.mock.model_info(model))
    }

    fn fallback_models(&self) -> Vec<ModelInfo> {
        self.catalog.clone()
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self.fallback_models())
    }

    async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
        let queue = self.queues.get(&req.model).ok_or_else(|| {
            ProviderError::Config(format!("unknown mock model {}/{}", self.id(), req.model))
        })?;
        // Agent turns have a thread key. Background requests (notably automatic
        // titles) must never race a turn for the next scripted response.
        if req.cache_key.is_none() {
            return self
                .mock
                .respond(MockResponse::Text("Offline mock session".into()));
        }
        let next = || {
            queue
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .next()
                .ok_or_else(|| {
                    ProviderError::Config(format!(
                        "mock script exhausted for {}/{}",
                        self.id(),
                        req.model
                    ))
                })
        };
        let mut response = next()?;
        if let Response::Error {
            message,
            retry_ms: Some(ms),
        } = response
        {
            let delay = Duration::from_millis(ms.into());
            req.wait_observer.retrying(
                &ProviderError::Http {
                    status: 500,
                    message,
                },
                1,
                1,
                delay,
            );
            tokio::time::sleep(delay).await;
            req.wait_observer.resumed();
            response = next()?;
        }
        self.mock.respond(response.into_mock())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Long {
    messages: u32,
}

impl Long {
    fn responses(&self) -> Result<impl Iterator<Item = Response> + use<>, ProviderError> {
        // One hidden environment row, two rows per prompt, and one assistant
        // tool step plus one result per call. Four rows cannot end a clean turn.
        if self.messages < 3 || self.messages == 4 {
            return Err(ProviderError::Config(
                "long.messages must be 3 or at least 5".into(),
            ));
        }
        let mut remaining = self.messages - 1;
        let turns = (1_u32..).map_while(move |turn| {
            if remaining == 0 {
                return None;
            }
            remaining -= 2;
            let double = !remaining.is_multiple_of(2);
            let tool = if double || (turn.is_multiple_of(10) && remaining >= 2) {
                let mut calls = vec![Call {
                    name: "read".into(),
                    input: serde_json::json!({"path":"README.md", "limit": 12}),
                }];
                if double {
                    calls.push(Call {
                        name: "read".into(),
                        input: serde_json::json!({"path":"src/main.rs", "limit": 12}),
                    });
                }
                remaining -= if double { 3 } else { 2 };
                Some(Response::ToolCalls { text: Some(format!("Checking the working tree for review {turn}.")), calls })
            } else {
                None
            };
            let text = match turn % 4 {
                0 => format!("### Review {turn}\n\n- Checked the [entry point](src/main.rs#L1).\n- **Next:** compare the output with [the README](README.md)."),
                1 => format!("The [example](src/main.rs) can print the current revision:\n\n```rust\nfn main() {{\n    println!(\"revision {turn}\");\n}}\n```"),
                2 => format!("**Verification {turn}.** Run `git diff --check` first. The [project notes](README.md) describe the expected output.\n\n> Keep the working tree clean between runs."),
                _ => format!("Pass {turn}: [main.rs](src/main.rs#L1) still has a single entry point.\n\n1. Build the binary.\n2. Compare stdout.\n3. Record the result in [README.md](README.md)."),
            };
            let answer = if turn.is_multiple_of(7) {
                Response::ReasoningThenText { reasoning: format!("Review {turn} needs a check of both the code and its documentation."), text }
            } else {
                Response::Text { text }
            };
            Some(tool.into_iter().chain(std::iter::once(answer)))
        });
        Ok(turns.flatten())
    }
}
