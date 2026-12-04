use crate::app_state::AppState;
use crate::client::session_controller::format_compact_relative_time;
use crate::client::types::{ScheduledRunView, ScheduledTask, TaskScheduleSpec};
use crate::engine::scheduler::{
    STANDARD_TIMEZONES, TimezoneOption, parse_timezone_to_offset, preview_cron_runs_tz_ms,
};
use crate::i18n::{AppLocale, format_commas, tr};
use chrono::{DateTime, Local, NaiveTime, Offset as _, Timelike};
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerState};
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::time_field::{TimeField, TimeFieldEvent, TimeFieldState, TimePrecision};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use serde_json::{Value, json};
use std::collections::HashSet;

fn format_tz_offset(tz: &TimezoneOption) -> String {
    let sign = if tz.offset_hours >= 0 { "+" } else { "" };
    if tz.offset_minutes == 0 { format!("{sign}{}", tz.offset_hours) } else { format!("{sign}{}:{:02}", tz.offset_hours, tz.offset_minutes) }
}

fn format_timezone_dropdown_label(tz_id: &str) -> String {
    STANDARD_TIMEZONES.iter().find(|tz| tz.id.eq_ignore_ascii_case(tz_id))
        .map(|tz| format!("{} {}", tz.id, format_tz_offset(tz)))
        .unwrap_or_else(|| tz_id.to_string())
}

fn format_timezone_item_label(tz: &TimezoneOption, locale: AppLocale) -> String {
    let offset_str = format_tz_offset(tz);
    let region = if locale == AppLocale::ZhCn { tz.name_zh } else { tz.name_en };
    if tz.id.eq_ignore_ascii_case(&local_timezone_name()) {
        format!("{} ({} · {} · {})", tz.id, offset_str, region, tr(locale, "scheduled.timezone.local"))
    } else {
        format!("{} ({} · {})", tz.id, offset_str, region)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ScheduledViewMode { List, Detail(String), Edit(Option<String>) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScheduleKind { Daily, Weekdays, Weekly, Hourly, Once, Custom, Manual }

impl ScheduleKind {
    fn all() -> &'static [Self] {
        &[Self::Daily, Self::Weekdays, Self::Weekly, Self::Hourly, Self::Once, Self::Custom, Self::Manual]
    }
    fn i18n_key(&self) -> &'static str {
        match self {
            Self::Daily => "scheduled.schedule.daily",
            Self::Weekdays => "scheduled.schedule.weekdays",
            Self::Weekly => "scheduled.schedule.weekly",
            Self::Hourly => "scheduled.schedule.hourly",
            Self::Once => "scheduled.schedule.once",
            Self::Custom => "scheduled.schedule.custom",
            Self::Manual => "scheduled.schedule.manual",
        }
    }
}

pub struct ScheduledPageView {
    app_state: Entity<AppState>,
    mode: ScheduledViewMode,
    busy: bool,
    action_error: Option<String>,
    confirm_delete_id: Option<String>,
    history_task_id: Option<String>,
    runs: Vec<ScheduledRunView>,
    runs_has_more: bool,
    runs_error: Option<String>,
    editing_task_id: Option<String>,
    name_input: Entity<InputState>,
    desc_input: Entity<InputState>,
    prompt_input: Entity<TextareaState>,
    cwd_path: String,
    time_input: Entity<InputState>,
    minute_input: Entity<InputState>,
    once_input: Entity<InputState>,
    cron_input: Entity<InputState>,
    max_duration_input: Entity<InputState>,
    schedule_kind: ScheduleKind,
    weekday: usize,
    model_key: Option<(String, String)>,
    thinking_level: Option<String>,
    tool_preset: String,
    execution_target: String,
    start_date_picker: Entity<DatePickerState>,
    start_time_field: Entity<TimeFieldState>,
    timezone: String,
    acknowledged_writes: bool,
    cron_preview_runs: Vec<String>,
    cron_preview_error: Option<String>,
}

impl Render for ScheduledPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_page(window, cx)
    }
}

fn setting_row(label: &'static str, ctrl: AnyElement, cx: &gpui_kit::App) -> impl IntoElement {
    h_flex().w_full().justify_between().items_center().gap_4()
        .child(div().flex_1().min_w_0().text_sm().font_medium().text_color(cx.theme().foreground).child(label))
        .child(div().w(px(340.)).flex_shrink_0().child(ctrl))
}

fn dropdown_btn(id: &'static str, label: impl Into<SharedString>) -> Button {
    Button::new(id).outline().h(px(32.)).w_full().dropdown_caret(true).label(label)
}

fn status_badge(status: &str, locale: AppLocale) -> impl IntoElement {
    Tag::secondary().small().child(tr(locale, status_i18n_key(status)))
}

fn format_last_run_rel(task: &ScheduledTask, locale: AppLocale) -> String {
    task.last_run.as_ref()
        .and_then(|r| r.started_at.as_deref().or(r.scheduled_for.as_deref()))
        .map(|s| format_compact_relative_time(Some(s)).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tr(locale, "scheduled.never").to_string())
}

