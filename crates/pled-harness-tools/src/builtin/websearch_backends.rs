//! Search backends for [`super::WebSearchTool`]: automatic fallback (`DuckDuckGo ->
//! Parallel MCP -> Exa MCP` with challenge cooldown), hosted MCP endpoints
//! (Parallel and Exa; optional `PARALLEL_API_KEY` / `EXA_API_KEY`), self-hosted
//! SearXNG JSON API, Brave Search API (`BRAVE_API_KEY`), and Tavily Search API
//! (`TAVILY_API_KEY`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use pled_harness_types::{WebConfig, WebSearchBackend};
use serde_json::{Value, json};

use super::super::webfetch::shared_web_client;
use super::{
    DuckDuckGoBackend, MAX_SEARCH_PAGE_BYTES, SearchBackend, SearchResponse, SearchResult,
    WebSearchError,
};

pub const PARALLEL_MCP_ENDPOINT: &str = "https://mcp.parallel.ai/mcp";
pub const EXA_MCP_ENDPOINT: &str = "https://mcp.exa.ai/mcp";
pub const BRAVE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";
pub const TAVILY_ENDPOINT: &str = "https://api.tavily.com/search";

/// Default cooldown after DuckDuckGo returns an anti-bot challenge.
const DDG_CHALLENGE_COOLDOWN: Duration = Duration::from_secs(300);

/// Maximum characters kept per result snippet so tool output stays compact.
const MAX_SNIPPET_CHARS: usize = 600;

/// Select the configured search backend from `[web]`.
pub fn backend_from_config(config: &WebConfig) -> Box<dyn SearchBackend> {
    let custom = config
        .search_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match config.search_backend {
        WebSearchBackend::Auto => Box::new(FallbackSearchBackend::default_chain()),
        WebSearchBackend::Parallel => {
            let backend = ParallelMcpBackend::new();
            let backend = match custom {
                Some(url) => backend.with_endpoint(url),
                None => backend,
            };
            Box::new(backend)
        }
        WebSearchBackend::Exa => {
            let backend = ExaMcpBackend::new();
            let backend = match custom {
                Some(url) => backend.with_endpoint(url),
                None => backend,
            };
            Box::new(backend)
        }
        WebSearchBackend::Searxng => Box::new(SearxngBackend::new(custom.map(str::to_owned))),
        WebSearchBackend::Brave => {
            let backend = BraveBackend::new();
            let backend = match custom {
                Some(url) => backend.with_endpoint(url),
                None => backend,
            };
            Box::new(backend)
        }
        WebSearchBackend::Tavily => {
            let backend = TavilyBackend::new();
            let backend = match custom {
                Some(url) => backend.with_endpoint(url),
                None => backend,
            };
            Box::new(backend)
        }
        WebSearchBackend::Duckduckgo => {
            let backend = DuckDuckGoBackend::new();
            let backend = match custom {
                Some(url) => backend.with_endpoint(url),
                None => backend,
            };
            Box::new(backend)
        }
    }
}

/// Tries DuckDuckGo first (cooling down after `Challenge` responses), then falls
/// back to Parallel MCP and finally Exa MCP.
pub struct FallbackSearchBackend {
    ddg: Arc<dyn SearchBackend>,
    parallel: Arc<dyn SearchBackend>,
    exa: Arc<dyn SearchBackend>,
    ddg_cooldown: Duration,
    ddg_blocked_until: Mutex<Option<Instant>>,
}

impl FallbackSearchBackend {
    pub fn default_chain() -> Self {
        Self::new(
            Arc::new(DuckDuckGoBackend::new()),
            Arc::new(ParallelMcpBackend::new()),
            Arc::new(ExaMcpBackend::new()),
        )
    }

    pub fn new(
        ddg: Arc<dyn SearchBackend>,
        parallel: Arc<dyn SearchBackend>,
        exa: Arc<dyn SearchBackend>,
    ) -> Self {
        Self {
            ddg,
            parallel,
            exa,
            ddg_cooldown: DDG_CHALLENGE_COOLDOWN,
            ddg_blocked_until: Mutex::new(None),
        }
    }

