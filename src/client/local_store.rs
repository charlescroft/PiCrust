//! Local-first atomic filesystem read/write store for configurations, sessions,
//! scheduled tasks, subagent profiles, MCP servers, project trust, and Git worktrees.

use crate::client::native_index::{pi_sessions_root, scan_local_sessions, user_home};
use crate::client::types::{
    McpServerRow, PluginRow, ScheduledRunView, ScheduledTask, SubagentProfileRow, WorktreeInfo,
};
use chrono::Utc;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn pi_agent_dir() -> PathBuf {
    std::env::var("PI_CODING_AGENT_DIR")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home().join(".pi").join("agent"))
}

pub fn standalone_chat_workspace_dir() -> PathBuf { pi_agent_dir().join("chat-workspace") }
pub fn temp_chat_root_dir() -> PathBuf { pi_agent_dir().join("chats") }

fn normalized_path_str(p: &Path) -> String {
    let raw = p.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    #[cfg(windows)]
    { trimmed.to_lowercase() }
    #[cfg(not(windows))]
    { trimmed.to_string() }
}

pub fn is_temp_chat_folder(cwd: &Path) -> bool {
    let (root, cand) = (normalized_path_str(&temp_chat_root_dir()), normalized_path_str(cwd));
    cand.strip_prefix(&format!("{root}/"))
        .is_some_and(|rel| !rel.is_empty() && !rel.contains('/'))
}

pub fn is_chat_workspace_cwd(cwd: &Path) -> bool {
    let cand = normalized_path_str(cwd);
    let root = normalized_path_str(&temp_chat_root_dir());
    let standalone = normalized_path_str(&standalone_chat_workspace_dir());
    cand == root || cand == standalone || cand.starts_with(&format!("{root}/"))
}

pub const TEMP_CHAT_TTL_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TempChatRecord {
    pub session_id: String,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    #[serde(default)]
    pub cwd: Option<String>,
}

fn temp_chats_registry_path() -> PathBuf { pi_agent_dir().join("picrust-temp-chats.json") }

pub fn now_unix_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn load_temp_chat_records() -> Vec<TempChatRecord> {
    fs::read_to_string(temp_chats_registry_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_temp_chat_records(records: &[TempChatRecord]) {
    if let Ok(val) = serde_json::to_value(records) {
        let _ = write_json_pretty_atomic(&temp_chats_registry_path(), &val);
    }
}

pub fn load_active_temp_chat_ids(now_ms: i64) -> HashSet<String> {
    load_temp_chat_records().into_iter().filter(|r| r.expires_at_ms > now_ms).map(|r| r.session_id).collect()
}

pub fn register_temp_chat(session_id: &str, cwd: Option<&str>, ttl_ms: i64) {
    let now = now_unix_ms();
    let mut records = load_temp_chat_records();
    records.retain(|r| r.session_id != session_id);
    records.push(TempChatRecord {
        session_id: session_id.to_string(),
        created_at_ms: now,
        expires_at_ms: now + ttl_ms.max(60_000),
        cwd: cwd.map(String::from),
    });
    save_temp_chat_records(&records);
}

pub fn unregister_temp_chat(session_id: &str) {
    let mut records = load_temp_chat_records();
    let before = records.len();
    records.retain(|r| r.session_id != session_id);
    if records.len() != before {
        save_temp_chat_records(&records);
    }
}

pub fn collect_expired_temp_chat_ids(now_ms: i64) -> Vec<String> {
    load_temp_chat_records().into_iter().filter(|r| r.expires_at_ms <= now_ms).map(|r| r.session_id).collect()
}

fn unix_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// Atomic file replacement via sibling temp file + rename.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file.tmp");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp-{}-{}", std::process::id(), unix_nanos()));
    {
        let mut f = File::create(&tmp_path).map_err(|e| format!("create tmp {}: {e}", tmp_path.display()))?;
        f.write_all(bytes).map_err(|e| format!("write tmp {}: {e}", tmp_path.display()))?;
        let _ = f.sync_all();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let _ = fs::set_permissions(&tmp_path, meta.permissions());
        } else if path.starts_with(pi_agent_dir()) {
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
        }
    }
    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("rename {} -> {}: {e}", tmp_path.display(), path.display())
    })
}

pub fn read_json_object_or_empty(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

pub fn write_json_pretty_atomic(path: &Path, val: &Value) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(val).map_err(|e| format!("serialize json: {e}"))?;
    text.push('\n');
    write_file_atomic(path, text.as_bytes())
}

fn random_hex_8() -> String {
    let nanos = unix_nanos();
    let mixed = nanos.wrapping_mul(6364136223846793005).wrapping_add((std::process::id() as u128) ^ (nanos >> 32));
    format!("{:08x}", mixed as u32)
}

fn generate_uuid_v4() -> String {
    let n = unix_nanos();
    let a = (n & 0xffff_ffff) as u32;
    let b = ((n >> 32) & 0xffff) as u16;
    let c = (((n >> 48) & 0x0fff) as u16) | 0x4000;
    let d = (((n >> 60) & 0x3fff) as u16) | 0x8000;
    let e = n.wrapping_mul(1103515245).wrapping_add(12345) & 0xffff_ffff_ffff;
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

fn canonical_path_string(cwd: &str) -> String {
    fs::canonicalize(cwd).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| cwd.to_string())
}

// 1. Session Rename, Delete & Fork (`~/.pi/agent/sessions/<encoded-cwd>/*.jsonl`)

pub fn find_session_file_by_id(session_id: &str) -> Option<PathBuf> {
    scan_local_sessions(&pi_sessions_root())
        .into_iter()
        .find(|s| s.id == session_id)
        .and_then(|s| s.path.map(PathBuf::from))
}

