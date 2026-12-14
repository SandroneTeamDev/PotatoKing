use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    pub args: HashMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct ModelResponse {
    pub text: String,
    pub tool_calls: Option<Vec<ToolCallRequest>>,
    pub stop_reason: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cache_read_tokens: Option<u64>,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn id(&self) -> &str;
    fn kind(&self) -> &str;
    async fn invoke(
        &self,
        model: &str,
        messages: Vec<Value>,
        tools: Option<Vec<ToolSchema>>,
    ) -> Result<ModelResponse, String>;
    async fn list_models(&self) -> Vec<String>;
    async fn health_check(&self) -> bool;
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| match part {
                Value::String(text) => text.clone(),
                Value::Object(map) => map.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                _ => String::new(),
            })
            .collect::<Vec<_>>()
            .join(""),
        other => other.to_string(),
    }
}

fn parse_args(raw: &str) -> HashMap<String, Value> {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .map(|map| map.into_iter().collect())
        .unwrap_or_default()
}

fn stop_reason(value: Option<&str>, mapping: &[(&str, &str)]) -> String {
    let Some(value) = value else { return "stop".to_string() };
    for (key, mapped) in mapping {
        if *key == value {
            return mapped.to_string();
        }
    }
    "end_turn".to_string()
}

pub struct OpenAIProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub extra_headers: HashMap<String, String>,
    pub extra_body: Value,
}

impl OpenAIProvider {
    fn headers(&self) -> reqwest::header::HeaderMap {
        let mut map = reqwest::header::HeaderMap::new();
        map.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        if let Some(key) = &self.api_key {
            if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")) {
                map.insert(reqwest::header::AUTHORIZATION, value);
            }
        }
        for (name, value) in &self.extra_headers {
            if let (Ok(name), Ok(value)) = (
                reqwest::header::HeaderName::from_bytes(name.as_bytes()),
                reqwest::header::HeaderValue::from_str(value),
            ) {
                map.insert(name, value);
            }
        }
        map
    }
}

#[async_trait]
impl ModelProvider for OpenAIProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> &str {
        "openai"
    }

    async fn invoke(
        &self,
        model: &str,
        messages: Vec<Value>,
        tools: Option<Vec<ToolSchema>>,
    ) -> Result<ModelResponse, String> {
        let mut body = json!({ "model": model, "messages": messages });
        if let Value::Object(extra) = &self.extra_body {
            if let Some(target) = body.as_object_mut() {
                for (key, value) in extra {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        if let Some(list) = &tools {
            if !list.is_empty() {
                let mapped: Vec<Value> = list
                    .iter()
                    .map(|tool| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": tool.name,
                                "description": tool.description,
                                "parameters": tool.parameters,
                            }
                        })
                    })
                    .collect();
                if let Some(target) = body.as_object_mut() {
                    target.insert("tools".to_string(), Value::Array(mapped));
                }
            }
        }

        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let response = client()
            .post(&url)
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("provider {} request failed: {error}", self.id))?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("provider {} error {}: {text}", self.id, status.as_u16()));
        }

        let data: Value = response
            .json()
            .await
            .map_err(|error| format!("provider {} invalid json: {error}", self.id))?;

        let message = data["choices"][0]["message"].clone();
        let text = message["content"].as_str().unwrap_or("").to_string();
        let tool_calls = message["tool_calls"].as_array().map(|calls| {
            calls
                .iter()
                .map(|call| ToolCallRequest {
                    id: call["id"].as_str().unwrap_or("").to_string(),
                    name: call["function"]["name"].as_str().unwrap_or("").to_string(),
                    args: parse_args(call["function"]["arguments"].as_str().unwrap_or("{}")),
                })
                .collect::<Vec<_>>()
        });

        let usage = &data["usage"];
        Ok(ModelResponse {
            text,
            tool_calls: tool_calls.filter(|calls| !calls.is_empty()),
            stop_reason: stop_reason(
                data["choices"][0]["finish_reason"].as_str(),
                &[
                    ("tool_calls", "tool_use"),
                    ("function_call", "tool_use"),
                    ("length", "max_tokens"),
                ],
            ),
            tokens_in: usage["prompt_tokens"].as_u64().unwrap_or(0),
            tokens_out: usage["completion_tokens"].as_u64().unwrap_or(0),
            cache_read_tokens: usage["prompt_tokens_details"]["cached_tokens"].as_u64(),
        })
    }

    async fn list_models(&self) -> Vec<String> {
        let url = format!("{}/models", self.base_url.trim_end_matches('/'));
        let response = client().get(&url).headers(self.headers()).send().await;
        let Ok(response) = response else { return Vec::new() };
        if !response.status().is_success() {
            return Vec::new();
        }
        let Ok(data) = response.json::<Value>().await else { return Vec::new() };
        data["data"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| entry["id"].as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn health_check(&self) -> bool {
        !self.list_models().await.is_empty()
    }
}

pub struct AnthropicProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub extra_headers: HashMap<String, String>,
    pub extra_body: Value,
}

