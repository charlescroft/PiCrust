pub mod local_store;
pub mod native_index;
pub mod session_controller;
pub mod sidecar;
pub mod sse;
pub mod types;
pub mod workspace_extras;

use anyhow::Result;
use reqwest::{Client, Method, RequestBuilder, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::OnceLock;
use std::time::Duration;
use types::*;

pub(crate) fn tokio_runtime() -> &'static tokio::runtime::Handle {
    static RT: OnceLock<tokio::runtime::Handle> = OnceLock::new();
    RT.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build single-thread tokio http runtime");
        let handle = rt.handle().clone();
        std::thread::Builder::new()
            .name("picrust-http".to_string())
            .stack_size(512 * 1024)
            .spawn(move || rt.block_on(std::future::pending::<()>()))
            .expect("spawn single-thread tokio http driver");
        handle
    })
}

async fn run_on_tokio<F, T>(fut: F) -> Result<T>
where
    F: Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = smol::channel::bounded(1);
    tokio_runtime().spawn(async move {
        let _ = tx.send(fut.await).await;
    });
    rx.recv().await.map_err(|_| anyhow::anyhow!("HTTP worker cancelled"))?
}

/// Creates a `std::process::Command` with `CREATE_NO_WINDOW` set on Windows so background
/// tools (`git`, `node`, etc.) never flash a black console window over the GUI.
pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

async fn decode_response<T: DeserializeOwned>(resp: Response, rich_error: bool) -> Result<T> {
    if !rich_error {
        return Ok(resp.error_for_status()?.json::<T>().await?);
    }
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(String::from))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if text.trim().is_empty() {
                    status.to_string()
                } else {
                    text.chars().take(300).collect()
                }
            });
        anyhow::bail!("{detail}");
    }
    Ok(resp.json::<T>().await?)
}

#[derive(Clone)]
pub struct PiDaemonClient {
    http: Client,
    pub base_url: String,
    pub token: String,
    pub instance_id: String,
}