pub fn rename_session_local(session_id: &str, new_name: &str) -> Result<PathBuf, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("Session name cannot be empty".to_string());
    }
    let path = find_session_file_by_id(session_id)
        .ok_or_else(|| format!("Session {session_id} not found on disk"))?;
    let entry = json!({
        "type": "session_info",
        "id": random_hex_8(),
        "parentId": read_last_entry_id(&path),
        "timestamp": Utc::now().to_rfc3339(),
        "name": trimmed,
    });
    let mut line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = OpenOptions::new().create(true).append(true).open(&path)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    file.write_all(line.as_bytes()).map_err(|e| format!("append {}: {e}", path.display()))?;
    let _ = file.sync_all();
    Ok(path)
}

fn read_last_entry_id(path: &Path) -> Value {
    let Ok(file) = File::open(path) else { return Value::Null; };
    let mut last_id = None;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        if let Ok(val) = serde_json::from_str::<Value>(line.trim()) {
            if val.get("type").and_then(Value::as_str) != Some("session") {
                if let Some(id) = val.get("id").and_then(Value::as_str) {
                    last_id = Some(id.to_string());
                }
            }
        }
    }
    last_id.map(Value::String).unwrap_or(Value::Null)
}

/// Deletes a session `.jsonl` file, cascades to subagent children, and re-parents forked children.
pub fn delete_session_local(session_id: &str) -> Result<(), String> {
    let all = scan_local_sessions(&pi_sessions_root());
    let target = all.iter().find(|s| s.id == session_id)
        .ok_or_else(|| format!("Session {session_id} not found"))?;
    let target_path_str = target.path.as_deref()
        .ok_or_else(|| format!("Session {session_id} has no file path"))?;
    let target_path = PathBuf::from(target_path_str);
    let deleted_parent = target.parent_session.as_deref();

    let mut to_delete = HashSet::from([session_id.to_string()]);
    loop {
        let before = to_delete.len();
        for s in &all {
            if !to_delete.contains(&s.id)
                && s.relation.as_ref().is_some_and(|r| {
                    r.kind.as_deref() == Some("subagent")
                        && r.parent_session_id.as_deref().is_some_and(|pid| to_delete.contains(pid))
                })
            {
                to_delete.insert(s.id.clone());
            }
        }
        if to_delete.len() == before { break; }
    }

    for s in &all {
        if to_delete.contains(&s.id) {
            if let Some(ref p) = s.path { let _ = fs::remove_file(p); }
            if let Some(ref cwd) = s.cwd {
                let p = Path::new(cwd);
                if is_temp_chat_folder(p) && p.exists() { let _ = fs::remove_dir_all(p); }
            }
            unregister_temp_chat(&s.id);
        } else if s.parent_session.as_deref() == Some(target_path_str) {
            if let Some(ref child_path) = s.path {
                let _ = reparent_session_header(Path::new(child_path), deleted_parent);
            }
        }
    }
    if target_path.exists() { let _ = fs::remove_file(&target_path); }
    if target.cwd.as_deref().is_some_and(|c| is_temp_chat_folder(Path::new(c))) {
        if let Some(dir) = target_path.parent() {
            if fs::read_dir(dir).is_ok_and(|mut it| it.next().is_none()) {
                let _ = fs::remove_dir(dir);
            }
        }
    }
    unregister_temp_chat(session_id);
    Ok(())
}

fn reparent_session_header(path: &Path, new_parent: Option<&str>) -> Result<(), String> {
    let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = raw.lines().map(String::from).collect();
    if let Some(first) = lines.first_mut() {
        if let Ok(mut hdr) = serde_json::from_str::<Value>(first) {
            if let Some(obj) = hdr.as_object_mut() {
                match new_parent.filter(|p| !p.is_empty()) {
                    Some(p) => { obj.insert("parentSession".to_string(), Value::String(p.to_string())); }
                    None => { obj.remove("parentSession"); }
                }
                if let Ok(serialized) = serde_json::to_string(&hdr) {
                    *first = serialized;
                    let mut out = lines.join("\n");
                    out.push('\n');
                    return write_file_atomic(path, out.as_bytes());
                }
            }
        }
    }
    Ok(())
}