impl ScheduledPageView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_cwd = app_state.read(cx).active_cwd.to_string_lossy().into_owned();
        let time_input = cx.new(|cx| InputState::new(window, cx).default_value("09:00"));
        let start_date_picker = cx.new(|cx| {
            let mut st = DatePickerState::new(window, cx).date_format("%Y-%m-%d");
            st.set_date(Local::now().date_naive(), window, cx);
            st
        });
        let start_time_field = cx.new(|cx| {
            let mut st = TimeFieldState::new(window, cx).precision(TimePrecision::Minute);
            if let Some(t) = NaiveTime::from_hms_opt(9, 0, 0) { st.set_time(t, window, cx); }
            st
        });
        let time_in_sync = time_input.clone();
        cx.subscribe(&start_time_field, move |_, st, ev: &TimeFieldEvent, cx| {
            if matches!(ev, TimeFieldEvent::Change(_)) {
                let _ = st.read(cx).time().format("%H:%M").to_string();
                let _ = time_in_sync.update(cx, |_, cx| cx.notify());
            }
        }).detach();

        Self {
            app_state, mode: ScheduledViewMode::List, busy: false, action_error: None, confirm_delete_id: None,
            history_task_id: None, runs: Vec::new(), runs_has_more: false, runs_error: None, editing_task_id: None,
            name_input: cx.new(|cx| InputState::new(window, cx).placeholder("Daily repo summary")),
            desc_input: cx.new(|cx| InputState::new(window, cx)),
            prompt_input: cx.new(|cx| TextareaState::new(window, cx).rows(6)),
            cwd_path: default_cwd, time_input,
            minute_input: cx.new(|cx| InputState::new(window, cx).default_value("0")),
            once_input: cx.new(|cx| InputState::new(window, cx).placeholder("2026-05-01T09:00")),
            cron_input: cx.new(|cx| InputState::new(window, cx).placeholder("0 9 * * 1-5").default_value("0 9 * * 1-5")),
            max_duration_input: cx.new(|cx| InputState::new(window, cx).default_value("30")),
            schedule_kind: ScheduleKind::Daily, weekday: 1, model_key: None, thinking_level: None,
            tool_preset: "default".to_string(), execution_target: "new".to_string(),
            start_date_picker, start_time_field, timezone: local_timezone_name(),
            acknowledged_writes: false, cron_preview_runs: Vec::new(), cron_preview_error: None,
        }
    }

    fn open_editor(&mut self, task: Option<&ScheduledTask>, window: &mut Window, cx: &mut Context<Self>) {
        let default_cwd = self.app_state.read(cx).active_cwd.to_string_lossy().into_owned();
        self.action_error = None;
        self.cron_preview_runs.clear();
        self.cron_preview_error = None;

        if let Some(t) = task {
            self.editing_task_id = Some(t.id.clone());
            self.name_input.update(cx, |s, cx| s.set_value(&t.name, window, cx));
            self.desc_input.update(cx, |s, cx| s.set_value(t.description.as_deref().unwrap_or(""), window, cx));
            self.prompt_input.update(cx, |s, cx| s.set_value(&t.prompt, window, cx));
            self.cwd_path = t.cwd.clone();
            self.max_duration_input.update(cx, |s, cx| s.set_value(&t.max_duration_min.to_string(), window, cx));
            self.model_key = t.model.as_ref().map(|m| (m.provider.clone(), m.model_id.clone()));
            self.thinking_level = t.thinking_level.clone();
            self.tool_preset = t.tool_preset.clone();
            self.execution_target = if t.execution_target == "reuse" { "reuse" } else { "new" }.to_string();
            self.acknowledged_writes = matches!(self.tool_preset.as_str(), "default" | "full");

            match &t.schedule {
                TaskScheduleSpec::Manual => self.schedule_kind = ScheduleKind::Manual,
                TaskScheduleSpec::Once { at } => {
                    self.schedule_kind = ScheduleKind::Once;
                    self.once_input.update(cx, |s, cx| s.set_value(at, window, cx));
                }
                TaskScheduleSpec::Cron { expr, timezone } => {
                    self.timezone = if timezone.trim().is_empty() { local_timezone_name() } else { timezone.clone() };
                    self.cron_input.update(cx, |s, cx| s.set_value(expr, window, cx));
                    if let Some((kind, time_str, min_str, wd)) = parse_preset_from_cron(expr) {
                        self.schedule_kind = kind;
                        self.time_input.update(cx, |s, cx| s.set_value(&time_str, window, cx));
                        if let Some((hh, mm)) = parse_hhmm(&time_str) {
                            if let Some(nt) = NaiveTime::from_hms_opt(hh, mm, 0) {
                                self.start_time_field.update(cx, |s, cx| s.set_time(nt, window, cx));
                            }
                        }
                        self.minute_input.update(cx, |s, cx| s.set_value(&min_str, window, cx));
                        self.weekday = wd;
                    } else {
                        self.schedule_kind = ScheduleKind::Custom;
                    }
                }
            }
            self.mode = ScheduledViewMode::Edit(Some(t.id.clone()));
        } else {
            self.editing_task_id = None;
            self.execution_target = "new".to_string();
            self.timezone = local_timezone_name();
            self.name_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.desc_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.prompt_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.cwd_path = default_cwd;
            self.time_input.update(cx, |s, cx| s.set_value("09:00", window, cx));
            self.start_date_picker.update(cx, |s, cx| s.set_date(Local::now().date_naive(), window, cx));
            if let Some(nt) = NaiveTime::from_hms_opt(9, 0, 0) {
                self.start_time_field.update(cx, |s, cx| s.set_time(nt, window, cx));
            }
            self.minute_input.update(cx, |s, cx| s.set_value("0", window, cx));
            self.once_input.update(cx, |s, cx| s.set_value("", window, cx));
            self.cron_input.update(cx, |s, cx| s.set_value("0 9 * * 1-5", window, cx));
            self.max_duration_input.update(cx, |s, cx| s.set_value("30", window, cx));
            self.schedule_kind = ScheduleKind::Daily;
            self.weekday = 1;
            self.model_key = None;
            self.thinking_level = None;
            self.tool_preset = "default".to_string();
            self.acknowledged_writes = true;
            self.mode = ScheduledViewMode::Edit(None);
        }
        self.preview_cron_now(cx);
        cx.notify();
    }

    fn current_cron_expr(&self, cx: &gpui_kit::App) -> Option<String> {
        match self.schedule_kind {
            ScheduleKind::Manual | ScheduleKind::Once => None,
            ScheduleKind::Custom => {
                let s = self.cron_input.read(cx).value().trim().to_string();
                (!s.is_empty()).then_some(s)
            }
            ScheduleKind::Hourly => {
                let m = self.minute_input.read(cx).value().trim().parse::<u32>().unwrap_or(0).min(59);
                Some(format!("{m} * * * *"))
            }
            ScheduleKind::Daily | ScheduleKind::Weekdays | ScheduleKind::Weekly => {
                let t = self.start_time_field.read(cx).time();
                let (hh, mm) = (t.hour(), t.minute());
                match self.schedule_kind {
                    ScheduleKind::Daily => Some(format!("{mm} {hh} * * *")),
                    ScheduleKind::Weekdays => Some(format!("{mm} {hh} * * 1-5")),
                    ScheduleKind::Weekly => Some(format!("{mm} {hh} * * {}", self.weekday)),
                    _ => None,
                }
            }
        }
    }

    fn effective_timezone(&self) -> String {
        let tz = self.timezone.trim();
        if tz.is_empty() { local_timezone_name() } else { tz.to_string() }
    }

    fn preview_cron_now(&mut self, cx: &mut Context<Self>) {
        let Some(expr) = self.current_cron_expr(cx) else {
            self.cron_preview_runs.clear();
            self.cron_preview_error = None;
            return;
        };
        let tz = self.effective_timezone();
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        match preview_cron_runs_tz_ms(&expr, Some(&tz), now_ms, 5) {
            Ok(runs) => {
                let offset = parse_timezone_to_offset(&tz).unwrap_or_else(|| Local::now().offset().fix());
                self.cron_preview_error = None;
                self.cron_preview_runs = runs.into_iter().filter_map(|ms| {
                    DateTime::from_timestamp_millis(ms as i64).map(|dt| dt.with_timezone(&offset).format("%Y-%m-%d %H:%M:%S").to_string())
                }).collect();
            }
            Err(e) => { self.cron_preview_runs.clear(); self.cron_preview_error = Some(e); }
        }
    }

    fn submit_editor(&mut self, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().trim().to_string();
        let desc = self.desc_input.read(cx).value().trim().to_string();
        let prompt = self.prompt_input.read(cx).value().to_string();
        let cwd = self.cwd_path.trim().to_string();
        if name.is_empty() || prompt.trim().is_empty() || cwd.is_empty() { return; }
        let max_dur = self.max_duration_input.read(cx).value().trim().parse::<u64>().unwrap_or(30).clamp(1, 24 * 60);
        let schedule_val = match self.schedule_kind {
            ScheduleKind::Manual => json!({ "kind": "manual" }),
            ScheduleKind::Once => {
                let date_str = self.start_date_picker.read(cx).date().format("%Y-%m-%d")
                    .map(|s| s.to_string()).unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());
                let combined = format!("{date_str}T{}", self.start_time_field.read(cx).time().format("%H:%M"));
                json!({ "kind": "once", "at": parse_once_to_iso(&combined).unwrap_or(combined) })
            }
            _ => json!({ "kind": "cron", "expr": self.current_cron_expr(cx).unwrap_or_else(|| "0 9 * * *".into()), "timezone": self.effective_timezone() }),
        };

        let mut payload = json!({
            "name": name, "prompt": prompt, "cwd": cwd, "schedule": schedule_val,
            "toolPreset": self.tool_preset, "executionTarget": self.execution_target, "maxDurationMin": max_dur,
        });
        if let Some(obj) = payload.as_object_mut() {
            if !desc.is_empty() { obj.insert("description".into(), Value::String(desc)); }
            if let Some((ref p, ref id)) = self.model_key { obj.insert("model".into(), json!({ "provider": p, "modelId": id })); }
            if let Some(ref tl) = self.thinking_level { obj.insert("thinkingLevel".into(), Value::String(tl.clone())); }
            if matches!(self.tool_preset.as_str(), "default" | "full") {
                obj.insert("acknowledgeUnattendedWrites".into(), json!(self.acknowledged_writes));
            }
        }

        let edit_id = self.editing_task_id.clone();
        let (connected, client) = { let s = self.app_state.read(cx); (s.sidecar_connected, s.client.clone()) };
        let app_state = self.app_state.clone();
        let msg_key = if edit_id.is_some() { "toast.scheduledUpdated" } else { "toast.scheduledCreated" };
        if !connected {
            let local_res = match edit_id {
                Some(ref id) => crate::client::local_store::update_scheduled_task_local(id, &payload).map(|_| id.clone()),
                None => crate::client::local_store::create_scheduled_task_local(&payload)
                    .map(|v| v.get("id").and_then(Value::as_str).unwrap_or("").to_string()),
            };
            match local_res {
                Ok(tid) => {
                    app_state.update(cx, |s, cx| { s.refresh_scheduled_tasks(cx); let m = tr(s.locale, msg_key); s.show_success_toast(m, cx); });
                    self.load_run_history(tid.clone(), None, cx);
                    self.mode = ScheduledViewMode::Detail(tid);
                }
                Err(e) => app_state.update(cx, |s, cx| s.show_toast(e, cx)),
            }
            cx.notify();
            return;
        }

        self.busy = true;
        self.action_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = match edit_id {
                Some(ref id) => client.update_scheduled_task(id, payload).await,
                None => client.create_scheduled_task_payload(payload).await,
            };
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match res {
                    Ok(val) => {
                        let new_id = val.get("task").and_then(|t| t.get("id")).and_then(Value::as_str).map(String::from).or(edit_id);
                        app_state.update(cx, |s, cx| { s.refresh_scheduled_tasks(cx); let m = tr(s.locale, msg_key); s.show_success_toast(m, cx); });
                        if let Some(tid) = new_id {
                            view.load_run_history(tid.clone(), None, cx);
                            view.mode = ScheduledViewMode::Detail(tid);
                        } else {
                            view.mode = ScheduledViewMode::List;
                        }
                    }
                    Err(e) => app_state.update(cx, |s, cx| s.show_toast(e.to_string(), cx)),
                }
                cx.notify();
            });
        }).detach();
    }

    fn load_run_history(&mut self, task_id: String, before: Option<String>, cx: &mut Context<Self>) {
        if before.is_none() {
            self.history_task_id = Some(task_id.clone());
            self.runs.clear();
            self.runs_has_more = false;
            self.runs_error = None;
        }
        if !self.app_state.read(cx).sidecar_connected {
            self.runs = crate::client::local_store::load_scheduled_task_runs_local(&task_id);
            self.runs_has_more = false;
            self.runs_error = None;
            cx.notify();
            return;
        }
        let client = self.app_state.read(cx).client.clone();
        cx.spawn(async move |this, cx| {
            let res = client.get_scheduled_runs(&task_id, 20, before.as_deref()).await;
            let _ = this.update(cx, |view, cx| {
                if view.history_task_id.as_deref() != Some(task_id.as_str()) { return; }
                match res {
                    Ok(val) => {
                        let page: Vec<ScheduledRunView> = val.get("runs").and_then(Value::as_array)
                            .map(|arr| arr.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect())
                            .unwrap_or_default();
                        if before.is_some() { view.runs.extend(page); } else { view.runs = page; }
                        view.runs_has_more = val.get("hasMore").and_then(Value::as_bool).unwrap_or(false);
                        view.runs_error = None;
                    }
                    Err(e) => view.runs_error = Some(e.to_string()),
                }
                cx.notify();
            });
        }).detach();
    }

    fn collect_projects(&self, cx: &gpui_kit::App) -> Vec<(String, String)> {
        let s = self.app_state.read(cx);
        let mut projs: Vec<(String, String)> = Vec::new();
        for (name, list) in s.grouped_project_sessions() {
            if let Some(cwd) = list.first().and_then(|sess| sess.cwd.as_deref()) {
                if !projs.iter().any(|(n, _)| n == &name) { projs.push((name, cwd.to_string())); }
            }
        }
        for p in &s.extra_projects {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Project".into());
            if !projs.iter().any(|(n, _)| n == &name) { projs.push((name, p.to_string_lossy().into_owned())); }
        }
        let active_cwd = s.active_cwd.to_string_lossy().into_owned();
        let active_name = s.active_cwd.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Current Project".into());
        if !projs.iter().any(|(_, c)| c == &active_cwd) { projs.insert(0, (active_name, active_cwd)); }
        projs
    }

    fn render_owner_banner(&self, show: bool, locale: AppLocale, cx: &Context<Self>) -> Option<impl IntoElement> {
        show.then(|| {
            let app_takeover = self.app_state.clone();
            let is_taking_over = self.app_state.read(cx).is_async_op_pending("sched:takeover");
            h_flex().w_full().p_3().rounded_md().border_1().border_color(cx.theme().warning.opacity(0.5))
                .bg(cx.theme().secondary).justify_between().items_center().gap_3()
                .child(h_flex().gap_2().items_center().child(Icon::new(IconName::Info).small()).child(div().text_xs().child(tr(locale, "scheduled.ownerNotice"))))
                .child(
                    Button::new("sched-takeover").outline().small().h(px(28.)).loading(is_taking_over)
                        .loading_icon(Icon::new(crate::icons::LoaderCircleIcon)).disabled(is_taking_over).label(tr(locale, "scheduled.takeOver"))
                        .on_click(move |_, _, cx| {
                            app_takeover.update(cx, |s, cx| {
                                if !s.begin_async_op("sched:takeover", cx) { return; }
                                let home = crate::client::native_index::user_home();
                                let _ = std::fs::remove_file(home.join(".pi/agent/scheduled-tasks/scheduler.lock"));
                                let _ = std::fs::remove_file(home.join(".pi/agent/scheduled-tasks/scheduler-lease.json"));
                                let (client, ent) = (s.client.clone(), cx.entity().clone());
                                cx.spawn(async move |_, cx| {
                                    let _ = client.takeover_scheduler().await;
                                    let _ = ent.update(cx, |s, cx| { s.end_async_op("sched:takeover", cx); s.refresh_scheduled_tasks(cx); });
                                }).detach();
                            });
                        }),
                )
        })
    }

    fn render_task_card(&self, idx: usize, t: &ScheduledTask, running_ids: &HashSet<String>, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tid = t.id.clone();
        let status = task_status(t, running_ids);
        let time_meta = match &t.next_run_at {
            Some(next) => format!("{}: {}", tr(locale, "scheduled.nextRun"), format_local_dt(next)),
            None => format!("{}: {}", tr(locale, "scheduled.lastRun"), format_last_run_rel(t, locale)),
        };

        h_flex().id(("sched-card", idx)).w_full().p_3().rounded_md().border_1().border_color(cx.theme().border)
            .bg(cx.theme().secondary).cursor_pointer().hover(|s| s.bg(cx.theme().secondary.opacity(0.85)))
            .justify_between().items_center().gap_3()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_error = None;
                this.load_run_history(tid.clone(), None, cx);
                this.mode = ScheduledViewMode::Detail(tid.clone());
                cx.notify();
            }))
            .child(
                h_flex().flex_1().min_w_0().items_center().gap_2p5()
                    .child(Badge::new().dot().color(status_color(status, cx)))
                    .child(
                        v_flex().flex_1().min_w_0().gap_0p5()
                            .child(div().text_sm().font_medium().truncate().child(SharedString::from(t.name.clone())))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(SharedString::from(describe_schedule(&t.schedule, locale)))),
                    ),
            )
            .child(
                h_flex().flex_shrink_0().items_center().gap_2p5()
                    .child(status_badge(status, locale))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(time_meta)))
                    .children((t.unread_runs > 0).then(|| Tag::primary().small().child(SharedString::from(format_commas(t.unread_runs))))),
            )
    }

    fn render_run_row(&self, r_idx: usize, run: &ScheduledRunView, task_id: &str, locale: AppLocale, cx: &Context<Self>) -> impl IntoElement {
        let dot_col = match run.status.as_str() {
            "succeeded" => cx.theme().success,
            "running" => cx.theme().primary,
            "failed" | "aborted" => cx.theme().danger,
            _ => cx.theme().muted_foreground,
        };
        let ts = run.started_at.as_deref().or(run.scheduled_for.as_deref()).map(format_local_dt).unwrap_or_default();
        let (app_open, tid_seen, rid_seen) = (self.app_state.clone(), task_id.to_string(), run.run_id.clone());

        h_flex().p_2p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary)
            .justify_between().items_center().gap_2()
            .child(
                v_flex().flex_1().min_w_0().gap_0p5()
                    .child(
                        h_flex().gap_2().items_center()
                            .child(Badge::new().dot().color(dot_col))
                            .child(div().text_xs().font_semibold().child(SharedString::from(run.status.clone())))
                            .child(Tag::secondary().small().child(SharedString::from(run.trigger.clone())))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(ts))),
                    )
                    .children(run.error.as_ref().map(|e| div().text_xs().text_color(cx.theme().danger).child(SharedString::from(e.clone())))),
            )
            .children(run.session_id.clone().map(|sid| {
                Button::new(("sched-open-run", r_idx)).outline().small().h(px(26.)).label(tr(locale, "scheduled.history.open"))
                    .on_click(move |_, _, cx| {
                        let (client, t_id, r_id) = (app_open.read(cx).client.clone(), tid_seen.clone(), rid_seen.clone());
                        cx.spawn(async move |_| { let _ = client.mark_scheduled_run_seen(&t_id, &r_id).await; }).detach();
                        app_open.update(cx, |s, cx| s.select_session(sid.clone(), cx));
                    })
            }))
    }

    fn render_list_view(&self, tasks: &[ScheduledTask], running_ids: &HashSet<String>, show_owner: bool, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let app_refresh = self.app_state.clone();
        let body = if tasks.is_empty() {
            div().flex_1().flex().items_center().justify_center().child(
                Empty::new().header(
                    EmptyHeader::new()
                        .media(EmptyMedia::new().child(Icon::new(IconName::Calendar)))
                        .title(EmptyTitle::new().child(tr(locale, "page.noScheduled")))
                        .description(EmptyDescription::new().child(tr(locale, "page.noScheduledDesc"))),
                ),
            ).into_any_element()
        } else {
            let mut cards = Vec::with_capacity(tasks.len());
            for (i, t) in tasks.iter().enumerate() {
                cards.push(self.render_task_card(i, t, running_ids, locale, cx));
            }
            v_flex().gap_2().children(cards).into_any_element()
        };

        v_flex().gap_4()
            .child(
                h_flex().justify_between().items_center().gap_3()
                    .child(
                        v_flex().gap_0p5()
                            .child(div().text_lg().font_semibold().child(tr(locale, "page.scheduledTitle")))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "scheduled.subtitle"))),
                    )
                    .child(
                        h_flex().items_center().gap_2()
                            .child(Button::new("sched-refresh").outline().small().h(px(28.)).icon(IconName::RefreshCw).label(tr(locale, "page.refresh"))
                                .on_click(move |_, _, cx| app_refresh.update(cx, |s, cx| s.refresh_scheduled_tasks(cx))))
                            .child(Button::new("sched-new").primary().small().h(px(28.)).icon(IconName::Plus).label(tr(locale, "scheduled.new"))
                                .on_click(cx.listener(|this, _, window, cx| this.open_editor(None, window, cx)))),
                    ),
            )
            .children(self.render_owner_banner(show_owner, locale, cx))
            .child(body)
            .into_any_element()
    }

    fn render_detail_view(&self, task: &ScheduledTask, task_id: &str, running_ids: &HashSet<String>, show_owner: bool, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let status = task_status(task, running_ids);
        let is_running = running_ids.contains(&task.id) || task.last_run.as_ref().is_some_and(|r| r.status == "running");
        let (tid_run, tid_toggle, tid_del) = (task.id.clone(), task.id.clone(), task.id.clone());
        let (next_enabled, task_for_edit) = (!task.enabled, task.clone());
        let show_toggle = !matches!(task.schedule, TaskScheduleSpec::Manual) && status != "done";

        let next_run_str = task.next_run_at.as_deref().map(format_local_dt).unwrap_or_else(|| "—".to_string());
        let model_str = match (&task.model, &task.thinking_level) {
            (Some(m), Some(th)) => format!("{}/{} · {th}", m.provider, m.model_id),
            (Some(m), None) => format!("{}/{}", m.provider, m.model_id),
            (None, Some(th)) => format!("{} · {th}", tr(locale, "scheduled.model.default")),
            (None, None) => tr(locale, "scheduled.model.default").to_string(),
        };

        let mut hist = v_flex().gap_2().child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(tr(locale, "scheduled.history.title")));
        if let Some(ref rerr) = self.runs_error {
            hist = hist.child(div().text_xs().text_color(cx.theme().danger).child(SharedString::from(rerr.clone())));
        } else if self.runs.is_empty() {
            hist = hist.child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "scheduled.history.empty")));
        } else {
            hist = hist.children(self.runs.iter().enumerate().map(|(i, r)| self.render_run_row(i, r, task_id, locale, cx)));
            if self.runs_has_more {
                if let Some(last_id) = self.runs.last().map(|r| r.run_id.clone()) {
                    let tid_more = task_id.to_string();
                    hist = hist.child(Button::new("sched-load-more").outline().small().h(px(28.)).label(tr(locale, "scheduled.history.loadMore"))
                        .on_click(cx.listener(move |this, _, _, cx| this.load_run_history(tid_more.clone(), Some(last_id.clone()), cx))));
                }
            }
        }

        v_flex().gap_4()
            .child(h_flex().child(
                Button::new("sched-back-list").ghost().small().h(px(28.)).icon(IconName::ArrowLeft).label(tr(locale, "scheduled.back"))
                    .on_click(cx.listener(|this, _, _, cx| { this.mode = ScheduledViewMode::List; this.action_error = None; cx.notify(); })),
            ))
            .child(
                h_flex().justify_between().items_start().gap_3()
                    .child(
                        v_flex().flex_1().min_w_0().gap_0p5()
                            .child(div().text_lg().font_semibold().child(SharedString::from(task.name.clone())))
                            .children(task.description.as_ref().filter(|d| !d.is_empty()).map(|d| div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(d.clone())))),
                    )
                    .child(
                        h_flex().flex_shrink_0().items_center().gap_2()
                            .child(Button::new("sched-detail-run").primary().small().h(px(28.)).disabled(self.busy || is_running).label(tr(locale, "scheduled.runNow"))
                                .on_click(cx.listener(move |this, _, _, cx| this.run_task_now(tid_run.clone(), cx))))
                            .children(show_toggle.then(|| {
                                Button::new("sched-detail-toggle").outline().small().h(px(28.)).disabled(self.busy)
                                    .label(tr(locale, if task.enabled { "scheduled.pause" } else { "scheduled.resume" }))
                                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_task_enabled(tid_toggle.clone(), next_enabled, cx)))
                            }))
                            .child(Button::new("sched-detail-edit").outline().small().h(px(28.)).label(tr(locale, "chat.edit"))
                                .on_click(cx.listener(move |this, _, window, cx| this.open_editor(Some(&task_for_edit), window, cx))))
                            .child(Button::new("sched-detail-delete").danger().small().h(px(28.)).label(tr(locale, "scheduled.delete"))
                                .on_click(cx.listener(move |this, _, _, cx| { this.confirm_delete_id = Some(tid_del.clone()); cx.notify(); }))),
                    ),
            )
            .children(self.action_error.as_ref().map(|err| {
                div().p_2p5().rounded_md().bg(cx.theme().danger.opacity(0.12)).border_1().border_color(cx.theme().danger)
                    .text_xs().text_color(cx.theme().danger).child(SharedString::from(err.clone()))
            }))
            .children(task.auto_paused_reason.as_ref().map(|reason| {
                div().p_2p5().rounded_md().bg(cx.theme().warning.opacity(0.12)).border_1().border_color(cx.theme().warning)
                    .text_xs().child(SharedString::from(reason.clone()))
            }))
            .children(self.render_owner_banner(show_owner, locale, cx))
            .child(
                v_flex().p_3().gap_2().rounded_lg().border_1().border_color(cx.theme().border).bg(cx.theme().secondary)
                    .child(fact_row(tr(locale, "scheduled.field.schedule"), SharedString::from(describe_schedule(&task.schedule, locale)), cx))
                    .child(fact_row(tr(locale, "scheduled.nextRun"), SharedString::from(next_run_str), cx))
                    .child(fact_row(tr(locale, "scheduled.lastRun"), SharedString::from(format_last_run_rel(task, locale)), cx))
                    .child(fact_row(tr(locale, "scheduled.field.folder"), SharedString::from(task.cwd.clone()), cx))
                    .child(fact_row(tr(locale, "scheduled.field.tools"), SharedString::from(task.tool_preset.clone()), cx))
                    .child(fact_row(tr(locale, "scheduled.field.model"), SharedString::from(model_str), cx))
                    .child(fact_row(tr(locale, "scheduled.field.timeLimit"),
                        SharedString::from(format!("{} {}", format_commas(task.max_duration_min), tr(locale, "scheduled.field.timeLimitMinutes"))), cx)),
            )
            .child(
                v_flex().gap_1p5()
                    .child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(tr(locale, "scheduled.field.prompt")))
                    .child(div().w_full().p_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary).text_xs().child(SharedString::from(task.prompt.clone()))),
            )
            .child(hist)
            .into_any_element()
    }

    fn render_edit_view(&self, edit_opt: Option<String>, selected_task: Option<&ScheduledTask>, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let back_label = selected_task.map(|t| t.name.clone()).unwrap_or_else(|| tr(locale, "scheduled.back").to_string());
        let back_target = edit_opt.clone().map(ScheduledViewMode::Detail).unwrap_or(ScheduledViewMode::List);
        let is_edit = edit_opt.is_some();

        let projects = self.collect_projects(cx);
        let cur_cwd = self.cwd_path.trim().to_string();
        let selected_proj_name = projects.iter().find(|(_, cwd)| cwd == &cur_cwd).map(|(n, _)| n.clone()).unwrap_or_else(|| {
            if cur_cwd.is_empty() {
                projects.first().map(|(n, _)| n.clone()).unwrap_or_else(|| "Project".into())
            } else {
                std::path::Path::new(&cur_cwd).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| cur_cwd.clone())
            }
        });

        let models = self.app_state.read(cx).visible_picker_models();
        let selected_model_info = self.model_key.as_ref()
            .and_then(|(p, id)| models.iter().find(|m| &m.provider == p && &m.id == id))
            .or_else(|| self.app_state.read(cx).selected_model.as_ref()).cloned();
        let supported_thinking: Vec<String> = selected_model_info.as_ref().map(|m| m.thinking_levels.clone()).unwrap_or_default();
        let has_thinking = !supported_thinking.is_empty();
        let model_label = self.model_key.as_ref().map(|(p, id)| format!("{id} ({p})")).unwrap_or_else(|| tr(locale, "scheduled.model.default").to_string());
        let thinking_label = if !has_thinking {
            tr(locale, "scheduled.thinking.unsupported").to_string()
        } else {
            self.thinking_level.as_ref().filter(|lvl| supported_thinking.contains(lvl)).cloned()
                .unwrap_or_else(|| tr(locale, "scheduled.thinking.default").to_string())
        };
        let missing_required = self.name_input.read(cx).value().trim().is_empty()
            || self.prompt_input.read(cx).value().trim().is_empty()
            || self.cwd_path.trim().is_empty();

        let entity = cx.entity().clone();
        let project_dropdown = {
            let (e_proj, projs) = (entity.clone(), projects);
            dropdown_btn("sched-proj-dropdown", selected_proj_name).dropdown_menu(move |mut menu, _, _| {
                for (p_name, p_cwd) in &projs {
                    let (e_p, target_cwd) = (e_proj.clone(), p_cwd.clone());
                    menu = menu.item(PopupMenuItem::new(p_name.clone()).checked(&cur_cwd == p_cwd).on_click(move |_, _, cx| {
                        e_p.update(cx, |this, cx| { this.cwd_path = target_cwd.clone(); cx.notify(); });
                    }));
                }
                let e_browse = e_proj.clone();
                menu.separator().item(PopupMenuItem::new(tr(locale, "scheduled.field.browse")).on_click(move |_, _, cx| {
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false, directories: true, multiple: false, prompt: Some(tr(locale, "sidebar.selectProjectFolder").to_string().into()),
                    });
                    let e_b = e_browse.clone();
                    cx.spawn(async move |cx| {
                        if let Ok(Ok(Some(paths))) = rx.await {
                            if let Some(path) = paths.into_iter().next() {
                                let _ = e_b.update(cx, |this, cx| { this.cwd_path = path.to_string_lossy().into_owned(); cx.notify(); });
                            }
                        }
                    }).detach();
                }))
            }).into_any_element()
        };

        let repeat_dropdown = {
            let (e_sched, cur_kind) = (entity.clone(), self.schedule_kind);
            dropdown_btn("sched-repeat-btn", tr(locale, cur_kind.i18n_key())).dropdown_menu(move |mut menu, _, _| {
                for &kind in ScheduleKind::all() {
                    let e_k = e_sched.clone();
                    menu = menu.item(PopupMenuItem::new(tr(locale, kind.i18n_key())).checked(cur_kind == kind).on_click(move |_, _, cx| {
                        e_k.update(cx, |v, cx| { v.schedule_kind = kind; v.preview_cron_now(cx); cx.notify(); });
                    }));
                }
                menu
            }).into_any_element()
        };

        let tz_dropdown = {
            let (e_tz, cur_tz) = (entity.clone(), self.timezone.clone());
            dropdown_btn("sched-timezone-dropdown", format_timezone_dropdown_label(&cur_tz)).dropdown_menu(move |mut menu, _, _| {
                for tz in STANDARD_TIMEZONES {
                    let (e_t, tz_id) = (e_tz.clone(), tz.id.to_string());
                    menu = menu.item(PopupMenuItem::new(format_timezone_item_label(tz, locale)).checked(cur_tz.eq_ignore_ascii_case(tz.id)).on_click(move |_, _, cx| {
                        e_t.update(cx, |this, cx| { this.timezone = tz_id.clone(); this.preview_cron_now(cx); cx.notify(); });
                    }));
                }
                menu
            }).into_any_element()
        };

        let model_dropdown = {
            let (e_mod, cur_key) = (entity.clone(), self.model_key.clone());
            dropdown_btn("sched-model-btn", model_label).dropdown_menu(move |mut menu, _, _| {
                let e_def = e_mod.clone();
                menu = menu.item(PopupMenuItem::new(tr(locale, "scheduled.model.default")).checked(cur_key.is_none()).on_click(move |_, _, cx| {
                    e_def.update(cx, |v, cx| { v.model_key = None; v.thinking_level = None; cx.notify(); });
                }));
                for m in &models {
                    let (e_m, p, id, supported) = (e_mod.clone(), m.provider.clone(), m.id.clone(), m.thinking_levels.clone());
                    let is_cur = cur_key.as_ref().is_some_and(|(kp, ki)| kp == &p && ki == &id);
                    menu = menu.item(PopupMenuItem::new(m.display_label()).checked(is_cur).on_click(move |_, _, cx| {
                        e_m.update(cx, |v, cx| {
                            v.model_key = Some((p.clone(), id.clone()));
                            if v.thinking_level.as_ref().is_some_and(|cur_t| !supported.contains(cur_t)) { v.thinking_level = None; }
                            cx.notify();
                        });
                    }));
                }
                menu
            }).into_any_element()
        };

        let thinking_ctrl: AnyElement = {
            let (e_think, cur_think) = (entity.clone(), self.thinking_level.clone());
            if !has_thinking {
                Button::new("sched-think-btn-disabled").outline().h(px(32.)).w_full().disabled(true).label(thinking_label).into_any_element()
            } else if supported_thinking.len() <= 2 {
                let e_def = e_think.clone();
                let mut tabs = TabBar::new("sched-think-tabs").segmented().w_full().h(px(32.)).child(
                    Tab::new().flex_1().label(tr(locale, "scheduled.thinking.default")).selected(cur_think.is_none())
                        .on_click(move |_, _, cx| e_def.update(cx, |v, cx| { v.thinking_level = None; cx.notify(); })),
                );
                for lvl in supported_thinking {
                    let (e_l, lvl_c) = (e_think.clone(), lvl.clone());
                    tabs = tabs.child(Tab::new().flex_1().label(lvl.clone()).selected(cur_think.as_deref() == Some(lvl.as_str()))
                        .on_click(move |_, _, cx| e_l.update(cx, |v, cx| { v.thinking_level = Some(lvl_c.clone()); cx.notify(); })));
                }
                tabs.into_any_element()
            } else {
                dropdown_btn("sched-think-btn", thinking_label).dropdown_menu(move |mut menu, _, _| {
                    let e_def = e_think.clone();
                    menu = menu.item(PopupMenuItem::new(tr(locale, "scheduled.thinking.default")).checked(cur_think.is_none())
                        .on_click(move |_, _, cx| e_def.update(cx, |v, cx| { v.thinking_level = None; cx.notify(); })));
                    for lvl in &supported_thinking {
                        let (e_l, lvl_c) = (e_think.clone(), lvl.clone());
                        menu = menu.item(PopupMenuItem::new(lvl.clone()).checked(cur_think.as_deref() == Some(lvl.as_str()))
                            .on_click(move |_, _, cx| e_l.update(cx, |v, cx| { v.thinking_level = Some(lvl_c.clone()); cx.notify(); })));
                    }
                    menu
                }).into_any_element()
            }
        };

        let (back_t1, back_t2) = (back_target.clone(), back_target);
        v_flex().gap_4()
            .child(h_flex().child(
                Button::new("sched-edit-back").ghost().h(px(32.)).icon(IconName::ArrowLeft).label(back_label)
                    .on_click(cx.listener(move |this, _, _, cx| { this.mode = back_t1.clone(); cx.notify(); })),
            ))
            .child(
                v_flex().w_full().max_w(px(760.)).mx_auto().gap_4()
                    .child(
                        GroupBox::new().outline().title(tr(locale, "scheduled.section.basic")).gap_4()
                            .child(setting_row(tr(locale, "scheduled.field.name"), Input::new(&self.name_input).h(px(32.)).into_any_element(), cx))
                            .child(v_flex().w_full().gap_1p5()
                                .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(tr(locale, "scheduled.field.prompt")))
                                .child(Textarea::new(&self.prompt_input))),
                    )
                    .child(
                        GroupBox::new().outline().title(tr(locale, "scheduled.section.execution")).gap_4()
                            .child(setting_row(
                                tr(locale, "scheduled.execTarget"),
                                TabBar::new("sched-exec-target-tabs").segmented().w_full().h(px(32.))
                                    .child(Tab::new().flex_1().label(tr(locale, "scheduled.execTargetNew")).selected(self.execution_target == "new")
                                        .on_click(cx.listener(|this, _, _, cx| { this.execution_target = "new".into(); cx.notify(); })))
                                    .child(Tab::new().flex_1().label(tr(locale, "scheduled.execTargetReuse")).selected(self.execution_target == "reuse")
                                        .on_click(cx.listener(|this, _, _, cx| { this.execution_target = "reuse".into(); cx.notify(); })))
                                    .into_any_element(),
                                cx,
                            ))
                            .child(setting_row(tr(locale, "scheduled.field.project"), project_dropdown, cx)),
                    )
                    .child(
                        GroupBox::new().outline().title(tr(locale, "scheduled.section.schedule")).gap_4()
                            .child(setting_row(tr(locale, "scheduled.field.repeat"), repeat_dropdown, cx))
                            .child(setting_row(tr(locale, "scheduled.field.startDate"), DatePicker::new(&self.start_date_picker).w_full().h(px(32.)).into_any_element(), cx))
                            .child(setting_row(tr(locale, "scheduled.field.startTime"), TimeField::new(&self.start_time_field).w_full().h(px(32.)).into_any_element(), cx))
                            .child(setting_row(tr(locale, "scheduled.field.timezone"), tz_dropdown, cx))
                            .children((!self.cron_preview_runs.is_empty()).then(|| {
                                v_flex().w_full().p_3().gap_1p5().rounded_lg().bg(cx.theme().secondary.opacity(0.35)).border_1().border_color(cx.theme().border)
                                    .child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground)
                                        .child(format!("{} ({}):", tr(locale, "scheduled.preview.title"), format_timezone_dropdown_label(&self.timezone))))
                                    .children(self.cron_preview_runs.iter().take(3).map(|run| div().text_xs().text_color(cx.theme().foreground).child(format!("• {run}"))))
                            })),
                    )
                    .child(
                        GroupBox::new().outline().title(tr(locale, "scheduled.section.model")).gap_4()
                            .child(setting_row(tr(locale, "scheduled.field.model"), model_dropdown, cx))
                            .child(setting_row(tr(locale, "scheduled.field.thinking"), thinking_ctrl, cx)),
                    )
                    .child(
                        GroupBox::new().outline().title(tr(locale, "scheduled.section.tools")).gap_4()
                            .child(setting_row(
                                tr(locale, "scheduled.field.tools"),
                                TabBar::new("sched-tools-tabs").segmented().w_full().h(px(32.))
                                    .child(Tab::new().flex_1().label(tr(locale, "scheduled.tools.full")).selected(self.tool_preset == "full")
                                        .on_click(cx.listener(|this, _, _, cx| { this.tool_preset = "full".into(); this.acknowledged_writes = true; cx.notify(); })))
                                    .child(Tab::new().flex_1().label(tr(locale, "scheduled.tools.default")).selected(self.tool_preset == "default")
                                        .on_click(cx.listener(|this, _, _, cx| { this.tool_preset = "default".into(); this.acknowledged_writes = true; cx.notify(); })))
                                    .child(Tab::new().flex_1().label(tr(locale, "scheduled.tools.none")).selected(matches!(self.tool_preset.as_str(), "none" | "read-only"))
                                        .on_click(cx.listener(|this, _, _, cx| { this.tool_preset = "none".into(); cx.notify(); })))
                                    .into_any_element(),
                                cx,
                            ))
                            .children(matches!(self.tool_preset.as_str(), "default" | "full").then(|| {
                                v_flex().gap_2().p_2p5().rounded_md().bg(cx.theme().warning.opacity(0.08)).border_1().border_color(cx.theme().warning.opacity(0.35))
                                    .child(div().text_xs().text_color(cx.theme().foreground).child(tr(locale, "scheduled.tools.writeWarning")))
                                    .child(Checkbox::new("sched-ack-writes").checked(self.acknowledged_writes).label(tr(locale, "scheduled.tools.writeAck"))
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| { this.acknowledged_writes = *checked; cx.notify(); })))
                            })),
                    )
                    .child(
                        h_flex().justify_end().gap_2().pt_2()
                            .child(Button::new("sched-cancel-btn").outline().h(px(32.)).w(px(100.)).disabled(self.busy).label(tr(locale, "scheduled.cancel"))
                                .on_click(cx.listener(move |this, _, _, cx| { this.mode = back_t2.clone(); cx.notify(); })))
                            .child(Button::new("sched-save-btn").primary().h(px(32.)).w(px(124.)).disabled(self.busy || missing_required)
                                .label(tr(locale, if is_edit { "scheduled.save" } else { "scheduled.create" }))
                                .on_click(cx.listener(|this, _, _, cx| this.submit_editor(cx)))),
                    ),
            )
            .into_any_element()
    }

    fn render_delete_dialog(&self, del_id: String, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        div().id("sched-del-backdrop").occlude().absolute().inset_0().flex().items_center().justify_center()
            .bg(cx.theme().background.opacity(0.75))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex().w(px(380.)).p_4().gap_3().rounded_xl().border_1().border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg()
                    .child(div().text_sm().font_semibold().child(tr(locale, "scheduled.confirmDeleteTitle")))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "scheduled.confirmDeleteBody")))
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(Button::new("sched-del-cancel").ghost().small().h(px(28.)).label(tr(locale, "scheduled.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| { this.confirm_delete_id = None; cx.notify(); })))
                            .child(Button::new("sched-del-confirm").danger().small().h(px(28.)).label(tr(locale, "scheduled.delete"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let id = del_id.clone();
                                    this.confirm_delete_id = None;
                                    this.delete_task_now(id, cx);
                                }))),
                    ),
            )
    }

    pub fn render_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (tasks, locale, running_ids, show_owner) = {
            let s = self.app_state.read(cx);
            (s.scheduled_tasks.clone(), s.locale, s.scheduled_running_ids.clone(),
             !s.scheduler_owner.owner && s.scheduler_owner.alive && s.scheduler_owner.fresh)
        };
        let selected_task = match &self.mode {
            ScheduledViewMode::Detail(id) | ScheduledViewMode::Edit(Some(id)) => tasks.iter().find(|t| &t.id == id).cloned(),
            _ => None,
        };
        if matches!(self.mode, ScheduledViewMode::Detail(_)) && selected_task.is_none() {
            self.mode = ScheduledViewMode::List;
        }
        if let ScheduledViewMode::Detail(ref id) = self.mode {
            if self.history_task_id.as_deref() != Some(id.as_str()) { self.load_run_history(id.clone(), None, cx); }
        }

        let body = match self.mode.clone() {
            ScheduledViewMode::List => self.render_list_view(&tasks, &running_ids, show_owner, locale, cx),
            ScheduledViewMode::Detail(tid) => self.render_detail_view(selected_task.as_ref().unwrap(), &tid, &running_ids, show_owner, locale, cx),
            ScheduledViewMode::Edit(edit_opt) => self.render_edit_view(edit_opt, selected_task.as_ref(), locale, cx),
        };

        let mut root = div().relative().size_full().child(
            v_flex().id("scheduled-scroll-shell").size_full().overflow_y_scroll().p_6().gap_4().child(body),
        );
        if let Some(del_id) = self.confirm_delete_id.clone() { root = root.child(self.render_delete_dialog(del_id, locale, cx)); }
        root
    }

    fn run_task_now(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.app_state.read(cx).sidecar_connected { return; }
        self.busy = true;
        self.action_error = None;
        let (client, app_state) = (self.app_state.read(cx).client.clone(), self.app_state.clone());
        cx.spawn(async move |this, cx| {
            let res = client.run_scheduled_task(&id).await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                if let Err(e) = res {
                    app_state.update(cx, |s, cx| s.show_toast(e.to_string(), cx));
                } else {
                    app_state.update(cx, |s, cx| { s.refresh_scheduled_tasks(cx); let m = tr(s.locale, "toast.scheduledTriggered"); s.show_success_toast(m, cx); });
                    view.load_run_history(id, None, cx);
                }
                cx.notify();
            });
        }).detach();
    }

    fn toggle_task_enabled(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        if !self.app_state.read(cx).sidecar_connected {
            let _ = crate::client::local_store::update_scheduled_task_local(&id, &json!({ "enabled": enabled }));
            self.app_state.update(cx, |s, cx| s.refresh_scheduled_tasks(cx));
            cx.notify();
            return;
        }
        self.busy = true;
        let (client, app_state) = (self.app_state.read(cx).client.clone(), self.app_state.clone());
        cx.spawn(async move |this, cx| {
            let res = client.update_scheduled_task(&id, json!({ "enabled": enabled })).await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                if let Err(e) = res {
                    app_state.update(cx, |s, cx| s.show_toast(e.to_string(), cx));
                } else {
                    let key = if enabled { "toast.scheduledEnabled" } else { "toast.scheduledDisabled" };
                    app_state.update(cx, |s, cx| { s.refresh_scheduled_tasks(cx); let m = tr(s.locale, key); s.show_success_toast(m, cx); });
                }
                cx.notify();
            });
        }).detach();
    }

    fn delete_task_now(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.app_state.read(cx).sidecar_connected {
            let _ = crate::client::local_store::delete_scheduled_task_local(&id);
            self.app_state.update(cx, |s, cx| s.refresh_scheduled_tasks(cx));
            self.mode = ScheduledViewMode::List;
            cx.notify();
            return;
        }
        self.busy = true;
        let (client, app_state) = (self.app_state.read(cx).client.clone(), self.app_state.clone());
        cx.spawn(async move |this, cx| {
            let res = client.delete_scheduled_task(&id).await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                if let Err(e) = res {
                    app_state.update(cx, |s, cx| s.show_toast(e.to_string(), cx));
                } else {
                    app_state.update(cx, |s, cx| { s.refresh_scheduled_tasks(cx); let m = tr(s.locale, "toast.scheduledDeleted"); s.show_success_toast(m, cx); });
                    view.mode = ScheduledViewMode::List;
                }
                cx.notify();
            });
        }).detach();
    }
}