fn anthropic_headers(api_key: &Option<String>, extra: &HashMap<String, String>) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    map.insert(
        reqwest::header::CONTENT_TYPE,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    map.insert(
        "anthropic-version",
        reqwest::header::HeaderValue::from_static("2023-06-01"),
    );
    if let Some(key) = api_key {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(key) {
            map.insert("x-api-key", value);
        }
    }
    for (name, value) in extra {
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_str(value),
        ) {
            map.insert(name, value);
        }
    }
    map
}

#[async_trait]
impl ModelProvider for AnthropicProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> &str {
        "anthropic"
    }

    async fn invoke(
        &self,
        model: &str,
        messages: Vec<Value>,
        tools: Option<Vec<ToolSchema>>,
    ) -> Result<ModelResponse, String> {
        let system = messages
            .iter()
            .filter(|message| message["role"] == "system")
            .map(|message| text_of(&message["content"]))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");

        let converted = convert_anthropic(&messages);

        let mut body = json!({
            "model": model,
            "max_tokens": 8192,
            "messages": converted,
        });
        if let Value::Object(extra) = &self.extra_body {
            if let Some(target) = body.as_object_mut() {
                for (key, value) in extra {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if let Some(list) = &tools {
            if !list.is_empty() {
                let mapped: Vec<Value> = list
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "input_schema": tool.parameters,
                        })
                    })
                    .collect();
                body["tools"] = Value::Array(mapped);
            }
        }

        let url = format!("{}/v1/messages", self.base_url.trim_end_matches('/'));
        let response = client()
            .post(&url)
            .headers(anthropic_headers(&self.api_key, &self.extra_headers))
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("provider {} request failed: {error}", self.id))?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("provider {} error {}: {text}", self.id, status.as_u16()));
        }
        let data: Value = response
            .json()
            .await
            .map_err(|error| format!("provider {} invalid json: {error}", self.id))?;

        let blocks = data["content"].as_array().cloned().unwrap_or_default();
        let text = blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .map(|block| block["text"].as_str().unwrap_or("").to_string())
            .collect::<Vec<_>>()
            .join("");
        let tool_calls: Vec<ToolCallRequest> = blocks
            .iter()
            .filter(|block| block["type"] == "tool_use")
            .map(|block| ToolCallRequest {
                id: block["id"].as_str().unwrap_or("").to_string(),
                name: block["name"].as_str().unwrap_or("").to_string(),
                args: block["input"]
                    .as_object()
                    .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default(),
            })
            .collect();

        let usage = &data["usage"];
        Ok(ModelResponse {
            text,
            tool_calls: if tool_calls.is_empty() { None } else { Some(tool_calls) },
            stop_reason: stop_reason(
                data["stop_reason"].as_str(),
                &[
                    ("tool_use", "tool_use"),
                    ("max_tokens", "max_tokens"),
                    ("end_turn", "end_turn"),
                ],
            ),
            tokens_in: usage["input_tokens"].as_u64().unwrap_or(0),
            tokens_out: usage["output_tokens"].as_u64().unwrap_or(0),
            cache_read_tokens: usage["cache_read_input_tokens"].as_u64(),
        })
    }

    async fn list_models(&self) -> Vec<String> {
        let url = format!("{}/v1/models", self.base_url.trim_end_matches('/'));
        let response = client()
            .get(&url)
            .headers(anthropic_headers(&self.api_key, &self.extra_headers))
            .send()
            .await;
        let Ok(response) = response else { return Vec::new() };
        if !response.status().is_success() {
            return Vec::new();
        }
        let Ok(data) = response.json::<Value>().await else { return Vec::new() };
        data["data"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| entry["id"].as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn health_check(&self) -> bool {
        !self.list_models().await.is_empty()
    }
}

fn convert_anthropic(messages: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let role_raw = message["role"].as_str().unwrap_or("user");
        if role_raw == "system" {
            continue;
        }
        let role = if role_raw == "assistant" { "assistant" } else { "user" };
        let mut blocks: Vec<Value> = Vec::new();

        if role == "assistant" {
            let text = text_of(&message["content"]);
            if !text.is_empty() {
                blocks.push(json!({ "type": "text", "text": text }));
            }
            if let Some(calls) = message["tool_calls"].as_array() {
                for call in calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call["id"].as_str().unwrap_or(""),
                        "name": call["function"]["name"].as_str().unwrap_or(""),
                        "input": parse_args(call["function"]["arguments"].as_str().unwrap_or("{}")),
                    }));
                }
            }
        } else if role_raw == "tool" {
            blocks.push(json!({
                "type": "tool_result",
                "tool_use_id": message["tool_call_id"].as_str().unwrap_or(""),
                "content": text_of(&message["content"]),
            }));
        } else {
            let text = text_of(&message["content"]);
            if !text.is_empty() {
                blocks.push(json!({ "type": "text", "text": text }));
            }
        }

        if blocks.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last["role"] == role {
                if let Some(list) = last["content"].as_array_mut() {
                    list.extend(blocks);
                }
                continue;
            }
        }
        out.push(json!({ "role": role, "content": blocks }));
    }
    out
}