    pub fn with_ddg_cooldown(mut self, cooldown: Duration) -> Self {
        self.ddg_cooldown = cooldown;
        self
    }

    fn is_ddg_cooling_down(&self) -> bool {
        let guard = self
            .ddg_blocked_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.is_some_and(|until| Instant::now() < until)
    }

    fn mark_ddg_challenged(&self) {
        if self.ddg_cooldown.is_zero() {
            return;
        }
        let mut guard = self
            .ddg_blocked_until
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some(Instant::now() + self.ddg_cooldown);
    }
}

#[async_trait]
impl SearchBackend for FallbackSearchBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let mut ddg_err = None;
        if !self.is_ddg_cooling_down() {
            match self.ddg.search(query, num_results, timeout).await {
                Ok(resp) => return Ok(resp),
                Err(err) => {
                    if matches!(err, WebSearchError::Challenge(_)) {
                        self.mark_ddg_challenged();
                    }
                    ddg_err = Some(err);
                }
            }
        }

        let parallel_err = match self.parallel.search(query, num_results, timeout).await {
            Ok(resp) => return Ok(resp),
            Err(err) => err,
        };

        let exa_err = match self.exa.search(query, num_results, timeout).await {
            Ok(resp) => return Ok(resp),
            Err(err) => err,
        };

        // Prefer Parallel/Exa diagnostics over an earlier DDG error.
        let _ = ddg_err;
        Err(match (&parallel_err, &exa_err) {
            (WebSearchError::Network(_), _) => parallel_err,
            (_, WebSearchError::Network(_)) => exa_err,
            _ => parallel_err,
        })
    }
}

fn web_client() -> reqwest::Client {
    match shared_web_client() {
        Ok(shared) => shared.clone(),
        Err(_) => reqwest::Client::new(),
    }
}

fn env_key(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn compact_snippet(raw: &str) -> String {
    let mut lines = Vec::new();
    let mut prev_blank = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !lines.is_empty() && !prev_blank {
                lines.push("");
                prev_blank = true;
            }
        } else {
            lines.push(trimmed);
            prev_blank = false;
        }
    }
    while lines.last() == Some(&"") {
        lines.pop();
    }
    let joined = lines.join("\n");
    truncate_chars(&joined, MAX_SNIPPET_CHARS)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let trimmed = prefix.trim_end();
        format!("{trimmed}…")
    } else {
        prefix
    }
}

/// Official Exa hosted MCP search backend (`https://mcp.exa.ai/mcp`).
/// Works without an API key under Exa's free tier; sends `x-api-key` when `EXA_API_KEY` is set.
pub struct ExaMcpBackend {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
}

impl ExaMcpBackend {
    pub fn new() -> Self {
        Self::with_client(web_client())
    }

    pub fn with_client(client: reqwest::Client) -> Self {
        Self {
            client,
            endpoint: EXA_MCP_ENDPOINT.to_string(),
            api_key: env_key("EXA_API_KEY"),
        }
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }
}

impl Default for ExaMcpBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SearchBackend for ExaMcpBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "web_search_exa",
                "arguments": {
                    "query": query,
                    "numResults": num_results,
                    "objective": query,
                }
            }
        });
        let mut req = self
            .client
            .post(self.endpoint.as_str())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .header(
                reqwest::header::USER_AGENT,
                pled_harness_types::user_agent(),
            )
            .json(&payload)
            .timeout(timeout);
        if let Some(key) = &self.api_key {
            req = req.header("x-api-key", key);
        }
        let mut response = req
            .send()
            .await
            .map_err(|e| WebSearchError::Network(e.to_string()))?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(WebSearchError::Network(
                "Exa search rate limit exceeded (HTTP 429); try again shortly or set EXA_API_KEY"
                    .to_string(),
            ));
        }
        if !status.is_success() {
            return Err(WebSearchError::Network(format!(
                "Exa search returned HTTP {status}"
            )));
        }
        let body = pled_harness_net::read_body_capped(&mut response, MAX_SEARCH_PAGE_BYTES)
            .await
            .map_err(|e| WebSearchError::Network(format!("failed reading response: {e}")))?;
        let body = String::from_utf8_lossy(&body);
        parse_exa_mcp_response(&body, num_results)
    }
}