fn fact_row(label: &'static str, value: SharedString, cx: &gpui_kit::App) -> impl IntoElement {
    h_flex().justify_between().gap_3().text_xs()
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(div().flex_1().min_w_0().truncate().text_right().child(value))
}

fn task_status(task: &ScheduledTask, running: &HashSet<String>) -> &'static str {
    if running.contains(&task.id) || task.last_run.as_ref().is_some_and(|r| r.status == "running") { return "running"; }
    if task.auto_paused_reason.is_some() { return "attention"; }
    if !task.enabled {
        return if matches!(task.schedule, TaskScheduleSpec::Once { .. }) && task.last_run.is_some() { "done" } else { "paused" };
    }
    if matches!(task.schedule, TaskScheduleSpec::Manual) { return "manual"; }
    "active"
}

fn status_i18n_key(status: &str) -> &'static str {
    match status {
        "running" => "scheduled.status.running",
        "active" => "scheduled.status.active",
        "paused" => "scheduled.status.paused",
        "attention" => "scheduled.status.attention",
        "manual" => "scheduled.status.manual",
        _ => "scheduled.status.done",
    }
}

fn status_color(status: &str, cx: &gpui_kit::App) -> gpui_kit::Hsla {
    match status {
        "running" => cx.theme().primary,
        "active" => cx.theme().success,
        "attention" => cx.theme().warning,
        _ => cx.theme().muted_foreground,
    }
}