pub struct GeminiProvider {
    pub id: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub extra_headers: HashMap<String, String>,
    pub extra_body: Value,
}

fn gemini_headers(api_key: &Option<String>, extra: &HashMap<String, String>) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    map.insert(
        reqwest::header::CONTENT_TYPE,
        reqwest::header::HeaderValue::from_static("application/json"),
    );
    if let Some(key) = api_key {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(key) {
            map.insert("x-goog-api-key", value);
        }
    }
    for (name, value) in extra {
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_str(value),
        ) {
            map.insert(name, value);
        }
    }
    map
}

#[async_trait]
impl ModelProvider for GeminiProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> &str {
        "gemini"
    }

    async fn invoke(
        &self,
        model: &str,
        messages: Vec<Value>,
        tools: Option<Vec<ToolSchema>>,
    ) -> Result<ModelResponse, String> {
        let system = messages
            .iter()
            .filter(|message| message["role"] == "system")
            .map(|message| text_of(&message["content"]))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");

        let converted = convert_gemini(&messages);
        let mut body = json!({ "contents": converted });
        if let Value::Object(extra) = &self.extra_body {
            if let Some(target) = body.as_object_mut() {
                for (key, value) in extra {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
        if !system.is_empty() {
            body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
        }
        if let Some(list) = &tools {
            if !list.is_empty() {
                let mapped: Vec<Value> = list
                    .iter()
                    .map(|tool| {
                        json!({
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        })
                    })
                    .collect();
                body["tools"] = json!([{ "functionDeclarations": mapped }]);
            }
        }

        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url.trim_end_matches('/'),
            model
        );
        let response = client()
            .post(&url)
            .headers(gemini_headers(&self.api_key, &self.extra_headers))
            .json(&body)
            .send()
            .await
            .map_err(|error| format!("provider {} request failed: {error}", self.id))?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!("provider {} error {}: {text}", self.id, status.as_u16()));
        }
        let data: Value = response
            .json()
            .await
            .map_err(|error| format!("provider {} invalid json: {error}", self.id))?;

        let candidate = &data["candidates"][0];
        let parts = candidate["content"]["parts"].as_array().cloned().unwrap_or_default();
        let text = parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
        let tool_calls: Vec<ToolCallRequest> = parts
            .iter()
            .enumerate()
            .filter(|(_, part)| !part["functionCall"].is_null())
            .map(|(index, part)| ToolCallRequest {
                id: format!(
                    "{}-{}-{}",
                    part["functionCall"]["name"].as_str().unwrap_or("call"),
                    index,
                    crate::types::now_ms()
                ),
                name: part["functionCall"]["name"].as_str().unwrap_or("").to_string(),
                args: part["functionCall"]["args"]
                    .as_object()
                    .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                    .unwrap_or_default(),
            })
            .collect();

        let usage = &data["usageMetadata"];
        Ok(ModelResponse {
            text,
            tool_calls: if tool_calls.is_empty() { None } else { Some(tool_calls) },
            stop_reason: stop_reason(
                candidate["finishReason"].as_str(),
                &[("STOP", "end_turn"), ("MAX_TOKENS", "max_tokens")],
            ),
            tokens_in: usage["promptTokenCount"].as_u64().unwrap_or(0),
            tokens_out: usage["candidatesTokenCount"].as_u64().unwrap_or(0),
            cache_read_tokens: usage["cachedContentTokenCount"].as_u64(),
        })
    }

    async fn list_models(&self) -> Vec<String> {
        let url = format!("{}/v1beta/models", self.base_url.trim_end_matches('/'));
        let response = client()
            .get(&url)
            .headers(gemini_headers(&self.api_key, &self.extra_headers))
            .send()
            .await;
        let Ok(response) = response else { return Vec::new() };
        if !response.status().is_success() {
            return Vec::new();
        }
        let Ok(data) = response.json::<Value>().await else { return Vec::new() };
        data["models"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| {
                        entry["name"]
                            .as_str()
                            .map(|name| name.trim_start_matches("models/").to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn health_check(&self) -> bool {
        !self.list_models().await.is_empty()
    }
}

fn convert_gemini(messages: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut pending: HashMap<String, String> = HashMap::new();

    for message in messages {
        let role_raw = message["role"].as_str().unwrap_or("user");
        if role_raw == "system" {
            continue;
        }
        let role = if role_raw == "assistant" { "model" } else { "user" };
        let mut parts: Vec<Value> = Vec::new();

        if role == "model" {
            let text = text_of(&message["content"]);
            if !text.is_empty() {
                parts.push(json!({ "text": text }));
            }
            if let Some(calls) = message["tool_calls"].as_array() {
                for call in calls {
                    let name = call["function"]["name"].as_str().unwrap_or("").to_string();
                    if let Some(id) = call["id"].as_str() {
                        pending.insert(id.to_string(), name.clone());
                    }
                    parts.push(json!({
                        "functionCall": {
                            "name": name,
                            "args": parse_args(call["function"]["arguments"].as_str().unwrap_or("{}")),
                        }
                    }));
                }
            }
        } else if role_raw == "tool" {
            let id = message["tool_call_id"].as_str().unwrap_or("");
            let name = pending.get(id).cloned().unwrap_or_else(|| "tool".to_string());
            parts.push(json!({
                "functionResponse": {
                    "name": name,
                    "response": { "result": text_of(&message["content"]) },
                }
            }));
        } else {
            let text = text_of(&message["content"]);
            if !text.is_empty() {
                parts.push(json!({ "text": text }));
            }
        }

        if parts.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last["role"] == role {
                if let Some(list) = last["parts"].as_array_mut() {
                    list.extend(parts);
                }
                continue;
            }
        }
        out.push(json!({ "role": role, "parts": parts }));
    }
    out
}

pub fn default_base_url(kind: &str) -> &'static str {
    match kind {
        "ollama" => "http://127.0.0.1:11434/v1",
        "llama_cpp" => "http://127.0.0.1:8080/v1",
        "mnn" => "http://127.0.0.1:8080/v1",
        _ => "http://127.0.0.1:1234/v1",
    }
}

pub fn create_provider(config: &crate::types::ProviderConfig) -> Arc<dyn ModelProvider> {
    let base = if config.base_url.is_empty() {
        default_base_url(config.kind.as_str()).to_string()
    } else {
        config.base_url.clone()
    };
    let body = config.body.clone().unwrap_or_else(|| json!({}));
    match config.kind.as_str() {
        "anthropic" => Arc::new(AnthropicProvider {
            id: config.id.clone(),
            base_url: base,
            api_key: config.api_key.clone(),
            extra_headers: config.headers.clone(),
            extra_body: body,
        }),
        "gemini" => Arc::new(GeminiProvider {
            id: config.id.clone(),
            base_url: base,
            api_key: config.api_key.clone(),
            extra_headers: config.headers.clone(),
            extra_body: body,
        }),
        _ => Arc::new(OpenAIProvider {
            id: config.id.clone(),
            base_url: base,
            api_key: config.api_key.clone(),
            extra_headers: config.headers.clone(),
            extra_body: body,
        }),
    }
}
