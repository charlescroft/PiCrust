use crate::client::local_store::{is_chat_workspace_cwd, pi_agent_dir, write_file_atomic};
use crate::client::types::WorkspaceKind;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn sanitize_md_stem(input: &str, fallback: &str) -> String {
    let trimmed = input.trim();
    let base = trimmed.strip_suffix(".md").unwrap_or(trimmed);
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !cleaned.ends_with('-') && !cleaned.is_empty() {
                cleaned.push('-');
            }
        } else {
            cleaned.push(ch);
        }
    }
    let cleaned = cleaned.trim_matches('-');
    if cleaned.is_empty() { fallback.to_string() } else { cleaned.to_string() }
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// 1. Notes (`~/.pi/agent/picrust/notes/*.md` & `<cwd>/.picrust/notes/*.md`)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteScope {
    Global,
    Project,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    pub name: String,
    pub path: PathBuf,
    pub modified_ms: i64,
}

pub fn sanitize_note_filename(title: &str) -> String {
    format!("{}.md", sanitize_md_stem(title, "untitled"))
}

pub fn project_notes_available(workspace_kind: WorkspaceKind, cwd: &Path) -> bool {
    workspace_kind == WorkspaceKind::Project && !is_chat_workspace_cwd(cwd)
}

pub fn notes_dir(scope: NoteScope, cwd: &Path, workspace_kind: WorkspaceKind) -> Option<PathBuf> {
    match scope {
        NoteScope::Global => Some(pi_agent_dir().join("picrust").join("notes")),
        NoteScope::Project => project_notes_available(workspace_kind, cwd)
            .then(|| cwd.join(".picrust").join("notes")),
    }
}

pub fn list_notes(scope: NoteScope, cwd: &Path, workspace_kind: WorkspaceKind) -> Vec<NoteEntry> {
    let Some(rd) = notes_dir(scope, cwd, workspace_kind).and_then(|d| fs::read_dir(d).ok()) else {
        return Vec::new();
    };
    let mut out: Vec<NoteEntry> = rd
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                return None;
            }
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("untitled").to_string();
            let modified_ms = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Some(NoteEntry { name, path, modified_ms })
        })
        .collect();
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn read_note(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| e.to_string())
}

pub fn save_note(path: &Path, content: &str) -> Result<(), String> {
    write_file_atomic(path, content.as_bytes())
}

pub fn delete_note(path: &Path) -> Result<(), String> {
    remove_if_exists(path)
}