fn describe_schedule(sched: &TaskScheduleSpec, locale: AppLocale) -> String {
    match sched {
        TaskScheduleSpec::Manual => tr(locale, "scheduled.schedule.manual").to_string(),
        TaskScheduleSpec::Once { at } => format!("{} · {}", tr(locale, "scheduled.schedule.once"), format_local_dt(at)),
        TaskScheduleSpec::Cron { expr, .. } => match parse_preset_from_cron(expr) {
            Some((ScheduleKind::Hourly, _, min_str, _)) => format!("{} (:{min_str})", tr(locale, "scheduled.schedule.hourly")),
            Some((ScheduleKind::Daily, time_str, _, _)) => format!("{} {time_str}", tr(locale, "scheduled.schedule.daily")),
            Some((ScheduleKind::Weekdays, time_str, _, _)) => format!("{} {time_str}", tr(locale, "scheduled.schedule.weekdays")),
            Some((ScheduleKind::Weekly, time_str, _, wd)) => {
                let days = if locale == AppLocale::ZhCn { ["周日", "周一", "周二", "周三", "周四", "周五", "周六"] } else { ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] };
                format!("{} {} {time_str}", tr(locale, "scheduled.schedule.weekly"), days.get(wd).copied().unwrap_or("Mon"))
            }
            _ => expr.clone(),
        },
    }
}

