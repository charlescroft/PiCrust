use crate::client::PiDaemonClient;
use crate::client::native_index::{
    FileMatch, fuzzy_search_files, pi_sessions_root, scan_local_sessions, user_home,
};
use crate::client::session_controller::{
    SessionController, apply_optimistic_todo_args, apply_todo_tool_output_text,
    build_diff_from_tool, compute_context_tokens_from_payload, compute_stats_from_jsonl,
    current_local_hhmm, extract_artifacts_from_markdown, extract_model_and_thinking_from_jsonl,
    extract_subagent_session_id, extract_todos_from_jsonl,
    extract_todos_from_payload, extract_turn_usage, flatten_content_text, flatten_tool_args,
    merge_turn_usage, parse_compaction_summary, parse_message_content,
    parse_session_jsonl_with_siblings, parse_session_messages, parse_subagent_async_json_widget,
    parse_todo_tool_details, parse_todo_widget_lines,
};
use crate::client::sidecar::SidecarProcess;
use crate::client::sse::{AgentSseEvent, consume_agent_sse};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use crate::client::types::*;
use crate::i18n::AppLocale;
use gpui_kit::{AppContext as _, Context, Entity, Pixels, SharedString, Window, px};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsAddKind {
    AddProviderPicker,
    ProviderModel,
    AddModelToProvider {
        provider_id: String,
    },
    DiscoveredModelsPicker {
        provider_id: String,
        discovered: Vec<ConfiguredModelInfo>,
    },
    EditProvider {
        provider_id: String,
    },
    EditModel {
        provider_id: String,
        model_id: String,
    },
    PluginInfo(PluginRow),
    SkillInfo(SkillRow),
    ProviderApiKey {
        provider_id: String,
        provider_name: String,
    },
    McpServer,
    SubagentProfile,
    Skill,
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspacePage {
    Chat,
    Tasks,
    Scheduled,
    Artifacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Info,
    #[allow(dead_code)]
    Warning,
    Error,
}

impl ChatMessage {
    pub(crate) fn simple(id: u64, role: MessageRole, content: String) -> Self {
        Self {
            id,
            entry_id: None,
            role,
            model_label: None,
            timestamp: current_local_hhmm(),
            thinking: SharedString::default(),
            process_steps: Vec::new(),
            process_message_count: 1,
            thinking_ms: None,
            thinking_expanded: false,
            content,
            tool_calls: Vec::new(),
            attachments: Vec::new(),
            is_streaming: false,
            turn_duration_ms: None,
            token_summary: None,
            turn_usage: None,
            stop_reason: None,
            error_message: None,
        }
    }
}

impl SubagentRunInfo {
    fn simple(id: String, kind: &str, label: String, state: String) -> Self {
        Self {
            id,
            kind: kind.to_string(),
            label,
            state,
            started_at: None,
            ended_at: None,
            model: None,
            thinking: None,
            current_tool: None,
            turn_count: None,
            tool_count: None,
            progress_text: None,
            session_id: None,
            source: None,
            log_path: None,
            output_tail: Vec::new(),
            children: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    Artifact,
    Files,
    FileViewer,
    Terminal,
    Inspector,
    GitGraph,
    Workflows,
}

pub struct AppState {
    pub client: PiDaemonClient,
    pub _sidecar: Option<SidecarProcess>,
    pub sidecar_connected: bool,
    pub sidecar_reconnect_epoch: u64,
    pub controller: SessionController,

    pub active_page: WorkspacePage,
    pub sidebar_collapsed: bool,
    pub right_panel_open: bool,
    pub right_panel_tab: RightPanelTab,
    pub open_right_tabs: Vec<RightPanelTab>,
    pub right_panel_width: Pixels,
    pub right_panel_resizing: bool,
    pub settings_open: bool,
    /// Page the settings modal should open on (0 = General, 1 = Models).
    pub settings_initial_page: usize,
    pub settings_busy: bool,
    /// Shows a transient "Saved" confirmation in the settings footer.
    pub settings_saved_flash: bool,
    pub settings_add_kind: Option<SettingsAddKind>,
    pub find_open: bool,
    pub find_query: SharedString,

    pub dark_mode: bool,
    pub theme_mode: String,
    pub has_unread_completed_tasks: bool,
    pub light_theme_name: SharedString,
    pub dark_theme_name: SharedString,
    pub chat_font_size: f32,
    pub ui_font_size: f32,
    pub preview_font_size: f32,
    pub chat_content_width: f32,
    pub chat_font_slider: Entity<SliderState>,
    pub ui_font_slider: Entity<SliderState>,
    pub preview_font_slider: Entity<SliderState>,
    pub chat_width_slider: Entity<SliderState>,
    pub send_shortcut: SendShortcut,
    pub locale: AppLocale,
    pub user_collapse_chars: usize,
    pub notify_enabled: bool,
    pub notify_sound: bool,
    pub thinking_expanded_default: bool,
    pub diff_view_mode: String,
    pub file_link_click_action: String,
    pub has_user_selected_model: bool,
    pub initial_sidecar_sync_done: bool,
    pub session_state_loading: bool,
    pub window_active: bool,
    pub window_inactive_since: Option<std::time::Instant>,
    /// `auto` probes local cores; `manual` pins `core_url`.
    pub core_mode: String,
    pub core_url: String,
    pub core_probe_results: Vec<crate::core_probe::CoreCandidate>,
    pub core_probing: bool,
    pub artifacts_prompt_enabled: bool,
    pub auto_title_enabled: bool,
    pub active_cwd: PathBuf,
    pub active_workspace_kind: WorkspaceKind,
    pub active_is_temp_chat: bool,
    pub temp_chat_ids: HashSet<String>,
    pub worktrees: Vec<WorktreeInfo>,
    pub active_branch: Option<SharedString>,

    pub sessions: Vec<SessionSummary>,
    pub running_session_ids: HashSet<String>,
    pub unread_session_ids: HashSet<String>,
    pub artifacts_page_index: usize,
    pub artifacts_search_query: String,
    pub artifacts_type_filter: String,
    pub has_earlier_messages: bool,
    pub is_loading_earlier: bool,
    pub collapsed_projects: HashSet<String>,
    pub archived_projects: HashSet<String>,
    pub archived_session_ids: HashSet<String>,
    pub extra_projects: Vec<PathBuf>,
    pub project_order: Vec<String>,
    pub projects_section_collapsed: bool,
    pub chats_section_collapsed: bool,
    pub archived_section_collapsed: bool,
    pub toast_message: Option<SharedString>,
    pub toast_kind: ToastKind,
    pub toast_seq: u64,
    pub toast_expires_at: Option<std::time::Instant>,
    pub show_new_session_questionnaire: bool,
    pub last_sidecar_refresh: std::time::Instant,
    pub renaming_session_id: Option<String>,
    pub forking_entry_id: Option<String>,
    pub pending_async_ops: std::collections::HashSet<String>,
    pub active_session_id: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub branch_siblings: Vec<BranchSibling>,
    pub is_agent_running: bool,
    pub is_compacting: bool,
    pub outbox: Vec<QueuedPrompt>,
    pub session_outboxes: HashMap<String, Vec<QueuedPrompt>>,
    pub pending_ui_request: Option<ExtensionUiRequest>,
    /// Further extension dialogs waiting behind `pending_ui_request` (an extension
    /// walking asks sequentially sends one request per question).
    pub dialog_queue: Vec<ExtensionUiRequest>,
    /// Extension dialog matched to a finished `ask_user_question` tool call, answered
    /// with the canonical questionnaire payload shape.
    pub questionnaire_request_id: Option<String>,

    pub models: Vec<ModelInfo>,
    pub selected_model: Option<ModelInfo>,
    pub pending_preferred_model: Option<(String, String)>,
    pub enabled_models_overview: EnabledModelsOverview,
    pub configured_providers: Vec<ConfiguredProviderInfo>,
    pub configured_providers_raw: Value,
    pub expanded_configured_providers: HashSet<String>,
    pub disabled_providers: HashSet<String>,
    pub discovering_provider_id: Option<String>,
    /// Last model-discovery failure, keyed by provider id (`None` = clear).
    pub discover_error: Option<(String, String)>,
    pub discover_error_seq: u64,
    pub deleted_model_refs: HashSet<(String, String)>,
    pub auth_providers: Vec<(String, String, bool)>,
    pub oauth_providers: Vec<(String, String, bool)>,
    pub running_events_subscribed: bool,
    pub thinking_level: ThinkingLevel,
    pub has_user_selected_thinking: bool,
    pub tool_preset: ToolPreset,
    pub auto_compaction: bool,
    pub auto_retry: bool,
    pub steering_mode: SteeringMode,
    pub follow_up_mode: SteeringMode,
    pub stats: SessionStats,
    pub subagent_runs: Vec<SubagentRunInfo>,
    pub tool_subagent_runs: Vec<SubagentRunInfo>,
    pub background_task_runs: Vec<SubagentRunInfo>,
    pub focused_sub_run_id: Option<String>,
    pub focused_sub_messages: Vec<ChatMessage>,
    pub focused_sub_log_lines: Vec<String>,
    pub subagent_status_text: Option<String>,

    pub artifacts: Vec<ArtifactRecord>,
    pub active_artifact_id: Option<String>,

    pub tasks: Vec<TaskSnapshot>,
    pub scheduled_tasks: Vec<ScheduledTask>,
    pub scheduler_owner: SchedulerOwnerStatus,
    pub scheduled_running_ids: HashSet<String>,
    pub mcp_servers: Vec<McpServerRow>,
    pub mcp_project_trusted: bool,
    pub skills: Vec<SkillRow>,
    pub plugins: Vec<PluginRow>,
    pub plugins_updating: bool,
    pub settings_loading: bool,
    pub subagents: Vec<SubagentProfileRow>,
    pub subagent_built_in_enabled: bool,
    pub subagent_max_concurrent: usize,
    pub network_proxy: NetworkProxyState,

    pub open_file_path: Option<PathBuf>,
    pub open_file_content: SharedString,
    pub open_file_diff_patch: Option<SharedString>,
    pub file_search_results: Vec<FileMatch>,
    pub todos: Vec<TodoWidgetItem>,
    pub todos_expanded: bool,
    /// Items the user dismissed from the rpiv-todos panel.
    pub dismissed_todo_ids: std::collections::HashSet<String>,
    /// Files changed in the project working tree, refreshed when a run settles.
    /// Set once the panel is dismissed: the todo panel stays hidden for the rest
    /// of this session no matter how often the extension re-emits its widget.
    /// Only switching/starting a session clears it.
    pub todos_hidden: bool,
    /// Session whose todo panel the user dismissed, so re-selecting the same
    /// session (or a refresh that re-runs select_session) keeps it hidden.
    pub todos_hidden_session: Option<String>,
    /// True once structured `todo` tool calls or `rpiv-todo-state` entries populated
    /// `self.todos` in the current session, preventing lossy widget scraping from
    /// clearing completed or collapsed tasks.
    pub todos_from_tool: bool,
    pub retry_status: Option<SharedString>,
    pub draft_restore_text: Option<String>,
    pub pending_composer_mention: Option<String>,
    pub pending_image_attachments: Vec<AttachmentItem>,
    pub pending_composer_paste: Option<String>,
    #[allow(dead_code)]
    pub status_banner: Option<SharedString>,
    pub agy_link_state: Option<AgyLinkState>,
    pub agy_link_status_text: Option<String>,
    pub notes_modal_open: bool,
    pub credentials_modal_open: bool,
    pub agy_link_loading: bool,
    pub agy_link_copy_auth_url_pending: bool,
    pub agy_link_auth_copied: bool,
    pub agy_link_details_account_id: Option<String>,
    pub settings_deleting_keys: std::collections::HashSet<String>,
    pub suppress_next_prompt_reload: bool,
    pub settings_open_nonce: u64,
    pub continuing_msg_id: Option<u64>,
    pub continuing_prefix_text: String,
}

impl AppState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let port: u16 = std::env::var("PI_SIDECAR_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(38471);
        let token = std::env::var("PI_DESKTOP_API_TOKEN")
            .unwrap_or_else(|_| uuid::Uuid::new_v4().to_string());
        let instance_id = std::env::var("PI_DESKTOP_INSTANCE_ID")
            .unwrap_or_else(|_| uuid::Uuid::new_v4().to_string());

        let sidecar = SidecarProcess::spawn_if_available(port, token.clone(), instance_id.clone());
        let base_url = sidecar
            .as_ref()
            .map(SidecarProcess::base_url)
            .unwrap_or_else(|| format!("http://127.0.0.1:{port}"));
        let client = sidecar
            .as_ref()
            .map(|s| PiDaemonClient::new(base_url.clone(), &s.token, &s.instance_id))
            .unwrap_or_else(|| PiDaemonClient::new(base_url.clone(), token, instance_id));

        // A configured manual core (Settings › General › Pi Core) overrides the
        // bundled sidecar address only when mode is "manual".
        let settings_snapshot = crate::app_settings::load_app_settings();
        let configured_core = settings_snapshot
            .core
            .url
            .trim()
            .trim_end_matches('/')
            .to_string();
        let core_url = if settings_snapshot.core.mode == "manual" && !configured_core.is_empty() {
            Some(configured_core)
        } else {
            None
        };
        let client = match core_url {
            Some(base) if base != base_url => {
                PiDaemonClient::new(base, &client.token, &client.instance_id)
            }
            _ => client,
        };

        // A fresh install has no workspace: start at the home directory rather
        // than whatever directory the process happened to inherit, and never
        // fabricate a demo project/session. The chat panel renders its empty
        // state and the model picker stays empty until the user configures a
        // provider.
        let now_ms = crate::client::local_store::now_unix_ms();
        for expired_id in crate::client::local_store::collect_expired_temp_chat_ids(now_ms) {
            let _ = crate::client::local_store::delete_session_local(&expired_id);
        }
        let temp_chat_ids = crate::client::local_store::load_active_temp_chat_ids(now_ms);

        let chat_prefs = settings_snapshot.chat;
        let archived_projects: HashSet<String> = chat_prefs.archived_projects.iter().cloned().collect();
        let archived_session_ids: HashSet<String> = chat_prefs.archived_session_ids.iter().cloned().collect();

        let mut cwd = user_home();
        let mut sessions = scan_local_sessions(&pi_sessions_root());
        for s in &mut sessions {
            if archived_session_ids.contains(&s.id) {
                s.archived = true;
            }
        }
        let mut ctrl = SessionController::default();

        let mut messages = Vec::new();
        let mut initial_siblings = Vec::new();
        let mut artifacts = Vec::new();
        let mut todos = Vec::new();
        let mut active_workspace_kind = WorkspaceKind::Project;
        let mut initial_stats = SessionStats::default();
        let models: Vec<ModelInfo> = Vec::new();

        let active_session_id = sessions.first().map(|s| s.id.clone());
        let active_is_temp_chat = active_session_id
            .as_ref()
            .is_some_and(|id| temp_chat_ids.contains(id));
        if let Some(first) = sessions.first() {
            if let Some(ref first_cwd) = first.cwd {
                cwd = PathBuf::from(first_cwd);
            }
            active_workspace_kind = first.workspace_kind.unwrap_or(WorkspaceKind::Project);
            if let Some(ref first_path) = first.path {
                let p = PathBuf::from(first_path);
                let (parsed_msgs, siblings) =
                    parse_session_jsonl_with_siblings(&p, None, &mut ctrl.next_local_msg_id);
                messages = parsed_msgs;
                initial_siblings = siblings;
                initial_stats = compute_stats_from_jsonl(&p, None);
                todos = extract_todos_from_jsonl(&p);
                let sid_ref = active_session_id.as_deref();
                for msg in &messages {
                    artifacts.extend(extract_artifacts_from_markdown(&msg.content, sid_ref));
                }
                let mut scanned_arts =
                    crate::client::native_index::scan_all_local_artifacts(&sessions);
                for a in artifacts {
                    if !scanned_arts.iter().any(|sa| sa.identifier == a.identifier) {
                        scanned_arts.push(a);
                    }
                }
                artifacts = scanned_arts;
            }
        }

        let initial_branch = None;
        let active_artifact_id = artifacts.first().map(|a| a.identifier.clone());

        let appearance = crate::themes::load_appearance_prefs();
        let initial_chat_font_size = appearance.chat_font_size.clamp(9.0, 22.0);
        let initial_ui_font_size = appearance.ui_font_size.clamp(5.0, 21.0);
        let initial_preview_font_size = appearance.preview_font_size.clamp(9.0, 22.0);
        let initial_chat_width = appearance.chat_content_width.clamp(756.0, 1512.0);
        let initial_locale = crate::themes::locale_from_prefs(&appearance.locale);
        let initial_send_shortcut = crate::themes::send_shortcut_from_prefs(&appearance.send_shortcut);

        macro_rules! make_slider {
            ($min:expr, $max:expr, $step:expr, $val:expr, $setter:ident) => {{
                let s = cx.new(|_| SliderState::new().min($min).max($max).step($step).default_value($val));
                cx.subscribe(&s, |this, _, ev: &SliderEvent, cx| {
                    let (SliderEvent::Change(v) | SliderEvent::Release(v)) = ev;
                    this.$setter(v.start(), cx);
                }).detach();
                s
            }};
        }
        let chat_font_slider = make_slider!(9.0, 22.0, 1.0, initial_chat_font_size, set_chat_font_size);
        let ui_font_slider = make_slider!(5.0, 21.0, 1.0, initial_ui_font_size, set_ui_font_size);
        let preview_font_slider = make_slider!(9.0, 22.0, 1.0, initial_preview_font_size, set_preview_font_size);
        let chat_width_slider = make_slider!(756.0, 1512.0, 10.0, initial_chat_width, set_chat_content_width);

        let mut state = Self {
            client,
            _sidecar: sidecar,
            sidecar_connected: false,
            sidecar_reconnect_epoch: 0,
            controller: ctrl,
            active_page: WorkspacePage::Chat,
            sidebar_collapsed: false,
            right_panel_open: false,
            right_panel_tab: RightPanelTab::Inspector,
            open_right_tabs: Vec::new(),
            right_panel_width: px(440.),
            right_panel_resizing: false,
            settings_open: false,
            settings_initial_page: 0,
            settings_busy: false,
            settings_saved_flash: false,
            settings_add_kind: None,
            find_open: false,
            find_query: SharedString::default(),
            dark_mode: appearance.dark_mode,
            theme_mode: appearance.theme_mode,
            has_unread_completed_tasks: false,
            light_theme_name: SharedString::from(appearance.light_theme),
            dark_theme_name: SharedString::from(appearance.dark_theme),
            chat_font_size: initial_chat_font_size,
            ui_font_size: initial_ui_font_size,
            preview_font_size: initial_preview_font_size,
            chat_content_width: initial_chat_width,
            chat_font_slider,
            ui_font_slider,
            preview_font_slider,
            chat_width_slider,
            send_shortcut: initial_send_shortcut,
            locale: initial_locale,
            user_collapse_chars: appearance.user_collapse_chars,
            notify_enabled: appearance.notify_enabled,
            notify_sound: appearance.notify_sound,
            thinking_expanded_default: appearance.thinking_expanded_default,
            diff_view_mode: appearance.diff_view_mode,
            file_link_click_action: chat_prefs.file_link_click_action.clone(),
            has_user_selected_model: false,
            initial_sidecar_sync_done: false,
            session_state_loading: false,
            window_active: true,
            window_inactive_since: None,
            core_mode: appearance.core_mode,
            core_url: appearance.core_url,
            core_probe_results: Vec::new(),
            core_probing: false,
            artifacts_prompt_enabled: true,
            auto_title_enabled: true,
            active_cwd: cwd,
            active_workspace_kind,
            active_is_temp_chat,
            temp_chat_ids,
            worktrees: Vec::new(),
            active_branch: initial_branch,
            sessions,
            running_session_ids: HashSet::new(),
            unread_session_ids: HashSet::new(),
            artifacts_page_index: 0,
            artifacts_search_query: String::new(),
            artifacts_type_filter: "all".to_string(),
            has_earlier_messages: false,
            is_loading_earlier: false,
            collapsed_projects: chat_prefs.collapsed_projects.iter().cloned().collect(),
            archived_projects,
            archived_session_ids,
            extra_projects: Vec::new(),
            project_order: chat_prefs.project_order,
            projects_section_collapsed: chat_prefs.projects_section_collapsed,
            chats_section_collapsed: chat_prefs.chats_section_collapsed,
            archived_section_collapsed: chat_prefs.archived_section_collapsed,
            toast_message: None,
            toast_kind: ToastKind::Info,
            toast_seq: 0,
            toast_expires_at: None,
            show_new_session_questionnaire: false,
            last_sidecar_refresh: std::time::Instant::now(),
            renaming_session_id: None,
            forking_entry_id: None,
            pending_async_ops: std::collections::HashSet::new(),
            active_session_id,
            messages,
            branch_siblings: initial_siblings,
            is_agent_running: false,
            is_compacting: false,
            outbox: Vec::new(),
            session_outboxes: HashMap::new(),
            pending_ui_request: None,
            dialog_queue: Vec::new(),
            questionnaire_request_id: None,
            selected_model: models.first().cloned(),
            pending_preferred_model: None,
            models,
            enabled_models_overview: EnabledModelsOverview::default(),
            configured_providers: Vec::new(),
            configured_providers_raw: json!({ "providers": {} }),
            expanded_configured_providers: HashSet::new(),
            disabled_providers: chat_prefs.disabled_providers.iter().cloned().collect(),
            discovering_provider_id: None,
            discover_error: None,
            discover_error_seq: 0,
            deleted_model_refs: HashSet::new(),
            auth_providers: Vec::new(),
            oauth_providers: Vec::new(),
            running_events_subscribed: false,
            thinking_level: ThinkingLevel::Medium,
            has_user_selected_thinking: false,
            tool_preset: ToolPreset::Default,
            auto_compaction: true,
            auto_retry: true,
            steering_mode: SteeringMode::All,
            follow_up_mode: SteeringMode::All,
            stats: initial_stats,
            subagent_runs: Vec::new(),
            tool_subagent_runs: Vec::new(),
            background_task_runs: Vec::new(),
            focused_sub_run_id: None,
            focused_sub_messages: Vec::new(),
            focused_sub_log_lines: Vec::new(),
            subagent_status_text: None,
            artifacts,
            active_artifact_id,
            tasks: Vec::new(),
            scheduled_tasks: Vec::new(),
            scheduler_owner: SchedulerOwnerStatus::default(),
            scheduled_running_ids: HashSet::new(),
            mcp_servers: Vec::new(),
            mcp_project_trusted: false,
            skills: Vec::new(),
            plugins: Vec::new(),
            plugins_updating: false,
            settings_loading: false,
            subagents: Vec::new(),
            subagent_built_in_enabled: true,
            subagent_max_concurrent: 4,
            network_proxy: NetworkProxyState::default(),
            open_file_path: None,
            open_file_content: SharedString::default(),
            open_file_diff_patch: None,
            file_search_results: Vec::new(),
            todos,
            todos_expanded: false,
            dismissed_todo_ids: std::collections::HashSet::new(),
            todos_hidden: false,
            todos_hidden_session: None,
            todos_from_tool: false,
            retry_status: None,
            draft_restore_text: None,
            pending_composer_mention: None,
            pending_image_attachments: Vec::new(),
            pending_composer_paste: None,
            status_banner: None,
            agy_link_state: None,
            agy_link_status_text: None,
            notes_modal_open: false,
            credentials_modal_open: false,
            agy_link_loading: false,
            agy_link_copy_auth_url_pending: false,
            agy_link_auth_copied: false,
            agy_link_details_account_id: None,
            settings_deleting_keys: std::collections::HashSet::new(),
            suppress_next_prompt_reload: false,
            settings_open_nonce: 0,
            continuing_msg_id: None,
            continuing_prefix_text: String::new(),
        };

        // Populate initial state immediately from local disk store (Phase 6.3.1 zero-RPC path)
        state.load_local_store_snapshot();
        state.sync_tool_subagent_runs_from_messages();

        // Fallback timer so offline / manual mode never spins the context window loader indefinitely
        let entity_boot = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            smol::Timer::after(std::time::Duration::from_secs(5)).await;
            let _ = entity_boot.update(cx, |this, cx| {
                if !this.initial_sidecar_sync_done {
                    this.initial_sidecar_sync_done = true;
                    cx.notify();
                }
            });
            smol::Timer::after(std::time::Duration::from_secs(3)).await;
            let _ = entity_boot.update(cx, |this, cx| {
                if !this.has_user_selected_model
                    && this.selected_model.is_none()
                    && this.pending_preferred_model.is_some()
                {
                    this.pending_preferred_model = None;
                    this.ensure_selected_model_visible(cx);
                    cx.notify();
                }
            });
        })
        .detach();

        // Kick off initial sidecar probe & refresh + lightweight external session watcher
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            smol::Timer::after(std::time::Duration::from_millis(250)).await;
            let _ = entity.update(cx, |this, cx| {
                this.refresh_branch_async(cx);
                this.refresh_from_sidecar(cx);
                this.start_external_jsonl_watcher(cx);
                this.start_sidecar_watchdog(cx);
                if this.core_mode == "auto" {
                    this.probe_core_candidates(cx);
                }
            });
        })
        .detach();

        let _ = &mut state;
        state
    }

    /// Loads static configuration, models, MCP servers, subagents, scheduled tasks,
    /// and Git worktrees directly from `~/.pi/agent/` and `<cwd>/.pi/` without RPC.
    pub fn load_local_store_snapshot(&mut self) {
        use crate::client::local_store;
        let cwd_str = self.active_cwd.to_string_lossy().into_owned();
        self.apply_models_config_response(&local_store::read_models_config_local());

        let global_settings = local_store::read_global_settings();
        let enabled_patterns: Vec<String> = global_settings
            .get("enabledModels")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        let all_enabled = enabled_patterns.is_empty();
        let is_enabled_ref = |prov: &str, model_ref: &str| {
            all_enabled || enabled_patterns.iter().any(|p| p == model_ref || p == &format!("{prov}/*"))
        };
        let def_levels = |r: bool| {
            if r { vec!["off".into(), "low".into(), "medium".into(), "high".into()] } else { vec!["off".into()] }
        };

        let auth_map = local_store::read_json_object_or_empty(&local_store::pi_agent_dir().join("auth.json"));
        let (mut local_models, mut overview_providers): (Vec<ModelInfo>, Vec<EnabledProviderGroup>) = (Vec::new(), Vec::new());

        for cp in &self.configured_providers {
            let prov_name = cp.display_name.clone().unwrap_or_else(|| cp.id.clone());
            let (mut prov_items, mut enabled_cnt) = (Vec::new(), 0usize);
            for cm in &cp.models {
                let model_ref = format!("{}/{}", cp.id, cm.id);
                let is_enabled = is_enabled_ref(&cp.id, &model_ref);
                enabled_cnt += usize::from(is_enabled);
                local_models.push(ModelInfo {
                    provider: cp.id.clone(),
                    id: cm.id.clone(),
                    name: cm.name.clone(),
                    provider_name: Some(prov_name.clone()),
                    reasoning: cm.reasoning,
                    context_window: cm.context_window,
                    max_input_tokens: cm.max_input_tokens,
                    enabled: Some(is_enabled),
                    thinking_levels: def_levels(cm.reasoning),
                    thinking_level_map: cm.thinking_level_map.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect(),
                });
                prov_items.push(EnabledModelItem {
                    id: cm.id.clone(),
                    name: cm.name.clone().unwrap_or_else(|| cm.id.clone()),
                    model_ref,
                    enabled: is_enabled,
                    context_window: cm.context_window,
                });
            }
            overview_providers.push(EnabledProviderGroup {
                id: cp.id.clone(),
                name: prov_name,
                kind: "custom".into(),
                enabled_count: enabled_cnt,
                models: prov_items,
            });
        }

        let mut local_auth: Vec<(String, String, bool)> = Vec::new();
        for preset in crate::provider_catalog::all() {
            let has_auth = auth_map.contains_key(preset.id)
                || preset.env_vars.iter().any(|v| std::env::var(v).is_ok_and(|s| !s.trim().is_empty()));
            local_auth.push((preset.id.to_string(), preset.name.to_string(), has_auth));
            if !has_auth || preset.models.is_empty() || local_models.iter().any(|m| m.provider == preset.id) {
                continue;
            }
            let (mut prov_items, mut enabled_cnt) = (Vec::new(), 0usize);
            for seed in preset.models {
                let model_ref = format!("{}/{}", preset.id, seed.id);
                let is_enabled = is_enabled_ref(preset.id, &model_ref);
                enabled_cnt += usize::from(is_enabled);
                local_models.push(ModelInfo {
                    provider: preset.id.to_string(),
                    id: seed.id.to_string(),
                    name: Some(seed.name.to_string()),
                    provider_name: Some(preset.name.to_string()),
                    reasoning: seed.reasoning,
                    context_window: Some(seed.context_window),
                    max_input_tokens: None,
                    enabled: Some(is_enabled),
                    thinking_levels: def_levels(seed.reasoning),
                    thinking_level_map: HashMap::new(),
                });
                prov_items.push(EnabledModelItem {
                    id: seed.id.to_string(),
                    name: seed.name.to_string(),
                    model_ref,
                    enabled: is_enabled,
                    context_window: Some(seed.context_window),
                });
            }
            overview_providers.push(EnabledProviderGroup {
                id: preset.id.to_string(),
                name: preset.name.to_string(),
                kind: "builtin".into(),
                enabled_count: enabled_cnt,
                models: prov_items,
            });
        }

        for cp in &self.configured_providers {
            let name = cp.display_name.clone().unwrap_or_else(|| cp.id.clone());
            merge_auth_provider(&mut local_auth, &cp.id, &name, true, true);
        }
        for (id, name, configured) in self.auth_providers.drain(..) {
            if let Some(ex) = local_auth.iter_mut().find(|(i, _, _)| *i == id) {
                ex.2 |= configured;
                if ex.1.is_empty() { ex.1 = name; }
            } else {
                local_auth.push((id, name, configured));
            }
        }
        self.auth_providers = local_auth;

        let mut merged_oauth: Vec<(String, String, bool)> = crate::provider_catalog::all()
            .iter()
            .filter(|p| p.oauth)
            .map(|p| (p.id.to_string(), p.name.to_string(), false))
            .collect();
        for (id, name, logged_in) in self.oauth_providers.drain(..) {
            merge_auth_provider(&mut merged_oauth, &id, &name, logged_in, false);
        }
        self.oauth_providers = merged_oauth;

        if !local_models.is_empty() && (self.models.is_empty() || !self.sidecar_connected) {
            let enabled_total = local_models.iter().filter(|m| m.enabled.unwrap_or(true)).count();
            let available_total = local_models.len();
            self.models = local_models;
            self.enabled_models_overview = EnabledModelsOverview {
                all_enabled,
                enabled_total,
                available_total,
                scope: "global".into(),
                settings_path: local_store::global_settings_path().to_string_lossy().into_owned(),
                editable: true,
                providers: overview_providers,
            };
        }

        self.enrich_thinking_levels_from_config();

        if self.selected_model.is_none() {
            let chat_prefs = crate::app_settings::load_app_settings().chat;
            let mut candidates: Vec<(String, String)> = Vec::new();
            let mut session_thinking: Option<ThinkingLevel> = None;
            if let Some(sid) = self.active_session_id.as_deref() {
                if let Some(pair) = chat_prefs.session_models.get(sid) {
                    candidates.push(pair.clone());
                }
            }
            if let Some(pair) = chat_prefs.workspace_models.get(&cwd_str) {
                candidates.push(pair.clone());
            }
            if let (Some(lp), Some(lm)) = (
                chat_prefs.last_selected_provider.as_deref(),
                chat_prefs.last_selected_model_id.as_deref(),
            ) {
                candidates.push((lp.to_string(), lm.to_string()));
            }
            if let Some(sid) = self.active_session_id.as_deref() {
                if let Some(path_str) = self
                    .sessions
                    .iter()
                    .find(|s| s.id == sid)
                    .and_then(|s| s.path.as_deref())
                {
                    let (pair, tl) = extract_model_and_thinking_from_jsonl(Path::new(path_str));
                    if let Some(pair) = pair {
                        candidates.push(pair);
                    }
                    session_thinking = tl;
                }
            }
            if let (Some(dp), Some(dm)) = (
                global_settings.get("defaultProvider").and_then(Value::as_str),
                global_settings.get("defaultModel").and_then(Value::as_str),
            ) {
                candidates.push((dp.to_string(), dm.to_string()));
            }
            let _ = self.apply_preferred_model_or_defer(&candidates);
            if self.selected_model.is_none() && self.pending_preferred_model.is_none() && !self.models.is_empty() {
                self.selected_model = self
                    .visible_picker_models()
                    .into_iter()
                    .next()
                    .or_else(|| self.models.iter().find(|m| m.enabled.unwrap_or(true)).or_else(|| self.models.first()).cloned());
            }
            let global_tl = global_settings
                .get("defaultThinkingLevel")
                .and_then(Value::as_str)
                .and_then(parse_thinking_level_str);
            let target_pair = self.active_model_pair();
            let (resolved_tl, _) = resolve_thinking_for_session(
                &chat_prefs,
                self.active_session_id.as_deref(),
                target_pair.as_ref().map(|(p, id)| (p.as_str(), id.as_str())),
                session_thinking,
                global_tl,
            );
            self.thinking_level = resolved_tl;
            self.clamp_thinking_level_to_model();
            self.sync_stats_context_window();
        }

        let pi_web = local_store::read_pi_web_settings();
        if let Some(en) = pi_web.get("artifactsPrompt").and_then(Value::as_bool) { self.artifacts_prompt_enabled = en; }
        if let Some(en) = pi_web.get("autoTitle").and_then(Value::as_bool) { self.auto_title_enabled = en; }
        if let Some(np) = pi_web.get("networkProxy").and_then(Value::as_object) {
            self.network_proxy.enabled = np.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            self.network_proxy.url = np.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            self.network_proxy.no_proxy = np.get("noProxy").and_then(Value::as_str).unwrap_or("").to_string();
        }

        let sub = local_store::read_subagent_settings_local();
        self.subagent_built_in_enabled = sub.enabled;
        self.subagent_max_concurrent = sub.max_concurrent;
        self.subagents = local_store::list_subagent_profiles_local(Some(&cwd_str));
        self.mcp_project_trusted = local_store::is_project_trusted_local(&cwd_str);
        self.mcp_servers = local_store::read_mcp_servers_local(Some(&cwd_str));
        let local_plugins = local_store::read_plugins_local(Some(&cwd_str));
        if !local_plugins.is_empty() || self.plugins.is_empty() {
            self.plugins = local_plugins;
        }

        let local_tasks = local_store::load_scheduled_tasks_local();
        if !local_tasks.is_empty() || self.scheduled_tasks.is_empty() {
            self.scheduled_tasks = local_tasks;
        }
        let wt_snap = local_store::inspect_git_worktrees_local(&cwd_str);
        if wt_snap.is_git {
            self.worktrees = wt_snap.worktrees;
        }
    }

    pub fn open_right_tab(&mut self, tab: RightPanelTab, cx: &mut Context<Self>) {
        if !self.open_right_tabs.contains(&tab) { self.open_right_tabs.push(tab); }
        self.right_panel_tab = tab;
        self.right_panel_open = true;
        cx.notify();
    }

    pub fn toggle_right_tab(&mut self, tab: RightPanelTab, cx: &mut Context<Self>) {
        if self.right_panel_open && self.right_panel_tab == tab {
            self.right_panel_open = false;
            cx.notify();
        } else {
            self.open_right_tab(tab, cx);
        }
    }

    pub fn toggle_git_graph(&mut self, cx: &mut Context<Self>) { self.toggle_right_tab(RightPanelTab::GitGraph, cx); }

    pub fn close_right_tab(&mut self, tab: RightPanelTab, cx: &mut Context<Self>) {
        self.open_right_tabs.retain(|t| *t != tab);
        if self.open_right_tabs.is_empty() { self.right_panel_open = false; }
        else if self.right_panel_tab == tab { self.right_panel_tab = *self.open_right_tabs.last().unwrap(); }
        cx.notify();
    }

    fn apply_running_ids(&mut self, mut next_running: HashSet<String>) {
        if self.suppress_next_prompt_reload {
            if let Some(ref sid) = self.active_session_id { next_running.remove(sid); }
        }
        let active_id = self.active_session_id.as_deref();
        for prev_id in &self.running_session_ids {
            if !next_running.contains(prev_id) && active_id != Some(prev_id.as_str()) {
                self.unread_session_ids.insert(prev_id.clone());
            }
        }
        self.running_session_ids = next_running;
        for sess in &mut self.sessions { sess.is_running = self.running_session_ids.contains(&sess.id); }
    }

    pub fn grouped_project_sessions(&self) -> BTreeMap<String, Vec<&SessionSummary>> {
        let mut map: BTreeMap<String, Vec<&SessionSummary>> = BTreeMap::new();
        for sess in &self.sessions {
            if sess.is_subagent() || sess.archived || self.archived_session_ids.contains(&sess.id) || sess.pinned || sess.workspace_kind == Some(WorkspaceKind::Chat) {
                continue;
            }
            let group = sess.project_name.clone()
                .or_else(|| sess.cwd.as_deref().and_then(|c| PathBuf::from(c).file_name().map(|n| n.to_string_lossy().into_owned())))
                .unwrap_or_else(|| "Workspace".to_string());
            if !self.archived_projects.contains(&group) { map.entry(group).or_default().push(sess); }
        }
        for path in &self.extra_projects {
            let group = path.file_name().and_then(|n| n.to_str()).unwrap_or("Workspace").to_string();
            if !self.archived_projects.contains(&group) { map.entry(group).or_default(); }
        }
        map
    }

    fn refresh_branch_async(&mut self, cx: &mut Context<Self>) {
        if self.active_workspace_kind == WorkspaceKind::Chat {
            self.active_branch = None;
            if self.right_panel_tab == RightPanelTab::GitGraph {
                self.close_right_tab(RightPanelTab::GitGraph, cx);
            }
            return;
        }
        let (cwd, entity) = (self.active_cwd.clone(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            let branch = smol::unblock(move || resolve_git_branch(&cwd)).await;
            let _ = entity.update(cx, |this, cx| {
                let changed = this.active_branch != branch;
                this.active_branch = branch;
                if this.active_branch.is_none() && this.right_panel_tab == RightPanelTab::GitGraph {
                    this.close_right_tab(RightPanelTab::GitGraph, cx);
                }
                if changed { cx.notify(); }
            });
        }).detach();
    }

    fn run_git_async(&self, args: Vec<String>, refresh_branch: bool, cx: &mut Context<Self>) {
        let (cwd, entity) = (self.active_cwd.clone(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            let _ = smol::unblock(move || crate::client::hidden_command("git").arg("-C").arg(&cwd).args(&args).output().ok()).await;
            if refresh_branch {
                let _ = entity.update(cx, |this, cx| { this.active_branch = resolve_git_branch(&this.active_cwd); cx.notify(); });
            }
        }).detach();
    }

    pub fn switch_git_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        self.run_git_async(vec!["checkout".into(), branch.clone()], true, cx);
        self.active_branch = Some(SharedString::from(branch));
        cx.notify();
    }

    fn git_remote_op(&mut self, op: &str, branch: Option<String>, refresh_branch: bool, cx: &mut Context<Self>) {
        let mut args = vec![op.to_string()];
        if let Some(b) = branch { args.extend(["origin".to_string(), b]); }
        self.run_git_async(args, refresh_branch, cx);
    }

    pub fn git_pull(&mut self, branch: Option<String>, cx: &mut Context<Self>) { self.git_remote_op("pull", branch, true, cx); }
    pub fn git_push(&mut self, branch: Option<String>, cx: &mut Context<Self>) { self.git_remote_op("push", branch, false, cx); }

    pub fn delete_git_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        self.run_git_async(vec!["branch".into(), "-D".into(), branch], true, cx);
    }

    pub fn sync_archived_flags(&mut self) {
        for sess in &mut self.sessions { sess.archived = self.archived_session_ids.contains(&sess.id); }
    }

    pub fn toggle_archive_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        let now_archived = !(self.archived_session_ids.contains(&session_id) || self.sessions.iter().any(|s| s.id == session_id && s.archived));
        if now_archived { self.archived_session_ids.insert(session_id.clone()); } else { self.archived_session_ids.remove(&session_id); }
        if let Some(sess) = self.sessions.iter_mut().find(|s| s.id == session_id) { sess.archived = now_archived; }
        let ids: Vec<String> = self.archived_session_ids.iter().cloned().collect();
        crate::app_settings::update_app_settings(|s| s.chat.archived_session_ids = ids);
        self.show_success_toast(crate::i18n::tr(self.locale, if now_archived { "toast.sessionArchived" } else { "toast.sessionUnarchived" }), cx);
    }

    pub fn archive_project(&mut self, project_name: String, cx: &mut Context<Self>) {
        if self.archived_projects.insert(project_name) {
            let projects: Vec<String> = self.archived_projects.iter().cloned().collect();
            crate::app_settings::update_app_settings(|s| s.chat.archived_projects = projects);
            self.show_success_toast(crate::i18n::tr(self.locale, "toast.projectArchived"), cx);
        }
    }

    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        if active { self.window_inactive_since = None; }
        else if self.window_inactive_since.is_none() { self.window_inactive_since = Some(std::time::Instant::now()); }
    }

    pub fn on_window_activated(&mut self, cx: &mut Context<Self>) {
        if self.last_sidecar_refresh.elapsed() >= std::time::Duration::from_secs(15) {
            self.refresh_from_sidecar(cx);
        } else if self.sidecar_connected {
            if !self.running_events_subscribed { self.subscribe_running_events(cx); }
            if let Some(sid) = self.active_session_id.clone().filter(|_| self.controller.sse_task.is_none()) {
                self.connect_session_sse(sid, cx);
            }
        }
    }

    pub fn reorder_project_group(&mut self, from_name: &str, to_name: &str, cx: &mut Context<Self>) {
        if from_name == to_name { return; }
        let grouped = self.grouped_project_sessions();
        let mut names: Vec<String> = self.project_order.iter().filter(|p| grouped.contains_key(*p)).cloned().collect();
        for k in grouped.keys() { if !names.contains(k) { names.push(k.clone()); } }
        if let Some(from_idx) = names.iter().position(|n| n == from_name) {
            let item = names.remove(from_idx);
            let to_idx = names.iter().position(|n| n == to_name).unwrap_or(names.len());
            names.insert(to_idx, item);
            self.project_order = names.clone();
            crate::app_settings::update_app_settings(|s| s.chat.project_order = names);
            cx.notify();
        }
    }

    pub fn open_project_composer(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.extra_projects.contains(&path) { self.extra_projects.push(path.clone()); }
        self.active_cwd = path.clone();
        self.restore_model_for_workspace(&path, cx);
        self.start_new_composer(WorkspaceKind::Project, cx);
    }

    pub fn add_project_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.projects_section_collapsed = false;
        self.open_project_composer(path, cx);
    }

    pub fn save_sidebar_collapse_state(&self) {
        let (chats, projects, archived) = (self.chats_section_collapsed, self.projects_section_collapsed, self.archived_section_collapsed);
        let collapsed: Vec<String> = self.collapsed_projects.iter().cloned().collect();
        crate::app_settings::update_app_settings(|s| {
            s.chat.chats_section_collapsed = chats;
            s.chat.projects_section_collapsed = projects;
            s.chat.archived_section_collapsed = archived;
            s.chat.collapsed_projects = collapsed;
        });
    }

    pub fn collapse_all_projects(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.grouped_project_sessions().keys().cloned().collect();
        self.collapsed_projects.extend(keys);
        self.save_sidebar_collapse_state();
        cx.notify();
    }

    pub fn expand_all_projects(&mut self, cx: &mut Context<Self>) {
        self.collapsed_projects.clear();
        self.save_sidebar_collapse_state();
        cx.notify();
    }

    fn persist_appearance_only(&self) {
        crate::themes::save_appearance_prefs(&crate::themes::AppearancePrefs {
            dark_mode: self.dark_mode,
            theme_mode: self.theme_mode.clone(),
            light_theme: self.light_theme_name.to_string(),
            dark_theme: self.dark_theme_name.to_string(),
            chat_font_size: self.chat_font_size,
            ui_font_size: self.ui_font_size,
            preview_font_size: self.preview_font_size,
            chat_content_width: self.chat_content_width,
            locale: self.locale.code().to_string(),
            send_shortcut: self.send_shortcut.as_str().to_string(),
            user_collapse_chars: self.user_collapse_chars,
            notify_enabled: self.notify_enabled,
            notify_sound: self.notify_sound,
            thinking_expanded_default: self.thinking_expanded_default,
            diff_view_mode: self.diff_view_mode.clone(),
            core_mode: self.core_mode.clone(),
            core_url: self.core_url.clone(),
            todos_hidden: false,
        });
    }

    pub fn set_send_shortcut(&mut self, v: SendShortcut, cx: &mut Context<Self>) { self.send_shortcut = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_user_collapse_chars(&mut self, v: usize, cx: &mut Context<Self>) { self.user_collapse_chars = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_notify_enabled(&mut self, v: bool, cx: &mut Context<Self>) { self.notify_enabled = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_notify_sound(&mut self, v: bool, cx: &mut Context<Self>) { self.notify_sound = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_thinking_expanded_default(&mut self, v: bool, cx: &mut Context<Self>) { self.thinking_expanded_default = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_locale(&mut self, v: AppLocale, cx: &mut Context<Self>) { self.locale = v; self.persist_appearance_only(); cx.notify(); }
    pub fn set_chat_font_size(&mut self, v: f32, cx: &mut Context<Self>) { self.chat_font_size = v.clamp(9.0, 22.0); self.persist_appearance_only(); cx.notify(); }
    pub fn set_preview_font_size(&mut self, v: f32, cx: &mut Context<Self>) { self.preview_font_size = v.clamp(9.0, 22.0); self.persist_appearance_only(); cx.notify(); }
    pub fn set_chat_content_width(&mut self, v: f32, cx: &mut Context<Self>) { self.chat_content_width = v.clamp(756.0, 1512.0); self.persist_appearance_only(); cx.notify(); }
    pub fn set_light_theme(&mut self, name: SharedString, cx: &mut Context<Self>) { self.light_theme_name = name; self.persist_and_apply_appearance(cx); cx.notify(); }
    pub fn set_dark_theme(&mut self, name: SharedString, cx: &mut Context<Self>) { self.dark_theme_name = name; self.persist_and_apply_appearance(cx); cx.notify(); }
    pub fn mark_tasks_read(&mut self, cx: &mut Context<Self>) { self.has_unread_completed_tasks = false; cx.notify(); }

    pub fn set_core_mode(&mut self, mode: String, cx: &mut Context<Self>) {
        self.core_mode = mode;
        self.sidecar_reconnect_epoch = self.sidecar_reconnect_epoch.wrapping_add(1);
        self.persist_appearance_only();
        if self.core_mode == "auto" { self.probe_core_candidates(cx); }
        cx.notify();
    }

    pub fn set_core_url(&mut self, url: String, cx: &mut Context<Self>) {
        let normalized = url.trim().trim_end_matches('/').to_string();
        self.core_url = normalized.clone();
        self.persist_appearance_only();
        if !normalized.is_empty() && normalized != self.client.base_url {
            self.client = PiDaemonClient::new(normalized, self.client.token.clone(), self.client.instance_id.clone());
            self.controller.stop_sse();
            self.running_events_subscribed = false;
            self.refresh_from_sidecar(cx);
        }
        cx.notify();
    }

    pub fn probe_core_candidates(&mut self, cx: &mut Context<Self>) {
        if self.core_probing { return; }
        self.core_probing = true;
        let (tx, rx) = smol::channel::unbounded();
        std::thread::spawn(move || { let _ = tx.send_blocking(crate::core_probe::probe_candidates()); });
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let found = rx.recv().await.ok();
            let _ = entity.update(cx, |s, cx| {
                if let Some(f) = found { s.core_probe_results = f; }
                s.core_probing = false;
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub fn dismiss_todos(&mut self, cx: &mut Context<Self>) {
        self.dismissed_todo_ids.extend(self.todos.iter().map(|i| i.id.to_string()));
        self.todos.clear();
        self.todos_expanded = false;
        self.todos_hidden = true;
        self.todos_hidden_session = self.active_session_id.clone();
        cx.notify();
    }

    fn prune_dismissed_todos(&mut self) {
        if self.todos_hidden { self.todos.clear(); }
        else if !self.dismissed_todo_ids.is_empty() { self.todos.retain(|t| !self.dismissed_todo_ids.contains(t.id.as_ref())); }
    }

    pub fn set_todos(&mut self, items: Vec<TodoWidgetItem>) {
        if self.todos_hidden { self.todos.clear(); }
        else if self.dismissed_todo_ids.is_empty() { self.todos = items; }
        else { self.todos = items.into_iter().filter(|t| !self.dismissed_todo_ids.contains(t.id.as_ref())).collect(); }
    }

    pub fn persist_and_apply_appearance(&self, cx: &mut gpui_kit::App) {
        self.persist_appearance_only();
        crate::themes::apply_appearance(self.dark_mode, self.light_theme_name.as_ref(), self.dark_theme_name.as_ref(), cx);
    }

    pub fn load_artifact_versions(&mut self, session_id: &str, identifier: &str, cx: &mut Context<Self>) {
        let (sid, aid, client, entity) = (session_id.to_string(), identifier.to_string(), self.client.clone(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_artifact_item(&sid, &aid).await {
                if let Some(vs) = val.get("versions").and_then(Value::as_array) {
                    let latest = vs.last().and_then(|v| v.get("content")).and_then(Value::as_str).map(String::from);
                    let prev = (vs.len() >= 2).then(|| vs[vs.len() - 2].get("content").and_then(Value::as_str).map(String::from)).flatten();
                    let _ = entity.update(cx, |this, cx| {
                        if let Some(art) = this.artifacts.iter_mut().find(|a| a.identifier == aid) {
                            if art.content.is_empty() { if let Some(c) = latest { art.content = c; } }
                            if prev.is_some() { art.previous_content = prev; }
                        }
                        cx.notify();
                    });
                }
            }
        }).detach();
    }

    pub fn set_ui_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.ui_font_size = size.clamp(5.0, 21.0);
        crate::themes::apply_ui_font_size(self.ui_font_size, cx);
        self.persist_appearance_only();
        cx.notify();
    }

    pub fn set_theme_mode(&mut self, mode: String, cx: &mut Context<Self>) {
        self.theme_mode = mode.clone();
        if mode == "dark" { self.dark_mode = true; } else if mode == "light" { self.dark_mode = false; }
        self.persist_and_apply_appearance(cx);
        cx.notify();
    }

    pub fn effective_model_context_window(&self) -> Option<u64> {
        let agy_limit = self
            .selected_model
            .as_ref()
            .filter(|m| m.provider == "agy-link")
            .and_then(|_| self.agy_link_state.as_ref())
            .map(|s| s.settings.effective_compact_limit)
            .filter(|&w| w > 0);
        agy_limit.or_else(|| {
            self.selected_model
                .as_ref()
                .and_then(|m| m.effective_input_limit())
                .filter(|&w| w > 0)
        })
    }

    pub fn is_context_window_loading(&self) -> bool {
        self.stats.context_window.is_none()
            && (!self.initial_sidecar_sync_done || self.session_state_loading)
    }

    pub fn apply_context_tokens(&mut self, tokens: u64) {
        self.stats.context_tokens = Some(tokens);
        if let Some(win) = self
            .effective_model_context_window()
            .or(self.stats.context_window)
            .filter(|&w| w > 0)
        {
            self.stats.context_window = Some(win);
            self.stats.context_used_pct =
                ((tokens as f64 / win as f64) * 100.0).clamp(0.0, 100.0) as f32;
            self.stats.has_context_usage = true;
        } else {
            self.stats.context_used_pct = 0.0;
            self.stats.has_context_usage = false;
        }
    }

    pub fn sync_stats_context_window(&mut self) {
        if let Some(cw) = self.effective_model_context_window() {
            self.stats.context_window = Some(cw);
            if let Some(tokens) = self.stats.context_tokens {
                self.stats.context_used_pct =
                    ((tokens as f64 / cw as f64) * 100.0).clamp(0.0, 100.0) as f32;
                self.stats.has_context_usage = true;
            }
        }
    }

    fn active_model_pair(&self) -> Option<(String, String)> {
        self.selected_model
            .as_ref()
            .map(|m| (m.provider.clone(), m.id.clone()))
            .or_else(|| self.pending_preferred_model.clone())
    }

    pub fn restore_model_for_workspace(&mut self, cwd: &Path, cx: &mut Context<Self>) -> bool {
        let cwd_key = cwd.to_string_lossy().into_owned();
        let chat_prefs = crate::app_settings::load_app_settings().chat;
        let mut candidates: Vec<(String, String)> = Vec::new();
        if let Some(pair) = chat_prefs.workspace_models.get(&cwd_key) {
            candidates.push(pair.clone());
        }
        if let Some(pair) = self
            .sessions
            .iter()
            .find(|s| s.cwd.as_deref() == Some(cwd_key.as_str()))
            .and_then(|s| s.path.as_deref())
            .and_then(|p| extract_model_and_thinking_from_jsonl(Path::new(p)).0)
        {
            candidates.push(pair);
        }
        if let (Some(lp), Some(lm)) = (
            chat_prefs.last_selected_provider.as_deref(),
            chat_prefs.last_selected_model_id.as_deref(),
        ) {
            candidates.push((lp.to_string(), lm.to_string()));
        }
        let restored = if !candidates.is_empty() {
            let r = self.apply_preferred_model_or_defer(&candidates);
            self.ensure_selected_model_visible(cx);
            r
        } else {
            false
        };
        let target_pair = self.active_model_pair();
        self.thinking_level = saved_thinking_level_from_prefs(
            &chat_prefs,
            target_pair.as_ref().map(|(p, id)| (p.as_str(), id.as_str())),
            None,
        );
        self.clamp_thinking_level_to_model();
        restored
    }

    pub fn select_model(&mut self, model: ModelInfo, cx: &mut Context<Self>) {
        let prov = model.provider.clone();
        let mid = model.id.clone();
        let model_key = format!("{prov}:{mid}");
        let saved_for_model = crate::app_settings::load_app_settings()
            .chat
            .model_thinking_levels
            .get(&model_key)
            .and_then(|s| parse_thinking_level_str(s));
        self.selected_model = Some(model.clone());
        self.pending_preferred_model = None;
        self.has_user_selected_model = true;
        if let Some(lvl) = saved_for_model {
            self.thinking_level = lvl;
        }
        self.clamp_thinking_level_to_model();
        self.sync_stats_context_window();
        let clamped_lvl = self.thinking_level;
        let clamped_str = clamped_lvl.as_str().to_string();
        let cwd_key = self.active_cwd.to_string_lossy().into_owned();
        let active_sid = self.active_session_id.clone();
        crate::app_settings::update_app_settings(|s| {
            s.chat.last_selected_provider = Some(prov.clone());
            s.chat.last_selected_model_id = Some(mid.clone());
            s.chat
                .workspace_models
                .insert(cwd_key.clone(), (prov.clone(), mid.clone()));
            if let Some(ref sid) = active_sid {
                s.chat
                    .session_models
                    .insert(sid.clone(), (prov.clone(), mid.clone()));
                s.chat
                    .session_thinking_levels
                    .insert(sid.clone(), clamped_str.clone());
            }
        });
        if let Some(sid) = self.active_session_id.clone() {
            if self.sidecar_connected {
                let client = self.client.clone();
                cx.spawn(async move |_, _| {
                    let _ = client
                        .set_session_model(&sid, &model.provider, &model.id)
                        .await;
                    let _ = client.set_thinking_level(&sid, clamped_lvl).await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub fn set_file_link_click_action(&mut self, action: String, cx: &mut Context<Self>) {
        let normalized = if action == "open_default" {
            "open_default".to_string()
        } else {
            "preview".to_string()
        };
        self.file_link_click_action = normalized.clone();
        crate::app_settings::update_app_settings(|s| {
            s.chat.file_link_click_action = normalized;
        });
        cx.notify();
    }

    pub fn preview_file_in_sidebar(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "html" | "htm" | "pdf" | "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "icns" | "avif" | "tiff" | "tif" | "docx" | "xlsx" | "xls" | "ods") {
            let path_str = path.to_string_lossy().into_owned();
            if let Some(ex) = self.artifacts.iter().find(|a| a.file_path.as_deref() == Some(path_str.as_str())) {
                self.active_artifact_id = Some(ex.identifier.clone());
            } else {
                let id = format!("file-preview-{}", self.artifacts.len() + 1);
                let kind = match ext.as_str() { "html" | "htm" => ArtifactKind::Html, "svg" => ArtifactKind::Svg, _ => ArtifactKind::Code };
                self.artifacts.push(ArtifactRecord {
                    identifier: id.clone(),
                    title: path.file_name().and_then(|n| n.to_str()).unwrap_or("File").to_string(),
                    kind,
                    language: Some(ext),
                    content: String::new(),
                    previous_content: None,
                    version: 1,
                    session_id: self.active_session_id.clone(),
                    file_path: Some(path_str),
                    favorite: false,
                    updated_at: None,
                });
                self.active_artifact_id = Some(id);
            }
            self.open_right_tab(RightPanelTab::Artifact, cx);
        } else {
            self.open_file(path, cx);
        }
    }

    pub fn toggle_theme(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        self.persist_and_apply_appearance(cx);
        cx.notify();
    }

    pub fn navigate_to_branch_entry(&mut self, target_entry_id: &str, cx: &mut Context<Self>) {
        let Some(sid) = self.active_session_id.clone() else { return; };
        if let Some(path_str) = self.sessions.iter().find(|s| s.id == sid).and_then(|s| s.path.as_deref()) {
            let (parsed, siblings) = parse_session_jsonl_with_siblings(&PathBuf::from(path_str), Some(target_entry_id), &mut self.controller.next_local_msg_id);
            if !parsed.is_empty() {
                self.messages = parsed;
                self.branch_siblings = siblings;
            }
        }
        if self.sidecar_connected {
            let (client, target, entity) = (self.client.clone(), target_entry_id.to_string(), cx.entity().clone());
            cx.spawn(async move |_, cx| {
                let _ = client.navigate_tree(&sid, &target).await;
                if let Ok(val) = client.get_json_path(&format!("/api/sessions/{sid}/context?leafId={target}")).await {
                    let _ = entity.update(cx, |this, cx| {
                        if this.active_session_id.as_deref() == Some(sid.as_str()) {
                            let parsed = parse_session_messages(&val, &mut this.controller.next_local_msg_id);
                            if !parsed.is_empty() { this.messages = parsed; }
                            cx.notify();
                        }
                    });
                }
            }).detach();
        }
        cx.notify();
    }

    pub fn edit_user_message(
        &mut self,
        text: String,
        entry_id: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.draft_restore_text = Some(text);
        if let Some(eid) = entry_id {
            self.navigate_to_branch_entry(eid.as_ref(), cx);
        } else {
            cx.notify();
        }
    }

    /// Retries a failed turn that produced no actual assistant output.
    pub fn retry_failed_turn(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        if self.is_agent_running || self.controller.send_in_flight { return; }
        let Some(assistant_idx) = self.messages.iter().position(|m| m.id == msg_id && m.role == MessageRole::Assistant) else { return; };
        let Some(user_idx) = (0..assistant_idx).rev().find(|&i| self.messages[i].role == MessageRole::User) else { return; };

        let user_text = self.messages[user_idx].content.clone();
        let user_entry_id = self.messages[user_idx].entry_id.as_deref().map(str::to_string);
        let assistant_entry_id = self.messages[assistant_idx].entry_id.as_deref().map(str::to_string);
        let mut user_attachments = self.messages[user_idx].attachments.clone();
        for att in &mut user_attachments {
            if att.is_image() && att.base64_data.is_none() {
                if let Some(bytes) = att.local_path.as_ref().and_then(|p| std::fs::read(p).ok()) {
                    att.size_bytes = bytes.len();
                    att.base64_data = Some(crate::client::session_controller::encode_base64(&bytes));
                }
            }
        }
        self.messages.remove(assistant_idx);
        self.messages.remove(user_idx);

        let rollback_parent_id = self.active_session_id.as_deref()
            .and_then(|sid| self.sessions.iter().find(|s| s.id == sid).and_then(|s| s.path.as_deref()))
            .and_then(|p| crate::client::session_controller::prune_failed_turn_from_jsonl(
                std::path::Path::new(p), user_entry_id.as_deref(), assistant_entry_id.as_deref(),
            ));

        if self.sidecar_connected {
            if let (Some(sid), Some(pid)) = (self.active_session_id.clone(), rollback_parent_id) {
                let (client, entity) = (self.client.clone(), cx.entity().clone());
                cx.spawn(async move |_, cx| {
                    let _ = client.navigate_tree(&sid, &pid).await;
                    let _ = entity.update(cx, |this, cx| this.dispatch_single_prompt_with_attachments(user_text, user_attachments, cx));
                }).detach();
                cx.notify();
                return;
            }
        }
        self.dispatch_single_prompt_with_attachments(user_text, user_attachments, cx);
    }

    /// Sends an implicit continuation prompt for an assistant turn interrupted mid-response.
    pub fn continue_interrupted_turn(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        if self.is_agent_running || self.controller.send_in_flight || !self.sidecar_connected { return; }
        let Some(sid) = self.active_session_id.clone() else { return; };
        let Some(idx) = self.messages.iter().position(|m| m.id == msg_id && m.role == MessageRole::Assistant) else { return; };

        self.continuing_msg_id = Some(msg_id);
        self.continuing_prefix_text = self.messages[idx].content.clone();
        self.messages[idx].error_message = None;
        self.messages[idx].stop_reason = None;
        self.messages[idx].is_streaming = true;
        self.is_agent_running = true;
        self.controller.send_in_flight = true;
        if self.controller.sse_task.is_none() { self.connect_session_sse(sid.clone(), cx); }

        let (client, entity, thinking_lvl) = (self.client.clone(), cx.entity().clone(), self.thinking_level);
        let model_pair = self.selected_model.as_ref().map(|m| (m.provider.clone(), m.id.clone()));
        cx.spawn(async move |_, cx| {
            let model_sync = match model_pair.as_ref() {
                Some((p, m)) => Self::sync_session_model_and_thinking(&client, &sid, p, m, thinking_lvl).await,
                None => Ok(()),
            };
            let res = match model_sync {
                Ok(()) => client.send_agent_command(&sid, json!({ "type": "prompt", "message": crate::client::session_controller::IMPLICIT_CONTINUE_PROMPT })).await,
                Err(err) => Err(err),
            };
            let _ = entity.update(cx, |this, cx| {
                this.controller.send_in_flight = false;
                if let Err(err) = res {
                    this.is_agent_running = false;
                    this.continuing_msg_id = None;
                    this.continuing_prefix_text.clear();
                    if let Some(m) = this.messages.iter_mut().find(|m| m.id == msg_id) {
                        m.is_streaming = false;
                        m.stop_reason = Some(SharedString::from("error"));
                        m.error_message = Some(SharedString::from(format!("{err:#}")));
                    }
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }

    fn fork_session_impl(&mut self, id: String, entry_id: Option<String>, cx: &mut Context<Self>) {
        if self.forking_entry_id.is_some() { return; }
        self.forking_entry_id = Some(entry_id.clone().unwrap_or_else(|| "__session__".to_string()));
        cx.notify();
        if !self.sidecar_connected {
            if let Ok((new_id, _)) = crate::client::local_store::fork_session_local(&id, entry_id.as_deref()) {
                let scanned = scan_local_sessions(&pi_sessions_root());
                if !scanned.is_empty() {
                    self.sessions = scanned;
                    self.sync_archived_flags();
                }
                self.select_session(new_id, cx);
                self.show_success_toast(crate::i18n::tr(self.locale, "toast.sessionForked"), cx);
            }
            self.forking_entry_id = None;
            cx.notify();
            return;
        }
        let (client, entity) = (self.client.clone(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            let res = client.fork_session(&id, entry_id.as_deref().unwrap_or("")).await;
            let _ = entity.update(cx, |this, cx| {
                this.forking_entry_id = None;
                match res {
                    Ok(val) => {
                        this.refresh_from_sidecar(cx);
                        if let Some(new_id) = val.get("session").and_then(|s| s.get("id")).or_else(|| val.get("sessionId")).and_then(Value::as_str) {
                            this.select_session(new_id.to_string(), cx);
                            this.show_success_toast(crate::i18n::tr(this.locale, "toast.sessionForked"), cx);
                        }
                    }
                    Err(err) => this.show_error_toast(err.to_string(), cx),
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn fork_session_from_entry(&mut self, id: String, entry_id: String, cx: &mut Context<Self>) {
        self.fork_session_impl(id, Some(entry_id), cx);
    }

    pub fn active_subagent_runs(&self) -> Vec<SubagentRunInfo> {
        let mut merged = self.subagent_runs.clone();
        for bg in &self.background_task_runs {
            if let Some(ex) = merged.iter_mut().find(|r| r.id == bg.id) { *ex = bg.clone(); }
            else { merged.push(bg.clone()); }
        }
        for tool_run in &self.tool_subagent_runs {
            if merged.iter().any(|r| r.id == tool_run.id) { continue; }
            let mut run = tool_run.clone();
            if let Some(ref sid) = run.session_id {
                if self.running_session_ids.contains(sid) {
                    run.state = "running".into();
                } else if run.is_active() && self.running_events_subscribed && !self.is_agent_running
                    && !self.messages.iter().rev().take(4).any(|m| m.tool_calls.iter().any(|t| t.id.as_ref() == run.id && t.is_running))
                {
                    run.state = "complete".into();
                }
            }
            merged.push(run);
        }
        merged.sort_by_key(|r| if r.is_active() { 0u8 } else { 1u8 });
        merged
    }

    pub fn focused_sub_run(&self) -> Option<SubagentRunInfo> {
        let tid = self.focused_sub_run_id.as_deref()?;
        self.active_subagent_runs().into_iter().find(|r| r.id == tid)
    }

    pub fn focus_sub_run(&mut self, run_id: String, cx: &mut Context<Self>) {
        self.focused_sub_run_id = Some(run_id);
        self.focused_sub_messages.clear();
        self.focused_sub_log_lines.clear();
        self.refresh_focused_sub_run_data(cx);
        cx.notify();
    }

    pub fn exit_focused_sub_run(&mut self, cx: &mut Context<Self>) {
        if self.focused_sub_run_id.is_some() || !self.focused_sub_messages.is_empty() || !self.focused_sub_log_lines.is_empty() {
            self.focused_sub_run_id = None;
            self.focused_sub_messages.clear();
            self.focused_sub_log_lines.clear();
            cx.notify();
        }
    }

    pub fn refresh_focused_sub_run_data(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.focused_sub_run() else { return; };
        let target_id = run.id.clone();
        if let Some(log_path) = run.log_path.clone() {
            let (entity, tid_log) = (cx.entity().clone(), target_id.clone());
            cx.spawn(async move |_, cx| {
                let lines = smol::unblock(move || {
                    use std::io::{Read as _, Seek as _, SeekFrom};
                    let Ok(mut file) = std::fs::File::open(&log_path) else { return Vec::new(); };
                    let (len, max_bytes) = (file.metadata().map(|m| m.len()).unwrap_or(0), 32 * 1024u64);
                    if len > max_bytes { let _ = file.seek(SeekFrom::End(-(max_bytes as i64))); }
                    let mut buf = Vec::new();
                    if file.read_to_end(&mut buf).is_err() { return Vec::new(); }
                    let mut all: Vec<String> = String::from_utf8_lossy(&buf).lines().skip(usize::from(len > max_bytes))
                        .map(|l| if l.chars().count() > 240 { format!("{}…", l.chars().take(240).collect::<String>()) } else { l.to_string() })
                        .collect();
                    if all.len() > 120 { all.drain(0..all.len() - 120); }
                    all
                }).await;
                let _ = entity.update(cx, |this, cx| {
                    if this.focused_sub_run_id.as_deref() == Some(tid_log.as_str()) && this.focused_sub_log_lines != lines {
                        this.focused_sub_log_lines = lines;
                        cx.notify();
                    }
                });
            }).detach();
        }
        if let Some(child_sid) = run.session_id.filter(|_| self.sidecar_connected) {
            let (client, entity) = (self.client.clone(), cx.entity().clone());
            cx.spawn(async move |_, cx| {
                if let Ok(payload) = client.get_session(&child_sid).await {
                    let _ = entity.update(cx, |this, cx| {
                        if this.focused_sub_run_id.as_deref() == Some(target_id.as_str()) {
                            let mut next_id = 1u64;
                            this.focused_sub_messages = parse_session_messages(&payload, &mut next_id);
                            cx.notify();
                        }
                    });
                }
            }).detach();
        }
    }

    pub fn apply_pi_web_subagent_details(&mut self, tool_call_id: &str, details: &Value, is_error: bool) {
        let sid = details.get("sessionId").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(String::from);
        let profile = details.get("profile").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("subagent").to_string();
        let desc = details.get("description").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(|s| s.chars().take(80).collect::<String>());
        let state = match details.get("status").and_then(Value::as_str).unwrap_or(if is_error { "failed" } else { "completed" }) {
            "starting" => "running",
            "completed" => "complete",
            "aborted" | "interrupted" => "stopped",
            other => other,
        }.to_string();
        if let Some(run) = self.tool_subagent_runs.iter_mut().find(|r| r.id == tool_call_id) {
            run.label = profile;
            run.state = state;
            if desc.is_some() { run.progress_text = desc; }
            if sid.is_some() { run.session_id = sid; }
            run.current_tool = None;
        } else {
            let mut run = SubagentRunInfo::simple(tool_call_id.to_string(), "subagent", profile, state);
            run.progress_text = desc;
            run.session_id = sid;
            self.tool_subagent_runs.push(run);
        }
    }

    pub fn sync_tool_subagent_runs_from_messages(&mut self) {
        for msg in &self.messages {
            for tc in &msg.tool_calls {
                if !matches!(tc.name.as_ref(), "Agent" | "subagent" | "subagent_launch") { continue; }
                let sid = tc.subagent_session_id.as_ref().map(|s| s.to_string())
                    .or_else(|| tc.arguments.iter().find(|(k, _)| k.as_ref() == "resume").map(|(_, v)| v.to_string()));
                let state = if sid.as_ref().is_some_and(|s| self.running_session_ids.contains(s)) { "running" }
                    else if tc.is_error { "failed" }
                    else if tc.is_running { "running" }
                    else { "complete" };
                if let Some(ex) = self.tool_subagent_runs.iter_mut().find(|r| r.id == tc.id.as_ref()) {
                    if ex.session_id.is_none() && sid.is_some() { ex.session_id = sid; }
                    ex.state = state.into();
                    continue;
                }
                let is_builtin = tc.name.as_ref() == "Agent";
                let label = tc.arguments.iter()
                    .find(|(k, _)| if is_builtin { k.as_ref() == "subagent_type" } else { matches!(k.as_ref(), "agent" | "key") })
                    .map(|(_, v)| v.to_string())
                    .unwrap_or_else(|| if is_builtin { "general-purpose" } else { "subagent" }.into());
                let mut run = SubagentRunInfo::simple(tc.id.to_string(), "subagent", label, state.into());
                run.model = tc.arguments.iter().find(|(k, _)| k.as_ref() == "model").map(|(_, v)| v.to_string());
                run.progress_text = tc.arguments.iter().find(|(k, _)| matches!(k.as_ref(), "description" | "task" | "prompt")).map(|(_, v)| v.chars().take(80).collect());
                run.session_id = sid;
                self.tool_subagent_runs.push(run);
            }
        }
    }

    async fn sync_session_model_and_thinking(
        client: &PiDaemonClient,
        sid: &str,
        provider: &str,
        model_id: &str,
        thinking: ThinkingLevel,
    ) -> anyhow::Result<()> {
        if client.set_session_model(sid, provider, model_id).await.is_err() {
            smol::Timer::after(std::time::Duration::from_millis(150)).await;
            client
                .set_session_model(sid, provider, model_id)
                .await
                .map_err(|e| anyhow::anyhow!("Failed to switch session model to {provider}/{model_id}: {e}"))?;
        }
        let _ = client.set_thinking_level(sid, thinking).await;
        Ok(())
    }

    fn spawn_model_thinking_sync(&self, sid: String, provider: String, model_id: String, cx: &Context<Self>) {
        if !self.sidecar_connected { return; }
        let (client, tl) = (self.client.clone(), self.thinking_level);
        cx.spawn(async move |_, _| {
            if client.set_session_model(&sid, &provider, &model_id).await.is_ok() {
                let _ = client.set_thinking_level(&sid, tl).await;
            }
        }).detach();
    }

    async fn fetch_settings_snapshot(client: &PiDaemonClient, cwd: &str) -> SettingsSnapshot {
        let (enabled_models, auth, oauth, mcp, subagent_settings, subagents, skills, plugins, proxy) = futures::join!(
            async { client.get_enabled_models(Some(cwd)).await.ok() },
            async { client.get_auth_all_providers().await.ok() },
            async { client.get_oauth_providers().await.ok() },
            async { client.get_mcp(Some(cwd)).await.ok() },
            async { client.get_subagent_settings().await.ok() },
            async { client.get_subagents(Some(cwd)).await.ok() },
            async { client.get_skills(Some(cwd)).await.ok() },
            async { client.get_plugins(Some(cwd)).await.ok() },
            async { client.get_network_proxy().await.ok() },
        );
        SettingsSnapshot { enabled_models, auth, oauth, mcp, subagent_settings, subagents, skills, plugins, proxy }
    }

    fn apply_settings_snapshot(&mut self, snap: SettingsSnapshot) {
        if let Some(val) = snap.enabled_models { self.apply_enabled_models_response(&val); }
        if let Some(val) = snap.auth { self.apply_auth_providers_response(&val); }
        if let Some(val) = snap.oauth { self.apply_oauth_providers_response(&val); }
        if let Some(val) = snap.mcp { self.apply_mcp_response(&val); }
        if let Some(val) = snap.subagent_settings {
            if let Some(en) = val.get("enabled").and_then(Value::as_bool) { self.subagent_built_in_enabled = en; }
            if let Some(mc) = val.get("maxConcurrent").and_then(Value::as_u64) { self.subagent_max_concurrent = mc as usize; }
        }
        if let Some(val) = snap.subagents { self.apply_subagents_response(&val); }
        if let Some(val) = snap.skills { self.apply_skills_response(&val); }
        if let Some(val) = snap.plugins {
            self.apply_plugins_response(&val);
        } else if self.plugins.is_empty() {
            let cwd_str = self.active_cwd.to_string_lossy().into_owned();
            self.plugins = crate::client::local_store::read_plugins_local(Some(&cwd_str));
        }
        self.settings_loading = false;
        if let Some(val) = snap.proxy { self.apply_network_proxy_response(&val); }
    }

    pub fn refresh_from_sidecar(&mut self, cx: &mut Context<Self>) {
        self.sidecar_reconnect_epoch = self.sidecar_reconnect_epoch.wrapping_add(1);
        if self.core_mode == "auto" && self._sidecar.as_mut().map(|sc| !sc.is_alive()).unwrap_or(true) {
            let port: u16 = std::env::var("PI_SIDECAR_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(38471);
            if let Some(sc) = SidecarProcess::spawn_if_available(port, self.client.token.clone(), self.client.instance_id.clone()) {
                let base_url = sc.base_url();
                self.client = PiDaemonClient::new(base_url.clone(), &sc.token, &sc.instance_id);
                self.core_url = base_url;
                self._sidecar = Some(sc);
                self.controller.stop_sse();
                self.running_events_subscribed = false;
            }
        }

        let req_epoch = self.sidecar_reconnect_epoch;
        let (client, cwd_str, active_sid, entity) = (
            self.client.clone(),
            self.active_cwd.to_string_lossy().into_owned(),
            self.active_session_id.clone(),
            cx.entity().clone(),
        );
        cx.spawn(async move |_, cx| {
            let mut health_ok = client.health().await.is_ok();
            for _ in 0..4 {
                if health_ok { break; }
                smol::Timer::after(std::time::Duration::from_millis(350)).await;
                health_ok = client.health().await.is_ok();
            }
            if !health_ok {
                let _ = entity.update(cx, |this, cx| {
                    if std::mem::replace(&mut this.sidecar_connected, false) {
                        this.controller.stop_sse();
                        this.running_events_subscribed = false;
                        cx.notify();
                    }
                });
                return;
            }

            let (
                (sessions_val, running_val, models_val, models_config_val, artifacts_settings_val, auto_title_settings_val),
                (tasks_val, sched_val, artifacts_val, worktrees_val, agent_state_val, settings_snap),
            ) = futures::join!(
                async {
                    futures::join!(
                        async { client.list_sessions(false).await.ok() },
                        async { client.get_json_path("/api/agent/running").await.ok() },
                        async { client.get_models(Some(&cwd_str)).await.ok() },
                        async { client.get_models_config().await.ok() },
                        async { client.get_artifacts_settings().await.ok() },
                        async { client.get_session_title_settings().await.ok() },
                    )
                },
                async {
                    futures::join!(
                        async { client.get_agent_tasks().await.ok() },
                        async { client.get_scheduled_tasks().await.ok() },
                        async { client.get_artifacts(None).await.ok() },
                        async { client.list_worktrees(&cwd_str).await.ok() },
                        async {
                            match active_sid.as_deref() {
                                Some(sid) => client.get_agent_state(sid).await.ok(),
                                None => None,
                            }
                        },
                        Self::fetch_settings_snapshot(&client, &cwd_str),
                    )
                }
            );

            let _ = entity.update(cx, |this, cx| {
                if this.sidecar_reconnect_epoch != req_epoch {
                    return;
                }
                this.sidecar_connected = true;
                this.last_sidecar_refresh = std::time::Instant::now();
                this.subscribe_running_events(cx);
                let apply_ids = |this: &mut Self, val: &Value| {
                    if let Some(ids) = val.get("runningSessionIds").and_then(Value::as_array) {
                        this.apply_running_ids(ids.iter().filter_map(Value::as_str).map(String::from).collect());
                    }
                };
                if let Some(val) = sessions_val {
                    if let Some(arr) = val.get("sessions").and_then(Value::as_array) {
                        this.sessions = arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
                        this.sync_archived_flags();
                        this.cleanup_expired_temp_chats(cx);
                    }
                    apply_ids(this, &val);
                }
                if let Some(val) = running_val { apply_ids(this, &val); }
                if let Some(val) = models_val { this.apply_models_response(&val); }
                this.apply_settings_snapshot(settings_snap);
                if let Some(val) = models_config_val {
                    this.apply_models_config_response(&val);
                    this.enrich_thinking_levels_from_config();
                }
                this.ensure_selected_model_visible(cx);
                if let Some(en) = artifacts_settings_val.and_then(|v| v.get("enabled").and_then(Value::as_bool)) {
                    this.artifacts_prompt_enabled = en;
                }
                if let Some(en) = auto_title_settings_val.and_then(|v| v.get("enabled").and_then(Value::as_bool)) {
                    this.auto_title_enabled = en;
                }
                this.apply_tasks_response(tasks_val.as_ref().unwrap_or(&json!({ "tasks": [] })));
                if let Some(val) = sched_val { this.apply_scheduled_tasks_response(&val); }
                if let Some(val) = artifacts_val { this.apply_artifacts_response(&val); }
                if this.active_session_id == active_sid {
                    if let Some(arr) = worktrees_val.as_ref().and_then(|v| v.get("worktrees")).and_then(Value::as_array) {
                        this.worktrees = arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
                    }
                    if let Some(val) = agent_state_val {
                        let prev_selected = this.selected_model.clone();
                        let prev_thinking = this.thinking_level;
                        this.apply_agent_state_response(&val);
                        if let Some(ref sel) = prev_selected {
                            if this.selected_model.as_ref().map(|m| (&m.provider, &m.id)) != Some((&sel.provider, &sel.id)) {
                                // Keep our resolved preferred model instead of letting cold sidecar fallback clobber it
                                this.selected_model = Some(sel.clone());
                                this.thinking_level = prev_thinking;
                                this.clamp_thinking_level_to_model();
                            }
                        }
                        if !this.is_agent_running && this.pending_preferred_model.is_none() {
                            let sidecar_model = val.get("state").and_then(|s| s.get("model")).or_else(|| val.get("model")).and_then(|m| {
                                Some((m.get("provider").and_then(Value::as_str)?.to_string(), m.get("id").and_then(Value::as_str)?.to_string()))
                            });
                            let sidecar_tl = val.get("state").and_then(|s| s.get("thinkingLevel")).and_then(Value::as_str).and_then(parse_thinking_level_str);
                            let differs = match (&sidecar_model, &this.selected_model) {
                                (Some((sp, sm)), Some(sel)) => sp != &sel.provider || sm != &sel.id || sidecar_tl != Some(this.thinking_level),
                                (None, Some(_)) => true,
                                _ => false,
                            };
                            if differs {
                                if let (Some(sid), Some(sel)) = (this.active_session_id.clone(), this.selected_model.clone()) {
                                    this.spawn_model_thinking_sync(sid, sel.provider, sel.id, cx);
                                }
                            }
                        }
                    }
                }
                this.initial_sidecar_sync_done = true;
                this.sync_stats_context_window();
                this.sync_tool_subagent_runs_from_messages();
                if let Some(sid) = this.active_session_id.clone() {
                    if this.messages.is_empty() {
                        this.select_session(sid, cx);
                    } else if this.controller.sse_task.is_none() {
                        this.connect_session_sse(sid, cx);
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn refresh_tasks_from_sidecar(&mut self, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            self.apply_tasks_response(&json!({ "tasks": [] }));
            cx.notify();
            return;
        }
        let client = self.client.clone();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let tasks_val = client.get_agent_tasks().await.ok();
            let _ = entity.update(cx, |this, cx| {
                if let Some(val) = tasks_val {
                    this.apply_tasks_response(&val);
                } else {
                    this.apply_tasks_response(&json!({ "tasks": [] }));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sync_active_agent_state(&mut self, session_id: String, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            return;
        }
        let client = self.client.clone();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_agent_state(&session_id).await {
                let _ = entity.update(cx, |this, cx| {
                    if this.active_session_id.as_deref() == Some(session_id.as_str()) {
                        this.apply_agent_state_response(&val);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn sanitize_thinking_levels(
        levels: &mut Vec<String>,
        map: &std::collections::HashMap<String, String>,
        nulled: &std::collections::HashSet<String>,
    ) {
        let filtered: Vec<String> = levels
            .iter()
            .filter(|l| !nulled.contains(l.as_str()))
            .cloned()
            .collect();
        let canonical_self_targets: std::collections::HashSet<String> = filtered
            .iter()
            .filter_map(|l| {
                let lower = l.to_lowercase();
                let target = map
                    .get(l.as_str())
                    .map(|v| v.to_lowercase())
                    .unwrap_or_else(|| lower.clone());
                if lower == target {
                    Some(target)
                } else {
                    None
                }
            })
            .collect();
        let mut seen_targets = std::collections::HashSet::new();
        let mut deduped = Vec::with_capacity(filtered.len());
        for l in filtered {
            let lower = l.to_lowercase();
            let target = map
                .get(l.as_str())
                .map(|v| v.to_lowercase())
                .unwrap_or_else(|| lower.clone());
            if lower != target && canonical_self_targets.contains(&target) {
                continue;
            }
            if seen_targets.insert(target) {
                deduped.push(l);
            }
        }
        *levels = deduped;
    }

    pub fn visible_picker_models(&self) -> Vec<ModelInfo> {
        let hidden: std::collections::HashSet<&str> = self
            .agy_link_state
            .as_ref()
            .map(|s| s.settings.hidden_models.iter().map(|id| id.trim()).collect())
            .unwrap_or_default();
        let selected: Vec<&str> = self
            .agy_link_state
            .as_ref()
            .map(|s| {
                s.settings
                    .selected_models
                    .iter()
                    .map(|id| id.trim())
                    .filter(|id| !id.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        self.models
            .iter()
            .filter(|m| {
                if self.disabled_providers.contains(&m.provider) {
                    return false;
                }
                if self
                    .deleted_model_refs
                    .contains(&(m.provider.clone(), m.id.clone()))
                {
                    return false;
                }
                if m.enabled == Some(false) {
                    return false;
                }
                if m.provider == "agy-link" {
                    if hidden.contains(m.id.as_str()) {
                        return false;
                    }
                    if !selected.is_empty() && !selected.iter().any(|s| *s == m.id.as_str()) {
                        return false;
                    }
                }
                if !self.enabled_models_overview.all_enabled {
                    if let Some(ep) = self
                        .enabled_models_overview
                        .providers
                        .iter()
                        .find(|p| p.id == m.provider)
                    {
                        if let Some(em) = ep.models.iter().find(|em| em.id == m.id) {
                            if !em.enabled {
                                return false;
                            }
                        }
                    }
                }
                if let Some(cfg_prov) = self
                    .configured_providers
                    .iter()
                    .find(|p| p.id == m.provider)
                {
                    return cfg_prov.models.iter().any(|cm| cm.id == m.id);
                }
                true
            })
            .cloned()
            .collect()
    }

    fn is_model_explicitly_blocked(&self, provider: &str, model_id: &str) -> bool {
        if self.disabled_providers.contains(provider)
            || self
                .deleted_model_refs
                .contains(&(provider.to_string(), model_id.to_string()))
        {
            return true;
        }
        if !self.enabled_models_overview.all_enabled {
            if let Some(ep) = self
                .enabled_models_overview
                .providers
                .iter()
                .find(|p| p.id == provider)
            {
                if let Some(em) = ep.models.iter().find(|em| em.id == model_id) {
                    if !em.enabled {
                        return true;
                    }
                }
            }
        }
        self.models
            .iter()
            .find(|m| m.provider == provider && m.id == model_id)
            .is_some_and(|m| m.enabled == Some(false))
    }

    pub(crate) fn apply_preferred_model_or_defer(&mut self, candidates: &[(String, String)]) -> bool {
        let visible = self.visible_picker_models();
        let (selected, pending) = select_or_defer_preferred_model(&visible, candidates, |p, id| {
            self.is_model_explicitly_blocked(p, id)
        });
        if let Some(found) = selected {
            self.selected_model = Some(found);
            self.pending_preferred_model = None;
            self.clamp_thinking_level_to_model();
            self.sync_stats_context_window();
            return true;
        }
        if let Some(pref) = pending {
            self.pending_preferred_model = Some(pref);
        }
        false
    }

    pub(crate) fn try_resolve_pending_preferred_model(&mut self) -> bool {
        if self.has_user_selected_model {
            self.pending_preferred_model = None;
            return false;
        }
        let Some((p, id)) = self.pending_preferred_model.clone() else {
            return false;
        };
        if self.is_model_explicitly_blocked(&p, &id) {
            self.pending_preferred_model = None;
            return false;
        }
        if let Some(found) = self
            .visible_picker_models()
            .into_iter()
            .find(|m| m.provider == p && m.id == id)
        {
            self.selected_model = Some(found);
            self.pending_preferred_model = None;
            if !self.has_user_selected_thinking {
                let chat_prefs = crate::app_settings::load_app_settings().chat;
                let (resolved_tl, is_auth) = resolve_thinking_for_session(
                    &chat_prefs,
                    self.active_session_id.as_deref(),
                    Some((p.as_str(), id.as_str())),
                    None,
                    None,
                );
                if is_auth {
                    self.thinking_level = resolved_tl;
                }
            }
            self.clamp_thinking_level_to_model();
            self.sync_stats_context_window();
            return true;
        }
        false
    }

    /// Ensures `selected_model` always points to a model currently present in
    /// `visible_picker_models()`. If the previously selected model was deleted or
    /// disabled, falls back to the first visible model and syncs the active session.
    pub fn ensure_selected_model_visible(&mut self, cx: &mut Context<Self>) {
        let _ = self.try_resolve_pending_preferred_model();
        let visible = self.visible_picker_models();
        let still_visible = self.selected_model.as_ref().is_some_and(|sel| {
            visible
                .iter()
                .any(|m| m.provider == sel.provider && m.id == sel.id)
        });
        if still_visible {
            return;
        }
        if self.pending_preferred_model.is_some() {
            self.selected_model = None;
            return;
        }
        self.selected_model = visible.into_iter().next();
        self.clamp_thinking_level_to_model();
        if self.initial_sidecar_sync_done {
            if let (Some(sid), Some(next_model)) = (self.active_session_id.clone(), self.selected_model.clone()) {
                self.spawn_model_thinking_sync(sid, next_model.provider, next_model.id, cx);
            }
        }
    }

    fn apply_models_response(&mut self, val: &Value) {
        if let Some(items) = val.get("modelList").and_then(Value::as_array).or_else(|| val.get("models").and_then(Value::as_array)) {
            let levels_obj = val.get("thinkingLevels").and_then(Value::as_object);
            let maps_obj = val.get("thinkingLevelMaps").and_then(Value::as_object);
            let mut parsed: Vec<ModelInfo> = items
                .iter()
                .filter_map(|v| serde_json::from_value::<ModelInfo>(v.clone()).ok())
                .filter(|m| !self.deleted_model_refs.contains(&(m.provider.clone(), m.id.clone())))
                .collect();
            for m in &mut parsed {
                let key = format!("{}:{}", m.provider, m.id);
                if let Some(lvls) = levels_obj.and_then(|o| o.get(&key)).and_then(Value::as_array) {
                    m.thinking_levels = lvls.iter().filter_map(Value::as_str).map(String::from).collect();
                }
                let mut nulled = std::collections::HashSet::new();
                if let Some(map_obj) = maps_obj.and_then(|o| o.get(&key)).and_then(Value::as_object) {
                    for (k, v) in map_obj {
                        if v.is_null() { nulled.insert(k.clone()); }
                        else if let Some(lbl) = v.as_str() { m.thinking_level_map.insert(k.clone(), lbl.to_string()); }
                    }
                }
                Self::sanitize_thinking_levels(&mut m.thinking_levels, &m.thinking_level_map, &nulled);
                if self.disabled_providers.contains(&m.provider) {
                    m.enabled = Some(false);
                }
            }
            self.models = parsed;
            self.enrich_thinking_levels_from_config();
            if let Some(sel) = self.selected_model.clone() {
                if !self.models.iter().any(|m| m.provider == sel.provider && m.id == sel.id) {
                    if !self.is_model_explicitly_blocked(&sel.provider, &sel.id) && self.pending_preferred_model.is_none() {
                        self.pending_preferred_model = Some((sel.provider, sel.id));
                    }
                    self.selected_model = None;
                }
            }
        }
        if let Some(cur) = self.selected_model.clone() {
            if let Some(refreshed) = self.models.iter().find(|m| m.provider == cur.provider && m.id == cur.id).cloned() {
                self.selected_model = Some(refreshed);
            }
        }
        if !self.has_user_selected_model && !self.try_resolve_pending_preferred_model() && self.selected_model.is_none() && self.pending_preferred_model.is_none() {
            let chat_prefs = crate::app_settings::load_app_settings().chat;
            let cwd_key = self.active_cwd.to_string_lossy().into_owned();
            let mut candidates: Vec<(String, String)> = Vec::new();
            if let Some(pair) = chat_prefs.workspace_models.get(&cwd_key) {
                candidates.push(pair.clone());
            }
            if let (Some(lp), Some(lm)) = (
                chat_prefs.last_selected_provider.as_deref(),
                chat_prefs.last_selected_model_id.as_deref(),
            ) {
                candidates.push((lp.to_string(), lm.to_string()));
            }
            if let Some(def) = val.get("defaultModel") {
                if let (Some(p), Some(id)) = (def.get("provider").and_then(Value::as_str), def.get("modelId").and_then(Value::as_str)) {
                    candidates.push((p.to_string(), id.to_string()));
                }
            }
            let _ = self.apply_preferred_model_or_defer(&candidates);
        }
        if let Some(def) = val.get("defaultModel") {
            if let (Some(p), Some(id)) = (def.get("provider").and_then(Value::as_str), def.get("modelId").and_then(Value::as_str)) {
                if let Some(idx) = self.selected_model.as_ref().and_then(|cur| self.models.iter().position(|m| m.provider == cur.provider && m.id == cur.id)) {
                    self.selected_model = Some(self.models[idx].clone());
                } else if self.pending_preferred_model.is_none() {
                    if let Some(found) = self.visible_picker_models().into_iter().find(|m| m.provider == p && m.id == id) {
                        self.selected_model = Some(found);
                    }
                }
            }
        }
        if self.selected_model.is_none() && self.pending_preferred_model.is_none() {
            self.selected_model = self.visible_picker_models().into_iter().next().or_else(|| self.models.first().cloned());
        }
        if !self.has_user_selected_thinking {
            let chat_prefs = crate::app_settings::load_app_settings().chat;
            let target_pair = self.active_model_pair();
            let has_saved = self
                .active_session_id
                .as_deref()
                .and_then(|sid| chat_prefs.session_thinking_levels.get(sid))
                .or_else(|| {
                    target_pair
                        .as_ref()
                        .and_then(|(p, id)| chat_prefs.model_thinking_levels.get(&format!("{p}:{id}")))
                })
                .or(chat_prefs.last_thinking_level.as_ref())
                .is_some();
            if !has_saved {
                if let Some(parsed_tl) = val.get("defaultThinkingLevel").and_then(Value::as_str).and_then(parse_thinking_level_str) {
                    self.thinking_level = parsed_tl;
                }
            }
        }
        self.clamp_thinking_level_to_model();
        self.sync_stats_context_window();
    }

    /// pi only advertises the levels of models in its own capability catalog, so a
    /// custom provider configured with `reasoning: true` (or a `thinkingLevelMap`)
    /// still reports just `["off"]`. Fill those in from the model's own
    /// configuration so the composer shows the strengths the user set up.
    pub fn enrich_thinking_levels_from_config(&mut self) {
        if self.configured_providers.is_empty() {
            return;
        }
        let mut changed = false;
        for model in &mut self.models {
            let declared = self
                .configured_providers
                .iter()
                .find(|p| p.id == model.provider)
                .and_then(|p| p.models.iter().find(|m| m.id == model.id));
            let Some(declared) = declared else { continue };
            if model.max_input_tokens != declared.max_input_tokens {
                model.max_input_tokens = declared.max_input_tokens;
                changed = true;
            }
            // Hide only when the model is explicitly declared non-reasoning; a
            // missing flag (deepseek's entries) keeps the ladder visible.
            let wants_reasoning = should_offer_thinking_ladder(declared);
            if !wants_reasoning {
                continue;
            }
            let only_off = model.thinking_levels.is_empty()
                || (model.thinking_levels.len() == 1 && model.thinking_levels[0] == "off");
            if !only_off {
                continue;
            }
            let mut levels: Vec<String> = vec!["off".to_string()];
            for level in ["minimal", "low", "medium", "high", "xhigh"] {
                if let Some(mapped) = declared.thinking_level_map.get(level) {
                    if mapped.is_null() {
                        continue;
                    }
                    levels.push(level.to_string());
                    if let Some(label) = mapped.as_str() {
                        if !label.is_empty() {
                            model
                                .thinking_level_map
                                .insert(level.to_string(), label.to_string());
                        }
                    }
                } else if declared.thinking_level_map.is_empty() {
                    levels.push(level.to_string());
                }
            }
            if levels.len() > 1 {
                model.thinking_levels = levels;
                changed = true;
            }
        }
        if changed {
            if let Some(sel) = &self.selected_model {
                if let Some(fresh) = self
                    .models
                    .iter()
                    .find(|m| m.provider == sel.provider && m.id == sel.id)
                {
                    self.selected_model = Some(fresh.clone());
                }
            }
            if !self.has_user_selected_thinking {
                let chat_prefs = crate::app_settings::load_app_settings().chat;
                let target_pair = self.active_model_pair();
                let (resolved_tl, is_auth) = resolve_thinking_for_session(
                    &chat_prefs,
                    self.active_session_id.as_deref(),
                    target_pair.as_ref().map(|(p, id)| (p.as_str(), id.as_str())),
                    None,
                    None,
                );
                if is_auth {
                    self.thinking_level = resolved_tl;
                }
            }
            self.clamp_thinking_level_to_model();
        }
    }

    pub fn clamp_thinking_level_to_model(&mut self) {
        let Some(model) = self.selected_model.as_ref() else {
            // Preserve the user's saved/desired thinking level while waiting for models to load.
            return;
        };
        if (!model.reasoning && model.thinking_level_map.is_empty())
            || model.thinking_levels.is_empty()
        {
            self.thinking_level = ThinkingLevel::Off;
            return;
        }
        let supported = model.thinking_levels.clone();
        let cur = self.thinking_level;
        // Check if current level is supported (accounting for "max" == "xhigh")
        let is_supported = supported
            .iter()
            .any(|s| parse_thinking_level_str(s) == Some(cur));
        if !is_supported {
            // Pick the model's preferred reasoning level (medium, or first non-off), fallback to off
            let preferred = supported
                .iter()
                .filter(|s| s.as_str() != "off")
                .find_map(|s| {
                    let lvl = parse_thinking_level_str(s)?;
                    if lvl == ThinkingLevel::Medium {
                        Some(lvl)
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    supported
                        .iter()
                        .filter(|s| s.as_str() != "off")
                        .find_map(|s| parse_thinking_level_str(s))
                })
                .or_else(|| supported.first().and_then(|s| parse_thinking_level_str(s)))
                .unwrap_or(ThinkingLevel::Off);
            self.thinking_level = preferred;
        }
    }

    pub fn apply_scheduled_tasks_response(&mut self, val: &Value) {
        if let Some(arr) = val.get("tasks").and_then(Value::as_array) {
            self.scheduled_tasks = arr
                .iter()
                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                .collect();
            self.scheduled_running_ids = self
                .scheduled_tasks
                .iter()
                .filter(|t| {
                    t.last_run
                        .as_ref()
                        .is_some_and(|r| r.status == "running")
                })
                .map(|t| t.id.clone())
                .collect();
        }
        if let Some(sched) = val.get("scheduler") {
            let owner = sched.get("owner").and_then(Value::as_bool).unwrap_or(true);
            let info = sched.get("ownerInfo");
            self.scheduler_owner = SchedulerOwnerStatus {
                owner,
                pid: info.and_then(|i| i.get("pid")).and_then(Value::as_u64),
                heartbeat_at: info
                    .and_then(|i| i.get("heartbeatAt"))
                    .and_then(Value::as_str)
                    .map(String::from),
                started_at: info
                    .and_then(|i| i.get("startedAt"))
                    .and_then(Value::as_str)
                    .map(String::from),
                alive: info.and_then(|i| i.get("alive")).and_then(Value::as_bool).unwrap_or(true),
                fresh: info.and_then(|i| i.get("fresh")).and_then(Value::as_bool).unwrap_or(true),
            };
        }
    }

    pub fn refresh_scheduled_tasks(&mut self, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            self.scheduled_tasks = crate::client::local_store::load_scheduled_tasks_local();
            cx.notify();
            return;
        }
        let client = self.client.clone();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_scheduled_tasks().await {
                let _ = entity.update(cx, |this, cx| {
                    this.apply_scheduled_tasks_response(&val);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn apply_enabled_models_response(&mut self, val: &Value) {
        let mut providers = Vec::new();
        if let Some(arr) = val.get("providers").and_then(Value::as_array) {
            for p in arr {
                let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let name = p.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
                let kind = p.get("kind").and_then(Value::as_str).unwrap_or("builtin").to_string();
                let prov_disabled = self.disabled_providers.contains(&id);
                let mut enabled_count = if prov_disabled {
                    0
                } else {
                    p.get("enabledCount").and_then(Value::as_u64).unwrap_or(0) as usize
                };
                let models = p.get("models").and_then(Value::as_array).map(|m_arr| {
                    m_arr.iter().map(|m| {
                        let mid = m.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                        let enabled = !prov_disabled && m.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                        let cw = m.get("contextWindow").and_then(Value::as_u64);
                        if let Some(ex) = self.models.iter_mut().find(|x| x.provider == id && x.id == mid) {
                            if ex.context_window.is_none() { ex.context_window = cw; }
                            ex.enabled = Some(enabled);
                        }
                        EnabledModelItem {
                            name: m.get("name").and_then(Value::as_str).unwrap_or(&mid).to_string(),
                            model_ref: m.get("ref").and_then(Value::as_str).map(String::from).unwrap_or_else(|| format!("{id}/{mid}")),
                            id: mid,
                            enabled,
                            context_window: cw,
                        }
                    }).collect::<Vec<_>>()
                }).unwrap_or_default();
                if prov_disabled {
                    enabled_count = 0;
                    for ex in &mut self.models {
                        if ex.provider == id {
                            ex.enabled = Some(false);
                        }
                    }
                }
                providers.push(EnabledProviderGroup { id, name, kind, enabled_count, models });
            }
        }
        self.enabled_models_overview = EnabledModelsOverview {
            all_enabled: val.get("allEnabled").and_then(Value::as_bool).unwrap_or(true),
            enabled_total: val.get("enabledTotal").and_then(Value::as_u64).unwrap_or(0) as usize,
            available_total: val.get("availableTotal").and_then(Value::as_u64).unwrap_or(0) as usize,
            scope: val.get("scope").and_then(Value::as_str).unwrap_or("global").to_string(),
            settings_path: val.get("settingsPath").and_then(Value::as_str).unwrap_or("~/.pi/agent/settings.json").to_string(),
            editable: val.get("editable").and_then(Value::as_bool).unwrap_or(true),
            providers,
        };
        let _ = self.try_resolve_pending_preferred_model();
    }

    fn apply_auth_providers_response(&mut self, val: &Value) {
        if let Some(arr) = val.get("providers").and_then(Value::as_array) {
            for p in arr {
                let Some(id) = p.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue; };
                let name = p.get("name").or_else(|| p.get("displayName")).and_then(Value::as_str).unwrap_or(id);
                let configured = p.get("hasKey").or_else(|| p.get("configured")).or_else(|| p.get("loggedIn")).and_then(Value::as_bool).unwrap_or(false);
                merge_auth_provider(&mut self.auth_providers, id, name, configured, true);
            }
        }
    }

    fn apply_oauth_providers_response(&mut self, val: &Value) {
        if let Some(arr) = val.get("oauthProviders").or_else(|| val.get("providers")).and_then(Value::as_array) {
            for p in arr {
                let Some(id) = p.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue; };
                let name = p.get("name").and_then(Value::as_str).unwrap_or(id);
                let logged_in = p.get("loggedIn").and_then(Value::as_bool).unwrap_or(false);
                merge_auth_provider(&mut self.oauth_providers, id, name, logged_in, false);
            }
        }
        if let Some(arr) = val.get("apiKeyProviders").and_then(Value::as_array) {
            for p in arr {
                let Some(id) = p.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue; };
                let name = p.get("displayName").or_else(|| p.get("name")).and_then(Value::as_str).unwrap_or(id);
                let configured = p.get("configured").and_then(Value::as_bool).unwrap_or(false);
                merge_auth_provider(&mut self.auth_providers, id, name, configured, true);
            }
        }
        if let Some(names) = val.get("providerNames").and_then(Value::as_object) {
            for (id, name) in names {
                if let Some(name) = name.as_str() {
                    for list in [&mut self.auth_providers, &mut self.oauth_providers] {
                        if let Some(ex) = list.iter_mut().find(|(i, _, _)| i == id) {
                            if ex.1 == *id { ex.1 = name.to_string(); }
                        }
                    }
                }
            }
        }
    }

    pub fn apply_artifacts_response(&mut self, val: &Value) {
        let Some(arr) = val.get("artifacts").and_then(Value::as_array) else { return; };
        let mut parsed: Vec<ArtifactRecord> = arr.iter().filter_map(|v| {
            let path_opt = v.get("path").or_else(|| v.get("displayPath")).and_then(Value::as_str);
            let id = v.get("identifier").and_then(Value::as_str).or(path_opt).filter(|s| !s.is_empty())?.to_string();
            let ext = path_opt.and_then(|p| p.rsplit('.').next()).unwrap_or("");
            let kind = match ext.to_lowercase().as_str() {
                "html" | "htm" => ArtifactKind::Html,
                "svg" => ArtifactKind::Svg,
                "tsx" | "jsx" => ArtifactKind::React,
                "md" | "markdown" => ArtifactKind::Markdown,
                "mermaid" => ArtifactKind::Mermaid,
                _ => ArtifactKind::Code,
            };
            Some(ArtifactRecord {
                title: v.get("title").or_else(|| v.get("displayPath")).and_then(Value::as_str).unwrap_or(&id).to_string(),
                identifier: id,
                kind,
                language: Some(ext.to_string()),
                file_path: path_opt.map(String::from),
                content: v.get("content").and_then(Value::as_str).unwrap_or("").to_string(),
                previous_content: None,
                version: v.get("versionCount").and_then(Value::as_u64).unwrap_or(1) as usize,
                session_id: v.get("sessionId").and_then(Value::as_str).map(String::from),
                updated_at: v.get("updated").and_then(Value::as_str).map(String::from),
                favorite: v.get("favorite").and_then(Value::as_bool).unwrap_or(false),
            })
        }).collect();
        for art in &mut parsed {
            if let Some(prev) = self.artifacts.iter().find(|a| a.identifier == art.identifier) {
                if art.content.is_empty() && !prev.content.is_empty() { art.content = prev.content.clone(); }
                if art.previous_content.is_none() && prev.previous_content.is_some() { art.previous_content = prev.previous_content.clone(); }
            }
        }
        if !parsed.is_empty() { self.artifacts = parsed; }
    }

    pub fn refresh_artifacts_from_sidecar(&mut self, cx: &mut Context<Self>) {
        if !self.sidecar_connected { return; }
        let (client, entity) = (self.client.clone(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_artifacts(None).await {
                let _ = entity.update(cx, |this, cx| { this.apply_artifacts_response(&val); cx.notify(); });
            }
        }).detach();
    }

    pub fn apply_models_config_response(&mut self, val: &Value) {
        let root = val.get("config").unwrap_or(val);
        self.configured_providers_raw = root.clone();
        let local_cfg = crate::client::local_store::read_models_config_local();
        let mut out = Vec::new();
        if let Some(provs) = root.get("providers").and_then(Value::as_object) {
            for (pid, pval) in provs {
                let has_local_key = local_cfg.get("providers").and_then(Value::as_object)
                    .and_then(|m| m.get(pid)).and_then(|p| p.get("apiKey")).and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                let has_api_key = pval.get("apiKey").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
                    || has_local_key || crate::client::resolve_provider_key(pval, pid).is_some();
                let models = pval.get("models").and_then(Value::as_array).map(|arr| {
                    arr.iter().filter_map(|m| {
                        let id = m.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?.to_string();
                        Some(ConfiguredModelInfo {
                            id,
                            name: m.get("name").and_then(Value::as_str).map(String::from),
                            context_window: m.get("contextWindow").and_then(Value::as_u64),
                            max_input_tokens: m.get("maxInput").and_then(Value::as_u64),
                            max_tokens: m.get("maxTokens").and_then(Value::as_u64),
                            input: m.get("input").and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                                .unwrap_or_else(|| vec!["text".to_string()]),
                            reasoning_declared: m.get("reasoning").is_some(),
                            reasoning: m.get("reasoning").and_then(Value::as_bool).unwrap_or(false),
                            thinking_level_map: m.get("thinkingLevelMap").and_then(Value::as_object)
                                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                                .unwrap_or_default(),
                        })
                    }).collect()
                }).unwrap_or_default();
                out.push(ConfiguredProviderInfo {
                    id: pid.clone(),
                    display_name: pval.get("name").and_then(Value::as_str).map(String::from),
                    base_url: pval.get("baseUrl").and_then(Value::as_str).map(String::from),
                    api: pval.get("api").and_then(Value::as_str).map(String::from),
                    has_api_key,
                    supports_developer_role: pval.get("compat").and_then(|c| c.get("supportsDeveloperRole")).and_then(Value::as_bool),
                    models,
                });
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        self.configured_providers = out;
    }

    pub fn begin_async_op(&mut self, key: impl Into<String>, cx: &mut Context<Self>) -> bool {
        let key = key.into();
        if self.pending_async_ops.insert(key) {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn end_async_op(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.pending_async_ops.remove(key) {
            cx.notify();
        }
    }

    pub fn is_async_op_pending(&self, key: &str) -> bool {
        self.pending_async_ops.contains(key)
    }

    fn clone_models_config(&self) -> Value {
        if self.configured_providers_raw.is_object() {
            self.configured_providers_raw.clone()
        } else {
            json!({ "providers": {} })
        }
    }

    fn configured_model_to_obj(
        base: Option<serde_json::Map<String, Value>>,
        model: ConfiguredModelInfo,
    ) -> serde_json::Map<String, Value> {
        let mut obj = base.unwrap_or_default();
        obj.insert("id".to_string(), json!(model.id));
        if let Some(name) = model.name.filter(|s| !s.trim().is_empty()) {
            obj.insert("name".to_string(), json!(name));
        } else {
            obj.remove("name");
        }
        for (key, opt) in [
            ("contextWindow", model.context_window),
            ("maxInput", model.max_input_tokens),
            ("maxTokens", model.max_tokens),
        ] {
            if let Some(v) = opt {
                obj.insert(key.to_string(), json!(v));
            } else {
                obj.remove(key);
            }
        }
        if !model.input.is_empty() {
            obj.insert("input".to_string(), json!(model.input));
        }
        obj.insert("reasoning".to_string(), json!(model.reasoning));
        obj
    }

    fn save_models_config_and_refresh(&mut self, config: Value, cx: &mut Context<Self>) {
        let _ = crate::client::local_store::save_models_config_local(&config);
        self.apply_models_config_response(&crate::client::local_store::read_models_config_local());
        if self.sidecar_connected {
            let client = self.client.clone();
            let entity = cx.entity().clone();
            cx.spawn(async move |_, cx| {
                let _ = client.put_models_config(config).await;
                let _ = entity.update(cx, |s, cx| s.refresh_from_sidecar(cx));
            })
            .detach();
        }
        cx.notify();
    }

    fn persist_disabled_providers(&self) {
        let next: Vec<String> = self.disabled_providers.iter().cloned().collect();
        crate::app_settings::update_app_settings(|s| s.chat.disabled_providers = next);
    }

    fn mutate_enabled_models(
        &mut self,
        op_key: String,
        enabled: bool,
        local_refs: Vec<String>,
        sidecar_payload: Value,
        apply_local: impl FnOnce(&mut Self) + 'static,
        on_success_cleanup: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.begin_async_op(op_key.clone(), cx) {
            return;
        }
        let prev_overview = self.enabled_models_overview.clone();
        let prev_models_enabled: Vec<((String, String), Option<bool>)> = self
            .models
            .iter()
            .map(|m| ((m.provider.clone(), m.id.clone()), m.enabled))
            .collect();
        let prev_disabled = self.disabled_providers.clone();

        if !self.sidecar_connected {
            let seed_all: Vec<String> = self
                .models
                .iter()
                .filter(|m| m.enabled.unwrap_or(true))
                .map(|m| format!("{}/{}", m.provider, m.id))
                .collect();
            let _ = crate::client::local_store::update_enabled_models_local(&json!({
                "action": "set",
                "models": local_refs,
                "enabled": enabled,
                "seedAll": seed_all,
            }));
            apply_local(self);
            self.persist_disabled_providers();
            on_success_cleanup(self);
            self.ensure_selected_model_visible(cx);
            self.end_async_op(&op_key, cx);
            let msg = crate::i18n::tr(self.locale, "toast.modelUpdated");
            self.show_success_toast(msg, cx);
            return;
        }

        // Apply optimistically so provider/model switches never flicker or snap back while RPC runs,
        // and bump the refresh epoch so stale in-flight snapshots cannot overwrite this edit.
        self.sidecar_reconnect_epoch = self.sidecar_reconnect_epoch.wrapping_add(1);
        apply_local(self);
        self.persist_disabled_providers();
        cx.notify();

        let client = self.client.clone();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let res = client.set_enabled_model(sidecar_payload).await;
            let _ = entity.update(cx, |s, cx| {
                s.end_async_op(&op_key, cx);
                match res {
                    Ok(res) => {
                        on_success_cleanup(s);
                        s.apply_enabled_models_response(&res);
                        if enabled {
                            s.refresh_available_models_async(cx);
                        }
                        s.ensure_selected_model_visible(cx);
                        let msg = crate::i18n::tr(s.locale, "toast.modelUpdated");
                        s.show_success_toast(msg, cx);
                    }
                    Err(e) => {
                        s.enabled_models_overview = prev_overview;
                        for m in &mut s.models {
                            if let Some((_, prev_en)) = prev_models_enabled.iter().find(|((p, id), _)| *p == m.provider && *id == m.id) {
                                m.enabled = *prev_en;
                            }
                        }
                        s.disabled_providers = prev_disabled;
                        s.persist_disabled_providers();
                        s.show_error_toast(e.to_string(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_provider_enabled(&mut self, provider_id: String, enabled: bool, cx: &mut Context<Self>) {
        let local_refs: Vec<String> = self.enabled_models_overview.providers.iter().filter(|p| p.id == provider_id)
            .flat_map(|p| p.models.iter().map(|m| m.model_ref.clone()))
            .chain(self.configured_providers.iter().filter(|p| p.id == provider_id).flat_map(|p| p.models.iter().map(|m| format!("{}/{}", p.id, m.id))))
            .collect();
        let (cwd, pid_local, pid_clean) = (self.active_cwd.to_string_lossy().into_owned(), provider_id.clone(), provider_id.clone());
        self.mutate_enabled_models(
            format!("provider:enable:{provider_id}"), enabled, local_refs,
            json!({ "op": "provider", "provider": provider_id, "enabled": enabled, "cwd": cwd }),
            move |s| {
                if enabled { s.disabled_providers.remove(&pid_local); } else { s.disabled_providers.insert(pid_local.clone()); }
                for prov in &mut s.enabled_models_overview.providers {
                    if prov.id == pid_local {
                        for m in &mut prov.models { m.enabled = enabled; }
                        prov.enabled_count = if enabled { prov.models.len() } else { 0 };
                    }
                }
                for m in &mut s.models { if m.provider == pid_local { m.enabled = Some(enabled); } }
            },
            move |s| { if enabled { s.deleted_model_refs.retain(|(p, _)| p != &pid_clean); } },
            cx,
        );
    }

    pub fn set_model_enabled(&mut self, model_ref: String, enabled: bool, cx: &mut Context<Self>) {
        let (cwd, ref_local, ref_clean) = (self.active_cwd.to_string_lossy().into_owned(), model_ref.clone(), model_ref.clone());
        self.mutate_enabled_models(
            format!("model:enable:{model_ref}"), enabled, vec![model_ref.clone()],
            json!({ "op": "models", "refs": [model_ref], "enabled": enabled, "cwd": cwd }),
            move |s| {
                if enabled {
                    if let Some((prov_id, _)) = ref_local.split_once('/') {
                        s.disabled_providers.remove(prov_id);
                    }
                }
                for prov in &mut s.enabled_models_overview.providers {
                    for m in &mut prov.models {
                        if m.model_ref == ref_local || format!("{}/{}", prov.id, m.id) == ref_local { m.enabled = enabled; }
                    }
                    prov.enabled_count = prov.models.iter().filter(|m| m.enabled).count();
                }
                for m in &mut s.models { if format!("{}/{}", m.provider, m.id) == ref_local { m.enabled = Some(enabled); } }
                if !enabled {
                    if let Some((prov_id, _)) = ref_local.split_once('/') {
                        let any_visible_enabled = if let Some(cfg) = s.configured_providers.iter().find(|p| p.id == prov_id) {
                            cfg.models.iter().any(|cm| {
                                s.models
                                    .iter()
                                    .find(|m| m.provider == prov_id && m.id == cm.id)
                                    .and_then(|m| m.enabled)
                                    .unwrap_or(false)
                            })
                        } else {
                            s.enabled_models_overview
                                .providers
                                .iter()
                                .find(|p| p.id == prov_id)
                                .is_some_and(|p| p.enabled_count > 0)
                        };
                        if !any_visible_enabled {
                            s.disabled_providers.insert(prov_id.to_string());
                        }
                    }
                }
            },
            move |s| {
                if enabled { if let Some((p, id)) = ref_clean.split_once('/') { s.deleted_model_refs.remove(&(p.to_string(), id.to_string())); } }
            },
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_configured_provider(&mut self, provider_id: String, display_name: String, base_url: String, api: String, api_key: String, supports_developer_role: Option<bool>, cx: &mut Context<Self>) {
        let mut config = self.clone_models_config();
        if let Some(entry) = config.get_mut("providers").and_then(Value::as_object_mut).and_then(|p| p.get_mut(&provider_id)).and_then(Value::as_object_mut) {
            let (dn, bu, ap, ak) = (display_name.trim(), base_url.trim(), api.trim(), api_key.trim());
            if dn.is_empty() { entry.remove("name"); } else if dn != provider_id || entry.contains_key("name") { entry.insert("name".into(), json!(dn)); }
            if bu.is_empty() { entry.remove("baseUrl"); } else { entry.insert("baseUrl".into(), json!(bu)); }
            if !ap.is_empty() { entry.insert("api".into(), json!(ap)); }
            if ak.is_empty() { entry.remove("apiKey"); } else { entry.insert("apiKey".into(), json!(ak)); }
            if ap == "openai-completions" {
                if let Some(val) = supports_developer_role {
                    let compat = entry.entry("compat".to_string()).or_insert_with(|| json!({}));
                    if !compat.is_object() { *compat = json!({}); }
                    if let Some(obj) = compat.as_object_mut() { obj.insert("supportsDeveloperRole".into(), json!(val)); }
                }
            }
        }
        self.discover_error = None;
        self.save_models_config_and_refresh(config, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_configured_model(&mut self, provider_id: String, old_model_id: String, model: ConfiguredModelInfo, cx: &mut Context<Self>) {
        let mut config = self.clone_models_config();
        if let Some(arr) = config.get_mut("providers").and_then(|p| p.get_mut(&provider_id)).and_then(|p| p.get_mut("models")).and_then(Value::as_array_mut) {
            let existing = arr.iter().find(|m| m.get("id").and_then(Value::as_str) == Some(old_model_id.as_str())).and_then(Value::as_object).cloned();
            let val = Value::Object(Self::configured_model_to_obj(existing, model));
            if let Some(slot) = arr.iter_mut().find(|m| m.get("id").and_then(Value::as_str) == Some(old_model_id.as_str())) { *slot = val; } else { arr.push(val); }
        }
        self.save_models_config_and_refresh(config, cx);
    }

    async fn sync_deleted_model_config_to_sidecar(
        client: &PiDaemonClient,
        cwd_str: &str,
        disable_payload: Option<Value>,
        config: Value,
    ) {
        if let Some(payload) = disable_payload {
            let _ = client.set_enabled_model(payload).await;
        }
        let _ = client.put_models_config(config).await;
        let _ = client.set_enabled_model(json!({ "op": "prune", "cwd": cwd_str })).await;
        let _ = client.refresh_model_catalog().await;
    }

    pub fn delete_configured_provider(&mut self, provider_id: String, cx: &mut Context<Self>) {
        let del_key = format!("provider:{provider_id}");
        if !self.settings_deleting_keys.insert(del_key.clone()) { return; }
        cx.notify();
        let mut config = self.clone_models_config();
        if let Some(provs) = config.get_mut("providers").and_then(Value::as_object_mut) { provs.remove(&provider_id); }
        let disable_refs: Vec<String> = self.enabled_models_overview.providers.iter().filter(|p| p.id == provider_id)
            .flat_map(|p| p.models.iter().map(|m| m.model_ref.clone())).collect();
        let (sidecar_connected, client, cwd_str, entity) = (self.sidecar_connected, self.client.clone(), self.active_cwd.to_string_lossy().into_owned(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            smol::Timer::after(std::time::Duration::from_millis(250)).await;
            let _ = crate::client::local_store::save_models_config_local(&config);
            let _ = crate::client::local_store::delete_provider_auth_local(&provider_id);
            if !disable_refs.is_empty() {
                let _ = crate::client::local_store::update_enabled_models_local(&json!({ "action": "set", "models": disable_refs, "enabled": false }));
            }
            if sidecar_connected {
                let disable_payload = (!disable_refs.is_empty()).then(|| json!({ "op": "provider", "provider": provider_id, "enabled": false, "cwd": cwd_str }));
                Self::sync_deleted_model_config_to_sidecar(&client, &cwd_str, disable_payload, config).await;
            }
            let local_cfg = crate::client::local_store::read_models_config_local();
            let _ = entity.update(cx, |s, cx| {
                s.expanded_configured_providers.remove(&provider_id);
                if s.disabled_providers.remove(&provider_id) { s.persist_disabled_providers(); }
                s.settings_deleting_keys.remove(&del_key);
                if s.discover_error.as_ref().is_some_and(|(pid, _)| pid == &provider_id) { s.discover_error = None; }
                for m in &s.models { if m.provider == provider_id { s.deleted_model_refs.insert((provider_id.clone(), m.id.clone())); } }
                for prov in &mut s.enabled_models_overview.providers {
                    if prov.id == provider_id {
                        for m in &mut prov.models { s.deleted_model_refs.insert((provider_id.clone(), m.id.clone())); m.enabled = false; }
                        prov.enabled_count = 0;
                    }
                }
                s.models.retain(|m| m.provider != provider_id);
                s.apply_models_config_response(&local_cfg);
                s.ensure_selected_model_visible(cx);
                if sidecar_connected { s.refresh_from_sidecar(cx); } else { cx.notify(); }
            });
        }).detach();
    }

    pub fn delete_model_from_configured_provider(&mut self, provider_id: String, model_id: String, cx: &mut Context<Self>) {
        let del_key = format!("model:{provider_id}:{model_id}");
        if !self.settings_deleting_keys.insert(del_key.clone()) { return; }
        cx.notify();
        let mut config = self.clone_models_config();
        if let Some(arr) = config.get_mut("providers").and_then(|p| p.get_mut(&provider_id)).and_then(|p| p.get_mut("models")).and_then(Value::as_array_mut) {
            arr.retain(|m| m.get("id").and_then(Value::as_str) != Some(model_id.as_str()));
        }
        let _ = crate::client::local_store::save_models_config_local(&config);
        let model_ref = format!("{provider_id}/{model_id}");
        let _ = crate::client::local_store::update_enabled_models_local(&json!({ "action": "set", "models": [model_ref], "enabled": false }));
        if self.discover_error.as_ref().is_some_and(|(pid, _)| pid == &provider_id) { self.discover_error = None; }
        self.deleted_model_refs.insert((provider_id.clone(), model_id.clone()));
        self.models.retain(|m| !(m.provider == provider_id && m.id == model_id));
        for prov in &mut self.enabled_models_overview.providers {
            if prov.id == provider_id {
                prov.models.retain(|m| m.id != model_id);
                prov.enabled_count = prov.models.iter().filter(|m| m.enabled).count();
            }
        }
        self.apply_models_config_response(&crate::client::local_store::read_models_config_local());
        self.ensure_selected_model_visible(cx);
        let entity = cx.entity().clone();
        if self.sidecar_connected {
            let (client, cwd_str) = (self.client.clone(), self.active_cwd.to_string_lossy().into_owned());
            cx.spawn(async move |_, cx| {
                Self::sync_deleted_model_config_to_sidecar(
                    &client,
                    &cwd_str,
                    Some(json!({ "op": "models", "refs": [model_ref], "enabled": false, "cwd": cwd_str })),
                    config,
                ).await;
                let _ = entity.update(cx, |s, cx| { s.settings_deleting_keys.remove(&del_key); s.refresh_from_sidecar(cx); });
            }).detach();
        } else {
            cx.spawn(async move |_, cx| {
                smol::Timer::after(std::time::Duration::from_millis(250)).await;
                let _ = entity.update(cx, |s, cx| { s.settings_deleting_keys.remove(&del_key); cx.notify(); });
            }).detach();
        }
        cx.notify();
    }

    pub fn add_models_to_configured_provider(&mut self, provider_id: String, models: Vec<ConfiguredModelInfo>, cx: &mut Context<Self>) {
        if models.is_empty() { return; }
        let mut config = self.clone_models_config();
        if let Some(vec) = config.get_mut("providers").and_then(Value::as_object_mut)
            .and_then(|p| p.entry(provider_id.clone()).or_insert_with(|| json!({})).as_object_mut())
            .and_then(|po| po.entry("models").or_insert_with(|| json!([])).as_array_mut())
        {
            for model in models {
                let mid = model.id.clone();
                vec.retain(|m| m.get("id").and_then(Value::as_str) != Some(mid.as_str()));
                vec.push(Value::Object(Self::configured_model_to_obj(None, model)));
            }
        }
        self.expanded_configured_providers.insert(provider_id.clone());
        self.discover_error = None;
        if let Some(arr) = config.get("providers").and_then(|p| p.get(&provider_id)).and_then(|p| p.get("models")).and_then(Value::as_array) {
            for mid in arr.iter().filter_map(|m| m.get("id").and_then(Value::as_str)) {
                self.deleted_model_refs.remove(&(provider_id.clone(), mid.to_string()));
            }
        }
        self.save_models_config_and_refresh(config, cx);
    }

    pub fn add_model_to_configured_provider(&mut self, provider_id: String, model: ConfiguredModelInfo, cx: &mut Context<Self>) {
        self.add_models_to_configured_provider(provider_id, vec![model], cx);
    }

    pub fn discover_models_for_provider(&mut self, provider_id: String, cx: &mut Context<Self>) {
        if self.discovering_provider_id.is_some() { return; }
        let mut provider_raw = self.configured_providers_raw.get("providers").and_then(|p| p.get(&provider_id)).cloned().unwrap_or_else(|| json!({}));
        if let Some(preset) = crate::provider_catalog::find(&provider_id) {
            if provider_raw.get("baseUrl").and_then(Value::as_str).map_or(true, |v| v.trim().is_empty()) {
                provider_raw["baseUrl"] = json!(preset.base_url);
            }
            if provider_raw.get("api").and_then(Value::as_str).map_or(true, |v| v.trim().is_empty()) {
                provider_raw["api"] = json!(preset.api);
            }
        }
        self.discovering_provider_id = Some(provider_id.clone());
        self.discover_error = None;
        let (client, entity, pid_for_error) = (self.client.clone(), cx.entity().clone(), provider_id.clone());
        cx.spawn(async move |_, cx| {
            let has_base_url = provider_raw.get("baseUrl").and_then(Value::as_str).is_some_and(|u| !u.trim().is_empty());
            let discovered = if has_base_url {
                client.discover_models_from_provider(&provider_id, &provider_raw).await.map_err(|e| e.to_string())
            } else {
                Err("This provider has no Base URL - set one before probing".to_string())
            };
            let (mut failure, mut parsed_models) = (None, Vec::new());
            match discovered {
                Ok(payload) => {
                    if let Some(arr) = payload.get("models").and_then(Value::as_array) {
                        parsed_models = arr.iter().filter_map(|item| {
                            let id = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?.to_string();
                            Some(ConfiguredModelInfo {
                                id,
                                name: item.get("name").and_then(Value::as_str).map(String::from),
                                context_window: item.get("contextWindow").and_then(Value::as_u64),
                                max_input_tokens: item.get("maxInput").and_then(Value::as_u64),
                                max_tokens: item.get("maxTokens").and_then(Value::as_u64),
                                input: item.get("input").and_then(Value::as_array)
                                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                                    .unwrap_or_else(|| vec!["text".to_string()]),
                                reasoning: item.get("reasoning").and_then(Value::as_bool).unwrap_or(false),
                                reasoning_declared: true,
                                thinking_level_map: Default::default(),
                            })
                        }).collect();
                    }
                    if parsed_models.is_empty() { failure = Some("No models found for this provider".to_string()); }
                }
                Err(err) => failure = Some(err),
            }
            let _ = entity.update(cx, |s, cx| {
                s.discovering_provider_id = None;
                s.discover_error_seq = s.discover_error_seq.wrapping_add(1);
                let err_seq = s.discover_error_seq;
                s.discover_error = failure.map(|msg| (pid_for_error.clone(), msg));
                if s.discover_error.is_some() {
                    let weak_s = cx.entity().downgrade();
                    cx.spawn(async move |_, cx| {
                        smol::Timer::after(std::time::Duration::from_secs(8)).await;
                        let _ = weak_s.update(cx, |s, cx| {
                            if s.discover_error_seq == err_seq && s.discover_error.is_some() {
                                s.discover_error = None;
                                cx.notify();
                            }
                        });
                    }).detach();
                }
                s.expanded_configured_providers.insert(provider_id.clone());
                if !parsed_models.is_empty() {
                    s.settings_add_kind = Some(SettingsAddKind::DiscoveredModelsPicker { provider_id: pid_for_error, discovered: parsed_models });
                }
                s.refresh_from_sidecar(cx);
            });
        }).detach();
        cx.notify();
    }

    pub fn trigger_desktop_notification(&self, title: &str, body: &str) {
        if !self.notify_enabled {
            return;
        }
        let title = title.to_string();
        let body = body.to_string();
        let with_sound = self.notify_sound;
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            {
                if !send_macos_bundle_notification(&title, &body, with_sound) {
                    let esc = |s: &str| {
                        s.replace('\\', "\\\\")
                            .replace('"', "\\\"")
                            .replace('\n', " ")
                    };
                    let script = if with_sound {
                        format!(
                            "display notification \"{}\" with title \"{}\" sound name \"Glass\"",
                            esc(&body),
                            esc(&title)
                        )
                    } else {
                        format!(
                            "display notification \"{}\" with title \"{}\"",
                            esc(&body),
                            esc(&title)
                        )
                    };
                    let _ = std::process::Command::new("osascript")
                        .arg("-e")
                        .arg(script)
                        .status();
                }
                if with_sound {
                    let _ = std::process::Command::new("afplay")
                        .arg("/System/Library/Sounds/Glass.aiff")
                        .status();
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (title, body, with_sound);
            }
        });
    }

    pub fn start_external_jsonl_watcher(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let (mut last_file_sig, mut last_dir_sig): (Option<(String, u64, std::time::SystemTime)>, Option<(usize, u64)>) = (None, None);
            let (mut last_dir_scan, mut poll_ms) = (std::time::Instant::now(), 500u64);
            loop {
                smol::Timer::after(std::time::Duration::from_millis(poll_ms)).await;
                let (mut check_path, mut skip_active_parse, mut alive) = (None, false, false);
                let mut dir_scan_interval = std::time::Duration::from_secs(3);
                entity.update(cx, |this, cx| {
                    alive = true;
                    skip_active_parse = this.sidecar_connected && this.is_agent_running;
                    if this.window_active && this.focused_sub_run_id.is_some() {
                        this.refresh_focused_sub_run_data(cx);
                    }
                    let deep_idle = !this.window_active && !this.is_agent_running
                        && this.window_inactive_since.is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(120));
                    (poll_ms, dir_scan_interval) = if deep_idle {
                        (15_000, std::time::Duration::from_secs(60))
                    } else if !this.window_active {
                        (5_000, std::time::Duration::from_secs(30))
                    } else {
                        (500, std::time::Duration::from_secs(3))
                    };
                    if let Some(sid) = this.active_session_id.as_deref() {
                        if let Some(p) = this.sessions.iter().find(|s| s.id == sid).and_then(|s| s.path.as_deref()) {
                            let cw = this
                                .effective_model_context_window()
                                .or(this.stats.context_window)
                                .filter(|&w| w > 0);
                            check_path = Some((sid.to_string(), PathBuf::from(p), cw));
                        }
                    }
                });
                if !alive { break; }

                if !skip_active_parse {
                    if let Some((sid, path, cw)) = check_path {
                        if let Ok(meta) = std::fs::metadata(&path) {
                            if let Ok(mt) = meta.modified() {
                                let len = meta.len();
                                let changed = last_file_sig.as_ref().map_or(true, |(id, pl, pm)| id != &sid || *pl != len || *pm != mt);
                                last_file_sig = Some((sid.clone(), len, mt));
                                if changed {
                                    let path_bg = path.clone();
                                    let (parsed, siblings, stats, todos) = smol::unblock(move || {
                                        let mut dummy_id = 1u64;
                                        let (parsed, siblings) = parse_session_jsonl_with_siblings(&path_bg, None, &mut dummy_id);
                                        (parsed, siblings, compute_stats_from_jsonl(&path_bg, cw), extract_todos_from_jsonl(&path_bg))
                                    }).await;
                                    let _ = entity.update(cx, |this, cx| {
                                        if this.active_session_id.as_deref() == Some(sid.as_str())
                                            && !(this.sidecar_connected && this.is_agent_running)
                                            && !parsed.is_empty()
                                            && (parsed.len() != this.messages.len() || parsed.last().map(|m| &m.content) != this.messages.last().map(|m| &m.content))
                                        {
                                            let mut next_parsed = parsed;
                                            for m in &mut next_parsed { m.id = this.controller.alloc_msg_id(); }
                                            this.messages = next_parsed;
                                            this.branch_siblings = siblings;
                                            let prev_ctx_win = this.stats.context_window;
                                            let prev_ctx_tok = this.stats.context_tokens;
                                            this.stats = stats;
                                            if this.stats.context_window.is_none() {
                                                this.stats.context_window = prev_ctx_win;
                                            }
                                            if this.stats.context_tokens.is_none() {
                                                this.stats.context_tokens = prev_ctx_tok;
                                            }
                                            this.sync_stats_context_window();
                                            this.set_todos(todos);
                                            this.sync_tool_subagent_runs_from_messages();
                                            cx.notify();
                                        }
                                    });
                                }
                            }
                        }
                    }
                }

                if last_dir_scan.elapsed() >= dir_scan_interval {
                    last_dir_scan = std::time::Instant::now();
                    let (root, prev_sig) = (pi_sessions_root(), last_dir_sig);
                    let (sig, scanned_opt) = smol::unblock(move || {
                        let sig = crate::client::native_index::sessions_dir_signature(&root);
                        (sig, (prev_sig != Some(sig)).then(|| scan_local_sessions(&root)))
                    }).await;
                    last_dir_sig = Some(sig);
                    if let Some(scanned) = scanned_opt {
                        let _ = entity.update(cx, |this, cx| {
                            if !scanned.is_empty() && this.sessions.len() != scanned.len() {
                                this.sessions = scanned;
                                cx.notify();
                            }
                        });
                    }
                }
            }
        }).detach();
    }

    /// Persistent connection watchdog: keeps the sidecar permanently connected,
    /// tolerates transient slowness, and seamlessly respawns + rebinds SSE if it ever drops.
    pub fn start_sidecar_watchdog(&mut self, cx: &mut Context<Self>) {
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let mut consecutive_failures = 0u32;
            let mut boot_grace_ticks = 0u32;
            let mut crash_streak = 0u32;
            let mut last_reconnect_epoch = 0u64;
            let mut next_respawn_at: Option<std::time::Instant> = None;
            const MAX_AUTO_RESPAWN_STREAK: u32 = 5;

            loop {
                let mut wait_ms = 5000u64;
                let mut client_opt = None;
                let mut alive = false;
                let mut process_alive = false;

                let _ = entity.update(cx, |this, cx| {
                    alive = true;
                    if this.sidecar_reconnect_epoch != last_reconnect_epoch {
                        last_reconnect_epoch = this.sidecar_reconnect_epoch;
                        crash_streak = 0;
                        next_respawn_at = None;
                    }
                    if !this.sidecar_connected {
                        wait_ms = if crash_streak >= MAX_AUTO_RESPAWN_STREAK {
                            10_000
                        } else if this.window_active {
                            500
                        } else {
                            5_000
                        };
                    } else if !this.window_active && !this.is_agent_running {
                        wait_ms = 30_000;
                    }

                    if this.core_mode == "auto" {
                        let needs_respawn = match this._sidecar.as_mut() {
                            Some(sc) => !sc.is_alive(),
                            None => true,
                        };
                        let now = std::time::Instant::now();
                        let backoff_ready = next_respawn_at.map_or(true, |t| now >= t);
                        if needs_respawn && crash_streak < MAX_AUTO_RESPAWN_STREAK && backoff_ready {
                            let port: u16 = std::env::var("PI_SIDECAR_PORT")
                                .ok()
                                .and_then(|p| p.parse().ok())
                                .unwrap_or(38471);
                            let token = this.client.token.clone();
                            let inst = this.client.instance_id.clone();
                            crash_streak = crash_streak.saturating_add(1);
                            let delay_secs = (1u64 << crash_streak.min(5)).min(30);
                            next_respawn_at =
                                Some(now + std::time::Duration::from_secs(delay_secs));
                            if let Some(sc) = SidecarProcess::spawn_if_available(port, token, inst) {
                                let base_url = sc.base_url();
                                this.client =
                                    PiDaemonClient::new(base_url.clone(), &sc.token, &sc.instance_id);
                                this.core_url = base_url;
                                this._sidecar = Some(sc);
                                this.controller.stop_sse();
                                this.running_events_subscribed = false;
                                boot_grace_ticks = 0;
                                consecutive_failures = 0;
                                wait_ms = 400;
                                cx.notify();
                            } else {
                                wait_ms = delay_secs * 1000;
                            }
                        }
                        process_alive = this
                            ._sidecar
                            .as_mut()
                            .map(|sc| sc.is_alive())
                            .unwrap_or(false);
                    } else {
                        process_alive = true;
                    }

                    client_opt = Some(this.client.clone());
                });

                if !alive {
                    break;
                }

                smol::Timer::after(std::time::Duration::from_millis(wait_ms)).await;

                if let Some(client) = client_opt {
                    let healthy = client.health().await.is_ok();
                    let _ = entity.update(cx, |this, cx| {
                        if healthy {
                            consecutive_failures = 0;
                            boot_grace_ticks = 0;
                            crash_streak = 0;
                            next_respawn_at = None;
                            if !this.sidecar_connected {
                                this.sidecar_connected = true;
                                this.refresh_from_sidecar(cx);
                                cx.notify();
                            } else {
                                // Ensure running events & active session SSE stay bound
                                if !this.running_events_subscribed {
                                    this.subscribe_running_events(cx);
                                }
                                if let Some(sid) = this.active_session_id.clone() {
                                    if this.controller.sse_task.is_none() {
                                        this.connect_session_sse(sid, cx);
                                    }
                                }
                            }
                        } else if process_alive && !this.sidecar_connected && boot_grace_ticks < 20 {
                            // Node.js is still booting up (up to ~10s); keep polling fast without killing
                            boot_grace_ticks += 1;
                        } else {
                            consecutive_failures += 1;
                            // Require 3 consecutive failures before marking disconnected / respawning
                            // so transient load spikes never cause spurious disconnects.
                            if consecutive_failures >= 3 {
                                if this.core_mode == "auto" {
                                    if let Some(ref mut sc) = this._sidecar {
                                        sc.kill();
                                    }
                                    this._sidecar = None;
                                }
                                if this.sidecar_connected {
                                    this.sidecar_connected = false;
                                    this.controller.stop_sse();
                                    this.running_events_subscribed = false;
                                    cx.notify();
                                }
                                consecutive_failures = 0;
                            }
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn apply_tasks_response(&mut self, val: &Value) {
        let mut by_sid: BTreeMap<String, TaskSnapshot> = BTreeMap::new();
        let sess_meta = |sid: &str| {
            let sess = self.sessions.iter().find(|s| s.id == sid);
            let title = sess.map(|s| s.display_title().to_string())
                .unwrap_or_else(|| format!("Session {}", sid.chars().take(8).collect::<String>()));
            let project = sess.and_then(|s| {
                if s.workspace_kind == Some(WorkspaceKind::Chat) { Some("Chats".to_string()) }
                else {
                    s.project_name.clone().or_else(|| {
                        s.cwd.as_deref().and_then(|c| PathBuf::from(c).file_name().map(|n| n.to_string_lossy().into_owned()))
                    })
                }
            }).unwrap_or_else(|| "Workspace".to_string());
            (title, project, sess.and_then(|s| s.updated_at.clone()))
        };
        if let Some(arr) = val.get("tasks").and_then(Value::as_array) {
            for item in arr {
                let Some(sid) = item.get("sessionId").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from) else { continue; };
                let running = item.get("running").and_then(Value::as_bool).unwrap_or(false) || self.running_session_ids.contains(&sid);
                let waiting_prompts: Vec<String> = item.get("waiting").and_then(Value::as_array).map(|w| {
                    w.iter().filter_map(|r| r.get("prompt").or_else(|| r.get("method")).and_then(Value::as_str).map(String::from)).collect()
                }).unwrap_or_default();
                let activity_str = item.get("activity").and_then(|a| {
                    Some(match a.get("kind").and_then(Value::as_str)? {
                        "tool" => format!("Tool: {}", a.get("name").and_then(Value::as_str).unwrap_or("tool")),
                        "compacting" => "Compacting context".into(),
                        "retrying" => "Retrying".into(),
                        _ => "Thinking".into(),
                    })
                });
                let (title, project, updated_at) = sess_meta(&sid);
                let status = if !waiting_prompts.is_empty() { "waiting" } else if running { "running" } else { "recent" }.to_string();
                by_sid.insert(sid.clone(), TaskSnapshot {
                    session_id: sid,
                    title,
                    project,
                    status,
                    current_step: waiting_prompts.first().cloned().or(activity_str),
                    run_started_at: item.get("runStartedAt").and_then(Value::as_u64),
                    waiting_prompts,
                    last_run_status: item.get("lastRun").and_then(|lr| lr.get("status")).and_then(Value::as_str).map(String::from),
                    updated_at,
                });
            }
        }
        for sid in &self.running_session_ids {
            if by_sid.contains_key(sid) { continue; }
            let (title, project, updated_at) = sess_meta(sid);
            by_sid.insert(sid.clone(), TaskSnapshot {
                session_id: sid.clone(),
                title,
                project,
                status: "running".into(),
                current_step: Some("Running".into()),
                run_started_at: None,
                waiting_prompts: Vec::new(),
                last_run_status: None,
                updated_at,
            });
        }
        if by_sid.values().any(|t| t.status == "recent") && self.active_page != WorkspacePage::Tasks {
            self.has_unread_completed_tasks = true;
        }
        self.tasks = by_sid.into_values().collect();
    }

    pub fn apply_mcp_response(&mut self, val: &Value) {
        if let Some(trusted) = val.pointer("/project/trust/trusted").and_then(Value::as_bool) {
            self.mcp_project_trusted = trusted;
        }
        if let Some(arr) = val.get("servers").and_then(Value::as_array) {
            self.mcp_servers = arr
                .iter()
                .filter_map(|s| {
                    let name = s.get("name").and_then(Value::as_str).filter(|n| !n.is_empty())?.to_string();
                    let scope = s.get("scope").and_then(Value::as_str).unwrap_or("global").to_string();
                    let enabled = s.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                    let trusted = s.get("trusted").and_then(Value::as_bool).unwrap_or(scope != "project" || self.mcp_project_trusted);
                    let status = s
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or(if !enabled { "disabled" } else if !trusted { "untrusted" } else { "configured" })
                        .to_string();
                    Some(McpServerRow {
                        name,
                        scope,
                        transport: s.get("transport").and_then(Value::as_str).unwrap_or("stdio").to_string(),
                        status,
                        enabled,
                        tools_count: s.get("toolsCount").and_then(Value::as_u64).unwrap_or(0) as usize,
                        trusted,
                        needs_auth: s.get("needsAuth").and_then(Value::as_bool).unwrap_or(false),
                        error: s.get("error").and_then(Value::as_str).map(String::from),
                    })
                })
                .collect();
        }
    }

    fn apply_skills_response(&mut self, val: &Value) {
        if let Some(arr) = val.get("skills").and_then(Value::as_array) {
            self.skills = arr
                .iter()
                .filter_map(|s| {
                    let name = s.get("name").and_then(Value::as_str).filter(|n| !n.is_empty())?.to_string();
                    let disable_model_invocation = s.get("disableModelInvocation").and_then(Value::as_bool).unwrap_or(false);
                    Some(SkillRow {
                        name,
                        description: s.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                        source: s.get("source").and_then(Value::as_str).unwrap_or("user").to_string(),
                        file_path: s.get("filePath").and_then(Value::as_str).unwrap_or("").to_string(),
                        disable_model_invocation,
                        enabled: !disable_model_invocation,
                    })
                })
                .collect();
        }
    }

    pub fn apply_plugins_response(&mut self, val: &Value) {
        if val.get("packages").and_then(Value::as_array).is_none()
            && val.get("plugins").and_then(Value::as_array).is_none()
        {
            return;
        }
        self.plugins = if let Some(arr) = val.get("packages").and_then(Value::as_array) {
            arr.iter()
                .filter_map(|p| {
                    let source = p.get("source").and_then(Value::as_str).unwrap_or("").to_string();
                    let name = p
                        .get("packageName")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(|| source.clone());
                    if name.is_empty() { return None; }
                    let disabled = p.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                    let counts = p.get("counts");
                    let parts: Vec<String> = [("extensions", "ext"), ("skills", "skills"), ("prompts", "prompts"), ("themes", "themes")]
                        .into_iter()
                        .filter_map(|(k, lbl)| {
                            let n = counts.and_then(|c| c.get(k)).and_then(Value::as_u64).unwrap_or(0);
                            (n > 0).then(|| format!("{n} {lbl}"))
                        })
                        .collect();
                    Some(PluginRow {
                        name,
                        source,
                        scope: p.get("scope").and_then(Value::as_str).unwrap_or("global").to_string(),
                        version: p.get("version").or_else(|| p.get("configuredVersion")).and_then(Value::as_str).unwrap_or("—").to_string(),
                        description: p.get("description").and_then(Value::as_str).map(String::from),
                        latest_version: None,
                        enabled: !disabled,
                        status: p.get("status").and_then(Value::as_str).unwrap_or(if disabled { "disabled" } else { "loaded" }).to_string(),
                        resource_summary: parts.join(" · "),
                    })
                })
                .collect()
        } else if let Some(arr) = val.get("plugins").and_then(Value::as_array) {
            arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()
        } else {
            Vec::new()
        };
    }

    fn apply_subagents_response(&mut self, val: &Value) {
        if let Some(arr) = val.get("profiles").and_then(Value::as_array) {
            self.subagents = arr
                .iter()
                .filter_map(|p| {
                    let name = p.get("name").and_then(Value::as_str).filter(|n| !n.is_empty())?.to_string();
                    let scope = p.get("scope").and_then(Value::as_str).unwrap_or("builtin").to_string();
                    Some(SubagentProfileRow {
                        name,
                        display_name: p.get("displayName").and_then(Value::as_str).map(String::from),
                        built_in: scope == "builtin" || p.get("builtIn").and_then(Value::as_bool).unwrap_or(false),
                        scope,
                        enabled: p.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                        model: p.get("model").and_then(Value::as_str).map(String::from),
                        description: p.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                    })
                })
                .collect();
        }
    }

    pub fn apply_network_proxy_response(&mut self, val: &Value) {
        let settings = val.get("settings");
        let effective = val.get("effective");
        self.network_proxy = NetworkProxyState {
            enabled: settings.and_then(|s| s.get("enabled")).and_then(Value::as_bool).unwrap_or(false),
            url: settings.and_then(|s| s.get("url")).and_then(Value::as_str).unwrap_or("").to_string(),
            no_proxy: settings.and_then(|s| s.get("noProxy")).and_then(Value::as_str).unwrap_or("").to_string(),
            effective_url: effective.and_then(|e| e.get("url")).and_then(Value::as_str).map(String::from),
            effective_source: effective.and_then(|e| e.get("source")).and_then(Value::as_str).map(String::from),
            local: val.get("local").and_then(Value::as_bool).unwrap_or(true),
        };
    }

    fn apply_agent_state_response(&mut self, val: &Value) {
        let running = val.get("running").and_then(Value::as_bool).unwrap_or(false);
        let Some(st) = val.get("state") else { return; };
        if running {
            let streaming = st.get("isStreaming").and_then(Value::as_bool).unwrap_or(false)
                || st.get("isPromptRunning").and_then(Value::as_bool).unwrap_or(false);
            if !self.suppress_next_prompt_reload || !streaming { self.is_agent_running = streaming; }
            self.is_compacting = st.get("isCompacting").and_then(Value::as_bool).unwrap_or(false);
        }
        if let Some(ac) = st.get("autoCompactionEnabled").and_then(Value::as_bool) { self.auto_compaction = ac; }
        if let Some(ar) = st.get("autoRetryEnabled").and_then(Value::as_bool) { self.auto_retry = ar; }
        let chat_prefs = crate::app_settings::load_app_settings().chat;
        let saved_session_model = self
            .active_session_id
            .as_deref()
            .and_then(|sid| chat_prefs.session_models.get(sid))
            .cloned();
        let sidecar_model_pair = st.get("model").and_then(|m_obj| {
            Some((
                m_obj.get("provider").and_then(Value::as_str)?.to_string(),
                m_obj.get("id").and_then(Value::as_str)?.to_string(),
            ))
        });
        if let Some((ref p, ref id)) = sidecar_model_pair {
            let deferring_other = self
                .pending_preferred_model
                .as_ref()
                .is_some_and(|(pp, pid)| pp != p || pid != id);
            let keeping_saved_session_model = saved_session_model.as_ref().is_some_and(|(sp, sid)| {
                (sp != p || sid != id)
                    && self
                        .selected_model
                        .as_ref()
                        .is_some_and(|m| m.provider == *sp && m.id == *sid)
            });
            if !self.has_user_selected_model && !deferring_other && !keeping_saved_session_model {
                if let Some(found) = self.visible_picker_models().into_iter().find(|m| m.provider == *p && m.id == *id) {
                    self.selected_model = Some(found);
                    self.pending_preferred_model = None;
                } else if !self.is_model_explicitly_blocked(p, id) && self.pending_preferred_model.is_none() {
                    self.pending_preferred_model = Some((p.clone(), id.clone()));
                    if self.selected_model.is_some() {
                        self.selected_model = None;
                    }
                }
            }
        }
        let sidecar_matches_active = match (&sidecar_model_pair, &self.selected_model) {
            (Some((sp, sid)), Some(sel)) => sp == &sel.provider && sid == &sel.id,
            _ => false,
        };
        let has_saved_thinking = self
            .active_session_id
            .as_deref()
            .and_then(|sid| chat_prefs.session_thinking_levels.get(sid))
            .is_some()
            || self
                .active_model_pair()
                .and_then(|(p, id)| chat_prefs.model_thinking_levels.get(&format!("{p}:{id}")))
                .is_some();
        if !self.has_user_selected_thinking
            && !has_saved_thinking
            && self.pending_preferred_model.is_none()
            && sidecar_matches_active
        {
            if let Some(parsed) = st.get("thinkingLevel").and_then(Value::as_str).and_then(parse_thinking_level_str) {
                self.thinking_level = parsed;
            }
        }
        if let Some(m_obj) = st.get("model") {
            if let Some(w) = m_obj.get("contextWindow").and_then(Value::as_u64).filter(|&w| w > 0) {
                if self.stats.context_window.is_none() || sidecar_matches_active {
                    self.stats.context_window = Some(w);
                }
            }
        }
        self.clamp_thinking_level_to_model();
        self.sync_stats_context_window();
        if running {
            if let Some(sm) = st.get("streamingMessage").filter(|v| !v.is_null()) {
                self.seed_streaming_snapshot(sm);
            }
        }
        if let Some(cu) = st.get("contextUsage").filter(|v| !v.is_null()) {
            let win = cu.get("contextWindow").and_then(Value::as_u64);
            let tok = cu.get("tokens").and_then(Value::as_u64);
            let pct = cu.get("percent").and_then(Value::as_f64).map(|p| p as f32);
            if let Some(w) = self.effective_model_context_window().or(win) {
                self.stats.context_window = Some(w);
            }
            let effective_tok = match (self.stats.context_tokens, tok) {
                (Some(ex), Some(rep)) if self.stats.has_context_usage && ex > rep => Some(ex),
                (_, Some(rep)) => Some(rep),
                (ex, None) => ex,
            };
            self.stats.context_tokens = effective_tok;
            if let (Some(t), Some(w)) = (effective_tok, self.stats.context_window.filter(|&w| w > 0)) {
                self.stats.context_used_pct = ((t as f64 / w as f64) * 100.0).clamp(0.0, 100.0) as f32;
                self.stats.has_context_usage = true;
            } else if let Some(p) = pct {
                self.stats.context_used_pct = p;
                self.stats.has_context_usage = true;
            }
        }
        if let Some(widgets) = st.get("extensionWidgets").and_then(Value::as_array) {
            for w in widgets {
                let key = w.get("key").or_else(|| w.get("widgetKey")).and_then(Value::as_str).unwrap_or("");
                let lines: Vec<String> = w.get("lines").or_else(|| w.get("widgetLines")).and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                if key == "subagent-async" {
                    if let Some(runs) = parse_subagent_async_json_widget(&lines) { self.subagent_runs = runs; }
                } else if key.contains("todo") {
                    let parsed = parse_todo_widget_lines(&lines);
                    if !self.todos_from_tool && (!parsed.is_empty() || lines.is_empty()) { self.set_todos(parsed); }
                }
            }
        }
        if let Some(statuses) = st.get("extensionStatuses").and_then(Value::as_array) {
            for s in statuses {
                if s.get("key").and_then(Value::as_str).is_some_and(|k| k.starts_with("subagent")) {
                    self.subagent_status_text = s.get("text").and_then(Value::as_str).map(String::from);
                }
            }
        }
    }

    fn seed_streaming_snapshot(&mut self, msg_val: &Value) {
        let role = msg_val.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "assistant" {
            return;
        }
        let (text, thinking, tool_calls, steps) = parse_message_content(msg_val.get("content"));
        let model_label = msg_val
            .get("model")
            .or_else(|| msg_val.get("modelId"))
            .and_then(Value::as_str)
            .map(|s| SharedString::from(s.to_string()))
            .or_else(|| self.selected_model.as_ref().map(ModelInfo::display_label));

        if let Some(last) = self
            .messages
            .last_mut()
            .filter(|m| m.role == MessageRole::Assistant && (m.is_streaming || self.is_agent_running))
        {
            last.is_streaming = true;
            if last.content.is_empty() && !text.is_empty() {
                last.content = text;
            }
            if last.thinking.is_empty() && !thinking.is_empty() {
                last.thinking = SharedString::from(thinking);
            }
            if last.process_steps.is_empty() && !steps.is_empty() {
                last.process_steps = steps;
            }
            if last.tool_calls.is_empty() && !tool_calls.is_empty() {
                last.tool_calls = tool_calls;
            }
            return;
        }
        let id = self.controller.alloc_msg_id();
        let mut msg = ChatMessage::simple(id, MessageRole::Assistant, text);
        msg.model_label = model_label;
        msg.timestamp = SharedString::from("streaming");
        msg.thinking = SharedString::from(thinking);
        msg.process_steps = steps;
        msg.tool_calls = tool_calls;
        msg.is_streaming = true;
        self.messages.push(msg);
    }

    pub fn subscribe_running_events(&mut self, cx: &mut Context<Self>) {
        if self.running_events_subscribed { return; }
        self.running_events_subscribed = true;
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            loop {
                let (mut conn_info, mut is_connected, mut alive) = (None, false, false);
                let _ = entity.update(cx, |this, _| {
                    alive = true;
                    is_connected = this.sidecar_connected;
                    if is_connected {
                        conn_info = Some((this.client.raw_http(), this.client.running_events_url(), this.client.token.clone(), this.client.instance_id.clone()));
                    }
                });
                if !alive { break; }
                let Some((http, url, token, instance_id)) = conn_info.filter(|_| is_connected) else {
                    smol::Timer::after(std::time::Duration::from_millis(600)).await;
                    continue;
                };
                let res = crate::client::sse::consume_json_sse(http, url, token, instance_id, |val| {
                    if let Some(ids) = val.get("runningSessionIds").or_else(|| val.get("running")).and_then(Value::as_array) {
                        let running_set: HashSet<String> = ids.iter().filter_map(Value::as_str).map(String::from).collect();
                        let _ = entity.update(cx, |this, cx| {
                            let unknown_running = running_set.iter().any(|rid| !this.sessions.iter().any(|s| &s.id == rid));
                            this.apply_running_ids(running_set);
                            if let Some(sid) = this.active_session_id.clone() {
                                let running = this.running_session_ids.contains(&sid);
                                if !this.suppress_next_prompt_reload || !running { this.is_agent_running = running; }
                                if running {
                                    if this.controller.sse_task.is_none() { this.connect_session_sse(sid, cx); }
                                } else {
                                    this.is_compacting = false;
                                    this.retry_status = None;
                                }
                            }
                            if unknown_running {
                                let (c2, e2) = (this.client.clone(), cx.entity().clone());
                                cx.spawn(async move |_, cx| {
                                    if let Ok(sv) = c2.list_sessions(false).await {
                                        if let Some(arr) = sv.get("sessions").and_then(Value::as_array) {
                                            let parsed: Vec<SessionSummary> = arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
                                            if !parsed.is_empty() {
                                                let _ = e2.update(cx, |s, cx| { s.sessions = parsed; s.sync_archived_flags(); cx.notify(); });
                                            }
                                        }
                                    }
                                }).detach();
                            }
                            this.refresh_tasks_from_sidecar(cx);
                            cx.notify();
                        });
                    }
                    true
                }).await;
                smol::Timer::after(std::time::Duration::from_millis(if res.is_err() { 1000 } else { 500 })).await;
            }
            let _ = entity.update(cx, |this, _| { this.running_events_subscribed = false; });
        }).detach();
    }

    fn swap_outbox_for_session(&mut self, next_session_id: Option<&str>) {
        if let Some(prev_sid) = self.active_session_id.as_deref() {
            let prev_outbox = std::mem::take(&mut self.outbox);
            if prev_outbox.is_empty() {
                self.session_outboxes.remove(prev_sid);
            } else {
                self.session_outboxes.insert(prev_sid.to_string(), prev_outbox);
            }
        } else {
            self.outbox.clear();
        }
        if let Some(next_sid) = next_session_id {
            self.outbox = self.session_outboxes.remove(next_sid).unwrap_or_default();
        }
    }

    pub fn start_new_composer(&mut self, workspace_kind: WorkspaceKind, cx: &mut Context<Self>) {
        self.controller.next_load_id();
        self.controller.stop_sse();
        self.swap_outbox_for_session(None);
        self.active_session_id = None;
        self.active_workspace_kind = workspace_kind;
        self.active_is_temp_chat = false;
        if workspace_kind == WorkspaceKind::Chat {
            self.active_cwd = crate::client::local_store::standalone_chat_workspace_dir();
        } else if crate::client::local_store::is_chat_workspace_cwd(&self.active_cwd) {
            self.active_cwd = self
                .sessions
                .iter()
                .find(|s| s.workspace_kind != Some(WorkspaceKind::Chat))
                .and_then(|s| s.cwd.as_deref())
                .map(PathBuf::from)
                .or_else(|| self.extra_projects.first().cloned())
                .unwrap_or_else(user_home);
        }
        let cwd = self.active_cwd.clone();
        self.has_user_selected_model = false;
        self.has_user_selected_thinking = false;
        self.pending_preferred_model = None;
        self.restore_model_for_workspace(&cwd, cx);
        self.refresh_branch_async(cx);
        self.active_page = WorkspacePage::Chat;
        self.messages.clear();
        self.branch_siblings.clear();
        self.is_agent_running = false;
        self.is_compacting = false;
        self.retry_status = None;
        self.continuing_msg_id = None;
        self.continuing_prefix_text.clear();
        self.pending_ui_request = None;
        self.dialog_queue.clear();
        self.questionnaire_request_id = None;
        self.todos.clear();
        self.todos_expanded = false;
        self.todos_hidden = false;
        self.todos_hidden_session = None;
        self.todos_from_tool = false;
        self.dismissed_todo_ids.clear();
        
        
        self.stats = SessionStats::default();
        self.has_earlier_messages = false;
        self.is_loading_earlier = false;
        self.subagent_runs.clear();
        self.tool_subagent_runs.clear();
        self.background_task_runs.clear();
        self.focused_sub_run_id = None;
        self.focused_sub_messages.clear();
        self.focused_sub_log_lines.clear();
        self.subagent_status_text = None;
        cx.notify();
    }

    /// Starts an ephemeral temporary chat backed by the sidecar's `/api/chat-workspace`
    /// (`~/.pi/agent/chats/<stamp>-<hex>/`), which is automatically released on expiration
    /// or explicit deletion.
    pub fn start_new_temp_chat(&mut self, cx: &mut Context<Self>) {
        self.start_new_composer(WorkspaceKind::Chat, cx);
        self.active_is_temp_chat = true;
        self.active_cwd = crate::client::local_store::temp_chat_root_dir();
        if self.sidecar_connected {
            let client = self.client.clone();
            let entity = cx.entity().clone();
            cx.spawn(async move |_, cx| {
                if let Ok(cwd) = client.get_chat_workspace().await {
                    let _ = entity.update(cx, |this, cx| {
                        if this.active_session_id.is_none() && this.active_is_temp_chat {
                            this.active_cwd = cwd;
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub fn promote_temp_chat(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.temp_chat_ids.remove(&session_id);
        crate::client::local_store::unregister_temp_chat(&session_id);
        if self.active_session_id.as_deref() == Some(session_id.as_str()) {
            self.active_is_temp_chat = false;
        }
        let msg = crate::i18n::tr(self.locale, "toast.tempChatPromoted");
        self.show_success_toast(msg, cx);
    }

    pub fn release_temp_chat(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.delete_session_by_id(session_id, cx);
    }

    pub fn is_session_temp_chat(&self, sid: &str) -> bool {
        (self.active_is_temp_chat && self.active_session_id.as_deref() == Some(sid))
            || self.temp_chat_ids.contains(sid)
            || self.sessions.iter().any(|s| {
                s.id == sid
                    && s.cwd.as_deref().is_some_and(|c| {
                        crate::client::local_store::is_temp_chat_folder(Path::new(c))
                    })
            })
    }

    pub fn is_active_temp_chat(&self) -> bool {
        self.active_is_temp_chat
            || crate::client::local_store::is_temp_chat_folder(&self.active_cwd)
            || self
                .active_session_id
                .as_deref()
                .is_some_and(|sid| self.is_session_temp_chat(sid))
    }

    pub fn cleanup_expired_temp_chats(&mut self, cx: &mut Context<Self>) {
        let now_ms = crate::client::local_store::now_unix_ms();
        let expired = crate::client::local_store::collect_expired_temp_chat_ids(now_ms);
        if expired.is_empty() {
            return;
        }
        for id in expired {
            if self.running_session_ids.contains(&id) {
                continue;
            }
            self.delete_session_by_id(id, cx);
        }
    }

    /// Monotonic request_id guarded session selection (per AGENTS.md hard rule).


    pub fn set_artifacts_page_index(&mut self, page: usize, cx: &mut Context<Self>) {
        self.artifacts_page_index = page;
        cx.notify();
    }

    pub fn set_artifacts_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.artifacts_search_query = query;
        self.artifacts_page_index = 0;
        cx.notify();
    }

    pub fn set_artifacts_type_filter(&mut self, filter: String, cx: &mut Context<Self>) {
        self.artifacts_type_filter = filter;
        self.artifacts_page_index = 0;
        cx.notify();
    }

    pub fn load_earlier_messages(&mut self, cx: &mut Context<Self>) {
        if self.is_loading_earlier || !self.has_earlier_messages {
            return;
        }
        let Some(sid) = self.active_session_id.clone() else {
            return;
        };
        let earliest_entry_id = self.messages.first().and_then(|m| m.entry_id.as_ref()).map(|s| s.to_string());
        let Some(before_id) = earliest_entry_id else {
            self.has_earlier_messages = false;
            return;
        };
        self.is_loading_earlier = true;
        let client = self.client.clone();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let path = format!("/api/sessions/{sid}/context?before={before_id}&tail=50&wholeTurns=1");
            let res = client.get_json_path(&path).await;
            let _ = entity.update(cx, |this, cx| {
                this.is_loading_earlier = false;
                if let Ok(val) = res {
                    let ctx = val.get("context").unwrap_or(&val);
                    this.has_earlier_messages = ctx.get("hasEarlierMessages").and_then(Value::as_bool).unwrap_or(false);
                    let older_msgs = parse_session_messages(ctx, &mut this.controller.next_local_msg_id);
                    if !older_msgs.is_empty() {
                        let mut all = older_msgs;
                        all.extend(std::mem::take(&mut this.messages));
                        this.messages = all;
                    }
                } else {
                    this.has_earlier_messages = false;
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn apply_payload_stats_and_ctx(&mut self, payload: &Value) {
        if let Some(stats_obj) = payload.get("stats") {
            if let Some(tok) = stats_obj.get("tokens") {
                self.stats.input_tokens = tok.get("input").and_then(Value::as_u64).unwrap_or(0);
                self.stats.output_tokens = tok.get("output").and_then(Value::as_u64).unwrap_or(0);
                self.stats.cache_read_tokens = tok.get("cacheRead").and_then(Value::as_u64).unwrap_or(0);
                self.stats.cache_write_tokens = tok.get("cacheWrite").and_then(Value::as_u64).unwrap_or(0);
            }
            if let Some(cost) = stats_obj.get("cost").and_then(Value::as_f64) {
                self.stats.cost_usd = cost;
            }
        }
        if let Some(ctx_tok) = compute_context_tokens_from_payload(payload) {
            self.apply_context_tokens(ctx_tok);
        }
    }

    fn merge_parsed_messages(&mut self, mut parsed: Vec<ChatMessage>) {
        for (idx, m) in parsed.iter_mut().enumerate() {
            if let Some(prev) = self.messages.get(idx) {
                if prev.role == m.role && (prev.entry_id == m.entry_id || prev.content == m.content) {
                    m.id = prev.id;
                }
            }
        }
        self.messages = parsed;
    }

    fn merge_session_artifacts(&mut self, session_id: &str, match_session: bool) {
        for msg in &self.messages {
            for art in extract_artifacts_from_markdown(&msg.content, Some(session_id)) {
                let existing = self.artifacts.iter_mut().find(|a| {
                    a.identifier == art.identifier
                        && (!match_session || a.session_id.as_deref() == Some(session_id))
                });
                if let Some(ex) = existing {
                    if ex.content != art.content {
                        ex.previous_content = Some(std::mem::replace(&mut ex.content, art.content));
                        ex.version += 1;
                    }
                } else {
                    self.artifacts.push(art);
                }
            }
        }
    }

    pub fn select_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        if self.active_session_id.as_deref() == Some(session_id.as_str()) && !self.messages.is_empty() {
            if self.active_page != WorkspacePage::Chat || self.focused_sub_run_id.is_some() {
                self.active_page = WorkspacePage::Chat;
                self.focused_sub_run_id = None;
                self.focused_sub_messages.clear();
                self.focused_sub_log_lines.clear();
                cx.notify();
            }
            return;
        }

        let req_id = self.controller.next_load_id();
        self.controller.stop_sse();
        self.swap_outbox_for_session(Some(&session_id));
        self.active_session_id = Some(session_id.clone());
        self.unread_session_ids.remove(&session_id);
        self.active_page = WorkspacePage::Chat;
        self.pending_ui_request = None;
        self.dialog_queue.clear();
        self.questionnaire_request_id = None;
        self.has_user_selected_model = false;
        self.has_user_selected_thinking = false;
        self.pending_preferred_model = None;
        if !self.suppress_next_prompt_reload {
            self.is_agent_running = self.running_session_ids.contains(&session_id);
        }
        self.is_compacting = false;
        self.retry_status = None;
        self.continuing_msg_id = None;
        self.continuing_prefix_text.clear();
        self.subagent_runs.clear();
        self.tool_subagent_runs.clear();
        self.background_task_runs.clear();
        self.focused_sub_run_id = None;
        self.focused_sub_messages.clear();
        self.focused_sub_log_lines.clear();
        self.subagent_status_text = None;
        self.todos.clear();
        self.todos_expanded = false;
        self.todos_from_tool = false;
        if self.todos_hidden_session.as_deref() != Some(session_id.as_str()) {
            self.todos_hidden = false;
            self.todos_hidden_session = None;
            self.dismissed_todo_ids.clear();
        }
        self.stats = SessionStats::default();
        self.has_earlier_messages = false;
        self.is_loading_earlier = false;

        let mut local_jsonl_path: Option<PathBuf> = None;
        if let Some(summary) = self.sessions.iter().find(|s| s.id == session_id) {
            if let Some(cwd) = &summary.cwd { self.active_cwd = PathBuf::from(cwd); }
            if let Some(p) = &summary.path { local_jsonl_path = Some(PathBuf::from(p)); }
            self.active_workspace_kind = summary.workspace_kind.unwrap_or(WorkspaceKind::Project);
        }
        self.active_is_temp_chat = self.temp_chat_ids.contains(&session_id);
        self.refresh_branch_async(cx);

        self.messages.clear();
        self.branch_siblings.clear();
        let restored_local_model = if let Some(ref p) = local_jsonl_path {
            let (parsed, siblings) = parse_session_jsonl_with_siblings(p, None, &mut self.controller.next_local_msg_id);
            if !parsed.is_empty() { self.messages = parsed; }
            self.branch_siblings = siblings;
            let local_todos = extract_todos_from_jsonl(p);
            if !local_todos.is_empty() {
                self.todos_from_tool = true;
                self.set_todos(local_todos);
            }
            self.sync_tool_subagent_runs_from_messages();
            let (extracted_model, extracted_thinking) = extract_model_and_thinking_from_jsonl(p);
            let chat_prefs = crate::app_settings::load_app_settings().chat;
            let mut candidates: Vec<(String, String)> = Vec::new();
            if let Some(sess_pair) = chat_prefs.session_models.get(&session_id) {
                candidates.push(sess_pair.clone());
            }
            if let Some(pair) = extracted_model {
                candidates.push(pair);
            }
            let cwd_key = self.active_cwd.to_string_lossy().into_owned();
            if let Some(ws_pair) = chat_prefs.workspace_models.get(&cwd_key) {
                candidates.push(ws_pair.clone());
            }
            if let (Some(lp), Some(lm)) = (
                chat_prefs.last_selected_provider.as_deref(),
                chat_prefs.last_selected_model_id.as_deref(),
            ) {
                candidates.push((lp.to_string(), lm.to_string()));
            }
            let restored = self.apply_preferred_model_or_defer(&candidates);
            let target_pair = self.active_model_pair();
            let (resolved_tl, is_auth_tl) = resolve_thinking_for_session(
                &chat_prefs,
                Some(session_id.as_str()),
                target_pair.as_ref().map(|(p, id)| (p.as_str(), id.as_str())),
                extracted_thinking,
                None,
            );
            self.thinking_level = resolved_tl;
            let _ = is_auth_tl;
            self.clamp_thinking_level_to_model();
            self.ensure_selected_model_visible(cx);
            let resolved_ctx_win = self.effective_model_context_window();
            self.stats = compute_stats_from_jsonl(p, resolved_ctx_win);
            self.sync_stats_context_window();
            self.merge_session_artifacts(&session_id, false);
            restored
        } else {
            let cwd = self.active_cwd.clone();
            let restored = self.restore_model_for_workspace(&cwd, cx);
            self.clamp_thinking_level_to_model();
            self.ensure_selected_model_visible(cx);
            self.sync_stats_context_window();
            restored
        };
        cx.notify();

        if self.sidecar_connected { self.connect_session_sse(session_id.clone(), cx); }
        self.session_state_loading = self.sidecar_connected;
        let (client, entity) = (self.client.clone(), cx.entity().clone());
        let task = cx.spawn(async move |_, cx| {
            let (result, agent_state) = futures::join!(
                client.get_session(&session_id),
                async { client.get_agent_state(&session_id).await.ok() },
            );
            let _ = entity.update(cx, |this, cx| {
                if this.controller.load_request_id != req_id { return; }
                this.session_state_loading = false;
                if let Ok(payload) = result {
                    let ctx_obj = payload.get("context").unwrap_or(&payload);
                    this.has_earlier_messages = ctx_obj.get("hasEarlierMessages").and_then(Value::as_bool).unwrap_or(false);
                    let parsed = parse_session_messages(&payload, &mut this.controller.next_local_msg_id);
                    if !parsed.is_empty() && (this.messages.is_empty() || this.is_agent_running || parsed.len() > this.messages.len()) {
                        let same = parsed.len() == this.messages.len() && parsed.iter().zip(this.messages.iter()).all(|(a, b)| {
                            a.role == b.role && a.content == b.content && a.process_steps.len() == b.process_steps.len() && a.tool_calls.len() == b.tool_calls.len()
                        });
                        if !same { this.merge_parsed_messages(parsed); }
                    }
                    if let Some(payload_todos) = extract_todos_from_payload(&payload) {
                        this.todos_from_tool = true;
                        this.set_todos(payload_todos);
                    }
                    this.sync_tool_subagent_runs_from_messages();
                    this.apply_payload_stats_and_ctx(&payload);
                    this.merge_session_artifacts(&session_id, true);
                    if this.active_artifact_id.is_none() {
                        this.active_artifact_id = this.artifacts.iter()
                            .find(|a| a.session_id.as_deref() == Some(session_id.as_str()))
                            .or_else(|| this.artifacts.first())
                            .map(|a| a.identifier.clone());
                    }
                    if this.controller.sse_task.is_none() { this.connect_session_sse(session_id, cx); }
                }
                if let Some(st_val) = agent_state {
                    let prev_selected = this.selected_model.clone();
                    let prev_pending = this.pending_preferred_model.clone();
                    let prev_thinking = this.thinking_level;
                    this.apply_agent_state_response(&st_val);
                    let sidecar_model = st_val.get("state").and_then(|s| s.get("model")).or_else(|| st_val.get("model")).and_then(|m| {
                        Some((m.get("provider").and_then(Value::as_str)?.to_string(), m.get("id").and_then(Value::as_str)?.to_string()))
                    });
                    let sidecar_tl = st_val.get("state").and_then(|s| s.get("thinkingLevel")).and_then(Value::as_str).and_then(parse_thinking_level_str);
                    let stale = sidecar_model.as_ref().map_or(true, |(p, id)| !this.visible_picker_models().iter().any(|m| m.provider == *p && m.id == *id));
                    if restored_local_model {
                        if let Some(local_m) = prev_selected {
                            this.selected_model = Some(local_m);
                            this.pending_preferred_model = None;
                            this.thinking_level = prev_thinking;
                            this.clamp_thinking_level_to_model();
                            this.sync_stats_context_window();
                        }
                    } else if let Some(ref pend) = prev_pending {
                        let resolved_exact = this
                            .selected_model
                            .as_ref()
                            .is_some_and(|m| m.provider == pend.0 && m.id == pend.1);
                        if !resolved_exact {
                            this.pending_preferred_model = prev_pending;
                            this.selected_model = None;
                            this.thinking_level = prev_thinking;
                        }
                    }
                    let differs = match (&sidecar_model, &this.selected_model) {
                        (Some((sp, sm)), Some(sel)) => sp != &sel.provider || sm != &sel.id || sidecar_tl != Some(this.thinking_level),
                        (None, Some(_)) => true,
                        _ => false,
                    };
                    if (stale || differs) && !this.is_agent_running && this.pending_preferred_model.is_none() {
                        if let (Some(sid), Some(nm)) = (this.active_session_id.clone(), this.selected_model.clone()) {
                            this.spawn_model_thinking_sync(sid, nm.provider, nm.id, cx);
                        }
                    }
                }
                this.ensure_selected_model_visible(cx);
                cx.notify();
            });
        });
        self.controller.load_task = Some(task);
        cx.notify();
    }

    pub fn connect_session_sse(&mut self, session_id: String, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            return;
        }
        let entity = cx.entity().clone();

        let task = cx.spawn(async move |_, cx| {
            let sid = session_id.clone();
            loop {
                let mut conn_info: Option<(reqwest::Client, String, String, String)> = None;
                let mut still_active = false;
                let mut is_connected = false;
                let _ = entity.update(cx, |this, _| {
                    still_active = this.active_session_id.as_deref() == Some(sid.as_str());
                    is_connected = this.sidecar_connected;
                    if still_active && is_connected {
                        conn_info = Some((
                            this.client.raw_http(),
                            this.client.agent_events_url(&sid),
                            this.client.token.clone(),
                            this.client.instance_id.clone(),
                        ));
                    }
                });

                if !still_active {
                    break;
                }
                if !is_connected {
                    // Sidecar is momentarily reconnecting; wait seamlessly without exiting SSE task
                    smol::Timer::after(std::time::Duration::from_millis(500)).await;
                    continue;
                }
                let Some((http, url, token, instance_id)) = conn_info else {
                    smol::Timer::after(std::time::Duration::from_millis(500)).await;
                    continue;
                };

                let res = consume_agent_sse(
                    http,
                    url,
                    token,
                    instance_id,
                    |event| {
                        let mut keep_going = true;
                        let _ = entity.update(cx, |this, cx| {
                            if this.active_session_id.as_deref() != Some(sid.as_str()) {
                                keep_going = false;
                                return;
                            }
                            this.apply_sse_event(event, cx);
                        });
                        keep_going
                    },
                )
                .await;

                let mut still_same_session = false;
                let _ = entity.update(cx, |this, _| {
                    still_same_session = this.active_session_id.as_deref() == Some(sid.as_str());
                });
                if !still_same_session {
                    break;
                }
                let delay_ms = if res.is_err() { 800 } else { 400 };
                smol::Timer::after(std::time::Duration::from_millis(delay_ms)).await;
            }
            let _ = entity.update(cx, |this, _| {
                if this.active_session_id.as_deref() != Some(sid.as_str()) {
                    return;
                }
                this.controller.sse_task = None;
            });
        });
        self.controller.sse_task = Some(task);
    }

    fn update_tool_call_in_last_msg(
        &mut self,
        tool_call_id: &str,
        match_empty_id: bool,
        mut apply: impl FnMut(&mut ToolCallItem),
    ) {
        let Some(last) = self.messages.last_mut() else { return; };
        for tc in last.tool_calls.iter_mut().rev() {
            if tc.id.as_ref() == tool_call_id || (match_empty_id && tool_call_id.is_empty()) {
                apply(tc);
                break;
            }
        }
        for step in last.process_steps.iter_mut().rev() {
            if let ProcessStep::ToolCall(tc) = step {
                if tc.id.as_ref() == tool_call_id || (match_empty_id && tool_call_id.is_empty()) {
                    apply(tc);
                    break;
                }
            }
        }
    }

    fn archive_last_assistant_error(&mut self) {
        if let Some(last) = self.messages.last_mut() {
            if last.role == MessageRole::Assistant {
                if let Some(prev_err) = last.error_message.take() {
                    last.process_steps
                        .push(ProcessStep::Thinking(SharedString::from(format!("⚠️ {prev_err}"))));
                    last.stop_reason = None;
                }
            }
        }
    }

    fn apply_todo_tool_result(
        &mut self,
        details_val: Option<&Value>,
        output_text: &str,
        cx: &mut Context<Self>,
    ) {
        self.todos_from_tool = true;
        let updated_from_details = details_val
            .and_then(parse_todo_tool_details)
            .map(|items| {
                if !items.is_empty() {
                    self.todos_hidden = false;
                    self.todos_hidden_session = None;
                }
                self.set_todos(items);
            })
            .is_some();
        if !updated_from_details && !output_text.is_empty() {
            if !output_text.starts_with("No tasks") && !output_text.starts_with("Cleared ") {
                self.todos_hidden = false;
                self.todos_hidden_session = None;
            }
            apply_todo_tool_output_text(&mut self.todos, output_text);
            self.prune_dismissed_todos();
        }
        if let Some(sid) = self.active_session_id.clone() {
            self.sync_active_agent_state(sid, cx);
        }
    }

    fn push_sse_user_message_if_absent(&mut self, msg_val: &Value, lookback: usize, cx: &mut Context<Self>) {
        let user_text = flatten_content_text(msg_val.get("content"));
        if self.continuing_msg_id.is_some()
            || user_text.trim() == crate::client::session_controller::IMPLICIT_CONTINUE_PROMPT
        {
            return;
        }
        if !user_text.trim().is_empty()
            && !user_text.trim_start().starts_with("/agy ")
            && user_text.trim() != "/agy"
        {
            let already_present = self
                .messages
                .iter()
                .rev()
                .take(lookback)
                .any(|m| m.role == MessageRole::User && m.content.trim() == user_text.trim());
            if !already_present {
                let id = self.controller.alloc_msg_id();
                self.messages.push(ChatMessage::simple(id, MessageRole::User, user_text));
                cx.notify();
            }
        }
    }

    fn append_thinking_delta(last: &mut ChatMessage, td: &str) {
        let mut s = String::with_capacity(last.thinking.len() + td.len());
        s.push_str(last.thinking.as_ref());
        s.push_str(td);
        last.thinking = SharedString::from(s);
        if let Some(ProcessStep::Thinking(prev_t)) = last.process_steps.last_mut() {
            let mut next = String::with_capacity(prev_t.len() + td.len());
            next.push_str(prev_t.as_ref());
            next.push_str(td);
            *prev_t = SharedString::from(next);
        } else {
            last.process_steps.push(ProcessStep::Thinking(SharedString::from(td.to_string())));
        }
    }

    fn handle_sse_agent_end(&mut self, duration_ms: Option<u64>, cx: &mut Context<Self>) {
        if self.suppress_next_prompt_reload { return; }
        for bg in &mut self.background_task_runs {
            if bg.source.as_deref() == Some("agy") && bg.is_active() { bg.state = "complete".into(); }
        }
        for m in &mut self.messages {
            if m.role == MessageRole::Assistant { m.is_streaming = false; }
        }
        if let Some(last) = self.messages.last_mut().filter(|m| m.role == MessageRole::Assistant) {
            if last.timestamp.as_ref() == "streaming" || last.timestamp.is_empty() {
                last.timestamp = current_local_hhmm();
            }
            if let Some(ms) = duration_ms { last.turn_duration_ms = Some(ms); }
            let extracted = extract_artifacts_from_markdown(&last.content, self.active_session_id.as_deref());
            if !extracted.is_empty() {
                for art in extracted {
                    if let Some(ex) = self.artifacts.iter_mut().find(|a| a.identifier == art.identifier) {
                        ex.version += 1;
                        ex.previous_content = Some(std::mem::replace(&mut ex.content, art.content));
                        ex.title = art.title;
                    } else {
                        self.active_artifact_id = Some(art.identifier.clone());
                        self.artifacts.push(art);
                    }
                }
                self.open_right_tab(RightPanelTab::Artifact, cx);
            }
        }
    }

    fn handle_sse_prompt_done(&mut self, cx: &mut Context<Self>) {
        if self.suppress_next_prompt_reload {
            self.suppress_next_prompt_reload = false;
            self.is_agent_running = false;
            self.is_compacting = false;
            self.retry_status = None;
            self.continuing_msg_id = None;
            self.continuing_prefix_text.clear();
            cx.notify();
            return;
        }
        let was_running = std::mem::replace(&mut self.is_agent_running, false);
        self.is_compacting = false;
        self.retry_status = None;
        self.continuing_msg_id = None;
        self.continuing_prefix_text.clear();
        for m in &mut self.messages {
            if m.role == MessageRole::Assistant {
                m.is_streaming = false;
                for tc in &mut m.tool_calls { tc.is_running = false; }
                for step in &mut m.process_steps {
                    if let ProcessStep::ToolCall(tc) = step { tc.is_running = false; }
                }
            }
        }
        if let Some(last) = self.messages.last_mut().filter(|m| m.role == MessageRole::Assistant) {
            if last.timestamp.as_ref() == "streaming" || last.timestamp.is_empty() {
                last.timestamp = current_local_hhmm();
            }
        }
        if was_running {
            self.trigger_desktop_notification(
                crate::i18n::tr(self.locale, "notify.taskCompleteTitle"),
                crate::i18n::tr(self.locale, "notify.taskCompleteBody"),
            );
        }
        if self.outbox.is_empty() {
            if let Some(sid) = self.active_session_id.clone() {
                let (client, entity) = (self.client.clone(), cx.entity().clone());
                cx.spawn(async move |_, cx| {
                    let (session_res, state_res) = futures::join!(
                        client.get_session(&sid),
                        async { client.get_agent_state(&sid).await.ok() },
                    );
                    let _ = entity.update(cx, |this, cx| {
                        if this.active_session_id.as_deref() == Some(sid.as_str()) && !this.is_agent_running {
                            if let Some(st_val) = state_res { this.apply_agent_state_response(&st_val); }
                            if let Ok(payload) = session_res {
                                if let Some(path_str) = this.sessions.iter().find(|s| s.id == sid).and_then(|s| s.path.as_deref()) {
                                    let (_, siblings) = parse_session_jsonl_with_siblings(&PathBuf::from(path_str), None, &mut this.controller.next_local_msg_id);
                                    this.branch_siblings = siblings;
                                }
                                let parsed = parse_session_messages(&payload, &mut this.controller.next_local_msg_id);
                                if !parsed.is_empty() { this.merge_parsed_messages(parsed); }
                                this.apply_payload_stats_and_ctx(&payload);
                            }
                        }
                        cx.notify();
                    });
                }).detach();
            }
        }
        self.flush_next_outbox(cx);
    }

    fn handle_sse_message_start(&mut self, message: Option<Value>, cx: &mut Context<Self>) {
        let role = message.as_ref().and_then(|m| m.get("role")).and_then(Value::as_str).unwrap_or("assistant");
        if role == "user" {
            if let Some(msg_val) = message.as_ref() { self.push_sse_user_message_if_absent(msg_val, 3, cx); }
            return;
        }
        if role != "assistant" { return; }

        let model_label = message.as_ref()
            .and_then(|m| m.get("model").or_else(|| m.get("modelId")))
            .and_then(Value::as_str)
            .map(|s| SharedString::from(s.to_string()))
            .or_else(|| self.selected_model.as_ref().map(ModelInfo::display_label));
        let (snap_text, snap_thinking, snap_tools, snap_steps) = message.as_ref()
            .map(|m| parse_message_content(m.get("content")))
            .unwrap_or_else(|| (String::new(), String::new(), Vec::new(), Vec::new()));

        if let Some(last) = self.messages.last_mut().filter(|m| m.role == MessageRole::Assistant) {
            let is_continuing = self.continuing_msg_id == Some(last.id);
            let was_placeholder = last.timestamp.as_ref() == "sending"
                && last.content.is_empty() && last.thinking.is_empty()
                && last.process_steps.is_empty() && last.tool_calls.is_empty();
            let was_streaming = last.is_streaming;
            if was_placeholder {
                last.timestamp = SharedString::from("streaming");
                if let Some(lbl) = model_label.clone() { last.model_label = Some(lbl); }
            } else if last.model_label.is_none() {
                last.model_label = model_label.clone();
            }
            if is_continuing {
                last.error_message = None;
                last.stop_reason = None;
            } else if !last.content.trim().is_empty() && !was_streaming {
                let intermediate = std::mem::take(&mut last.content);
                last.process_steps.push(ProcessStep::Thinking(SharedString::from(intermediate)));
            }
            if !snap_text.is_empty() && !is_continuing { last.content = snap_text; }
            if !snap_thinking.is_empty() {
                if last.thinking.is_empty() {
                    last.thinking = SharedString::from(snap_thinking);
                } else if !last.thinking.as_ref().ends_with(&snap_thinking) {
                    last.thinking = SharedString::from(format!("{}\n{snap_thinking}", last.thinking));
                }
            }
            if !snap_steps.is_empty() {
                if last.process_steps.is_empty() {
                    last.process_steps = snap_steps;
                } else {
                    for step in snap_steps {
                        if let ProcessStep::Thinking(t) = step {
                            if !t.trim().is_empty() && !matches!(last.process_steps.last(), Some(ProcessStep::Thinking(prev)) if prev.as_ref() == t.as_ref()) {
                                last.process_steps.push(ProcessStep::Thinking(t));
                            }
                        }
                    }
                }
            }
            if !snap_tools.is_empty() && last.tool_calls.is_empty() { last.tool_calls = snap_tools; }
            last.is_streaming = true;
            if !was_streaming && !was_placeholder { last.process_message_count += 1; }
            if last.model_label.is_none() { last.model_label = model_label; }
            cx.notify();
            return;
        }

        for m in &mut self.messages { m.is_streaming = false; }
        let id = self.controller.alloc_msg_id();
        let mut msg = ChatMessage::simple(id, MessageRole::Assistant, snap_text);
        msg.model_label = model_label;
        msg.timestamp = SharedString::from("streaming");
        msg.thinking = SharedString::from(snap_thinking);
        msg.process_steps = snap_steps;
        msg.tool_calls = snap_tools;
        msg.is_streaming = true;
        self.messages.push(msg);
    }

    fn handle_sse_message_update(
        &mut self,
        assistant_message_event: Option<Value>,
        delta: Option<String>,
        thinking_delta: Option<String>,
    ) {
        let ev_type = assistant_message_event.as_ref().and_then(|ev| ev.get("type")).and_then(Value::as_str).unwrap_or("");
        if self.messages.last().map_or(true, |m| m.role != MessageRole::Assistant) {
            let id = self.controller.alloc_msg_id();
            let mut msg = ChatMessage::simple(id, MessageRole::Assistant, String::new());
            msg.model_label = self.selected_model.as_ref().map(ModelInfo::display_label);
            msg.timestamp = SharedString::from("streaming");
            msg.is_streaming = true;
            self.messages.push(msg);
        }
        let Some(last) = self.messages.last_mut() else { return; };
        last.is_streaming = true;
        if matches!(ev_type, "start" | "thinking_start" | "text_start") {
            if let Some(prev_err) = last.error_message.take() {
                last.process_steps.push(ProcessStep::Thinking(SharedString::from(format!("⚠️ {prev_err}"))));
                last.stop_reason = None;
            }
        }
        match ev_type {
            "thinking_start" => {
                if self.continuing_msg_id != Some(last.id) && !last.content.trim().is_empty() {
                    let intermediate = std::mem::take(&mut last.content);
                    last.process_steps.push(ProcessStep::Thinking(SharedString::from(intermediate)));
                }
                if !matches!(last.process_steps.last(), Some(ProcessStep::Thinking(t)) if t.trim().is_empty()) {
                    last.process_steps.push(ProcessStep::Thinking(SharedString::default()));
                }
            }
            "thinking_delta" => {
                if let Some(td) = assistant_message_event.as_ref().and_then(|ev| ev.get("delta")).and_then(Value::as_str) {
                    Self::append_thinking_delta(last, td);
                }
            }
            "thinking_end" => {
                if let Some(full) = assistant_message_event.as_ref().and_then(|ev| ev.get("content")).and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    if let Some(ProcessStep::Thinking(prev_t)) = last.process_steps.last_mut() {
                        *prev_t = SharedString::from(full.to_string());
                    } else if !last.process_steps.iter().rev().take(3).any(|s| matches!(s, ProcessStep::Thinking(p) if p.as_ref() == full)) {
                        last.process_steps.push(ProcessStep::Thinking(SharedString::from(full.to_string())));
                    }
                } else if matches!(last.process_steps.last(), Some(ProcessStep::Thinking(t)) if t.trim().is_empty()) {
                    last.process_steps.pop();
                }
            }
            "text_start" => {
                if self.continuing_msg_id == Some(last.id) {
                    last.content = self.continuing_prefix_text.clone();
                } else if !last.content.trim().is_empty() {
                    let intermediate = std::mem::take(&mut last.content);
                    last.process_steps.push(ProcessStep::Thinking(SharedString::from(intermediate)));
                } else {
                    last.content.clear();
                }
            }
            "text_delta" => {
                if let Some(d) = assistant_message_event.as_ref().and_then(|ev| ev.get("delta")).and_then(Value::as_str) {
                    last.content.push_str(d);
                }
            }
            "text_end" => {
                if let Some(full) = assistant_message_event.as_ref().and_then(|ev| ev.get("content")).and_then(Value::as_str) {
                    last.content = if self.continuing_msg_id == Some(last.id) {
                        format!("{}{}", self.continuing_prefix_text, full)
                    } else { full.to_string() };
                }
            }
            "toolcall_start" | "toolcall_delta" | "toolcall_end" | "start" | "done" => {}
            "error" => {
                if let Some(err_str) = assistant_message_event.as_ref()
                    .and_then(|ev| ev.get("errorMessage").or_else(|| ev.get("error")).or_else(|| ev.get("message")))
                    .and_then(Value::as_str)
                {
                    last.stop_reason = Some(SharedString::from("error"));
                    last.error_message = Some(SharedString::from(err_str.to_string()));
                }
            }
            _ => {
                if let Some(td) = thinking_delta { Self::append_thinking_delta(last, &td); }
                else if let Some(d) = delta { last.content.push_str(&d); }
            }
        }
    }

    fn handle_sse_message_end(&mut self, message: Option<Value>, cx: &mut Context<Self>) {
        let role = message.as_ref().and_then(|m| m.get("role")).and_then(Value::as_str).unwrap_or("assistant");
        match role {
            "toolResult" | "tool" => {
                if let Some(msg_val) = message.as_ref() {
                    let tool_call_id = msg_val.get("toolCallId").and_then(Value::as_str).unwrap_or("");
                    let mut resolved_name = msg_val.get("toolName").and_then(Value::as_str).unwrap_or("").to_string();
                    let is_error = msg_val.get("isError").and_then(Value::as_bool).unwrap_or(false);
                    let output_text = flatten_content_text(msg_val.get("content"));
                    let details_val = msg_val.get("details");
                    let subagent_sid = extract_subagent_session_id(details_val);
                    self.update_tool_call_in_last_msg(tool_call_id, true, |tc| {
                        if resolved_name.is_empty() { resolved_name = tc.name.to_string(); }
                        tc.is_running = false;
                        tc.is_error = is_error;
                        if !output_text.is_empty() { tc.output = SharedString::from(output_text.clone()); }
                        if subagent_sid.is_some() { tc.subagent_session_id = subagent_sid.clone(); }
                    });
                    if let Some(d) = details_val.filter(|d| d.get("kind").and_then(Value::as_str) == Some("pi-web-subagent")) {
                        self.apply_pi_web_subagent_details(tool_call_id, d, is_error);
                    }
                    if !is_error && (resolved_name == "todo" || details_val.and_then(|d| d.get("tasks")).is_some()) {
                        self.apply_todo_tool_result(details_val, &output_text, cx);
                    }
                }
                cx.notify();
                return;
            }
            "custom" | "notice" => {
                if let Some(msg_val) = message.as_ref() {
                    let txt = flatten_content_text(msg_val.get("content"));
                    if !txt.trim().is_empty() {
                        let id = self.controller.alloc_msg_id();
                        self.messages.push(ChatMessage::simple(id, MessageRole::Notice, txt));
                        cx.notify();
                    }
                }
                return;
            }
            "user" => {
                if let Some(msg_val) = message.as_ref() { self.push_sse_user_message_if_absent(msg_val, 4, cx); }
                return;
            }
            "assistant" => {}
            _ => return,
        }

        let mut pending_turn_ctx: Option<u64> = None;
        if let Some(last) = self.messages.last_mut().filter(|m| m.role == MessageRole::Assistant) {
            if let Some(msg_val) = message.as_ref() {
                let sr_str = msg_val.get("stopReason").and_then(Value::as_str);
                if let Some(sr) = sr_str { last.stop_reason = Some(SharedString::from(sr.to_string())); }
                if let Some(em) = msg_val.get("errorMessage").or_else(|| msg_val.get("error")).and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    last.error_message = Some(SharedString::from(em.to_string()));
                } else if sr_str != Some("error") {
                    if let Some(prev_err) = last.error_message.take() {
                        last.process_steps.push(ProcessStep::Thinking(SharedString::from(format!("⚠️ {prev_err}"))));
                    }
                }
                if let Some(turn_u) = extract_turn_usage(msg_val) { merge_turn_usage(&mut last.turn_usage, turn_u); }
                for img_att in crate::client::session_controller::extract_image_attachments_from_content(msg_val.get("content")) {
                    if !last.attachments.iter().any(|e| e.local_path.is_some() && e.local_path == img_att.local_path) {
                        last.attachments.push(img_att);
                    }
                }
                if let Some(u) = msg_val.get("usage") {
                    let sum = ["input", "output", "cacheRead", "cacheWrite"].iter().map(|k| u.get(*k).and_then(Value::as_u64).unwrap_or(0)).sum::<u64>();
                    if sum > 0 { pending_turn_ctx = Some(sum); }
                }
                if let Some(completed) = parse_session_messages(&json!({ "messages": [msg_val] }), &mut self.controller.next_local_msg_id).into_iter().next() {
                    if !completed.content.is_empty() {
                        if self.continuing_msg_id == Some(last.id) {
                            last.content = format!("{}{}", self.continuing_prefix_text, completed.content);
                            self.continuing_prefix_text = last.content.clone();
                        } else {
                            last.content = completed.content;
                        }
                    }
                }
            }
            if !self.is_compacting { last.is_streaming = false; }
            if last.timestamp.as_ref() == "streaming" || last.timestamp.is_empty() {
                last.timestamp = current_local_hhmm();
            }
        }
        if let Some(turn_ctx) = pending_turn_ctx { self.apply_context_tokens(turn_ctx); }
    }

    fn handle_sse_tool_start(&mut self, tool_call_id: String, tool_name: String, args: Option<Value>) {
        if tool_name == "todo" {
            self.todos_from_tool = true;
            if let Some(ref a) = args {
                if matches!(a.get("action").and_then(Value::as_str).unwrap_or(""), "create" | "update" | "list") {
                    self.todos_hidden = false;
                    self.todos_hidden_session = None;
                }
                if let Some(id_str) = a.get("id").and_then(|v| match v {
                    Value::Number(n) => Some(n.to_string()),
                    Value::String(s) => Some(s.trim_start_matches('#').to_string()),
                    _ => None,
                }).filter(|s| !s.is_empty()) {
                    self.dismissed_todo_ids.remove(&id_str);
                }
                apply_optimistic_todo_args(&mut self.todos, a);
                self.prune_dismissed_todos();
            }
        }
        if matches!(tool_name.as_str(), "Agent" | "subagent" | "subagent_launch") {
            let is_builtin = tool_name == "Agent";
            let agent_lbl = args.as_ref().and_then(|a| {
                if is_builtin { a.get("subagent_type") } else { a.get("agent").or_else(|| a.get("key")) }
            }).and_then(Value::as_str).unwrap_or(if is_builtin { "general-purpose" } else { "subagent" }).to_string();
            self.tool_subagent_runs.retain(|r| r.id != tool_call_id);
            let mut run = SubagentRunInfo::simple(tool_call_id.clone(), "subagent", agent_lbl, "running".into());
            run.model = args.as_ref().and_then(|a| a.get("model").and_then(Value::as_str)).map(String::from);
            run.progress_text = args.as_ref()
                .and_then(|a| a.get("description").or_else(|| a.get("task")).or_else(|| a.get("prompt")).and_then(Value::as_str))
                .map(|t| t.chars().take(80).collect());
            run.session_id = args.as_ref().and_then(|a| a.get("resume").and_then(Value::as_str)).filter(|s| !s.trim().is_empty()).map(String::from);
            self.tool_subagent_runs.push(run);
        } else if let Some(ref a) = args {
            if ["background", "isDaemon", "IsDaemon"].iter().any(|k| a.get(*k).and_then(Value::as_bool).unwrap_or(false)) {
                let lbl = a.get("toolSummary").or_else(|| a.get("description")).or_else(|| a.get("command")).or_else(|| a.get("CommandLine"))
                    .and_then(Value::as_str).map(|s| s.chars().take(64).collect()).unwrap_or_else(|| tool_name.clone());
                self.background_task_runs.retain(|r| r.id != tool_call_id);
                let mut bg = SubagentRunInfo::simple(tool_call_id.clone(), "background_task", lbl, "running".into());
                bg.current_tool = Some(tool_name.clone());
                bg.source = Some("tool".into());
                self.background_task_runs.push(bg);
            }
        }
        if let Some(last) = self.messages.last_mut() {
            if !last.content.trim().is_empty() {
                let intermediate = std::mem::take(&mut last.content);
                last.process_steps.push(ProcessStep::Thinking(SharedString::from(intermediate)));
            }
            let tc = ToolCallItem {
                id: SharedString::from(tool_call_id),
                name: SharedString::from(tool_name.clone()),
                arguments: flatten_tool_args(args.as_ref()),
                output: SharedString::default(),
                diff_patch: build_diff_from_tool(&tool_name, args.as_ref(), None),
                subagent_session_id: None,
                is_running: true,
                is_error: false,
                expanded: false,
            };
            last.process_steps.push(ProcessStep::ToolCall(tc.clone()));
            last.tool_calls.push(tc);
        }
    }

    fn handle_sse_tool_end(
        &mut self,
        tool_call_id: String,
        tool_name: String,
        result: Option<Value>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let details_val = result.as_ref().and_then(|v| v.get("details"));
        let out_content = result.as_ref().map(|v| flatten_content_text(v.get("content"))).unwrap_or_default();
        if tool_name == "todo" { self.apply_todo_tool_result(details_val, &out_content, cx); }
        let subagent_sid = extract_subagent_session_id(details_val);
        if let Some(d) = details_val.filter(|d| d.get("kind").and_then(Value::as_str) == Some("pi-web-subagent")) {
            self.apply_pi_web_subagent_details(&tool_call_id, d, is_error);
        } else if let Some(run) = self.tool_subagent_runs.iter_mut().find(|r| r.id == tool_call_id) {
            run.state = if is_error { "failed" } else { "complete" }.into();
            run.current_tool = None;
        }
        if let Some(bg) = self.background_task_runs.iter_mut().find(|r| r.id == tool_call_id) {
            bg.state = if is_error { "failed" } else { "complete" }.into();
            bg.current_tool = None;
            if !out_content.trim().is_empty() {
                bg.output_tail = out_content.lines().map(String::from).rev().take(120).collect::<Vec<_>>().into_iter().rev().collect();
                bg.progress_text = bg.output_tail.last().map(|l| l.chars().take(120).collect());
            }
        }
        if !is_error && tool_name == "bg_run" {
            let job_id = details_val.and_then(|d| d.get("id").and_then(Value::as_str)).map(String::from)
                .or_else(|| out_content.strip_prefix("Started ").and_then(|s| s.split(';').next()).map(|s| s.trim().to_string()));
            let log_path = details_val.and_then(|d| d.get("log").and_then(Value::as_str)).map(String::from)
                .or_else(|| out_content.split("log: ").nth(1).and_then(|s| s.split('.').next()).map(|s| s.trim().to_string()));
            if let Some(jid) = job_id.filter(|s| !s.is_empty()) {
                let cmd = self.messages.last().and_then(|m| m.tool_calls.iter().find(|t| t.id.as_ref() == tool_call_id))
                    .and_then(|tc| tc.arguments.iter().find(|(k, _)| k.as_ref() == "command").map(|(_, v)| v.chars().take(48).collect::<String>()));
                let label = match cmd { Some(c) if !c.is_empty() => format!("{jid} · {c}"), _ => jid.clone() };
                self.background_task_runs.retain(|r| r.id != jid);
                let mut bg = SubagentRunInfo::simple(jid, "background_task", label, "running".into());
                bg.current_tool = Some("bg_run".into());
                bg.progress_text = Some("Running in background…".into());
                bg.source = Some("pi-background".into());
                bg.log_path = log_path;
                self.background_task_runs.push(bg);
            }
        } else if !is_error && tool_name == "bash" {
            if let Some(jid) = out_content.split("moved to the background as ").nth(1)
                .and_then(|a| a.split(['.', ' ', '\n']).next()).filter(|s| !s.is_empty())
            {
                let log_path = out_content.lines().rev().find_map(|l| l.strip_prefix("log: ")).map(|s| s.trim().to_string());
                self.background_task_runs.retain(|r| r.id != jid);
                let mut bg = SubagentRunInfo::simple(jid.to_string(), "background_task", jid.to_string(), "running".into());
                bg.current_tool = Some("bash".into());
                bg.progress_text = Some("Moved to background…".into());
                bg.source = Some("pi-background".into());
                bg.log_path = log_path;
                self.background_task_runs.push(bg);
            }
        } else if !is_error && tool_name == "bg_kill" {
            if let Some(tid) = self.messages.last().and_then(|m| m.tool_calls.iter().find(|t| t.id.as_ref() == tool_call_id))
                .and_then(|tc| tc.arguments.iter().find(|(k, _)| k.as_ref() == "id").map(|(_, v)| v.to_string()))
            {
                if let Some(bg) = self.background_task_runs.iter_mut().find(|r| r.id == tid) {
                    bg.state = "stopped".into();
                    bg.current_tool = None;
                }
            }
        }
        let extra_diff = (tool_name == "edit").then(|| build_diff_from_tool(&tool_name, None, details_val)).flatten();
        let text = if !out_content.is_empty() {
            out_content
        } else {
            result.as_ref().map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).unwrap_or_default()
        };
        self.update_tool_call_in_last_msg(&tool_call_id, false, |tc| {
            tc.is_running = false;
            tc.is_error = is_error;
            if tc.diff_patch.is_none() { tc.diff_patch = extra_diff.clone(); }
            if subagent_sid.is_some() { tc.subagent_session_id = subagent_sid.clone(); }
            if !text.is_empty() { tc.output = SharedString::from(text.clone()); }
        });
    }

    fn handle_sse_ui_request(&mut self, payload: Value, cx: &mut Context<Self>) {
        match payload.get("method").and_then(Value::as_str).unwrap_or("") {
            "setWidget" => {
                let key = payload.get("widgetKey").or_else(|| payload.get("key")).and_then(Value::as_str).unwrap_or("");
                let lines: Vec<String> = payload.get("widgetLines").or_else(|| payload.get("lines")).and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                if key == "subagent-async" {
                    if lines.is_empty() { self.subagent_runs.clear(); }
                    else if let Some(runs) = parse_subagent_async_json_widget(&lines) { self.subagent_runs = runs; }
                    if self.focused_sub_run_id.is_some() { self.refresh_focused_sub_run_data(cx); }
                } else if key == "background-tasks" {
                    if lines.is_empty() { self.background_task_runs.clear(); }
                    else if let Some(runs) = crate::client::session_controller::parse_background_tasks_widget(&lines) { self.background_task_runs = runs; }
                    if self.focused_sub_run_id.is_some() { self.refresh_focused_sub_run_data(cx); }
                } else if key == "agy-link-state" {
                    self.agy_link_loading = false;
                    self.settings_deleting_keys.retain(|k| !k.starts_with("agy:"));
                    if lines.is_empty() {
                        self.agy_link_state = None;
                    } else if let Some(parsed) = crate::client::session_controller::parse_agy_link_widget_lines(&lines) {
                        if self.agy_link_copy_auth_url_pending {
                            if let Some(url) = parsed.pending_auth_url.as_ref().filter(|u| !u.trim().is_empty()) {
                                cx.write_to_clipboard(gpui_kit::gpui::ClipboardItem::new_string(url.clone()));
                                self.agy_link_copy_auth_url_pending = false;
                                self.agy_link_auth_copied = true;
                                self.status_banner = Some(SharedString::from("Copied Google OAuth login link to clipboard."));
                            }
                        }
                        let catalog_changed = self.agy_link_state.as_ref().map_or(true, |prev| {
                            prev.active_account_id != parsed.active_account_id
                                || prev.available_models != parsed.available_models
                                || prev.settings.hidden_models != parsed.settings.hidden_models
                                || prev.settings.selected_models != parsed.settings.selected_models
                                || prev.settings.auto_compact_override != parsed.settings.auto_compact_override
                                || prev.settings.effective_compact_limit != parsed.settings.effective_compact_limit
                        });
                        let new_limit = parsed.settings.effective_compact_limit;
                        if new_limit > 0 {
                            for m in &mut self.models {
                                if m.provider == "agy-link" {
                                    m.context_window = Some(new_limit);
                                }
                            }
                            if let Some(sel) = self.selected_model.as_mut().filter(|m| m.provider == "agy-link") {
                                sel.context_window = Some(new_limit);
                            }
                        }
                        self.agy_link_state = Some(parsed);
                        self.sync_agy_selected_model_visibility(cx);
                        self.sync_stats_context_window();
                        if catalog_changed {
                            self.refresh_available_models_async(cx);
                            self.refresh_enabled_models_async(cx);
                            if let Some(sid) = self.active_session_id.clone() {
                                self.sync_active_agent_state(sid, cx);
                            }
                        }
                    }
                } else if key.contains("todo") {
                    let parsed = parse_todo_widget_lines(&lines);
                    if !self.todos_from_tool && (!parsed.is_empty() || lines.is_empty()) { self.set_todos(parsed); }
                }
            }
            "setStatus" => {
                let key = payload.get("statusKey").and_then(Value::as_str).unwrap_or("");
                let txt = payload.get("statusText").and_then(Value::as_str);
                if key.starts_with("subagent") { self.subagent_status_text = txt.map(String::from); }
                else if key == "agy-link" { self.agy_link_status_text = txt.filter(|s| !s.trim().is_empty()).map(String::from); }
            }
            "notify" => {
                if let Some(msg) = payload.get("message").and_then(Value::as_str) {
                    let ntype = payload.get("notifyType").and_then(Value::as_str).unwrap_or("info");
                    let suppress = ntype == "info" && (self.suppress_next_prompt_reload || self.agy_link_loading);
                    if !suppress && matches!(ntype, "error" | "warning" | "info") {
                        self.status_banner = Some(SharedString::from(msg.lines().take(3).collect::<Vec<_>>().join(" | ")));
                    }
                }
            }
            _ => {
                if let Ok(req) = serde_json::from_value::<ExtensionUiRequest>(payload) {
                    let body = req.title.as_deref().or(req.message.as_deref()).unwrap_or("");
                    self.trigger_desktop_notification(crate::i18n::tr(self.locale, "notify.attentionTitle"), body);
                    self.push_extension_dialog(req);
                }
            }
        }
    }

    fn apply_sse_event(&mut self, event: AgentSseEvent, cx: &mut Context<Self>) {
        match event {
            AgentSseEvent::Connected { is_streaming } => {
                if is_streaming && !self.suppress_next_prompt_reload {
                    self.is_agent_running = true;
                    if let Some(sid) = self.active_session_id.clone() { self.sync_active_agent_state(sid, cx); }
                }
            }
            AgentSseEvent::AgentStart | AgentSseEvent::TurnStart => {
                if !self.suppress_next_prompt_reload { self.is_agent_running = true; }
            }
            AgentSseEvent::AgentEnd { duration_ms } | AgentSseEvent::TurnEnd { duration_ms, .. } => {
                self.handle_sse_agent_end(duration_ms, cx);
            }
            AgentSseEvent::PromptDone | AgentSseEvent::AgentSettled => {
                self.handle_sse_prompt_done(cx);
                return;
            }
            AgentSseEvent::MessageStart { message } => {
                self.handle_sse_message_start(message, cx);
            }
            AgentSseEvent::MessageUpdate { assistant_message_event, delta, thinking_delta } => {
                self.handle_sse_message_update(assistant_message_event, delta, thinking_delta);
            }
            AgentSseEvent::MessageEnd { message } => {
                self.handle_sse_message_end(message, cx);
            }
            AgentSseEvent::ToolExecutionStart { tool_call_id, tool_name, args } => {
                self.handle_sse_tool_start(tool_call_id, tool_name, args);
            }
            AgentSseEvent::ToolExecutionUpdate { tool_call_id, partial_result } => {
                let details_val = partial_result.as_ref().and_then(|v| v.get("details"));
                let subagent_sid = extract_subagent_session_id(details_val);
                if let Some(d) = details_val.filter(|d| d.get("kind").and_then(Value::as_str) == Some("pi-web-subagent")) {
                    self.apply_pi_web_subagent_details(&tool_call_id, d, false);
                }
                if let Some(run) = self.tool_subagent_runs.iter_mut().find(|r| r.id == tool_call_id) {
                    if let Some(prog) = details_val.and_then(|d| d.get("results")).and_then(Value::as_array).and_then(|a| a.first()).and_then(|r| r.get("progress")) {
                        run.current_tool = prog.get("currentTool").and_then(Value::as_str).map(String::from);
                        run.tool_count = prog.get("toolCount").and_then(Value::as_u64);
                        run.turn_count = prog.get("turnCount").and_then(Value::as_u64);
                        if let Some(m) = prog.get("model").and_then(Value::as_str) { run.model = Some(m.to_string()); }
                    }
                }
                let out_str = partial_result.as_ref().map(|v| {
                    let txt = flatten_content_text(v.get("content"));
                    if !txt.trim().is_empty() { txt } else { v.as_str().map(String::from).unwrap_or_default() }
                }).unwrap_or_default();
                self.update_tool_call_in_last_msg(&tool_call_id, false, |tc| {
                    if !out_str.is_empty() { tc.output = SharedString::from(out_str.clone()); }
                    if subagent_sid.is_some() { tc.subagent_session_id = subagent_sid.clone(); }
                });
            }
            AgentSseEvent::ToolExecutionEnd { tool_call_id, tool_name, result, is_error } => {
                self.handle_sse_tool_end(tool_call_id, tool_name, result, is_error, cx);
            }
            AgentSseEvent::ExtensionUiRequest { payload } => {
                self.handle_sse_ui_request(payload, cx);
            }
            AgentSseEvent::CompactionStart => {
                let active_turn = self.is_agent_running
                    && self.messages.last().is_some_and(|l| l.role == MessageRole::Assistant && l.is_streaming);
                self.is_compacting = true;
                self.is_agent_running = true;
                let step = CompactionStep { summary_markdown: String::new(), tokens_before: None, read_files: Vec::new(), modified_files: Vec::new(), is_running: true };
                if active_turn {
                    if let Some(last) = self.messages.last_mut() {
                        if !last.content.trim().is_empty() {
                            let inter = std::mem::take(&mut last.content);
                            last.process_steps.push(ProcessStep::Thinking(SharedString::from(inter)));
                        }
                        last.process_steps.push(ProcessStep::Compaction(step));
                        cx.notify();
                        return;
                    }
                }
                for m in &mut self.messages { m.is_streaming = false; }
                let id = self.controller.alloc_msg_id();
                let mut msg = ChatMessage::simple(id, MessageRole::System, String::new());
                msg.process_steps = vec![ProcessStep::Compaction(step)];
                msg.is_streaming = true;
                self.messages.push(msg);
            }
            AgentSseEvent::CompactionEnd { summary, result, aborted, error_message } => {
                self.is_compacting = false;
                let was_aborted = aborted.unwrap_or(false);
                if let Some(err) = error_message {
                    let msg = format!("Compaction failed: {err}");
                    self.record_assistant_error(msg.clone());
                    self.show_error_toast(msg, cx);
                }
                let raw_summary = summary.or_else(|| result.as_ref().and_then(|r| r.get("summary")).and_then(Value::as_str).map(String::from)).unwrap_or_default();
                let tokens_before = result.as_ref().and_then(|r| r.get("tokensBefore")).and_then(Value::as_u64);
                let (summary_markdown, read_files, modified_files) = parse_compaction_summary(&raw_summary);
                let mut remove_empty_system_idx: Option<usize> = None;
                for (msg_idx, msg) in self.messages.iter_mut().enumerate().rev() {
                    if let Some(step_pos) = msg.process_steps.iter().rposition(|s| matches!(s, ProcessStep::Compaction(c) if c.is_running)) {
                        if was_aborted {
                            msg.process_steps.remove(step_pos);
                            if msg.role == MessageRole::System && msg.process_steps.is_empty() && msg.content.trim().is_empty() {
                                remove_empty_system_idx = Some(msg_idx);
                            }
                        } else if let ProcessStep::Compaction(c) = &mut msg.process_steps[step_pos] {
                            c.is_running = false;
                            c.summary_markdown = summary_markdown;
                            c.tokens_before = tokens_before;
                            c.read_files = read_files;
                            c.modified_files = modified_files;
                        }
                        if msg.role == MessageRole::System {
                            msg.is_streaming = false;
                            if !self.messages.iter().any(|m| m.role == MessageRole::Assistant && m.is_streaming) {
                                self.is_agent_running = false;
                            }
                        }
                        break;
                    }
                }
                if let Some(idx) = remove_empty_system_idx {
                    self.messages.remove(idx);
                }
                if self.status_banner.as_deref() == Some("Compacting session context...") { self.status_banner = None; }
                if !was_aborted {
                    self.stats.context_tokens = None;
                    self.stats.context_used_pct = 0.0;
                    if let Some(sid) = self.active_session_id.clone() { self.sync_active_agent_state(sid, cx); }
                }
            }
            AgentSseEvent::AutoRetryStart { attempt, max_attempts, .. } => {
                self.archive_last_assistant_error();
                let att = attempt.unwrap_or(1);
                self.retry_status = Some(SharedString::from(match max_attempts {
                    Some(max) => format!("{att}/{max}"),
                    None => att.to_string(),
                }));
            }
            AgentSseEvent::AutoRetryEnd { success, final_error, error_message } => {
                self.retry_status = None;
                self.continuing_msg_id = None;
                self.continuing_prefix_text.clear();
                if success == Some(false) {
                    if let Some(err) = final_error.or(error_message).filter(|s| !s.trim().is_empty()) {
                        self.record_assistant_error(err);
                    }
                } else if success == Some(true) {
                    self.archive_last_assistant_error();
                }
            }
            AgentSseEvent::PromptError { error_message } | AgentSseEvent::StartupError { error_message } => {
                self.is_agent_running = false;
                self.retry_status = None;
                self.continuing_msg_id = None;
                self.continuing_prefix_text.clear();
                self.record_assistant_error(error_message.unwrap_or_else(|| "Request failed".to_string()));
            }
            AgentSseEvent::ExtensionError { error } => {
                self.record_assistant_error(error.unwrap_or_else(|| "Extension error".to_string()));
            }
            AgentSseEvent::Unknown => {}
        }
        cx.notify();
    }

    /// Route an `extension_ui_request` into app state. Extension dialogs are queued so
    /// the questionnaire renders one at a time, and an `ask_user_question` dialog is
    /// matched to its tool call so it submits the canonical answer envelope.
    ///
    /// Identical repeated questions or retried requests are automatically deduplicated.
    fn push_extension_dialog(&mut self, req: ExtensionUiRequest) {
        if req.method == "ask_user_question" {
            self.questionnaire_request_id = Some(req.request_id.clone());
        }

        let is_duplicate_id = self
            .pending_ui_request
            .as_ref()
            .map(|p| p.request_id == req.request_id)
            .unwrap_or(false)
            || self.dialog_queue.iter().any(|r| r.request_id == req.request_id);

        let same_content = |p: &ExtensionUiRequest| {
            p.method == req.method
                && p.title == req.title
                && p.message == req.message
                && p.options == req.options
                && p.questions.len() == req.questions.len()
                && p.questions
                    .iter()
                    .zip(req.questions.iter())
                    .all(|(a, b)| a.question.trim().eq_ignore_ascii_case(b.question.trim()))
        };
        let is_duplicate_content =
            self.pending_ui_request.as_ref().is_some_and(same_content)
                || self.dialog_queue.iter().any(same_content);

        if !is_duplicate_id && !is_duplicate_content {
            if self.pending_ui_request.is_none() {
                self.pending_ui_request = Some(req);
            } else {
                self.dialog_queue.push(req);
            }
        }
    }

    pub fn complete_pending_ui_request(&mut self, cx: &mut Context<Self>) {
        self.pending_ui_request = None;
        self.questionnaire_request_id = None;
        if !self.dialog_queue.is_empty() {
            let next = self.dialog_queue.remove(0);
            self.pending_ui_request = Some(next);
        }
        cx.notify();
    }

    pub fn has_agy_link_installed(&self) -> bool {
        if self.agy_link_state.is_some()
            || self.models.iter().any(|m| m.provider == "agy-link")
            || self.plugins.iter().any(|p| {
                p.enabled
                    && (p.name.to_ascii_lowercase().contains("pi-agy-link")
                        || p.source.to_ascii_lowercase().contains("pi-agy-link"))
            })
        {
            return true;
        }
        let has_ext_entry = |dir: std::path::PathBuf| {
            ["pi-agy-link", "pi-agy-link.ts", "pi-agy-link.js"]
                .iter()
                .any(|name| dir.join(name).exists())
        };
        has_ext_entry(crate::client::local_store::pi_agent_dir().join("extensions"))
            || has_ext_entry(self.active_cwd.join(".pi").join("extensions"))
    }

    pub fn open_agy_link_modal(&mut self, cx: &mut Context<Self>) {
        if !self.has_agy_link_installed() {
            return;
        }
        self.notes_modal_open = false;
        self.credentials_modal_open = false;
        self.settings_initial_page = 6;
        self.settings_open_nonce = self.settings_open_nonce.wrapping_add(1);
        self.discover_error = None;
        self.settings_open = true;
        cx.notify();
    }

    pub fn open_notes_modal(&mut self, cx: &mut Context<Self>) {
        self.credentials_modal_open = false;
        self.notes_modal_open = true;
        cx.notify();
    }

    pub fn close_notes_modal(&mut self, cx: &mut Context<Self>) {
        self.notes_modal_open = false;
        cx.notify();
    }

    pub fn take_note_from_message(&mut self, content: String, cx: &mut Context<Self>) {
        use crate::client::workspace_extras::{
            NoteScope, notes_dir, project_notes_available, sanitize_note_filename, save_note,
        };
        let scope = if project_notes_available(self.active_workspace_kind, &self.active_cwd) {
            NoteScope::Project
        } else {
            NoteScope::Global
        };
        let Some(dir) = notes_dir(scope, &self.active_cwd, self.active_workspace_kind) else {
            return;
        };
        let first_line = content
            .lines()
            .map(|l| l.trim().trim_start_matches(['#', '*', '-', '>', '`', ' ']))
            .find(|l| !l.is_empty())
            .unwrap_or("note");
        let base_title: String = first_line.chars().take(36).collect();
        let mut filename = sanitize_note_filename(&base_title);
        let mut target_path = dir.join(&filename);
        if target_path.exists() {
            let stem = filename.strip_suffix(".md").unwrap_or(&filename);
            let ts = chrono::Local::now().format("%H%M%S");
            filename = format!("{stem}-{ts}.md");
            target_path = dir.join(&filename);
        }
        match save_note(&target_path, &content) {
            Ok(()) => {
                let msg = crate::i18n::tr(self.locale, "notes.saved");
                self.show_success_toast(msg, cx);
            }
            Err(err) => {
                self.show_error_toast(err, cx);
            }
        }
    }

    pub fn open_credentials_modal(&mut self, cx: &mut Context<Self>) {
        self.notes_modal_open = false;
        self.credentials_modal_open = true;
        cx.notify();
    }

    pub fn close_credentials_modal(&mut self, cx: &mut Context<Self>) {
        self.credentials_modal_open = false;
        cx.notify();
    }

    pub fn copy_agy_auth_url(&mut self, cx: &mut Context<Self>) {
        self.copy_agy_command_auth_url("/agy auth-url", false, cx);
    }

    pub fn copy_agy_relogin_url(&mut self, account_id: &str, is_system_home: bool, cx: &mut Context<Self>) {
        let cmd = if is_system_home {
            "/agy primary-url".to_string()
        } else {
            format!("/agy reauth-url {account_id}")
        };
        self.copy_agy_command_auth_url(&cmd, true, cx);
    }

    pub fn copy_agy_command_auth_url(&mut self, cmd: &str, force_new: bool, cx: &mut Context<Self>) {
        if !force_new {
            if let Some(url) = self
                .agy_link_state
                .as_ref()
                .and_then(|s| s.pending_auth_url.as_ref())
                .filter(|u| !u.trim().is_empty())
                .cloned()
            {
                cx.write_to_clipboard(gpui_kit::gpui::ClipboardItem::new_string(url));
                self.agy_link_copy_auth_url_pending = false;
                self.agy_link_auth_copied = true;
                self.status_banner = Some(SharedString::from("Copied Google OAuth login link to clipboard."));
                cx.notify();
                return;
            }
        }
        self.agy_link_copy_auth_url_pending = true;
        self.agy_link_auth_copied = false;
        self.send_agy_command(cmd.to_string(), cx);
    }

    pub fn sync_agy_selected_model_visibility(&mut self, cx: &mut Context<Self>) {
        let Some(ref sel) = self.selected_model else {
            return;
        };
        if sel.provider != "agy-link" {
            return;
        }
        let is_hidden = self
            .agy_link_state
            .as_ref()
            .map(|st| {
                st.settings.hidden_models.iter().any(|h| h == &sel.id)
                    || (!st.settings.selected_models.is_empty()
                        && !st.settings.selected_models.iter().any(|s| s == &sel.id))
            })
            .unwrap_or(false);
        if !is_hidden {
            return;
        }
        if let Some(next_model) = self.visible_picker_models().into_iter().next() {
            self.selected_model = Some(next_model.clone());
            self.clamp_thinking_level_to_model();
            if let Some(sid) = self.active_session_id.clone() {
                self.spawn_model_thinking_sync(sid, next_model.provider, next_model.id, cx);
            }
        }
    }

    pub fn refresh_available_models_async(&mut self, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            return;
        }
        let client = self.client.clone();
        let cwd_str = self.active_cwd.to_string_lossy().into_owned();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_models(Some(&cwd_str)).await {
                let _ = entity.update(cx, |this, cx| {
                    let had_pending = this.pending_preferred_model.is_some();
                    this.apply_models_response(&val);
                    this.enrich_thinking_levels_from_config();
                    this.sync_agy_selected_model_visibility(cx);
                    this.ensure_selected_model_visible(cx);
                    if had_pending && this.pending_preferred_model.is_none() {
                        if let (Some(sid), Some(sel)) = (this.active_session_id.clone(), this.selected_model.clone()) {
                            this.spawn_model_thinking_sync(sid, sel.provider, sel.id, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn refresh_enabled_models_async(&mut self, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            return;
        }
        let client = self.client.clone();
        let cwd_str = self.active_cwd.to_string_lossy().into_owned();
        let epoch = self.sidecar_reconnect_epoch;
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            if let Ok(val) = client.get_enabled_models(Some(&cwd_str)).await {
                let _ = entity.update(cx, |this, cx| {
                    if this.sidecar_reconnect_epoch == epoch {
                        this.apply_enabled_models_response(&val);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn send_agy_command(&mut self, cmd: String, cx: &mut Context<Self>) {
        if !self.sidecar_connected {
            self.show_error_toast("AGY commands require Pi sidecar to be connected.", cx);
            return;
        }
        let Some(sid) = self.active_session_id.clone() else {
            self.show_error_toast("Open or start a session first to run AGY commands.", cx);
            return;
        };
        let client = self.client.clone();
        self.agy_link_loading = true;
        self.suppress_next_prompt_reload = true;
        cx.notify();
        let app_weak = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let res = client
                .send_agent_command(&sid, json!({ "type": "prompt", "message": cmd }))
                .await;
            if let Err(err) = res {
                let _ = app_weak.update(cx, |s, cx| {
                    s.agy_link_loading = false;
                    s.suppress_next_prompt_reload = false;
                    s.settings_deleting_keys.retain(|k| !k.starts_with("agy:"));
                    s.show_error_toast(format!("AGY command failed: {err}"), cx);
                });
                return;
            }
            smol::Timer::after(std::time::Duration::from_secs(12)).await;
            let _ = app_weak.update(cx, |s, cx| {
                s.suppress_next_prompt_reload = false;
                if s.agy_link_loading {
                    s.agy_link_loading = false;
                    s.settings_deleting_keys.retain(|k| !k.starts_with("agy:"));
                    let msg = crate::i18n::tr(s.locale, "agy.refreshTimeout");
                    s.show_error_toast(msg, cx);
                }
            });
        })
        .detach();
    }

    pub fn show_toast_with_kind(
        &mut self,
        kind: ToastKind,
        msg: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        let ttl = std::time::Duration::from_secs(4);
        self.toast_kind = kind;
        self.toast_message = Some(msg.into());
        self.toast_expires_at = Some(std::time::Instant::now() + ttl);
        cx.notify();
        let entity = cx.entity().downgrade();
        let timer = cx.background_executor().timer(ttl);
        cx.spawn(async move |_, cx| {
            timer.await;
            let _ = entity.update(cx, |s, cx| {
                if s.toast_seq == seq {
                    s.toast_message = None;
                    s.toast_expires_at = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn dismiss_toast(&mut self, cx: &mut Context<Self>) {
        if self.toast_message.is_some() {
            self.toast_seq = self.toast_seq.wrapping_add(1);
            self.toast_message = None;
            self.toast_expires_at = None;
            cx.notify();
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<SharedString>, cx: &mut Context<Self>) { self.show_toast_with_kind(ToastKind::Info, msg, cx); }
    pub fn show_success_toast(&mut self, msg: impl Into<SharedString>, cx: &mut Context<Self>) { self.show_toast_with_kind(ToastKind::Success, msg, cx); }
    pub fn show_error_toast(&mut self, msg: impl Into<SharedString>, cx: &mut Context<Self>) { self.show_toast_with_kind(ToastKind::Error, msg, cx); }

    fn record_assistant_error(&mut self, err: String) {
        if let Some(last) = self.messages.last_mut() {
            if last.role == MessageRole::Assistant && last.is_streaming {
                last.is_streaming = false;
                last.stop_reason = Some(SharedString::from("error"));
                last.error_message = Some(SharedString::from(err));
                if last.timestamp.as_ref() == "streaming" || last.timestamp.is_empty() {
                    last.timestamp = current_local_hhmm();
                }
                return;
            }
        }
        let id = self.controller.alloc_msg_id();
        let mut msg = ChatMessage::simple(id, MessageRole::Assistant, String::new());
        msg.model_label = self.selected_model.as_ref().map(ModelInfo::display_label);
        msg.stop_reason = Some(SharedString::from("error"));
        msg.error_message = Some(SharedString::from(err));
        self.messages.push(msg);
    }

    pub fn rename_session_by_id(&mut self, id: String, new_name: String, cx: &mut Context<Self>) {
        let trimmed = new_name.trim().to_string();
        if trimmed.is_empty() {
            self.renaming_session_id = None;
            cx.notify();
            return;
        }
        if let Some(sess) = self.sessions.iter_mut().find(|s| s.id == id) {
            sess.name = Some(trimmed.clone());
        }
        self.renaming_session_id = None;
        let _ = crate::client::local_store::rename_session_local(&id, &trimmed);
        if self.sidecar_connected {
            let client = self.client.clone();
            cx.spawn(async move |_, _| {
                let _ = client.rename_session(&id, &trimmed).await;
            })
            .detach();
        }
        let msg = crate::i18n::tr(self.locale, "toast.sessionRenamed");
        self.show_success_toast(msg, cx);
    }

    pub fn toggle_pin_session(&mut self, id: String, cx: &mut Context<Self>) {
        let mut now_pinned = false;
        if let Some(sess) = self.sessions.iter_mut().find(|s| s.id == id) {
            sess.pinned = !sess.pinned;
            now_pinned = sess.pinned;
        }
        let msg = crate::i18n::tr(
            self.locale,
            if now_pinned {
                "toast.sessionPinned"
            } else {
                "toast.sessionUnpinned"
            },
        );
        self.show_success_toast(msg, cx);
    }

    pub fn delete_session_by_id(&mut self, id: String, cx: &mut Context<Self>) {
        self.sessions.retain(|s| s.id != id);
        self.temp_chat_ids.remove(&id);
        crate::client::local_store::unregister_temp_chat(&id);
        let id_clean = id.clone();
        crate::app_settings::update_app_settings(|s| {
            s.chat.session_models.remove(&id_clean);
            s.chat.session_thinking_levels.remove(&id_clean);
        });
        if self.active_session_id.as_deref() == Some(id.as_str()) {
            self.start_new_composer(self.active_workspace_kind, cx);
        }
        let _ = crate::client::local_store::delete_session_local(&id);
        if self.sidecar_connected {
            let client = self.client.clone();
            cx.spawn(async move |_, _| {
                let _ = client.delete_session(&id).await;
            })
            .detach();
        }
        let msg = crate::i18n::tr(self.locale, "toast.sessionDeleted");
        self.show_success_toast(msg, cx);
    }

    pub fn fork_session_by_id(&mut self, id: String, cx: &mut Context<Self>) {
        self.fork_session_impl(id, None, cx);
    }

    pub fn set_thinking_level_choice(&mut self, level: ThinkingLevel, cx: &mut Context<Self>) {
        self.thinking_level = level;
        self.has_user_selected_thinking = true;
        let level_str = level.as_str().to_string();
        let model_key = self
            .active_model_pair()
            .map(|(p, id)| format!("{p}:{id}"));
        let active_sid = self.active_session_id.clone();
        crate::app_settings::update_app_settings(|s| {
            s.chat.last_thinking_level = Some(level_str.clone());
            if let Some(ref key) = model_key {
                s.chat.model_thinking_levels.insert(key.clone(), level_str.clone());
            }
            if let Some(ref sid) = active_sid {
                s.chat.session_thinking_levels.insert(sid.clone(), level_str.clone());
            }
        });
        if let Some(sid) = self.active_session_id.clone() {
            if self.sidecar_connected {
                let client = self.client.clone();
                let entity = cx.entity().clone();
                cx.spawn(async move |_, cx| {
                    let res = match client.set_thinking_level(&sid, level).await {
                        Ok(v) => Ok(v),
                        Err(_) => {
                            smol::Timer::after(std::time::Duration::from_millis(200)).await;
                            client.set_thinking_level(&sid, level).await
                        }
                    };
                    if let Err(err) = res {
                        let _ = entity.update(cx, |this, cx| {
                            this.show_error_toast(
                                format!("Failed to save thinking level: {err}"),
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn fire_agent_cmd(&self, cmd: Value, cx: &mut Context<Self>) {
        if self.sidecar_connected {
            if let Some(sid) = self.active_session_id.clone() {
                let client = self.client.clone();
                cx.spawn(async move |_, _| {
                    let _ = client.send_agent_command(&sid, cmd).await;
                })
                .detach();
            }
        }
    }

    pub fn set_tool_preset_choice(&mut self, preset: ToolPreset, cx: &mut Context<Self>) {
        self.tool_preset = preset;
        let tools = preset.tool_names();
        if self.sidecar_connected {
            if let Some(sid) = self.active_session_id.clone() {
                let client = self.client.clone();
                cx.spawn(async move |_, _| {
                    let _ = client.set_session_tools(&sid, &tools).await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub fn set_auto_compaction(&mut self, enabled: bool, cx: &mut Context<Self>) { self.auto_compaction = enabled; self.fire_agent_cmd(json!({ "type": "set_auto_compaction", "enabled": enabled }), cx); cx.notify(); }
    pub fn set_auto_retry(&mut self, enabled: bool, cx: &mut Context<Self>) { self.auto_retry = enabled; self.fire_agent_cmd(json!({ "type": "set_auto_retry", "enabled": enabled }), cx); cx.notify(); }
    pub fn set_steering_mode(&mut self, mode: SteeringMode, cx: &mut Context<Self>) { self.steering_mode = mode; self.fire_agent_cmd(json!({ "type": "set_steering_mode", "mode": mode.as_str() }), cx); cx.notify(); }
    pub fn set_follow_up_mode(&mut self, mode: SteeringMode, cx: &mut Context<Self>) { self.follow_up_mode = mode; self.fire_agent_cmd(json!({ "type": "set_follow_up_mode", "mode": mode.as_str() }), cx); cx.notify(); }

    pub fn trigger_compact(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.active_session_id.clone() else { return; };
        if self.sidecar_connected {
            self.is_compacting = true;
            let (client, entity) = (self.client.clone(), cx.entity().clone());
            cx.spawn(async move |_, cx| {
                if let Err(err) = client.send_agent_command(&sid, json!({ "type": "compact" })).await {
                    let _ = entity.update(cx, |this, cx| {
                        this.is_compacting = false;
                        this.status_banner = None;
                        this.show_error_toast(format!("Compaction failed: {err}"), cx);
                    });
                }
            })
            .detach();
        }
        self.status_banner = Some(SharedString::from("Compacting session context..."));
        cx.notify();
    }

    /// Built-in slash command dispatch aligned with hooks/useAgentSession.ts
    pub fn try_handle_slash_command(&mut self, raw_text: &str, cx: &mut Context<Self>) -> bool {
        let trimmed = raw_text.trim();
        if !trimmed.starts_with('/') {
            return false;
        }
        let mut parts = trimmed[1..].splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_lowercase();
        let args = parts.next().unwrap_or("").trim().to_string();

        match cmd.as_str() {
            "clear" | "new" => {
                self.start_new_composer(self.active_workspace_kind, cx);
                true
            }
            "session" => {
                self.open_right_tab(RightPanelTab::Inspector, cx);
                true
            }
            "mcp" if args.is_empty() => {
                self.open_settings(cx);
                true
            }
            "name" => {
                if let Some(sid) = self.active_session_id.clone() {
                    if !args.is_empty() {
                        self.rename_session_by_id(sid, args, cx);
                    }
                }
                true
            }
            "compact" => {
                self.trigger_compact(cx);
                true
            }
            "reload" => {
                self.refresh_from_sidecar(cx);
                self.status_banner = Some(SharedString::from("Reloaded session resources"));
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub fn handle_dropped_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
        const MAX_PENDING_IMAGES: usize = 10;
        let mut changed = false;
        for path in paths {
            if let Some(mime) = crate::client::session_controller::image_mime_for_path(path) {
                if self.pending_image_attachments.len() >= MAX_PENDING_IMAGES {
                    self.show_error_toast("Maximum 10 images per message", cx);
                    break;
                }
                match std::fs::read(path) {
                    Ok(bytes) if bytes.len() > MAX_IMAGE_BYTES => {
                        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("image");
                        self.show_error_toast(format!("Image too large (max 10 MB): {fname}"), cx);
                    }
                    Ok(bytes) => {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("image").to_string();
                        self.pending_image_attachments.push(AttachmentItem {
                            name: SharedString::from(name),
                            mime: SharedString::from(mime),
                            size_bytes: bytes.len(),
                            local_path: Some(path.clone()),
                            base64_data: Some(crate::client::session_controller::encode_base64(&bytes)),
                        });
                        changed = true;
                    }
                    Err(err) => self.show_error_toast(format!("Failed to read image: {err}"), cx),
                }
            } else {
                let display_ref = path.strip_prefix(&self.active_cwd)
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| path.to_string_lossy().into_owned());
                self.insert_composer_mention(&display_ref, cx);
                changed = true;
            }
        }
        if changed { cx.notify(); }
    }

    pub fn remove_pending_image_attachment(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx < self.pending_image_attachments.len() {
            self.pending_image_attachments.remove(idx);
            cx.notify();
        }
    }

    pub fn submit_prompt(&mut self, raw_text: String, cx: &mut Context<Self>) {
        let text = raw_text.trim().to_string();
        if (text.is_empty() && self.pending_image_attachments.is_empty()) || self.controller.send_in_flight { return; }
        if self.pending_image_attachments.is_empty() && self.try_handle_slash_command(&text, cx) { return; }
        let images = std::mem::take(&mut self.pending_image_attachments);
        if self.is_agent_running {
            let qid = self.controller.alloc_queue_id();
            self.outbox.push(QueuedPrompt { id: qid, text, attachments: images });
            cx.notify();
            return;
        }
        self.dispatch_single_prompt_with_attachments(text, images, cx);
    }

    fn dispatch_single_prompt_with_attachments(&mut self, text: String, attachments: Vec<AttachmentItem>, cx: &mut Context<Self>) {
        if self.selected_model.is_none() {
            self.controller.send_in_flight = false;
            self.is_agent_running = false;
            self.record_assistant_error("No model is configured yet. Open Settings → Models, pick a provider (for example OpenRouter or DeepSeek), paste its API key, and fetch the model list.".into());
            cx.notify();
            return;
        }
        self.controller.send_in_flight = true;
        let msg_id = self.controller.alloc_msg_id();
        let mut user_msg = ChatMessage::simple(msg_id, MessageRole::User, text.clone());
        user_msg.attachments = attachments.clone();
        self.messages.push(user_msg);

        let text = match crate::client::workspace_extras::auto_discover_prompt_block() {
            Some(cred_block) => format!("{text}\n\n{cred_block}"),
            None => text,
        };
        if !self.sidecar_connected {
            self.controller.send_in_flight = false;
            self.is_agent_running = false;
            self.record_assistant_error("Pi core is disconnected. Click the status indicator in the bottom-left corner to reconnect.".into());
            cx.notify();
            return;
        }

        let (client, active_session, is_temp_chat) = (self.client.clone(), self.active_session_id.clone(), self.active_is_temp_chat);
        if let Some(ref sid) = active_session {
            if self.controller.sse_task.is_none() { self.connect_session_sse(sid.clone(), cx); }
        } else if self.active_workspace_kind == WorkspaceKind::Chat {
            let dir = if is_temp_chat { crate::client::local_store::temp_chat_root_dir() } else { crate::client::local_store::standalone_chat_workspace_dir() };
            let _ = std::fs::create_dir_all(dir);
        }
        let (cwd, tool_names, thinking_lvl_enum, entity) = (
            self.active_cwd.to_string_lossy().into_owned(),
            self.tool_preset.tool_names(),
            self.thinking_level,
            cx.entity().clone(),
        );
        let provider = self.selected_model.as_ref().map(|m| m.provider.clone());
        let model_id = self.selected_model.as_ref().map(|m| m.id.clone());
        let thinking_lvl = Some(self.thinking_level.as_str().to_string());
        self.is_agent_running = true;
        let pending_reply_id = self.controller.alloc_msg_id();
        let mut reply_msg = ChatMessage::simple(pending_reply_id, MessageRole::Assistant, String::new());
        reply_msg.model_label = self.selected_model.as_ref().map(ModelInfo::display_label);
        reply_msg.timestamp = SharedString::from("sending");
        reply_msg.is_streaming = true;
        self.messages.push(reply_msg);
        cx.notify();

        let images_payload: Vec<Value> = attachments.iter().filter_map(|att| {
            let data = att.base64_data.as_ref().filter(|_| att.is_image())?;
            Some(json!({ "type": "image", "data": data, "mimeType": att.mime.as_ref() }))
        }).collect();

        cx.spawn(async move |_, cx| {
            let result = match active_session {
                Some(ref sid) => {
                    let model_sync = match (provider.as_deref(), model_id.as_deref()) {
                        (Some(p), Some(m)) => Self::sync_session_model_and_thinking(&client, sid, p, m, thinking_lvl_enum).await,
                        _ => Ok(()),
                    };
                    match model_sync {
                        Ok(()) => {
                            let mut cmd = json!({ "type": "prompt", "message": text });
                            if !images_payload.is_empty() {
                                if let Some(obj) = cmd.as_object_mut() { obj.insert("images".into(), json!(images_payload)); }
                            }
                            client.send_agent_command(sid, cmd).await
                        }
                        Err(err) => Err(err),
                    }
                }
                None => {
                    let eff_cwd = if is_temp_chat {
                        client.get_chat_workspace().await.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| cwd.clone())
                    } else { cwd.clone() };
                    client.start_new_session(&eff_cwd, &text, &tool_names, provider.as_deref(), model_id.as_deref(), thinking_lvl.as_deref(), &images_payload).await
                }
            };

            let _ = entity.update(cx, |this, cx| {
                this.controller.send_in_flight = false;
                match result {
                    Ok(val) => {
                        if this.active_session_id.is_none() {
                            if let Some(new_id) = val.get("sessionId").or_else(|| val.get("data").and_then(|d| d.get("sessionId"))).and_then(Value::as_str) {
                                this.active_session_id = Some(new_id.to_string());
                                if !this.sessions.iter().any(|s| s.id == new_id) {
                                    let first_msg = text.trim();
                                    let title_preview = (!first_msg.is_empty()).then(|| first_msg.chars().take(80).collect::<String>());
                                    let now_ts = chrono::Utc::now().to_rfc3339();
                                    this.sessions.insert(0, SessionSummary {
                                        id: new_id.to_string(),
                                        name: title_preview.clone(),
                                        first_message: title_preview,
                                        cwd: Some(this.active_cwd.to_string_lossy().into_owned()),
                                        project_name: this.active_cwd.file_name().and_then(|n| n.to_str()).map(String::from),
                                        updated_at: Some(now_ts.clone()),
                                        created_at: Some(now_ts),
                                        parent_session: None,
                                        message_count: this.messages.len(),
                                        is_running: true,
                                        awaiting_input: false,
                                        pinned: false,
                                        archived: false,
                                        workspace_kind: Some(this.active_workspace_kind),
                                        relation: None,
                                        path: None,
                                    });
                                }
                                if is_temp_chat {
                                    this.temp_chat_ids.insert(new_id.to_string());
                                    crate::client::local_store::register_temp_chat(new_id, None, crate::client::local_store::TEMP_CHAT_TTL_MS);
                                }
                                this.connect_session_sse(new_id.to_string(), cx);
                                this.refresh_from_sidecar(cx);
                            }
                        }
                        if let Some(m) = this.messages.iter_mut().find(|m| m.id == pending_reply_id && m.timestamp.as_ref() == "sending") {
                            m.timestamp = SharedString::from("streaming");
                        }
                        this.is_agent_running = true;
                    }
                    Err(err) => {
                        this.is_agent_running = false;
                        if let Some(m) = this.messages.iter_mut().find(|m| m.id == pending_reply_id && m.content.is_empty() && m.thinking.is_empty()) {
                            m.is_streaming = false;
                            m.timestamp = current_local_hhmm();
                            m.error_message = Some(SharedString::from(err.to_string()));
                        } else {
                            this.record_assistant_error(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn send_queued_now(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(pos) = self.outbox.iter().position(|q| q.id == id) else {
            return;
        };
        let item = self.outbox.remove(pos);
        if self.is_agent_running {
            if let Some(sid) = self.active_session_id.clone() {
                if self.sidecar_connected {
                    for m in &mut self.messages {
                        if m.role == MessageRole::Assistant {
                            m.is_streaming = false;
                        }
                    }
                    let msg_id = self.controller.alloc_msg_id();
                    let mut user_msg = ChatMessage::simple(msg_id, MessageRole::User, item.text.clone());
                    user_msg.attachments = item.attachments.clone();
                    self.messages.push(user_msg);

                    let images_payload: Vec<Value> = item
                        .attachments
                        .iter()
                        .filter_map(|att| {
                            let data = att.base64_data.as_ref().filter(|_| att.is_image())?;
                            Some(json!({ "type": "image", "data": data, "mimeType": att.mime.as_ref() }))
                        })
                        .collect();
                    let mut cmd = json!({ "type": "steer", "message": item.text });
                    if !images_payload.is_empty() {
                        if let Some(obj) = cmd.as_object_mut() {
                            obj.insert("images".to_string(), Value::Array(images_payload));
                        }
                    }

                    let client = self.client.clone();
                    let entity = cx.entity().clone();
                    cx.spawn(async move |_, cx| {
                        if let Err(err) = client.send_agent_command(&sid, cmd).await {
                            let _ = entity.update(cx, |this, cx| {
                                this.show_error_toast(format!("Failed to send steered message: {err}"), cx);
                            });
                        }
                    })
                    .detach();
                    cx.notify();
                    return;
                }
            }
        }
        self.dispatch_single_prompt_with_attachments(item.text, item.attachments, cx);
        cx.notify();
    }

    pub fn edit_queued_message(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(pos) = self.outbox.iter().position(|q| q.id == id) else {
            return;
        };
        let item = self.outbox.remove(pos);
        self.draft_restore_text = Some(item.text);
        cx.notify();
    }

    pub fn delete_queued_message(&mut self, id: u64, cx: &mut Context<Self>) {
        self.outbox.retain(|q| q.id != id);
        cx.notify();
    }

    fn flush_next_outbox(&mut self, cx: &mut Context<Self>) {
        if !self.is_agent_running && !self.outbox.is_empty() {
            let next = self.outbox.remove(0);
            self.dispatch_single_prompt_with_attachments(next.text, next.attachments, cx);
        }
    }

    pub fn stop_running_agent(&mut self, cx: &mut Context<Self>) {
        self.is_agent_running = false;
        if let Some(sid) = self.active_session_id.clone() {
            if self.sidecar_connected {
                let client = self.client.clone();
                cx.spawn(async move |_, _| {
                    let _ = client.abort_agent(&sid).await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub fn run_file_fuzzy_search(&mut self, query: &str, cx: &mut Context<Self>) {
        let root = self.active_cwd.clone();
        let q = query.to_string();
        let entity = cx.entity().clone();
        cx.spawn(async move |_, cx| {
            let matches = smol::unblock(move || fuzzy_search_files(&root, &q, 18)).await;
            let _ = entity.update(cx, |this, cx| {
                this.file_search_results = matches;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn insert_composer_mention(&mut self, relative_path: &str, cx: &mut Context<Self>) {
        let mention = format!("@{relative_path}");
        match &mut self.pending_composer_mention {
            Some(existing) => {
                if !existing.is_empty() {
                    existing.push(' ');
                }
                existing.push_str(&mention);
            }
            slot => {
                *slot = Some(mention);
            }
        }
        cx.notify();
    }

    pub fn open_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_file_with_diff(path, None, cx);
    }

    pub fn open_file_with_diff(&mut self, path: PathBuf, diff_patch: Option<SharedString>, cx: &mut Context<Self>) {
        self.open_file_path = Some(path.clone());
        self.open_file_diff_patch = diff_patch.clone();
        self.open_right_tab(RightPanelTab::FileViewer, cx);
        let (entity, cwd_clone) = (cx.entity().clone(), self.active_cwd.clone());
        cx.spawn(async move |_, cx| {
            let (content, patch_result) = smol::unblock(move || {
                let text = match std::fs::read(&path) {
                    Ok(b) if b.len() > 2 * 1024 * 1024 => format!("File too large to preview ({} bytes)", b.len()),
                    Ok(b) => String::from_utf8(b).unwrap_or_else(|_| "<Binary file>".into()),
                    Err(e) => format!("Failed to read file: {e}"),
                };
                let git_diff = diff_patch.or_else(|| {
                    let o = crate::client::hidden_command("git").arg("-C").arg(&cwd_clone).args(["diff", "HEAD", "--"]).arg(&path).output().ok()?;
                    (o.status.success() && !o.stdout.is_empty()).then(|| String::from_utf8_lossy(&o.stdout).to_string())
                        .filter(|s| !s.trim().is_empty()).map(SharedString::from)
                });
                (text, git_diff)
            }).await;
            let _ = entity.update(cx, |this, cx| {
                this.open_file_content = SharedString::from(content);
                this.open_file_diff_patch = patch_result;
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub fn open_settings(&mut self, cx: &mut Context<Self>) { self.open_settings_at(0, cx); }

    pub fn open_model_settings(&mut self, cx: &mut Context<Self>) { self.open_settings_at(1, cx); }

    fn open_settings_at(&mut self, page: usize, cx: &mut Context<Self>) {
        self.settings_initial_page = page;
        self.settings_open_nonce = self.settings_open_nonce.wrapping_add(1);
        self.discover_error = None;
        self.settings_open = true;
        self.refresh_settings_data(cx);
        cx.notify();
    }

    pub fn refresh_settings_data(&mut self, cx: &mut Context<Self>) {
        self.settings_loading = true;
        let sidecar_booting = self._sidecar.as_mut().is_some_and(|sc| sc.is_alive());
        let (client, cwd_str, entity) = (self.client.clone(), self.active_cwd.to_string_lossy().into_owned(), cx.entity().clone());
        cx.spawn(async move |_, cx| {
            let mut health_ok = client.health().await.is_ok();
            if !health_ok && sidecar_booting {
                for _ in 0..4 {
                    smol::Timer::after(std::time::Duration::from_millis(350)).await;
                    health_ok = client.health().await.is_ok();
                    if health_ok { break; }
                }
            }
            if !health_ok {
                let _ = entity.update(cx, |this, cx| {
                    this.sidecar_connected = false;
                    this.settings_loading = false;
                    this.load_local_store_snapshot();
                    cx.notify();
                });
                return;
            }
            let snap = Self::fetch_settings_snapshot(&client, &cwd_str).await;
            let _ = entity.update(cx, |this, cx| {
                this.sidecar_connected = true;
                this.apply_settings_snapshot(snap);
                cx.notify();
            });
        }).detach();
    }
}

struct SettingsSnapshot {
    enabled_models: Option<Value>,
    auth: Option<Value>,
    oauth: Option<Value>,
    mcp: Option<Value>,
    subagent_settings: Option<Value>,
    subagents: Option<Value>,
    skills: Option<Value>,
    plugins: Option<Value>,
    proxy: Option<Value>,
}

fn parse_thinking_level_str(raw: &str) -> Option<ThinkingLevel> {
    match raw.trim().to_lowercase().as_str() {
        "off" => Some(ThinkingLevel::Off),
        "minimal" => Some(ThinkingLevel::Minimal),
        "low" => Some(ThinkingLevel::Low),
        "medium" => Some(ThinkingLevel::Medium),
        "high" => Some(ThinkingLevel::High),
        "xhigh" | "max" => Some(ThinkingLevel::XHigh),
        _ => None,
    }
}

fn saved_thinking_level_from_prefs(
    chat_prefs: &crate::app_settings::ChatSettings,
    model_pair: Option<(&str, &str)>,
    global_fallback: Option<ThinkingLevel>,
) -> ThinkingLevel {
    resolve_thinking_for_session(chat_prefs, None, model_pair, None, global_fallback).0
}

/// Resolves the effective thinking level for a session + model, along with whether the
/// result came from an explicit user preference in `picrust-settings.json` (which must
/// not be clobbered by stale/clamped sidecar `agent_state` responses).
/// Priority: per-session override -> per-model preference -> session JSONL -> last global -> global settings -> Medium.
fn resolve_thinking_for_session(
    chat_prefs: &crate::app_settings::ChatSettings,
    session_id: Option<&str>,
    model_pair: Option<(&str, &str)>,
    jsonl_thinking: Option<ThinkingLevel>,
    global_fallback: Option<ThinkingLevel>,
) -> (ThinkingLevel, bool) {
    if let Some(sid) = session_id {
        if let Some(lvl) = chat_prefs
            .session_thinking_levels
            .get(sid)
            .and_then(|s| parse_thinking_level_str(s))
        {
            return (lvl, true);
        }
    }
    if let Some((p, id)) = model_pair {
        if let Some(lvl) = chat_prefs
            .model_thinking_levels
            .get(&format!("{p}:{id}"))
            .and_then(|s| parse_thinking_level_str(s))
        {
            return (lvl, true);
        }
    }
    if let Some(lvl) = jsonl_thinking {
        return (lvl, false);
    }
    if let Some(lvl) = chat_prefs
        .last_thinking_level
        .as_deref()
        .and_then(parse_thinking_level_str)
    {
        return (lvl, true);
    }
    (global_fallback.unwrap_or(ThinkingLevel::Medium), false)
}

fn resolve_git_branch(cwd: &Path) -> Option<SharedString> {
    let run = |args: &[&str]| -> Option<String> {
        let out = crate::client::hidden_command("git").arg("-C").arg(cwd).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    match run(&["branch", "--show-current"]) {
        Some(b) if !b.is_empty() => Some(SharedString::from(b)),
        Some(_) => run(&["rev-parse", "--short", "HEAD"]).filter(|h| !h.is_empty()).map(SharedString::from),
        None => None,
    }
}

/// Inserts or updates a provider entry, preserving catalog metadata and the
/// strongest known "configured" state (`merge_configured`) or the exact state
/// reported by the sidecar (false, used for OAuth login/logout).
fn merge_auth_provider(
    list: &mut Vec<(String, String, bool)>,
    id: &str,
    name: &str,
    configured: bool,
    merge_configured: bool,
) {
    if let Some(existing) = list.iter_mut().find(|(i, _, _)| i == id) {
        if !name.is_empty() && (existing.1 == existing.0 || existing.1.is_empty()) {
            existing.1 = name.to_string();
        }
        existing.2 = if merge_configured {
            existing.2 || configured
        } else {
            configured
        };
    } else {
        list.push((
            id.to_string(),
            if name.is_empty() { id.to_string() } else { name.to_string() },
            configured,
        ));
    }
}

/// Sends a native macOS notification via `UNUserNotificationCenter` when running
/// inside a `.app` bundle (so macOS displays the app's own `icon.icns` instead of
/// `osascript`'s Script Editor icon). Returns `false` outside a `.app` bundle.
#[cfg(target_os = "macos")]
fn send_macos_bundle_notification(title: &str, body: &str, _with_sound: bool) -> bool {
    use std::ffi::{CString, c_char, c_void};
    use std::sync::{Once, OnceLock};

    #[link(name = "UserNotifications", kind = "framework")]
    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {
        static _NSConcreteGlobalBlock: [usize; 32];
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    #[repr(C)]
    struct BlockDescriptor { reserved: usize, size: usize }
    #[repr(C)]
    struct GlobalBlock { isa: *const c_void, flags: i32, reserved: i32, invoke: *const c_void, descriptor: &'static BlockDescriptor }
    unsafe impl Sync for GlobalBlock {}
    unsafe impl Send for GlobalBlock {}

    unsafe extern "C" fn noop_auth_cb(_: *mut c_void, _: bool, _: *mut c_void) {}
    unsafe extern "C" fn noop_add_cb(_: *mut c_void, _: *mut c_void) {}

    static DESCRIPTOR: BlockDescriptor = BlockDescriptor { reserved: 0, size: std::mem::size_of::<GlobalBlock>() };
    static AUTH_BLOCK: OnceLock<GlobalBlock> = OnceLock::new();
    static ADD_BLOCK: OnceLock<GlobalBlock> = OnceLock::new();
    let mk_block = |invoke: *const c_void| GlobalBlock {
        isa: (&raw const _NSConcreteGlobalBlock).cast::<c_void>(),
        flags: 1 << 28,
        reserved: 0,
        invoke,
        descriptor: &DESCRIPTOR,
    };

    #[inline]
    unsafe fn sel(n: &[u8]) -> *mut c_void { unsafe { sel_registerName(n.as_ptr() as *const c_char) } }
    #[inline]
    unsafe fn cls(n: &[u8]) -> *mut c_void { unsafe { objc_getClass(n.as_ptr() as *const c_char) } }

    type Msg0 = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
    type Msg1Ptr = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    type Msg1Cstr = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void;
    type Msg2UsizePtr = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_void) -> *mut c_void;
    type Msg2PtrPtr = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    type Msg3Ptr = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void;

    unsafe {
        let msg0: Msg0 = std::mem::transmute(objc_msgSend as *const c_void);
        let msg1_ptr: Msg1Ptr = std::mem::transmute(objc_msgSend as *const c_void);
        let msg1_cstr: Msg1Cstr = std::mem::transmute(objc_msgSend as *const c_void);
        let msg2_usize_ptr: Msg2UsizePtr = std::mem::transmute(objc_msgSend as *const c_void);
        let msg2_ptr_ptr: Msg2PtrPtr = std::mem::transmute(objc_msgSend as *const c_void);
        let msg3_ptr: Msg3Ptr = std::mem::transmute(objc_msgSend as *const c_void);

        let pool = msg0(msg0(cls(b"NSAutoreleasePool\0"), sel(b"alloc\0")), sel(b"init\0"));
        let drain = |p: *mut c_void| { if !p.is_null() { msg0(p, sel(b"drain\0")); } };

        let main_bundle = msg0(cls(b"NSBundle\0"), sel(b"mainBundle\0"));
        if main_bundle.is_null() || msg0(main_bundle, sel(b"bundleIdentifier\0")).is_null() {
            drain(pool);
            return false;
        }

        let (center_cls, content_cls, req_cls, nsstring_cls) = (
            cls(b"UNUserNotificationCenter\0"),
            cls(b"UNMutableNotificationContent\0"),
            cls(b"UNNotificationRequest\0"),
            cls(b"NSString\0"),
        );
        if center_cls.is_null() || content_cls.is_null() || req_cls.is_null() || nsstring_cls.is_null() {
            drain(pool);
            return false;
        }
        let center = msg0(center_cls, sel(b"currentNotificationCenter\0"));
        if center.is_null() { drain(pool); return false; }

        static AUTH_ONCE: Once = Once::new();
        AUTH_ONCE.call_once(|| {
            let block = AUTH_BLOCK.get_or_init(|| mk_block(noop_auth_cb as *const c_void));
            msg2_usize_ptr(center, sel(b"requestAuthorizationWithOptions:completionHandler:\0"), 6, (block as *const GlobalBlock).cast_mut().cast());
        });

        let to_ns = |s: &str| {
            let cs = CString::new(s.replace('\0', "")).unwrap_or_default();
            msg1_cstr(nsstring_cls, sel(b"stringWithUTF8String:\0"), cs.as_ptr())
        };
        let (ns_title, ns_body, ns_id) = (to_ns(title), to_ns(body), to_ns(&format!("picrust-{}", uuid::Uuid::new_v4())));
        let content = msg0(msg0(content_cls, sel(b"alloc\0")), sel(b"init\0"));
        if !content.is_null() {
            msg1_ptr(content, sel(b"setTitle:\0"), ns_title);
            msg1_ptr(content, sel(b"setBody:\0"), ns_body);
            let req = msg3_ptr(req_cls, sel(b"requestWithIdentifier:content:trigger:\0"), ns_id, content, std::ptr::null_mut());
            if !req.is_null() {
                let block = ADD_BLOCK.get_or_init(|| mk_block(noop_add_cb as *const c_void));
                msg2_ptr_ptr(center, sel(b"addNotificationRequest:withCompletionHandler:\0"), req, (block as *const GlobalBlock).cast_mut().cast());
            }
            msg0(content, sel(b"release\0"));
        }
        drain(pool);
        true
    }
}

/// Whether a configured model should offer the strength ladder when pi reports
/// only `["off"]`: hidden only when models.json explicitly says non-reasoning.
fn should_offer_thinking_ladder(declared: &ConfiguredModelInfo) -> bool {
    declared.reasoning || !declared.thinking_level_map.is_empty() || !declared.reasoning_declared
}

#[cfg(test)]
mod thinking_enrichment_tests {
    use super::*;

    fn declared(reasoning: bool, reasoning_declared: bool) -> ConfiguredModelInfo {
        ConfiguredModelInfo {
            id: "m".into(),
            name: None,
            context_window: None,
            max_input_tokens: None,
            max_tokens: None,
            input: vec![],
            reasoning,
            reasoning_declared,
            thinking_level_map: Default::default(),
        }
    }

    #[test]
    fn absent_flag_offers_the_ladder() {
        // deepseek declares neither reasoning nor a map.
        assert!(should_offer_thinking_ladder(&declared(false, false)));
        // explicitly enabled reasoning
        assert!(should_offer_thinking_ladder(&declared(true, true)));
        // explicitly disabled reasoning stays hidden
        assert!(!should_offer_thinking_ladder(&declared(false, true)));
    }

    #[test]
    fn sanitize_thinking_levels_drops_aliases_and_nulled_entries() {
        let mut levels: Vec<String> = vec![
            "off".into(),
            "minimal".into(),
            "low".into(),
            "medium".into(),
            "high".into(),
            "xhigh".into(),
            "max".into(),
        ];
        let map: std::collections::HashMap<String, String> = [
            ("minimal", "low"),
            ("low", "low"),
            ("medium", "medium"),
            ("high", "high"),
            ("xhigh", "high"),
            ("max", "high"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let nulled: std::collections::HashSet<String> = ["off".to_string()].into_iter().collect();

        AppState::sanitize_thinking_levels(&mut levels, &map, &nulled);
        assert_eq!(levels, vec!["low", "medium", "high"]);
    }
}

fn select_or_defer_preferred_model(
    visible: &[ModelInfo],
    candidates: &[(String, String)],
    mut is_blocked: impl FnMut(&str, &str) -> bool,
) -> (Option<ModelInfo>, Option<(String, String)>) {
    for (p, id) in candidates {
        if p.is_empty() || id.is_empty() || is_blocked(p, id) {
            continue;
        }
        if let Some(found) = visible.iter().find(|m| m.provider == *p && m.id == *id).cloned() {
            return (Some(found), None);
        }
        // Highest-priority unblocked candidate is still waiting on async plugin/sidecar load:
        // defer rather than latching onto a random fallback model.
        return (None, Some((p.clone(), id.clone())));
    }
    (None, None)
}

#[cfg(test)]
mod startup_model_tests {
    use super::*;

    fn mk_model(provider: &str, id: &str, name: &str) -> ModelInfo {
        ModelInfo {
            provider: provider.into(),
            id: id.into(),
            name: Some(name.into()),
            provider_name: Some(provider.into()),
            reasoning: true,
            context_window: Some(200_000),
            max_input_tokens: None,
            enabled: Some(true),
            thinking_levels: vec![],
            thinking_level_map: Default::default(),
        }
    }

    #[test]
    fn deferred_plugin_model_does_not_latch_random_fallback_and_recovers_when_loaded() {
        let initial_visible = vec![mk_model("anthropic", "claude-sonnet-4", "Claude Sonnet 4")];
        let prefs = vec![("agy-link".to_string(), "gemini-4-hydrogen".to_string())];

        // While agy-link plugin is still loading, defer instead of picking anthropic/claude-sonnet-4
        let (sel1, pending1) = select_or_defer_preferred_model(&initial_visible, &prefs, |_, _| false);
        assert!(sel1.is_none());
        assert_eq!(pending1, Some(("agy-link".into(), "gemini-4-hydrogen".into())));

        // Once agy-link loads and pushes its models, resolving the pending preference restores it
        let mut loaded_visible = initial_visible;
        loaded_visible.push(mk_model("agy-link", "gemini-4-hydrogen", "Gemini 4 Hydrogen"));
        let pending_list = vec![pending1.unwrap()];
        let (sel2, pending2) = select_or_defer_preferred_model(&loaded_visible, &pending_list, |_, _| false);
        assert_eq!(sel2.as_ref().map(|m| m.id.as_str()), Some("gemini-4-hydrogen"));
        assert!(pending2.is_none());
    }

    #[test]
    fn explicitly_blocked_preferred_model_skips_to_next_candidate() {
        let visible = vec![mk_model("openai", "gpt-5", "GPT-5")];
        let prefs = vec![
            ("agy-link".to_string(), "gemini-4-hydrogen".to_string()),
            ("openai".to_string(), "gpt-5".to_string()),
        ];
        let (sel, pending) = select_or_defer_preferred_model(&visible, &prefs, |p, _| p == "agy-link");
        assert_eq!(sel.as_ref().map(|m| m.id.as_str()), Some("gpt-5"));
        assert!(pending.is_none());
    }

    #[test]
    fn saved_thinking_level_prefers_model_then_last_then_global_then_medium() {
        let mut prefs = crate::app_settings::ChatSettings::default();
        assert_eq!(saved_thinking_level_from_prefs(&prefs, Some(("agy-link", "gemini-4-hydrogen")), None), ThinkingLevel::Medium);
        assert_eq!(saved_thinking_level_from_prefs(&prefs, Some(("agy-link", "gemini-4-hydrogen")), Some(ThinkingLevel::Low)), ThinkingLevel::Low);

        prefs.last_thinking_level = Some("high".to_string());
        assert_eq!(saved_thinking_level_from_prefs(&prefs, Some(("agy-link", "gemini-4-hydrogen")), Some(ThinkingLevel::Low)), ThinkingLevel::High);

        prefs.model_thinking_levels.insert("agy-link:gemini-4-hydrogen".to_string(), "xhigh".to_string());
        assert_eq!(saved_thinking_level_from_prefs(&prefs, Some(("agy-link", "gemini-4-hydrogen")), Some(ThinkingLevel::Low)), ThinkingLevel::XHigh);
        assert_eq!(saved_thinking_level_from_prefs(&prefs, Some(("openai", "gpt-5")), Some(ThinkingLevel::Low)), ThinkingLevel::High);

        // Session-level override beats both model preference and stale JSONL thinking
        let (tl_model, auth_model) = resolve_thinking_for_session(
            &prefs,
            Some("sess-a"),
            Some(("agy-link", "gemini-4-hydrogen")),
            Some(ThinkingLevel::Medium),
            None,
        );
        assert_eq!(tl_model, ThinkingLevel::XHigh);
        assert!(auth_model);

        prefs.session_thinking_levels.insert("sess-a".to_string(), "low".to_string());
        let (tl_sess, auth_sess) = resolve_thinking_for_session(
            &prefs,
            Some("sess-a"),
            Some(("agy-link", "gemini-4-hydrogen")),
            Some(ThinkingLevel::Medium),
            None,
        );
        assert_eq!(tl_sess, ThinkingLevel::Low);
        assert!(auth_sess);
    }
}