/// Extract text content from an MCP JSON-RPC response (plain JSON or SSE `data:` framing).
fn extract_mcp_result_text(raw: &str, provider: &str) -> Result<String, WebSearchError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(WebSearchError::Parse(format!(
            "empty response from {provider} MCP"
        )));
    }
    let json_text = if trimmed.starts_with('{') {
        trimmed.to_string()
    } else {
        trimmed
            .lines()
            .filter_map(|line| line.strip_prefix("data:").map(str::trim))
            .filter(|data| !data.is_empty() && *data != "[DONE]")
            .last()
            .ok_or_else(|| {
                WebSearchError::Parse(format!("no JSON payload in {provider} MCP stream"))
            })?
            .to_string()
    };
    let value: Value = serde_json::from_str(&json_text)
        .map_err(|e| WebSearchError::Parse(format!("invalid {provider} MCP JSON: {e}")))?;
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown MCP error");
        return Err(WebSearchError::Network(format!(
            "{provider} MCP error: {message}"
        )));
    }
    let result = value
        .get("result")
        .ok_or_else(|| WebSearchError::Parse(format!("{provider} MCP response missing result")))?;
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let msg = if text.trim().is_empty() {
            format!("{provider} search returned an error")
        } else {
            format!(
                "{provider} search error: {}",
                truncate_chars(text.trim(), 300)
            )
        };
        return Err(WebSearchError::Network(msg));
    }
    Ok(text)
}

/// Official Parallel hosted MCP search backend (`https://mcp.parallel.ai/mcp`).
/// Works without an API key; sends `x-api-key` when `PARALLEL_API_KEY` is set.
pub struct ParallelMcpBackend {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
}

impl ParallelMcpBackend {
    pub fn new() -> Self {
        Self::with_client(web_client())
    }

    pub fn with_client(client: reqwest::Client) -> Self {
        Self {
            client,
            endpoint: PARALLEL_MCP_ENDPOINT.to_string(),
            api_key: env_key("PARALLEL_API_KEY"),
        }
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }
}

impl Default for ParallelMcpBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SearchBackend for ParallelMcpBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "web_search",
                "arguments": {
                    "objective": query,
                    "search_queries": [query],
                }
            }
        });
        let mut req = self
            .client
            .post(self.endpoint.as_str())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .header(
                reqwest::header::USER_AGENT,
                pled_harness_types::user_agent(),
            )
            .json(&payload)
            .timeout(timeout);
        if let Some(key) = &self.api_key {
            req = req.header("x-api-key", key);
        }
        let mut response = req
            .send()
            .await
            .map_err(|e| WebSearchError::Network(e.to_string()))?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(WebSearchError::Network(
                "Parallel search rate limit exceeded (HTTP 429); try again shortly or set PARALLEL_API_KEY"
                    .to_string(),
            ));
        }
        if !status.is_success() {
            return Err(WebSearchError::Network(format!(
                "Parallel search returned HTTP {status}"
            )));
        }
        let body = pled_harness_net::read_body_capped(&mut response, MAX_SEARCH_PAGE_BYTES)
            .await
            .map_err(|e| WebSearchError::Network(format!("failed reading response: {e}")))?;
        let body = String::from_utf8_lossy(&body);
        parse_parallel_mcp_response(&body, num_results)
    }
}