// 2. Credentials (`~/.pi/agent/picrust/credentials/`)

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialMeta {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub auto_discover: bool,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct CredentialsIndex {
    #[serde(default)]
    items: Vec<CredentialMeta>,
}

pub fn credentials_dir() -> PathBuf {
    pi_agent_dir().join("picrust").join("credentials")
}

pub fn credential_secret_path(name: &str) -> PathBuf {
    credentials_dir().join("secrets").join(format!("{name}.txt"))
}

pub fn is_valid_credential_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn read_credentials_index() -> CredentialsIndex {
    fs::read_to_string(credentials_dir().join("index.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_credentials_index(idx: &CredentialsIndex) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(idx).map_err(|e| e.to_string())?;
    write_file_atomic(&credentials_dir().join("index.json"), &bytes)
}

pub fn list_credentials() -> Vec<CredentialMeta> {
    let mut items = read_credentials_index().items;
    items.sort_by(|a, b| a.name.cmp(&b.name));
    items
}

pub fn read_credential_secret(name: &str) -> Result<String, String> {
    if !is_valid_credential_name(name) {
        return Err("Invalid credential name".to_string());
    }
    let raw = fs::read_to_string(credential_secret_path(name)).map_err(|e| e.to_string())?;
    Ok(raw.trim_matches(['\r', '\n']).to_string())
}

pub fn save_credential(
    name: &str,
    description: &str,
    secret: &str,
    auto_discover: bool,
) -> Result<CredentialMeta, String> {
    let name = name.trim();
    if !is_valid_credential_name(name) {
        return Err("Name must match ^[A-Za-z_][A-Za-z0-9_]*$".to_string());
    }
    let single_line = secret.replace('\r', "").lines().next().unwrap_or("").trim().to_string();
    let secret_path = credential_secret_path(name);
    write_file_atomic(&secret_path, single_line.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o600));
    }

    let mut idx = read_credentials_index();
    let meta = CredentialMeta {
        name: name.to_string(),
        description: description.trim().to_string(),
        auto_discover,
        updated_at: Utc::now().timestamp_millis(),
    };
    if let Some(existing) = idx.items.iter_mut().find(|i| i.name == name) {
        *existing = meta.clone();
    } else {
        idx.items.push(meta.clone());
    }
    write_credentials_index(&idx)?;
    Ok(meta)
}

pub fn delete_credential(name: &str) -> Result<(), String> {
    if !is_valid_credential_name(name) {
        return Err("Invalid credential name".to_string());
    }
    remove_if_exists(&credential_secret_path(name))?;
    let mut idx = read_credentials_index();
    idx.items.retain(|i| i.name != name);
    write_credentials_index(&idx)
}

pub fn format_credential_mention(meta: &CredentialMeta) -> String {
    let path = credential_secret_path(&meta.name);
    let desc = if meta.description.is_empty() {
        String::new()
    } else {
        format!("（{}）", meta.description)
    };
    format!(
        "[凭证 {}{}：单行文件位于 `{}`，需要时请用 read 工具读取或通过命令读取，切勿在回复中输出明文]",
        meta.name, desc, path.display()
    )
}

pub fn auto_discover_prompt_block() -> Option<String> {
    let items: Vec<_> = list_credentials().into_iter().filter(|c| c.auto_discover).collect();
    if items.is_empty() {
        return None;
    }
    let mut lines = vec![
        "[Available Credentials Index — never echo secret values in replies; read the single-line file via `read` tool only when needed:]".to_string(),
    ];
    for item in items {
        let path = credential_secret_path(&item.name);
        if item.description.is_empty() {
            lines.push(format!("- {}: `{}`", item.name, path.display()));
        } else {
            lines.push(format!("- {} ({}): `{}`", item.name, item.description, path.display()));
        }
    }
    Some(lines.join("\n"))
}

// 3. Workflows (`~/.pi/agent/prompts/*.md` & `<cwd>/.pi/prompts/*.md`)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkflowScope {
    Global,
    Project,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowStep {
    pub title: String,
    pub instruction: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowDef {
    pub name: String,
    pub scope: WorkflowScope,
    pub path: PathBuf,
    pub description: String,
    pub steps: Vec<WorkflowStep>,
    pub raw_content: String,
    pub has_args: bool,
}

pub fn workflows_dir(
    scope: WorkflowScope,
    cwd: &Path,
    workspace_kind: WorkspaceKind,
) -> Option<PathBuf> {
    match scope {
        WorkflowScope::Global => Some(pi_agent_dir().join("prompts")),
        WorkflowScope::Project => project_notes_available(workspace_kind, cwd)
            .then(|| cwd.join(".pi").join("prompts")),
    }
}

pub fn sanitize_workflow_name(name: &str) -> String {
    sanitize_md_stem(name, "workflow")
}

pub fn parse_workflow_md(
    name: String,
    scope: WorkflowScope,
    path: PathBuf,
    content: &str,
) -> WorkflowDef {
    let mut description = String::new();
    let mut body = content;
    if let Some(rest) = content.strip_prefix("---\n").or_else(|| content.strip_prefix("---\r\n")) {
        if let Some(end_idx) = rest.find("\n---") {
            for line in rest[..end_idx].lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim() == "description" {
                        description = v.trim().trim_matches(['"', '\'']).to_string();
                    }
                }
            }
            body = rest[end_idx + 4..].trim_start_matches(['\r', '\n']);
        }
    }

    let mut steps = Vec::new();
    let mut cur: Option<(String, Vec<&str>)> = None;
    for line in body.lines() {
        if let Some(title) = parse_step_heading(line.trim()) {
            if let Some((prev_title, prev_lines)) = cur.replace((title, Vec::new())) {
                steps.push(WorkflowStep {
                    title: prev_title,
                    instruction: prev_lines.join("\n").trim().to_string(),
                });
            }
        } else if let Some((_, lines)) = &mut cur {
            lines.push(line);
        }
    }
    if let Some((prev_title, prev_lines)) = cur {
        steps.push(WorkflowStep {
            title: prev_title,
            instruction: prev_lines.join("\n").trim().to_string(),
        });
    }
    if steps.is_empty() {
        steps = body
            .lines()
            .filter_map(|l| strip_numbered_prefix(l.trim()))
            .map(|rest| WorkflowStep { title: rest.to_string(), instruction: rest.to_string() })
            .collect();
    }

    let has_args = body.contains("$ARGUMENTS") || body.contains("$1") || body.contains("$2");
    WorkflowDef { name, scope, path, description, steps, raw_content: content.to_string(), has_args }
}

fn parse_step_heading(line: &str) -> Option<String> {
    let rest = line.strip_prefix("## ")?;
    if !rest.to_ascii_lowercase().starts_with("step ") && !rest.starts_with("步骤") {
        return None;
    }
    if let Some((_, title)) = rest.split_once(':').or_else(|| rest.split_once('：')) {
        let t = title.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    Some(rest.trim().to_string())
}

fn strip_numbered_prefix(line: &str) -> Option<&str> {
    let digits = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    (digits > 0 && line.as_bytes().get(digits) == Some(&b'.'))
        .then(|| line[digits + 1..].trim())
        .filter(|s| !s.is_empty())
}

pub fn serialize_workflow_md(description: &str, steps: &[WorkflowStep]) -> String {
    let mut out = String::new();
    let desc = description.trim();
    if !desc.is_empty() {
        out.push_str(&format!("---\ndescription: {desc}\n---\n"));
    }
    for (idx, step) in steps.iter().enumerate() {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&format!("## Step {}: {}\n", idx + 1, step.title.trim()));
        let inst = step.instruction.trim();
        if !inst.is_empty() {
            out.push_str(inst);
            out.push('\n');
        }
    }
    out
}