/// Fork a session locally up to `entry_id` into a new `.jsonl` file in the same directory.
pub fn fork_session_local(session_id: &str, entry_id: Option<&str>) -> Result<(String, PathBuf), String> {
    let src_path = find_session_file_by_id(session_id)
        .ok_or_else(|| format!("Session {session_id} not found"))?;
    let raw = fs::read_to_string(&src_path).map_err(|e| e.to_string())?;
    let parent_dir = src_path.parent().ok_or_else(|| "Invalid session directory".to_string())?;

    let new_id = generate_uuid_v4();
    let now = Utc::now();
    let new_path = parent_dir.join(format!("{}_{new_id}.jsonl", now.format("%Y-%m-%dT%H-%M-%S-%3fZ")));

    let mut header_line = None;
    let mut entries_by_id = HashMap::new();
    let mut ordered = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let Ok(mut val) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if idx == 0 && val.get("type").and_then(Value::as_str) == Some("session") {
            if let Some(obj) = val.as_object_mut() {
                obj.insert("id".to_string(), Value::String(new_id.clone()));
                obj.insert("timestamp".to_string(), Value::String(now.to_rfc3339()));
                obj.insert("parentSession".to_string(), Value::String(src_path.to_string_lossy().into_owned()));
            }
            header_line = serde_json::to_string(&val).ok();
            continue;
        }
        if let Some(eid) = val.get("id").and_then(Value::as_str) {
            entries_by_id.insert(eid.to_string(), val.clone());
        }
        ordered.push(val);
    }

    let requested_eid = entry_id.map(str::trim).filter(|s| !s.is_empty());
    let target_id = requested_eid
        .map(str::to_string)
        .or_else(|| ordered.last().and_then(|v| v.get("id").and_then(Value::as_str)).map(str::to_string));

    let mut branch = if let Some(mut cur_id) = target_id {
        let (mut chain, mut seen) = (Vec::new(), HashSet::new());
        while seen.insert(cur_id.clone()) {
            let Some(entry) = entries_by_id.get(&cur_id) else { break };
            chain.push(entry.clone());
            match entry.get("parentId").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                Some(pid) => cur_id = pid.to_string(),
                None => break,
            }
        }
        chain.reverse();
        chain
    } else {
        ordered
    };

    if requested_eid.is_some() && !branch.is_empty() {
        let start_idx = branch
            .iter()
            .rposition(|e| {
                e.get("type").and_then(Value::as_str) == Some("message")
                    && e.get("message").and_then(|m| m.get("role")).and_then(Value::as_str) == Some("user")
            })
            .unwrap_or_else(|| branch.len().saturating_sub(1));

        let (mut last_model, mut last_thinking, mut last_tool_sel) = (None, None, None);
        for entry in &branch[..start_idx] {
            match entry.get("type").and_then(Value::as_str) {
                Some("model_change") => last_model = Some(entry.clone()),
                Some("thinking_level_change") => last_thinking = Some(entry.clone()),
                Some("custom") if entry.get("customType").and_then(Value::as_str) == Some("pi-web:tool-selection") => {
                    last_tool_sel = Some(entry.clone());
                }
                _ => {}
            }
        }
        let mut section: Vec<Value> = [last_model, last_thinking, last_tool_sel].into_iter().flatten().collect();
        section.extend_from_slice(&branch[start_idx..]);
        let mut prev_id: Option<String> = None;
        for entry in &mut section {
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("parentId".to_string(), prev_id.clone().map(Value::String).unwrap_or(Value::Null));
            }
            prev_id = entry.get("id").and_then(Value::as_str).map(str::to_string);
        }
        branch = section;
    }

    let mut out_lines: Vec<String> = header_line.into_iter().collect();
    out_lines.extend(branch.iter().filter_map(|v| serde_json::to_string(v).ok()));
    let mut content = out_lines.join("\n");
    content.push('\n');
    write_file_atomic(&new_path, content.as_bytes())?;
    Ok((new_id, new_path))
}

// 2. Global Settings (`~/.pi/agent/settings.json`) & Pi-Web Settings

pub fn global_settings_path() -> PathBuf { pi_agent_dir().join("settings.json") }
pub fn pi_web_settings_path() -> PathBuf { pi_agent_dir().join("pi-web").join("settings.json") }
pub fn read_global_settings() -> Map<String, Value> { read_json_object_or_empty(&global_settings_path()) }

pub fn update_global_settings<F: FnOnce(&mut Map<String, Value>)>(mutate: F) -> Result<Map<String, Value>, String> {
    let path = global_settings_path();
    let mut map = read_json_object_or_empty(&path);
    mutate(&mut map);
    write_json_pretty_atomic(&path, &Value::Object(map.clone()))?;
    Ok(map)
}

pub fn read_pi_web_settings() -> Map<String, Value> {
    let mut map = read_json_object_or_empty(&pi_web_settings_path());
    map.entry("version".to_string()).or_insert_with(|| json!(1));
    map
}

pub fn update_pi_web_settings<F: FnOnce(&mut Map<String, Value>)>(mutate: F) -> Result<Map<String, Value>, String> {
    let path = pi_web_settings_path();
    let mut map = read_pi_web_settings();
    mutate(&mut map);
    map.insert("version".to_string(), json!(1));
    write_json_pretty_atomic(&path, &Value::Object(map.clone()))?;
    Ok(map)
}

pub fn set_artifacts_prompt_local(enabled: bool) -> Result<(), String> {
    update_pi_web_settings(|m| { m.insert("artifactsPrompt".to_string(), Value::Bool(enabled)); }).map(|_| ())
}

pub fn set_auto_session_title_local(enabled: bool) -> Result<(), String> {
    update_pi_web_settings(|m| { m.insert("autoTitle".to_string(), Value::Bool(enabled)); }).map(|_| ())
}

pub fn save_network_proxy_local(enabled: bool, url: &str, no_proxy: &str) -> Result<(), String> {
    update_pi_web_settings(|m| {
        m.insert("networkProxy".to_string(), json!({ "enabled": enabled, "url": url.trim(), "noProxy": no_proxy.trim() }));
    }).map(|_| ())
}

// 3. Models Config (`~/.pi/agent/models.json`) & Enabled Models (`settings.json`)

pub fn models_config_path() -> PathBuf { pi_agent_dir().join("models.json") }

pub fn read_models_config_local() -> Value {
    fs::read_to_string(models_config_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| json!({ "providers": {} }))
}

pub fn save_models_config_local(incoming: &Value) -> Result<(), String> {
    let existing = read_models_config_local();
    let mut merged = incoming.clone();
    if let (Some(old_provs), Some(new_provs)) = (
        existing.get("providers").and_then(Value::as_object),
        merged.get_mut("providers").and_then(Value::as_object_mut),
    ) {
        for (prov_id, prov_val) in new_provs.iter_mut() {
            if let Some(obj) = prov_val.as_object_mut() {
                if matches!(obj.get("apiKey").and_then(Value::as_str), None | Some("") | Some("__REDACTED__")) {
                    if let Some(old_key) = old_provs.get(prov_id).and_then(|p| p.get("apiKey")).and_then(Value::as_str).filter(|k| !k.is_empty()) {
                        obj.insert("apiKey".to_string(), Value::String(old_key.to_string()));
                    }
                }
            }
        }
    }
    write_json_pretty_atomic(&models_config_path(), &merged)
}