#[allow(dead_code)]
impl PiDaemonClient {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>, instance_id: impl Into<String>) -> Self {
        let http = Client::builder()
            .no_proxy()
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .pool_idle_timeout(None)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http, base_url: base_url.into(), token: token.into(), instance_id: instance_id.into() }
    }

    pub fn raw_http(&self) -> Client {
        self.http.clone()
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("{}{}", self.base_url.trim_end_matches('/'), path);
        self.http
            .request(method, url)
            .header("x-pi-desktop-token", &self.token)
            .header("x-pi-desktop-instance", &self.instance_id)
    }

    async fn send_retry<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        path: &str,
        body: Option<&impl Serialize>,
        retry_ms: u64,
        rich_error: bool,
    ) -> Result<T> {
        let build = || {
            let r = self.request(method.clone(), path);
            if let Some(b) = body { r.json(b) } else { r }
        };
        let (req1, req2) = (build(), build());
        run_on_tokio(async move {
            let resp = match req1.send().await {
                Ok(r) => r,
                Err(e) if e.is_connect() => {
                    tokio::time::sleep(Duration::from_millis(retry_ms)).await;
                    req2.send().await?
                }
                Err(e) => return Err(e.into()),
            };
            decode_response(resp, rich_error).await
        })
        .await
    }

    async fn send_once<T: DeserializeOwned + Send + 'static>(
        &self,
        req: RequestBuilder,
        rich_error: bool,
    ) -> Result<T> {
        run_on_tokio(async move { decode_response(req.send().await?, rich_error).await }).await
    }

    async fn get_json<T: DeserializeOwned + Send + 'static>(&self, path: &str) -> Result<T> {
        self.send_retry(Method::GET, path, Option::<&()>::None, 300, false).await
    }

    async fn post_json<B: Serialize, T: DeserializeOwned + Send + 'static>(&self, path: &str, body: &B) -> Result<T> {
        self.send_retry(Method::POST, path, Some(body), 350, true).await
    }

    async fn put_json<B: Serialize, T: DeserializeOwned + Send + 'static>(&self, path: &str, body: &B) -> Result<T> {
        self.send_retry(Method::PUT, path, Some(body), 300, false).await
    }

    async fn get_with_cwd(&self, base: &str, cwd: Option<&str>) -> Result<Value> {
        let path = match cwd {
            Some(c) => format!("{base}?cwd={}", url_encode(c)),
            None => base.to_string(),
        };
        self.get_json(&path).await
    }

    pub async fn health(&self) -> Result<Value> {
        let req = self.request(Method::GET, "/health").timeout(Duration::from_millis(2000));
        let fallback = self.request(Method::GET, "/api/home").timeout(Duration::from_millis(2000));
        run_on_tokio(async move {
            let resp = match req.send().await.and_then(|r| r.error_for_status()) {
                Ok(r) => r,
                Err(_) => fallback.send().await?.error_for_status()?,
            };
            Ok(resp.json::<Value>().await?)
        })
        .await
    }

    pub async fn get_json_path(&self, path: &str) -> Result<Value> {
        self.get_json(path).await
    }

    // --- Sessions ---
    pub async fn list_sessions(&self, summary: bool) -> Result<Value> {
        self.get_json(if summary { "/api/sessions?summary=1" } else { "/api/sessions" }).await
    }

    pub async fn get_session(&self, id: &str) -> Result<Value> {
        self.get_json(&format!("/api/sessions/{id}?tail=1000&wholeTurns=1")).await
    }

    pub async fn get_session_context(&self, id: &str, leaf_id: Option<&str>) -> Result<Value> {
        let path = match leaf_id {
            Some(leaf) => format!("/api/sessions/{id}/context?leafId={leaf}"),
            None => format!("/api/sessions/{id}/context"),
        };
        self.get_json(&path).await
    }

    pub async fn rename_session(&self, id: &str, name: &str) -> Result<Value> {
        let req = self.request(Method::PATCH, &format!("/api/sessions/{id}")).json(&json!({ "name": name }));
        self.send_once(req, false).await
    }

    pub async fn delete_session(&self, id: &str) -> Result<Value> {
        self.send_once(self.request(Method::DELETE, &format!("/api/sessions/{id}")), false).await
    }

    pub async fn fork_session(&self, id: &str, entry_id: &str) -> Result<Value> {
        self.post_json(&format!("/api/sessions/{id}/fork"), &json!({ "entryId": entry_id })).await
    }

    pub async fn get_chat_workspace(&self) -> Result<std::path::PathBuf> {
        let val: Value = self.get_json("/api/chat-workspace").await?;
        val.get("cwd")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(std::path::PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Missing cwd in /api/chat-workspace response"))
    }

    // --- Agent commands ---
    pub async fn start_new_session(
        &self,
        cwd: &str,
        message: &str,
        tool_names: &[&str],
        provider: Option<&str>,
        model_id: Option<&str>,
        thinking_level: Option<&str>,
        images: &[Value],
    ) -> Result<Value> {
        let mut body = json!({
            "cwd": cwd,
            "type": "prompt",
            "message": message,
            "toolNames": tool_names,
            "provider": provider,
            "modelId": model_id,
        });
        if let Some(obj) = body.as_object_mut() {
            if let Some(tl) = thinking_level {
                obj.insert("thinkingLevel".to_string(), json!(tl));
            }
            if !images.is_empty() {
                obj.insert("images".to_string(), json!(images));
            }
        }
        self.post_json("/api/agent/new", &body).await
    }

    pub async fn get_agent_state(&self, session_id: &str) -> Result<Value> {
        self.get_json(&format!("/api/agent/{session_id}?systemPrompt=0")).await
    }

    pub async fn send_agent_command(&self, session_id: &str, cmd: Value) -> Result<Value> {
        self.post_json(&format!("/api/agent/{session_id}"), &cmd).await
    }

    pub async fn abort_agent(&self, session_id: &str) -> Result<Value> {
        self.send_agent_command(session_id, json!({ "type": "abort" })).await
    }

    pub async fn navigate_tree(&self, session_id: &str, target_id: &str) -> Result<Value> {
        self.send_agent_command(session_id, json!({ "type": "navigate_tree", "targetId": target_id })).await
    }

    pub async fn set_session_model(&self, session_id: &str, provider: &str, model_id: &str) -> Result<Value> {
        self.send_agent_command(session_id, json!({ "type": "set_model", "provider": provider, "modelId": model_id })).await
    }

    pub async fn set_thinking_level(&self, session_id: &str, level: ThinkingLevel) -> Result<Value> {
        self.send_agent_command(session_id, json!({ "type": "set_thinking_level", "level": level.as_str() })).await
    }

    pub async fn set_session_tools(&self, session_id: &str, tool_names: &[&str]) -> Result<Value> {
        self.send_agent_command(session_id, json!({ "type": "set_tools", "toolNames": tool_names })).await
    }

    pub async fn respond_extension_ui(&self, session_id: &str, request_id: &str, response: Value) -> Result<Value> {
        let mut body = serde_json::Map::new();
        body.insert("type".to_string(), json!("extension_ui_response"));
        body.insert("id".to_string(), json!(request_id));
        if let Value::Object(map) = response {
            body.extend(map);
        }
        self.send_agent_command(session_id, Value::Object(body)).await
    }

    pub fn agent_events_url(&self, session_id: &str) -> String {
        format!("{}/api/agent/{session_id}/events?holder={}", self.base_url.trim_end_matches('/'), self.instance_id)
    }

    pub fn running_events_url(&self) -> String {
        format!("{}/api/agent/running/events", self.base_url.trim_end_matches('/'))
    }

    // --- Models & Auth ---
    pub async fn get_models(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/models", cwd).await
    }

    pub async fn get_enabled_models(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/models/enabled", cwd).await
    }

    pub async fn set_enabled_model(&self, action: Value) -> Result<Value> {
        self.put_json("/api/models/enabled", &action).await
    }

    pub async fn refresh_model_catalog(&self) -> Result<Value> {
        self.post_json("/api/models/refresh", &json!({})).await
    }

    pub async fn get_auth_all_providers(&self) -> Result<Value> {
        self.get_json("/api/auth/all-providers").await
    }

    pub async fn get_oauth_providers(&self) -> Result<Value> {
        self.get_json("/api/auth/providers").await
    }

    pub async fn set_api_key(&self, provider: &str, api_key: &str) -> Result<Value> {
        self.post_json(&format!("/api/auth/api-key/{provider}"), &json!({ "apiKey": api_key })).await
    }

    pub async fn get_models_config(&self) -> Result<Value> {
        self.get_json("/api/models-config").await
    }

    pub async fn put_models_config(&self, config: Value) -> Result<Value> {
        self.put_json("/api/models-config", &config).await
    }

    /// Lists a provider's models by asking the provider's own Base URL, mirroring
    /// pi's `buildModelsListUrl`. No pi service is involved.
    pub async fn discover_models_from_provider(&self, provider_name: &str, provider: &Value) -> Result<Value> {
        let base = provider
            .get("baseUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Provider has no Base URL"))?
            .trim_end_matches('/');
        let api = provider.get("api").and_then(Value::as_str).unwrap_or("openai-completions");
        let api_key = resolve_provider_key(provider, provider_name);

        let mut url = build_models_url(base, api)?;
        let extra_param = match api {
            "anthropic-messages" if !url.contains("limit=") => Some("limit=100"),
            "google-generative-ai" if !url.contains("pageSize=") => Some("pageSize=100"),
            _ => None,
        };
        if let Some(p) = extra_param {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(p);
        }

        let mut req = self.http.get(&url).header("Accept", "application/json");
        if api == "anthropic-messages" {
            req = req.header("anthropic-version", "2023-06-01");
        }
        if let Some(key) = api_key.as_deref() {
            req = match api {
                "anthropic-messages" => req.header("x-api-key", key),
                "google-generative-ai" => req.header("x-goog-api-key", key),
                _ => req.header("Authorization", format!("Bearer {key}")),
            };
        }

        run_on_tokio(async move {
            let resp = req.send().await?;
            let status = resp.status();
            let text = resp.text().await?;
            if !status.is_success() {
                anyhow::bail!("{url} -> HTTP {}: {}", status.as_u16(), text.chars().take(300).collect::<String>());
            }
            let payload: Value = serde_json::from_str(&text)
                .map_err(|_| anyhow::anyhow!("Upstream model list was not valid JSON"))?;
            let models = parse_models_list(&payload);
            if models.is_empty() {
                anyhow::bail!("No models found in the upstream response");
            }
            Ok(json!({ "models": models, "endpoint": url }))
        })
        .await
    }

    pub async fn discover_provider_models(&self, provider_name: &str, provider: Value) -> Result<Value> {
        self.post_json("/api/models-config/discover", &json!({ "providerName": provider_name, "provider": provider })).await
    }

    pub async fn get_artifacts_settings(&self) -> Result<Value> {
        self.get_json("/api/artifacts/settings").await
    }

    pub async fn set_artifacts_settings(&self, enabled: bool) -> Result<Value> {
        self.put_json("/api/artifacts/settings", &json!({ "enabled": enabled })).await
    }

    pub async fn get_session_title_settings(&self) -> Result<Value> {
        self.get_json("/api/session-title/settings").await
    }

    pub async fn set_session_title_settings(&self, enabled: bool) -> Result<Value> {
        self.put_json("/api/session-title/settings", &json!({ "enabled": enabled })).await
    }

    // --- Network Proxy ---
    pub async fn get_network_proxy(&self) -> Result<Value> {
        self.get_json("/api/network-proxy").await
    }

    pub async fn set_network_proxy(&self, payload: Value) -> Result<Value> {
        self.put_json("/api/network-proxy", &payload).await
    }

    // --- Worktrees & Git ---
    pub async fn validate_cwd(&self, cwd: &str) -> Result<Value> {
        self.post_json("/api/cwd/validate", &json!({ "cwd": cwd })).await
    }

    pub async fn list_worktrees(&self, cwd: &str) -> Result<Value> {
        self.get_json(&format!("/api/worktrees?cwd={}", url_encode(cwd))).await
    }

    pub async fn git_status(&self, cwd: &str) -> Result<Value> {
        self.get_json(&format!("/api/git/status?cwd={}", url_encode(cwd))).await
    }

    pub async fn git_diff(&self, cwd: &str, path: Option<&str>) -> Result<Value> {
        let mut url = format!("/api/git/diff?cwd={}", url_encode(cwd));
        if let Some(p) = path {
            url.push_str(&format!("&path={}", url_encode(p)));
        }
        self.get_json(&url).await
    }

    // --- MCP / Skills / Plugins / Subagents ---
    pub async fn get_mcp(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/mcp", cwd).await
    }

    pub async fn mcp_action(&self, payload: Value) -> Result<Value> {
        self.post_json("/api/mcp", &payload).await
    }

    pub async fn test_mcp_server(&self, payload: Value) -> Result<Value> {
        self.post_json("/api/mcp/test", &payload).await
    }

    pub async fn set_project_trust(&self, cwd: &str, trusted: bool) -> Result<Value> {
        self.put_json("/api/project-trust", &json!({ "cwd": cwd, "trusted": trusted })).await
    }

    pub async fn get_skills(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/skills", cwd).await
    }

    pub async fn toggle_skill(&self, file_path: &str, disable_model_invocation: bool) -> Result<Value> {
        let req = self.request(Method::PATCH, "/api/skills").json(&json!({
            "filePath": file_path,
            "disableModelInvocation": disable_model_invocation,
        }));
        self.send_once(req, false).await
    }

    pub async fn search_skills(&self, query: &str) -> Result<Value> {
        self.post_json("/api/skills/search", &json!({ "query": query, "limit": 20 })).await
    }

    pub async fn install_skill(&self, package: &str, scope: &str, cwd: Option<&str>) -> Result<Value> {
        let req = self
            .request(Method::POST, "/api/skills/install")
            .timeout(Duration::from_secs(125))
            .json(&json!({ "package": package, "scope": scope, "cwd": cwd }));
        self.send_once(req, true).await
    }

    pub async fn save_subagent_profile(&self, payload: Value) -> Result<Value> {
        self.put_json("/api/subagents/profiles", &payload).await
    }

    pub async fn get_plugins(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/plugins", cwd).await
    }

    pub async fn plugin_action(&self, payload: Value) -> Result<Value> {
        self.post_json("/api/plugins", &payload).await
    }

    pub async fn get_subagent_settings(&self) -> Result<Value> {
        self.get_json("/api/subagents/settings").await
    }

    pub async fn set_subagent_settings(&self, payload: Value) -> Result<Value> {
        self.put_json("/api/subagents/settings", &payload).await
    }

    pub async fn get_subagents(&self, cwd: Option<&str>) -> Result<Value> {
        self.get_with_cwd("/api/subagents/profiles", cwd).await
    }

    pub async fn toggle_subagent_profile(&self, payload: Value) -> Result<Value> {
        self.send_once(self.request(Method::PATCH, "/api/subagents/profiles").json(&payload), false).await
    }

    // --- Tasks / Scheduled / Artifacts ---
    pub async fn get_agent_tasks(&self) -> Result<Value> {
        self.get_json("/api/agent/tasks").await
    }

    pub async fn get_scheduled_tasks(&self) -> Result<Value> {
        self.get_json("/api/scheduled-tasks").await
    }

    pub async fn create_scheduled_task_payload(&self, payload: Value) -> Result<Value> {
        self.send_once(self.request(Method::POST, "/api/scheduled-tasks").json(&payload), true).await
    }

    pub async fn update_scheduled_task(&self, id: &str, payload: Value) -> Result<Value> {
        self.send_once(self.request(Method::PATCH, &format!("/api/scheduled-tasks/{id}")).json(&payload), true).await
    }

    pub async fn delete_scheduled_task(&self, id: &str) -> Result<Value> {
        self.send_once(self.request(Method::DELETE, &format!("/api/scheduled-tasks/{id}")), false).await
    }

    pub async fn run_scheduled_task(&self, id: &str) -> Result<Value> {
        self.post_json(&format!("/api/scheduled-tasks/{id}/run"), &json!({})).await
    }

    pub async fn get_scheduled_runs(&self, id: &str, limit: usize, before: Option<&str>) -> Result<Value> {
        let mut path = format!("/api/scheduled-tasks/{id}/runs?limit={limit}");
        if let Some(b) = before {
            path.push_str(&format!("&before={}", url_encode(b)));
        }
        self.get_json(&path).await
    }

    pub async fn mark_scheduled_run_seen(&self, id: &str, run_id: &str) -> Result<Value> {
        self.post_json(&format!("/api/scheduled-tasks/{id}/runs/{run_id}/seen"), &json!({})).await
    }

    pub async fn preview_scheduled_cron(&self, expr: &str, timezone: &str) -> Result<Value> {
        self.post_json("/api/scheduled-tasks/preview", &json!({ "expr": expr, "timezone": timezone })).await
    }

    pub async fn takeover_scheduler(&self) -> Result<Value> {
        self.post_json("/api/scheduled-tasks/scheduler/takeover", &json!({})).await
    }

    pub fn scheduled_events_url(&self) -> String {
        format!("{}/api/scheduled-tasks/events", self.base_url.trim_end_matches('/'))
    }

    pub async fn get_artifacts(&self, query: Option<&str>) -> Result<Value> {
        let path = match query {
            Some(q) if !q.is_empty() => format!("/api/artifacts?q={}", url_encode(q)),
            _ => "/api/artifacts".to_string(),
        };
        self.get_json(&path).await
    }

    pub async fn get_artifact_item(&self, session_id: &str, identifier: &str) -> Result<Value> {
        self.get_json(&format!(
            "/api/artifacts/item?session={}&identifier={}",
            url_encode(session_id),
            url_encode(identifier)
        ))
        .await
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Strips a pasted chat endpoint and appends the API root's `/models` path.
fn build_models_url(base: &str, api: &str) -> Result<String> {
    let mut url = base.trim();
    for suffix in ["/chat/completions", "/completions", "/messages", "/responses", "/embeddings", "/rerankings", "/rerank"] {
        if let Some(stripped) = url.strip_suffix(suffix) {
            url = stripped;
            break;
        }
    }
    let url = url.trim_end_matches('/');
    if url.to_ascii_lowercase().ends_with("/models") {
        return Ok(url.to_string());
    }
    let has_version = url
        .to_ascii_lowercase()
        .rsplit('/')
        .next()
        .is_some_and(|seg| {
            let rest = seg.strip_prefix('v').unwrap_or("");
            let rest = rest.strip_suffix("beta").unwrap_or(rest);
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
        });
    let version_path = if has_version {
        ""
    } else {
        match api {
            "anthropic-messages" => "/v1",
            "google-generative-ai" => "/v1beta",
            _ => "",
        }
    };
    Ok(format!("{url}{version_path}/models"))
}

/// Reads `{data:[...]}`, `{models:[...]}`, or a map of models into the
/// `models.json` entry shape the settings page understands.
pub fn parse_models_list(payload: &Value) -> Vec<Value> {
    let items: Vec<&Value> = ["data", "models", "items", "results"]
        .iter()
        .find_map(|k| payload.get(*k))
        .map(|arr| match arr {
            Value::Array(a) => a.iter().collect(),
            Value::Object(o) => o.values().collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default();

    let pick_u64 = |o: &serde_json::Map<String, Value>, keys: &[&str]| {
        keys.iter().find_map(|k| o.get(*k).and_then(Value::as_u64))
    };

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for item in items {
        let (raw_id, name) = match item {
            Value::String(s) => (s.trim().to_string(), None),
            Value::Object(o) => {
                let id = ["id", "name", "model"]
                    .iter()
                    .find_map(|k| o.get(*k).and_then(Value::as_str))
                    .unwrap_or("")
                    .trim()
                    .trim_start_matches("models/")
                    .to_string();
                let name = ["display_name", "displayName", "name"]
                    .iter()
                    .find_map(|k| o.get(*k).and_then(Value::as_str))
                    .map(str::to_string)
                    .filter(|n| !n.is_empty() && n != &id);
                (id, name)
            }
            _ => continue,
        };
        if raw_id.is_empty() || !seen.insert(raw_id.clone()) {
            continue;
        }
        let mut obj = serde_json::Map::new();
        obj.insert("id".to_string(), json!(raw_id));
        if let Some(name) = name {
            obj.insert("name".to_string(), json!(name));
        }
        if let Value::Object(o) = item {
            if ["supports_thinking", "supports_reasoning", "reasoning", "thinking"]
                .iter()
                .find_map(|k| o.get(*k).and_then(Value::as_bool))
                .unwrap_or(false)
            {
                obj.insert("reasoning".to_string(), json!(true));
            }
            if let Some(cw) = pick_u64(o, &["context_length", "max_context_length", "context_window", "contextWindow", "max_model_len"]) {
                obj.insert("contextWindow".to_string(), json!(cw));
            }
            if let Some(mi) = pick_u64(o, &["max_input_tokens", "maxInputTokens", "maxInput", "inputTokenLimit", "max_prompt_tokens"]) {
                obj.insert("maxInput".to_string(), json!(mi));
            }
            if let Some(mt) = pick_u64(o, &["max_output_tokens", "max_completion_tokens", "maxTokens", "outputTokenLimit"]) {
                obj.insert("maxTokens".to_string(), json!(mt));
            }
            if o.get("supports_images").and_then(Value::as_bool).unwrap_or(false) {
                obj.insert("input".to_string(), json!(["text", "image"]));
            }
        }
        out.push(Value::Object(obj));
    }
    out.sort_by(|a, b| {
        let key = |v: &Value| v.get("id").and_then(Value::as_str).unwrap_or("").to_lowercase();
        key(a).cmp(&key(b))
    });
    out
}

/// Resolves the token used to probe a provider's model list (`$ENV` -> literal -> stored).
pub fn resolve_provider_key(provider: &Value, provider_name: &str) -> Option<String> {
    if let Some(raw) = provider.get("apiKey").and_then(Value::as_str).map(str::trim) {
        if let Some(var) = raw.strip_prefix('$') {
            let name = var.trim_start_matches('{').trim_end_matches('}');
            if let Ok(value) = std::env::var(name) {
                if !value.trim().is_empty() {
                    return Some(value.trim().to_string());
                }
            }
        } else if !raw.is_empty() && !raw.starts_with('!') {
            return Some(raw.to_string());
        }
    }
    (!provider_name.is_empty()).then(|| stored_credential_key(provider_name)).flatten()
}

fn stored_credential_key(provider_name: &str) -> Option<String> {
    let agent_dir = crate::client::native_index::user_home().join(".pi").join("agent");
    let read_json = |file: &str| {
        std::fs::read_to_string(agent_dir.join(file))
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    };
    if let Some(key) = read_json("models.json")
        .as_ref()
        .and_then(|v| v.get("providers")?.get(provider_name)?.get("apiKey")?.as_str())
        .map(str::trim)
        .filter(|k| !k.is_empty() && !k.starts_with('$') && !k.starts_with('!'))
    {
        return Some(key.to_string());
    }
    read_json("auth.json")
        .as_ref()
        .and_then(|v| v.get(provider_name))
        .and_then(|e| {
            ["key", "apiKey", "access", "accessToken"]
                .iter()
                .find_map(|k| e.get(*k).and_then(Value::as_str))
        })
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(String::from)
}

#[cfg(test)]
mod discovery_tests {
    use super::*;

    #[test]
    fn builds_models_url_per_api() {
        assert_eq!(build_models_url("https://api.openai.com/v1", "openai-completions").unwrap(), "https://api.openai.com/v1/models");
        assert_eq!(build_models_url("https://api.anthropic.com", "anthropic-messages").unwrap(), "https://api.anthropic.com/v1/models");
        assert_eq!(build_models_url("https://api.anthropic.com/v1", "anthropic-messages").unwrap(), "https://api.anthropic.com/v1/models");
        assert_eq!(
            build_models_url("https://generativelanguage.googleapis.com", "google-generative-ai").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(build_models_url("https://host/v1/chat/completions", "openai-completions").unwrap(), "https://host/v1/models");
        assert_eq!(build_models_url("http://127.0.0.1:8045", "openai-responses").unwrap(), "http://127.0.0.1:8045/models");
    }

    #[test]
    fn every_catalog_provider_builds_a_models_url() {
        for preset in crate::provider_catalog::all() {
            let url = build_models_url(preset.base_url, preset.api)
                .unwrap_or_else(|e| panic!("{}: {e}", preset.id));
            assert!(url.ends_with("/models"), "{} produced unexpected model URL {url}", preset.id);
        }
    }

    #[test]
    fn resolves_env_and_literal_keys_for_probing() {
        // SAFETY: single-threaded test setup, no other thread reads the environment.
        unsafe { std::env::set_var("PI_GPUI_TEST_KEY", "sk-test-123") };
        assert_eq!(resolve_provider_key(&json!({ "apiKey": "$PI_GPUI_TEST_KEY" }), "unused"), Some("sk-test-123".to_string()));
        assert_eq!(resolve_provider_key(&json!({ "apiKey": "sk-literal" }), "unused"), Some("sk-literal".to_string()));
        assert_eq!(resolve_provider_key(&json!({ "apiKey": "!echo secret" }), ""), None);
    }

    #[test]
    fn parses_capabilities_from_model_list() {
        let payload = json!({
            "data": [{
                "id": "claude-opus-4-6",
                "display_name": "Claude Opus 4.6",
                "supports_thinking": true,
                "context_length": 250000,
                "max_output_tokens": 64000,
                "supports_images": true
            }]
        });
        let parsed = parse_models_list(&payload);
        assert_eq!(parsed.len(), 1);
        let m = &parsed[0];
        assert_eq!(m["id"], "claude-opus-4-6");
        assert_eq!(m["name"], "Claude Opus 4.6");
        assert_eq!(m["reasoning"], true);
        assert_eq!(m["contextWindow"], 250000);
        assert_eq!(m["maxTokens"], 64000);
        assert_eq!(m["input"], json!(["text", "image"]));
    }

    #[test]
    fn parses_openai_anthropic_and_google_lists() {
        let parsed = parse_models_list(&json!({ "data": [{ "id": "m-2" }, { "id": "m-1" }] }));
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["id"], "m-1");

        let parsed = parse_models_list(&json!({ "data": [{ "id": "claude-x", "display_name": "Claude X" }] }));
        assert_eq!(parsed[0]["display_name".to_string()], Value::Null);
        assert_eq!(parsed[0]["name"], "Claude X");

        let parsed = parse_models_list(&json!({ "models": [{ "name": "models/gemini-2", "displayName": "Gemini 2" }] }));
        assert_eq!(parsed[0]["id"], "gemini-2");
        assert_eq!(parsed[0]["name"], "Gemini 2");
    }
}

#[cfg(test)]
mod live_antigravity_discovery_test {
    use super::*;

    #[test]
    fn probes_antigravity_manager_with_stored_key() {
        let models_path = crate::client::native_index::user_home().join(".pi").join("agent").join("models.json");
        let Ok(raw) = std::fs::read_to_string(&models_path) else { return; };
        let Ok(parsed) = serde_json::from_str::<Value>(&raw) else { return; };
        let Some(provider) = parsed.get("providers").and_then(|p| p.get("antigravity")) else { return; };

        let key = resolve_provider_key(provider, "antigravity");
        assert!(key.is_some(), "antigravity apiKey should be found in models.json: {key:?}");
        assert_eq!(key.as_deref(), Some("sk-dcd0bdc0b8f24465a7c9e991299c4cdc"));

        let addr: std::net::SocketAddr = "127.0.0.1:8045".parse().unwrap();
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err() {
            return;
        }

        let client = PiDaemonClient::new("http://127.0.0.1:38471", "test", "test");
        let (tx, rx) = smol::channel::bounded(1);
        let prov = provider.clone();
        tokio_runtime().spawn(async move {
            let _ = tx.send(client.discover_models_from_provider("antigravity", &prov).await).await;
        });
        let payload = smol::block_on(rx.recv()).unwrap().expect("discovery should succeed");
        let models = payload["models"].as_array().expect("models array");
        assert!(!models.is_empty(), "should discover models from 8045");
        eprintln!("[test] discovered {} models from 8045! first={:?}", models.len(), &models[0]);
        assert!(models.iter().any(|m| m["reasoning"] == true), "should discover reasoning capabilities");
    }
}