/// Parse a Parallel MCP JSON-RPC response (either plain JSON or SSE `data:` framing).
pub fn parse_parallel_mcp_response(
    raw: &str,
    max_results: usize,
) -> Result<SearchResponse, WebSearchError> {
    let text = extract_mcp_result_text(raw, "Parallel")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(SearchResponse::default());
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed)
        && let Some(items) = value.get("results").and_then(Value::as_array)
    {
        let results = items
            .iter()
            .filter_map(|item| {
                let url = item.get("url").and_then(Value::as_str)?.trim();
                if url.is_empty() {
                    return None;
                }
                let raw_title = item.get("title").and_then(Value::as_str).unwrap_or(url);
                let title = raw_title.split_whitespace().collect::<Vec<_>>().join(" ");
                let title = if title.is_empty() {
                    url.to_string()
                } else {
                    title
                };
                let snippet = item
                    .get("excerpts")
                    .and_then(Value::as_array)
                    .map(|excerpts| {
                        excerpts
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n\n")
                    })
                    .or_else(|| {
                        item.get("snippet")
                            .or_else(|| item.get("description"))
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .map(|s| compact_snippet(&s))
                    .unwrap_or_default();
                Some(SearchResult {
                    title,
                    url: url.to_string(),
                    snippet,
                })
            })
            .take(max_results)
            .collect();
        return Ok(SearchResponse {
            results,
            note: None,
        });
    }
    let lowered = trimmed.to_ascii_lowercase();
    if lowered.contains("no results") || lowered.contains("no matching") {
        return Ok(SearchResponse::default());
    }
    Ok(SearchResponse {
        results: vec![SearchResult {
            title: "Search summary".to_string(),
            url: PARALLEL_MCP_ENDPOINT.to_string(),
            snippet: compact_snippet(trimmed),
        }],
        note: Some("Parallel returned unstructured text instead of results JSON".to_string()),
    })
}

/// Parse an Exa MCP JSON-RPC response (either plain JSON or SSE `data:` framing).
pub fn parse_exa_mcp_response(
    raw: &str,
    max_results: usize,
) -> Result<SearchResponse, WebSearchError> {
    let text = extract_mcp_result_text(raw, "Exa")?;
    Ok(parse_exa_text_blocks(&text, max_results))
}

fn parse_exa_text_blocks(text: &str, max_results: usize) -> SearchResponse {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return SearchResponse::default();
    }
    let mut results = Vec::new();
    let mut current_title: Option<String> = None;
    let mut current_url: Option<String> = None;
    let mut current_body = Vec::new();
    let mut in_body = false;

    let flush = |results: &mut Vec<SearchResult>,
                 title: &mut Option<String>,
                 url: &mut Option<String>,
                 body: &mut Vec<String>,
                 in_body: &mut bool| {
        if let Some(u) = url.take()
            && !u.is_empty()
            && results.len() < max_results
        {
            let t = title.take().unwrap_or_else(|| u.clone());
            let snippet = compact_snippet(&body.join("\n"));
            results.push(SearchResult {
                title: t,
                url: u,
                snippet,
            });
        } else {
            *title = None;
            *url = None;
        }
        body.clear();
        *in_body = false;
    };

    for line in trimmed.lines() {
        let t = line.trim();
        if t == "---" {
            flush(
                &mut results,
                &mut current_title,
                &mut current_url,
                &mut current_body,
                &mut in_body,
            );
            continue;
        }
        if let Some(rest) = t.strip_prefix("Title:") {
            if current_url.is_some() || current_title.is_some() {
                flush(
                    &mut results,
                    &mut current_title,
                    &mut current_url,
                    &mut current_body,
                    &mut in_body,
                );
            }
            current_title = Some(rest.trim().to_string());
            continue;
        }
        if !in_body {
            if let Some(rest) = t.strip_prefix("URL:") {
                current_url = Some(rest.trim().to_string());
                continue;
            }
            if t.starts_with("Published:") || t.starts_with("Author:") {
                continue;
            }
            if let Some(rest) = t
                .strip_prefix("Highlights:")
                .or_else(|| t.strip_prefix("Text:"))
            {
                in_body = true;
                let rest = rest.trim();
                if !rest.is_empty() {
                    current_body.push(rest.to_string());
                }
                continue;
            }
        }
        if in_body || current_url.is_some() {
            current_body.push(line.to_string());
        }
    }
    flush(
        &mut results,
        &mut current_title,
        &mut current_url,
        &mut current_body,
        &mut in_body,
    );

    if !results.is_empty() {
        return SearchResponse {
            results,
            note: None,
        };
    }

    // Fallback: never drop non-empty search text if Exa tweaks formatting.
    let lowered = trimmed.to_ascii_lowercase();
    if lowered.contains("no results") || lowered.contains("no matching") {
        return SearchResponse::default();
    }
    SearchResponse {
        results: vec![SearchResult {
            title: "Search summary".to_string(),
            url: EXA_MCP_ENDPOINT.to_string(),
            snippet: compact_snippet(trimmed),
        }],
        note: Some("Exa returned unstructured text instead of Title/URL blocks".to_string()),
    }
}