pub fn save_api_key_local(provider_id: &str, api_key: &str) -> Result<(), String> {
    let (provider_id, api_key) = (provider_id.trim(), api_key.trim());
    if provider_id.is_empty() || api_key.is_empty() {
        return Err("provider id and API key are required".to_string());
    }
    let path = pi_agent_dir().join("auth.json");
    let mut root = read_json_object_or_empty(&path);
    root.insert(provider_id.to_string(), json!({ "type": "api_key", "key": api_key }));
    write_json_pretty_atomic(&path, &Value::Object(root))
}

pub fn delete_provider_auth_local(provider_id: &str) -> Result<(), String> {
    let provider_id = provider_id.trim();
    let path = pi_agent_dir().join("auth.json");
    if provider_id.is_empty() || !path.exists() {
        return Ok(());
    }
    let mut root = read_json_object_or_empty(&path);
    if root.remove(provider_id).is_some() {
        write_json_pretty_atomic(&path, &Value::Object(root))?;
    }
    Ok(())
}

pub fn update_enabled_models_local(body: &Value) -> Result<Vec<String>, String> {
    let mut updated_list = Vec::new();
    update_global_settings(|settings| {
        let mut patterns: Vec<String> = settings
            .get("enabledModels")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        match body.get("action").and_then(Value::as_str).unwrap_or("set") {
            "clear" => patterns.clear(),
            _ => {
                let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                if !enabled && patterns.is_empty() {
                    if let Some(seed_all) = body.get("seedAll").and_then(Value::as_array) {
                        for m in seed_all.iter().filter_map(Value::as_str) {
                            if !patterns.iter().any(|p| p == m) { patterns.push(m.to_string()); }
                        }
                    }
                }
                if let Some(models) = body.get("models").and_then(Value::as_array) {
                    for m in models.iter().filter_map(Value::as_str) {
                        if enabled {
                            if !patterns.iter().any(|p| p == m) { patterns.push(m.to_string()); }
                        } else {
                            patterns.retain(|p| p != m);
                        }
                    }
                }
            }
        }
        updated_list = patterns.clone();
        if patterns.is_empty() {
            settings.remove("enabledModels");
        } else {
            settings.insert("enabledModels".to_string(), json!(patterns));
        }
    })?;
    Ok(updated_list)
}

// 4. Scheduled Tasks (`~/.pi/agent/scheduled-tasks.json` & `runs/*.jsonl`)

pub fn scheduled_tasks_file_path() -> PathBuf { pi_agent_dir().join("scheduled-tasks.json") }
pub fn scheduled_runs_dir() -> PathBuf { pi_agent_dir().join("scheduled-tasks").join("runs") }

pub fn load_scheduled_tasks_local() -> Vec<ScheduledTask> {
    read_json_object_or_empty(&scheduled_tasks_file_path())
        .get("tasks")
        .and_then(|t| serde_json::from_value(t.clone()).ok())
        .unwrap_or_default()
}

fn read_scheduled_tasks_raw_array() -> Vec<Value> {
    read_json_object_or_empty(&scheduled_tasks_file_path())
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn write_scheduled_tasks_raw_array(tasks: &[Value]) -> Result<(), String> {
    write_json_pretty_atomic(&scheduled_tasks_file_path(), &json!({ "version": 1, "tasks": tasks }))
}

pub fn create_scheduled_task_local(body: &Value) -> Result<Value, String> {
    let mut tasks = read_scheduled_tasks_raw_array();
    let now = Utc::now().to_rfc3339();
    let mut item = body.as_object().cloned().unwrap_or_default();
    let id = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())
        .map(String::from).unwrap_or_else(generate_uuid_v4);
    item.insert("id".to_string(), Value::String(id));
    item.entry("enabled".to_string()).or_insert(Value::Bool(true));
    item.entry("createdAt".to_string()).or_insert_with(|| Value::String(now.clone()));
    item.insert("updatedAt".to_string(), Value::String(now));
    let created = Value::Object(item);
    tasks.push(created.clone());
    write_scheduled_tasks_raw_array(&tasks)?;
    Ok(created)
}

pub fn update_scheduled_task_local(id: &str, patch: &Value) -> Result<Value, String> {
    let mut tasks = read_scheduled_tasks_raw_array();
    let target = tasks.iter_mut().find(|t| t.get("id").and_then(Value::as_str) == Some(id))
        .ok_or_else(|| format!("Scheduled task {id} not found"))?;
    if let (Some(obj), Some(patch_obj)) = (target.as_object_mut(), patch.as_object()) {
        for (k, v) in patch_obj {
            if k != "id" {
                if v.is_null() { obj.remove(k); } else { obj.insert(k.clone(), v.clone()); }
            }
        }
        obj.insert("updatedAt".to_string(), Value::String(Utc::now().to_rfc3339()));
    }
    let updated = target.clone();
    write_scheduled_tasks_raw_array(&tasks)?;
    Ok(updated)
}

pub fn delete_scheduled_task_local(id: &str) -> Result<(), String> {
    let mut tasks = read_scheduled_tasks_raw_array();
    let before = tasks.len();
    tasks.retain(|t| t.get("id").and_then(Value::as_str) != Some(id));
    if tasks.len() == before {
        return Err(format!("Scheduled task {id} not found"));
    }
    write_scheduled_tasks_raw_array(&tasks)?;
    let _ = fs::remove_file(scheduled_runs_dir().join(format!("{id}.jsonl")));
    let _ = fs::remove_file(scheduled_runs_dir().join(format!("{id}.archive.jsonl")));
    Ok(())
}