fn parse_preset_from_cron(expr: &str) -> Option<(ScheduleKind, String, String, usize)> {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 { return None; }
    let min: u32 = parts[0].parse().ok()?;
    if parts[1..5] == ["*", "*", "*", "*"] {
        return Some((ScheduleKind::Hourly, "09:00".to_string(), format!("{min:02}"), 1));
    }
    let hour: u32 = parts[1].parse().ok()?;
    let time_str = format!("{hour:02}:{min:02}");
    if parts[2] == "*" && parts[3] == "*" {
        let kind_wd = match parts[4] {
            "*" => Some((ScheduleKind::Daily, 1)),
            "1-5" => Some((ScheduleKind::Weekdays, 1)),
            raw => raw.parse::<usize>().ok().filter(|&w| w < 7).map(|w| (ScheduleKind::Weekly, w)),
        };
        return kind_wd.map(|(k, wd)| (k, time_str, format!("{min:02}"), wd));
    }
    None
}

fn parse_hhmm(raw: &str) -> Option<(u32, u32)> {
    let mut parts = raw.trim().split(':');
    let (hh, mm) = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    (hh < 24 && mm < 60).then_some((hh, mm))
}

fn parse_once_to_iso(raw: &str) -> Option<String> {
    if DateTime::parse_from_rfc3339(raw).is_ok() { return Some(raw.to_string()); }
    chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M").ok()
        .and_then(|naive| naive.and_local_timezone(Local).single())
        .map(|dt| dt.to_rfc3339())
}

fn format_local_dt(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso).map(|dt| dt.with_timezone(&Local).format("%b %d %H:%M").to_string()).unwrap_or_else(|_| iso.to_string())
}

fn local_timezone_name() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let t = tz.trim();
        if !t.is_empty() { return t.to_string(); }
    }
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        let s = target.to_string_lossy();
        if let Some(pos) = s.find("zoneinfo/") {
            let zone = &s[pos + "zoneinfo/".len()..];
            if !zone.is_empty() { return zone.to_string(); }
        }
    }
    "UTC".to_string()
}