/// Self-hosted or custom SearXNG JSON API backend (`<search_url>/search?format=json`).
pub struct SearxngBackend {
    client: reqwest::Client,
    base_url: Option<String>,
}

impl SearxngBackend {
    pub fn new(base_url: Option<String>) -> Self {
        Self::with_client(web_client(), base_url)
    }

    pub fn with_client(client: reqwest::Client, base_url: Option<String>) -> Self {
        Self { client, base_url }
    }
}

#[async_trait]
impl SearchBackend for SearxngBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let Some(base) = self
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(WebSearchError::InvalidInput(
                "web.search_url must be set for searxng backend".to_string(),
            ));
        };
        let endpoint = if base.ends_with("/search") {
            base.to_string()
        } else {
            format!("{}/search", base.trim_end_matches('/'))
        };
        let mut response = self
            .client
            .get(&endpoint)
            .query(&[("q", query), ("format", "json")])
            .header(reqwest::header::ACCEPT, "application/json")
            .header(
                reqwest::header::USER_AGENT,
                pled_harness_types::user_agent(),
            )
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| WebSearchError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(WebSearchError::Network(format!(
                "SearXNG returned HTTP {status}"
            )));
        }
        let body = pled_harness_net::read_body_capped(&mut response, MAX_SEARCH_PAGE_BYTES)
            .await
            .map_err(|e| WebSearchError::Network(format!("failed reading response: {e}")))?;
        parse_searxng_json(&String::from_utf8_lossy(&body), num_results)
    }
}

pub fn parse_searxng_json(raw: &str, max_results: usize) -> Result<SearchResponse, WebSearchError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| WebSearchError::Parse(format!("invalid SearXNG JSON: {e}")))?;
    let results = value
        .get("results")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let url = item.get("url").and_then(Value::as_str)?.trim();
                    if url.is_empty() {
                        return None;
                    }
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(url)
                        .trim();
                    let snippet = item
                        .get("content")
                        .and_then(Value::as_str)
                        .map(compact_snippet)
                        .unwrap_or_default();
                    Some(SearchResult {
                        title: title.to_string(),
                        url: url.to_string(),
                        snippet,
                    })
                })
                .take(max_results)
                .collect()
        })
        .unwrap_or_default();
    Ok(SearchResponse {
        results,
        note: None,
    })
}

/// Official Brave Search JSON API backend (requires `BRAVE_API_KEY`).
pub struct BraveBackend {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
}

impl BraveBackend {
    pub fn new() -> Self {
        Self::with_client(web_client())
    }

    pub fn with_client(client: reqwest::Client) -> Self {
        Self {
            client,
            endpoint: BRAVE_ENDPOINT.to_string(),
            api_key: env_key("BRAVE_API_KEY"),
        }
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }
}