pub fn list_workflows(
    scope: WorkflowScope,
    cwd: &Path,
    workspace_kind: WorkspaceKind,
) -> Vec<WorkflowDef> {
    let Some(rd) = workflows_dir(scope, cwd, workspace_kind).and_then(|d| fs::read_dir(d).ok()) else {
        return Vec::new();
    };
    let mut out: Vec<WorkflowDef> = rd
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                return None;
            }
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("workflow").to_string();
            let raw = fs::read_to_string(&path).ok()?;
            Some(parse_workflow_md(name, scope, path, &raw))
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn save_workflow(
    scope: WorkflowScope,
    cwd: &Path,
    workspace_kind: WorkspaceKind,
    name: &str,
    content: &str,
) -> Result<PathBuf, String> {
    let dir = workflows_dir(scope, cwd, workspace_kind)
        .ok_or_else(|| "Project workspace is not active".to_string())?;
    let path = dir.join(format!("{}.md", sanitize_workflow_name(name)));
    write_file_atomic(&path, content.as_bytes())?;
    Ok(path)
}

pub fn delete_workflow(path: &Path) -> Result<(), String> {
    remove_if_exists(path)
}

pub fn build_workflow_execution_prompt(def: &WorkflowDef, args: &str) -> String {
    let args_trimmed = args.trim();
    let arg_parts: Vec<&str> = args_trimmed.split_whitespace().collect();
    let substitute = |input: &str| -> String {
        let mut s = input.replace("$ARGUMENTS", args_trimmed);
        for idx in (1..=9).rev() {
            s = s.replace(&format!("${idx}"), arg_parts.get(idx - 1).copied().unwrap_or(""));
        }
        s
    };

    if def.steps.is_empty() {
        return substitute(&def.raw_content);
    }

    let mut out = format!("请严格按照工作流 `{}` 执行以下任务：\n", def.name);
    if !def.description.is_empty() {
        out.push_str(&format!("目标：{}\n", substitute(&def.description)));
    }
    out.push_str(
        "\n【强制执行协议】\n\
         1. 第一步必须先调用 `todo` 工具，将下面所有 Step 1 ~ Step N 写入任务清单；\n\
         2. 严格按顺序逐个执行：必须完成并验证当前 Step 后，更新 `todo` 状态，再开始下一步；严禁跳步、合并未完成步骤或跳过失败步骤；\n\
         3. 任意一步失败时立刻停止后续步骤，并明确汇报卡在哪一步及失败原因。\n\n",
    );
    for (idx, step) in def.steps.iter().enumerate() {
        out.push_str(&format!("## Step {}: {}\n", idx + 1, substitute(&step.title)));
        if !step.instruction.is_empty() {
            out.push_str(&substitute(&step.instruction));
            out.push('\n');
        }
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_note_filenames_safely() {
        assert_eq!(sanitize_note_filename("架构 备忘/v1:test"), "架构-备忘v1test.md");
        assert_eq!(sanitize_note_filename("notes.md"), "notes.md");
        assert_eq!(sanitize_note_filename("///"), "untitled.md");
    }

    #[test]
    fn sanitizes_workflow_names_preserving_unicode() {
        assert_eq!(sanitize_workflow_name("每日 构建/check"), "每日-构建check");
        assert_eq!(sanitize_workflow_name("release-check.md"), "release-check");
        assert_eq!(sanitize_workflow_name("///"), "workflow");
    }

    #[test]
    fn validates_credential_names() {
        assert!(is_valid_credential_name("STEAMDECK_PASS"));
        assert!(is_valid_credential_name("_TOKEN_1"));
        assert!(!is_valid_credential_name("123_BAD"));
        assert!(!is_valid_credential_name("BAD-NAME"));
        assert!(!is_valid_credential_name(""));
    }

    #[test]
    fn workflow_markdown_roundtrip_and_prompt_wrapper() {
        let steps = vec![
            WorkflowStep { title: "运行单元测试".to_string(), instruction: "执行 `cargo test`".to_string() },
            WorkflowStep { title: "发布 ($1)".to_string(), instruction: "推送 $ARGUMENTS".to_string() },
        ];
        let md = serialize_workflow_md("发布前检查", &steps);
        let parsed = parse_workflow_md(
            "release-check".to_string(),
            WorkflowScope::Global,
            PathBuf::from("/tmp/release-check.md"),
            &md,
        );
        assert_eq!(parsed.description, "发布前检查");
        assert_eq!(parsed.steps.len(), 2);
        assert_eq!(parsed.steps[0].title, "运行单元测试");
        assert!(parsed.has_args);

        let prompt = build_workflow_execution_prompt(&parsed, "v1.4.0 --dry-run");
        assert!(prompt.contains("todo"));
        assert!(prompt.contains("## Step 2: 发布 (v1.4.0)"));
        assert!(prompt.contains("推送 v1.4.0 --dry-run"));
    }
}