pub fn load_scheduled_task_runs_local(task_id: &str) -> Vec<ScheduledRunView> {
    let Ok(raw) = fs::read_to_string(scheduled_runs_dir().join(format!("{task_id}.jsonl"))) else {
        return Vec::new();
    };
    let mut out: Vec<_> = raw.lines()
        .filter_map(|l| serde_json::from_str::<ScheduledRunView>(l.trim()).ok())
        .collect();
    out.reverse();
    out
}

// 5. Subagent Settings & Profiles (`~/.pi/agent/agents/`)

#[derive(Debug, Clone, Default)]
pub struct LocalSubagentSettings {
    pub enabled: bool,
    pub max_concurrent: usize,
    pub disabled_built_ins: Vec<String>,
}

pub fn subagent_settings_path() -> PathBuf { pi_agent_dir().join("agents").join("settings.json") }

pub fn read_subagent_settings_local() -> LocalSubagentSettings {
    let map = read_json_object_or_empty(&subagent_settings_path());
    LocalSubagentSettings {
        enabled: map.get("builtInEnabled").and_then(Value::as_bool).unwrap_or(true),
        max_concurrent: map.get("maxConcurrent").and_then(Value::as_u64).map(|n| n.clamp(1, 8) as usize).unwrap_or(4),
        disabled_built_ins: map.get("disabledBuiltIns").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default(),
    }
}

pub fn save_subagent_settings_local(
    enabled: bool,
    max_concurrent: usize,
    disabled_built_ins: Option<Vec<String>>,
) -> Result<LocalSubagentSettings, String> {
    let path = subagent_settings_path();
    let mut map = read_json_object_or_empty(&path);
    map.insert("version".to_string(), json!(1));
    map.insert("builtInEnabled".to_string(), Value::Bool(enabled));
    map.insert("maxConcurrent".to_string(), json!(max_concurrent.clamp(1, 8)));
    if let Some(disabled) = disabled_built_ins {
        map.insert("disabledBuiltIns".to_string(), json!(disabled));
    } else {
        map.entry("disabledBuiltIns".to_string()).or_insert_with(|| json!([]));
    }
    write_json_pretty_atomic(&path, &Value::Object(map))?;
    Ok(read_subagent_settings_local())
}

pub fn list_subagent_profiles_local(cwd: Option<&str>) -> Vec<SubagentProfileRow> {
    let settings = read_subagent_settings_local();
    let builtins = [
        ("explore", "Explore", "Fast read-only codebase exploration and search specialist"),
        ("plan", "Plan", "Architecture and implementation planning specialist"),
        ("subagent", "Subagent", "General-purpose autonomous coding subagent"),
    ];
    let mut items: Vec<SubagentProfileRow> = builtins
        .into_iter()
        .map(|(name, disp, desc)| SubagentProfileRow {
            name: name.to_string(),
            display_name: Some(disp.to_string()),
            description: desc.to_string(),
            scope: "builtin".to_string(),
            built_in: true,
            enabled: !settings.disabled_built_ins.iter().any(|n| n == name),
            model: None,
        })
        .collect();
    items.extend(scan_agent_profile_dir(&pi_agent_dir().join("agents"), "user"));
    if let Some(c) = cwd.filter(|s| !s.is_empty()) {
        items.extend(scan_agent_profile_dir(&Path::new(c).join(".pi").join("agents"), "project"));
    }
    items
}

fn scan_agent_profile_dir(dir: &Path, scope: &str) -> Vec<SubagentProfileRow> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new(); };
    let mut out: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
        .filter_map(|p| parse_subagent_profile_md(&p, scope))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn parse_subagent_profile_md(path: &Path, scope: &str) -> Option<SubagentProfileRow> {
    let raw = fs::read_to_string(path).ok()?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let (fm, _) = split_frontmatter(&raw);
    let name = fm.get("name").cloned().filter(|s| !s.is_empty()).unwrap_or(stem);
    Some(SubagentProfileRow {
        name: name.clone(),
        display_name: Some(name),
        description: fm.get("description").cloned().unwrap_or_default(),
        scope: scope.to_string(),
        built_in: false,
        enabled: fm.get("enabled").is_none_or(|v| v != "false"),
        model: fm.get("model").cloned().filter(|s| !s.is_empty()),
    })
}

fn split_frontmatter(raw: &str) -> (HashMap<String, String>, String) {
    let mut map = HashMap::new();
    let trimmed = raw.trim_start_matches('\u{feff}');
    if let Some(after) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n")) {
        if let Some(end_idx) = after.find("\n---") {
            for line in after[..end_idx].lines() {
                if let Some((k, v)) = line.split_once(':') {
                    map.insert(k.trim().trim_matches(['"', '\'']).to_string(), v.trim().trim_matches(['"', '\'']).to_string());
                }
            }
            let body = after[end_idx + 4..].trim_start_matches('\r').trim_start_matches('\n');
            return (map, body.to_string());
        }
    }
    (map, raw.to_string())
}