impl Default for BraveBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SearchBackend for BraveBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let Some(key) = self.api_key.as_deref().filter(|s| !s.is_empty()) else {
            return Err(WebSearchError::InvalidInput(
                "BRAVE_API_KEY must be set for brave search backend".to_string(),
            ));
        };
        let count = num_results.clamp(1, 20).to_string();
        let mut response = self
            .client
            .get(self.endpoint.as_str())
            .query(&[("q", query), ("count", count.as_str())])
            .header("X-Subscription-Token", key)
            .header(reqwest::header::ACCEPT, "application/json")
            .header(
                reqwest::header::USER_AGENT,
                pled_harness_types::user_agent(),
            )
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| WebSearchError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(WebSearchError::Network(format!(
                "Brave search returned HTTP {status}"
            )));
        }
        let body = pled_harness_net::read_body_capped(&mut response, MAX_SEARCH_PAGE_BYTES)
            .await
            .map_err(|e| WebSearchError::Network(format!("failed reading response: {e}")))?;
        parse_brave_json(&String::from_utf8_lossy(&body), num_results)
    }
}

pub fn parse_brave_json(raw: &str, max_results: usize) -> Result<SearchResponse, WebSearchError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| WebSearchError::Parse(format!("invalid Brave JSON: {e}")))?;
    let results = value
        .pointer("/web/results")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let url = item.get("url").and_then(Value::as_str)?.trim();
                    if url.is_empty() {
                        return None;
                    }
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(url)
                        .trim();
                    let snippet = item
                        .get("description")
                        .and_then(Value::as_str)
                        .map(compact_snippet)
                        .unwrap_or_default();
                    Some(SearchResult {
                        title: title.to_string(),
                        url: url.to_string(),
                        snippet,
                    })
                })
                .take(max_results)
                .collect()
        })
        .unwrap_or_default();
    Ok(SearchResponse {
        results,
        note: None,
    })
}

/// Official Tavily Search JSON API backend (requires `TAVILY_API_KEY`).
pub struct TavilyBackend {
    client: reqwest::Client,
    endpoint: String,
    api_key: Option<String>,
}

impl TavilyBackend {
    pub fn new() -> Self {
        Self::with_client(web_client())
    }

    pub fn with_client(client: reqwest::Client) -> Self {
        Self {
            client,
            endpoint: TAVILY_ENDPOINT.to_string(),
            api_key: env_key("TAVILY_API_KEY"),
        }
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }
}

impl Default for TavilyBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SearchBackend for TavilyBackend {
    async fn search(
        &self,
        query: &str,
        num_results: usize,
        timeout: Duration,
    ) -> Result<SearchResponse, WebSearchError> {
        let Some(key) = self.api_key.as_deref().filter(|s| !s.is_empty()) else {
            return Err(WebSearchError::InvalidInput(
                "TAVILY_API_KEY must be set for tavily search backend".to_string(),
            ));
        };
        let payload = json!({
            "api_key": key,
            "query": query,
            "max_results": num_results.clamp(1, 20),
        });
        let mut response = self
            .client
            .post(self.endpoint.as_str())
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .header(
                reqwest::header::USER_AGENT,
                pled_harness_types::user_agent(),
            )
            .json(&payload)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| WebSearchError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            return Err(WebSearchError::Network(format!(
                "Tavily search returned HTTP {status}"
            )));
        }
        let body = pled_harness_net::read_body_capped(&mut response, MAX_SEARCH_PAGE_BYTES)
            .await
            .map_err(|e| WebSearchError::Network(format!("failed reading response: {e}")))?;
        parse_tavily_json(&String::from_utf8_lossy(&body), num_results)
    }
}

pub fn parse_tavily_json(raw: &str, max_results: usize) -> Result<SearchResponse, WebSearchError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| WebSearchError::Parse(format!("invalid Tavily JSON: {e}")))?;
    let results = value
        .get("results")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let url = item.get("url").and_then(Value::as_str)?.trim();
                    if url.is_empty() {
                        return None;
                    }
                    let title = item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(url)
                        .trim();
                    let snippet = item
                        .get("content")
                        .and_then(Value::as_str)
                        .map(compact_snippet)
                        .unwrap_or_default();
                    Some(SearchResult {
                        title: title.to_string(),
                        url: url.to_string(),
                        snippet,
                    })
                })
                .take(max_results)
                .collect()
        })
        .unwrap_or_default();
    Ok(SearchResponse {
        results,
        note: None,
    })
}