pub fn save_subagent_profile_local(cwd: Option<&str>, body: &Value) -> Result<(), String> {
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("user");
    let name = body.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
        .ok_or_else(|| "Profile name is required".to_string())?;
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(true);

    if scope == "builtin" || (matches!(name, "explore" | "plan" | "subagent") && body.get("systemPrompt").is_none()) {
        let mut cur = read_subagent_settings_local();
        cur.disabled_built_ins.retain(|n| n != name);
        if !enabled { cur.disabled_built_ins.push(name.to_string()); }
        save_subagent_settings_local(cur.enabled, cur.max_concurrent, Some(cur.disabled_built_ins))?;
        return Ok(());
    }

    let dir = if scope == "project" {
        let c = cwd.filter(|s| !s.is_empty()).ok_or_else(|| "Project cwd required for project-scoped profile".to_string())?;
        Path::new(c).join(".pi").join("agents")
    } else {
        pi_agent_dir().join("agents")
    };
    let safe_name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let get_str = |k: &str, def: &'static str| body.get(k).and_then(Value::as_str).unwrap_or(def);

    let mut md = format!("---\nname: {name}\n");
    for (k, val) in [
        ("description", get_str("description", "")),
        ("enabled", if enabled { "true" } else { "false" }),
        ("model", get_str("model", "")),
        ("thinkingLevel", get_str("thinkingLevel", "")),
        ("toolPreset", get_str("toolPreset", "default")),
    ] {
        if !val.is_empty() { md.push_str(&format!("{k}: {val}\n")); }
    }
    let max_turns = body.get("maxTurns").and_then(Value::as_u64).unwrap_or(15);
    md.push_str(&format!("maxTurns: {max_turns}\n---\n\n{}\n", get_str("systemPrompt", "").trim()));
    write_file_atomic(&dir.join(format!("{safe_name}.md")), md.as_bytes())
}

// 6. Skills Frontmatter Toggle (`disable-model-invocation` in `SKILL.md`)

pub fn toggle_skill_file_local(file_path: &Path, disable: bool) -> Result<(), String> {
    if file_path.extension().and_then(|e| e.to_str()) != Some("md") {
        return Err("Not a Markdown skill file".to_string());
    }
    let content = fs::read_to_string(file_path).map_err(|e| e.to_string())?;
    let updated = set_disable_model_invocation_frontmatter(&content, disable);
    if updated != content {
        write_file_atomic(file_path, updated.as_bytes())?;
    }
    Ok(())
}

pub fn set_disable_model_invocation_frontmatter(content: &str, disable: bool) -> String {
    let (bom, body) = match content.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", content),
    };
    let nl = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let fence_open = format!("---{nl}");
    if let Some(after_open) = body.strip_prefix(&fence_open) {
        if let Some(close_pos) = after_open.find(&format!("{nl}---")) {
            let (fm_head, tail) = after_open.split_at(close_pos);
            let mut lines: Vec<String> = fm_head.split(nl).map(String::from).collect();
            let key_idx = lines.iter().position(|l| {
                let t = l.trim_start();
                ["disable-model-invocation:", "\"disable-model-invocation\":", "'disable-model-invocation':"]
                    .iter()
                    .any(|p| t.starts_with(p))
            });
            if disable {
                let line = "disable-model-invocation: true".to_string();
                if let Some(ix) = key_idx { lines[ix] = line; } else { lines.insert(0, line); }
            } else if let Some(ix) = key_idx {
                lines.remove(ix);
            } else {
                return content.to_string();
            }
            return format!("{bom}{fence_open}{}{tail}", lines.join(nl));
        }
    }
    if disable {
        format!("{bom}---{nl}disable-model-invocation: true{nl}---{nl}{body}")
    } else {
        content.to_string()
    }
}

// 7. MCP Config (`~/.pi/agent/mcp.json` & `<cwd>/.pi/mcp.json`) & Project Trust

pub fn global_mcp_config_path() -> PathBuf { pi_agent_dir().join("mcp.json") }
pub fn project_mcp_config_path(cwd: &str) -> PathBuf { Path::new(cwd).join(".pi").join("mcp.json") }

pub fn read_mcp_servers_local(cwd: Option<&str>) -> Vec<McpServerRow> {
    let mut entries = parse_mcp_file(&global_mcp_config_path(), "global", true);
    if let Some(c) = cwd.filter(|s| !s.is_empty()) {
        entries.extend(parse_mcp_file(&project_mcp_config_path(c), "project", is_project_trusted_local(c)));
    }
    entries
}

fn parse_mcp_file(path: &Path, scope: &str, trusted: bool) -> Vec<McpServerRow> {
    let root = read_json_object_or_empty(path);
    let Some(servers) = root.get("mcpServers").and_then(Value::as_object) else { return Vec::new(); };
    servers
        .iter()
        .map(|(name, cfg)| McpServerRow {
            name: name.clone(),
            scope: scope.to_string(),
            transport: if cfg.get("url").and_then(Value::as_str).is_some() { "http" } else { "stdio" }.to_string(),
            status: "configured".to_string(),
            enabled: cfg.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            tools_count: 0,
            trusted,
            needs_auth: false,
            error: None,
        })
        .collect()
}

fn apply_mcp_entry_field(entry: &mut Map<String, Value>, k: &str, v: &Value, is_global: bool) {
    let is_default = is_global
        && ((k == "enabled" && v.as_bool() == Some(true))
            || (k == "exposure" && v.as_str() == Some("codemode")));
    if is_default {
        entry.remove(k);
    } else {
        entry.insert(k.to_string(), v.clone());
    }
}

pub fn mutate_mcp_config_local(cwd: Option<&str>, body: &Value) -> Result<(), String> {
    let scope = body.get("scope").and_then(Value::as_str).unwrap_or("global");
    let path = if scope == "project" {
        let c = cwd.or_else(|| body.get("cwd").and_then(Value::as_str)).filter(|s| !s.is_empty())
            .ok_or_else(|| "Project cwd required for project MCP config".to_string())?;
        project_mcp_config_path(c)
    } else {
        global_mcp_config_path()
    };
    let mut root = read_json_object_or_empty(&path);
    let mut servers = root.get("mcpServers").and_then(Value::as_object).cloned().unwrap_or_default();
    let action = body.get("action").and_then(Value::as_str).unwrap_or("update");
    let name = body.get("name").or_else(|| body.get("serverName")).and_then(Value::as_str).unwrap_or("");

    match action {
        "remove" | "delete" => { servers.remove(name); }
        "add" => {
            if let Some(cfg) = body.get("config").or_else(|| body.get("server")) {
                servers.insert(name.to_string(), cfg.clone());
            }
        }
        _ => {
            let mut entry = servers.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
            let is_global = scope == "global";
            if let Some(patch) = body.get("patch").and_then(Value::as_object) {
                for (k, v) in patch { apply_mcp_entry_field(&mut entry, k, v, is_global); }
            }
            for k in ["enabled", "exposure"] {
                if let Some(v) = body.get(k) {
                    if (k == "enabled" && v.is_boolean()) || (k == "exposure" && v.is_string()) {
                        apply_mcp_entry_field(&mut entry, k, v, is_global);
                    }
                }
            }
            servers.insert(name.to_string(), Value::Object(entry));
        }
    }
    root.insert("mcpServers".to_string(), Value::Object(servers));
    write_json_pretty_atomic(&path, &Value::Object(root))
}

pub fn trust_store_path() -> PathBuf { pi_agent_dir().join("trust.json") }

pub fn is_project_trusted_local(cwd: &str) -> bool {
    let map = read_json_object_or_empty(&trust_store_path());
    let resolved = canonical_path_string(cwd);
    if let Some(v) = map.get("projects").and_then(Value::as_object).and_then(|e| e.get(&resolved).or_else(|| e.get(cwd))) {
        if let Some(b) = v.as_bool().or_else(|| v.get("trusted").or_else(|| v.get("decision")).and_then(Value::as_bool)) {
            return b;
        }
    }
    map.get(&resolved).or_else(|| map.get(cwd)).and_then(Value::as_bool).unwrap_or(true)
}

pub fn set_project_trust_local(cwd: &str, trusted: bool) -> Result<(), String> {
    let path = trust_store_path();
    let mut map = read_json_object_or_empty(&path);
    let resolved = canonical_path_string(cwd);
    let mut projects = map.get("projects").and_then(Value::as_object).cloned().unwrap_or_default();
    projects.insert(resolved.clone(), Value::Bool(trusted));
    map.insert("projects".to_string(), Value::Object(projects));
    map.insert(resolved, Value::Bool(trusted));
    write_json_pretty_atomic(&path, &Value::Object(map))
}

// 8. Native Git Worktrees (`git worktree` CLI)

#[derive(Debug, Clone, Default)]
pub struct LocalWorktreeSnapshot {
    pub is_git: bool,
    pub worktrees: Vec<WorktreeInfo>,
}

pub fn inspect_git_worktrees_local(cwd: &str) -> LocalWorktreeSnapshot {
    if !Path::new(cwd).exists() {
        return LocalWorktreeSnapshot::default();
    }
    let Ok(output) = crate::client::hidden_command("git")
        .args(["-C", cwd, "worktree", "list", "--porcelain"])
        .output()
    else {
        return LocalWorktreeSnapshot::default();
    };
    if !output.status.success() {
        return LocalWorktreeSnapshot::default();
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut worktrees = Vec::new();
    let (mut cur_path, mut cur_branch) = (None, None);
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(path) = cur_path.take() {
                worktrees.push(WorktreeInfo {
                    path,
                    branch: cur_branch.take(),
                    is_main: worktrees.is_empty(),
                    dirty: false,
                });
            }
        } else if let Some(rest) = line.strip_prefix("worktree ") {
            cur_path = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("branch ") {
            let b = rest.trim().strip_prefix("refs/heads/").unwrap_or(rest.trim());
            cur_branch = Some(b.to_string());
        }
    }
    LocalWorktreeSnapshot { is_git: true, worktrees }
}

pub fn read_plugins_local(cwd: Option<&str>) -> Vec<PluginRow> {
    let mut out = Vec::new();
    let agent_dir = pi_agent_dir();
    out.extend(read_plugins_from_settings_file(&global_settings_path(), &agent_dir, "global"));
    if let Some(c) = cwd.filter(|s| !s.is_empty()) {
        let project_cfg_dir = Path::new(c).join(".pi");
        out.extend(read_plugins_from_settings_file(&project_cfg_dir.join("settings.json"), &project_cfg_dir, "project"));
    }
    out
}

fn read_plugins_from_settings_file(settings_path: &Path, base_dir: &Path, scope: &str) -> Vec<PluginRow> {
    let root = read_json_object_or_empty(settings_path);
    let Some(packages) = root.get("packages").and_then(Value::as_array) else { return Vec::new(); };
    packages.iter().filter_map(|entry| parse_local_package_entry(entry, base_dir, scope)).collect()
}

fn strip_npm_version_spec(spec: &str) -> (&str, Option<&str>) {
    let start = if spec.starts_with('@') { spec.find('/').map(|i| i + 1).unwrap_or(0) } else { 0 };
    match spec[start..].rfind('@') {
        Some(rel) if rel > 0 => (&spec[..start + rel], Some(&spec[start + rel + 1..]).filter(|v| !v.is_empty())),
        _ => (spec, None),
    }
}

fn resolve_local_package_path(source: &str, base_dir: &Path) -> (Option<PathBuf>, Option<String>) {
    if let Some(npm_spec) = source.strip_prefix("npm:") {
        let (pkg_name, ver) = strip_npm_version_spec(npm_spec);
        let dir = base_dir.join("npm").join("node_modules").join(pkg_name);
        let alt = pi_agent_dir().join("npm").join("node_modules").join(pkg_name);
        let found = if dir.exists() { Some(dir) } else if alt.exists() { Some(alt) } else { None };
        return (found, ver.map(String::from));
    }
    if let Some(git_rest) = source.strip_prefix("git:") {
        let no_ref = git_rest.split('@').next().unwrap_or(git_rest);
        let dir = pi_agent_dir().join("git").join(no_ref);
        return (dir.exists().then_some(dir), None);
    }
    let p = Path::new(source);
    let candidate = if p.is_absolute() { p.to_path_buf() } else { base_dir.join(p) };
    (candidate.exists().then_some(candidate), None)
}

fn read_local_package_manifest(installed: &Path) -> (Option<String>, Option<String>, Option<String>, String) {
    let pkg_json = if installed.is_dir() {
        installed.join("package.json")
    } else {
        installed.parent().map(|p| p.join("package.json")).unwrap_or_default()
    };
    let obj = read_json_object_or_empty(&pkg_json);
    let name = obj.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let version = obj.get("version").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let description = obj.get("description").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let pi_obj = obj.get("pi").and_then(Value::as_object);
    let summary = [("extensions", "ext"), ("skills", "skills"), ("prompts", "prompts"), ("themes", "themes")]
        .into_iter()
        .filter_map(|(k, lbl)| {
            let n = pi_obj.and_then(|p| p.get(k)).and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            (n > 0).then(|| format!("{n} {lbl}"))
        })
        .collect::<Vec<_>>()
        .join(" · ");
    (name, version, description, summary)
}

fn is_disabled_package_entry(entry: &Value) -> bool {
    let Some(obj) = entry.as_object() else { return false; };
    ["extensions", "skills", "prompts", "themes"].into_iter().all(|k| {
        obj.get(k).and_then(Value::as_array).is_some_and(|a| a.is_empty())
    })
}

fn parse_local_package_entry(entry: &Value, base_dir: &Path, scope: &str) -> Option<PluginRow> {
    let source = entry.as_str()
        .or_else(|| entry.get("source").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let disabled = is_disabled_package_entry(entry);
    let (installed, cfg_version) = resolve_local_package_path(&source, base_dir);
    let (manifest_name, manifest_version, description, resource_summary) = installed
        .as_deref()
        .map(read_local_package_manifest)
        .unwrap_or((None, None, None, String::new()));
    let name = manifest_name.unwrap_or_else(|| source.clone());
    let version = manifest_version.or(cfg_version).unwrap_or_else(|| "—".to_string());
    let status = if disabled { "disabled" } else if installed.is_some() { "loaded" } else { "missing" }.to_string();
    Some(PluginRow {
        name,
        source,
        scope: scope.to_string(),
        version,
        description,
        latest_version: None,
        enabled: !disabled,
        status,
        resource_summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surgical_skill_frontmatter_toggles_disable_model_invocation() {
        let initial = "---\nname: demo-skill\ndescription: A test skill\n---\n# Demo\nBody text\n";
        let disabled = set_disable_model_invocation_frontmatter(initial, true);
        assert!(disabled.contains("disable-model-invocation: true"));
        assert!(disabled.contains("name: demo-skill"));
        let reenabled = set_disable_model_invocation_frontmatter(&disabled, false);
        assert!(!reenabled.contains("disable-model-invocation"));
        assert_eq!(reenabled, initial);
    }

    #[test]
    fn atomic_file_write_and_json_roundtrip() {
        let tmp_dir = std::env::temp_dir().join(format!("pi-gpui-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();
        let file_path = tmp_dir.join("test.json");
        write_json_pretty_atomic(&file_path, &json!({ "version": 1, "ok": true })).unwrap();
        assert_eq!(read_json_object_or_empty(&file_path).get("ok").and_then(Value::as_bool), Some(true));
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn chat_workspace_path_detection_handles_standalone_and_temp_folders() {
        let standalone = standalone_chat_workspace_dir();
        let temp_root = temp_chat_root_dir();
        let temp_child = temp_root.join("20261116-133500-a1b2c3d4");
        let nested_sub = temp_child.join("nested");
        let unrelated_project = pi_agent_dir().join("projects").join("chats").join("repo");

        assert!(is_chat_workspace_cwd(&standalone));
        assert!(is_chat_workspace_cwd(&temp_root));
        assert!(is_chat_workspace_cwd(&temp_child));
        assert!(!is_temp_chat_folder(&standalone));
        assert!(!is_temp_chat_folder(&temp_root));
        assert!(is_temp_chat_folder(&temp_child));
        assert!(!is_temp_chat_folder(&nested_sub));
        assert!(!is_chat_workspace_cwd(&unrelated_project));
    }

    #[test]
    fn reads_plugins_from_settings_json_packages() {
        let tmp_dir = std::env::temp_dir().join(format!("pi-gpui-plugins-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);
        let mod_dir = tmp_dir.join("npm").join("node_modules").join("demo-pkg");
        fs::create_dir_all(&mod_dir).unwrap();
        write_json_pretty_atomic(&mod_dir.join("package.json"), &json!({
            "name": "demo-pkg",
            "version": "1.2.3",
            "description": "Demo plugin package",
            "pi": { "extensions": ["./index.ts"] }
        })).unwrap();
        let settings_path = tmp_dir.join("settings.json");
        write_json_pretty_atomic(&settings_path, &json!({
            "packages": [
                "npm:demo-pkg",
                { "source": "npm:@scope/disabled-pkg@0.5.0", "extensions": [], "skills": [], "prompts": [], "themes": [] }
            ]
        })).unwrap();

        let rows = read_plugins_from_settings_file(&settings_path, &tmp_dir, "global");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "demo-pkg");
        assert_eq!(rows[0].version, "1.2.3");
        assert!(rows[0].enabled);
        assert_eq!(rows[0].status, "loaded");
        assert_eq!(rows[0].resource_summary, "1 ext");
        assert_eq!(rows[1].version, "0.5.0");
        assert!(!rows[1].enabled);
        assert_eq!(rows[1].status, "disabled");
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
