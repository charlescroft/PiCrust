use crate::app_state::{AppState, RightPanelTab, WorkspacePage};
use crate::client::types::{
    AttachmentItem, MessageRole, ModelInfo, QueuedPrompt, SendShortcut, SteeringMode,
    ThinkingLevel, TodoWidgetItem, ToolPreset, WorkspaceKind,
};
use crate::i18n::{AppLocale, format_commas, format_tokens_km, tr};
use crate::icons::{AtSignIcon, LoaderCircleIcon, ShieldIcon, TrashIcon, ZapIcon};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Position, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::progress::{Progress, ProgressCircle};
use gpui_kit::component::select::{
    SearchableVec, Select, SelectDelegate, SelectEvent, SelectGroup, SelectItem, SelectState,
};
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, IndexPath, Sizable as _,
    StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _,
    Font, InteractiveElement as _, IntoElement, MouseButton, ObjectFit, ParentElement,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Task, TextRun, Window, div, px,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
struct FileBrowserEntry {
    name: String,
    relative_path: String,
    is_dir: bool,
}

fn list_workspace_directory(root: &Path, rel_dir: &str) -> Vec<FileBrowserEntry> {
    let target = if rel_dir.is_empty() { root.to_path_buf() } else { root.join(rel_dir) };
    let Ok(rd) = std::fs::read_dir(&target) else {
        return Vec::new();
    };
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | ".next" | ".next-desktop" | "dist" | ".DS_Store"
        ) {
            continue;
        }
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        let relative_path = if rel_dir.is_empty() { name.clone() } else { format!("{rel_dir}/{name}") };
        let item = FileBrowserEntry { name, relative_path, is_dir };
        if is_dir { dirs.push(item); } else { files.push(item); }
    }
    dirs.sort_by_key(|a| a.name.to_lowercase());
    files.sort_by_key(|a| a.name.to_lowercase());
    dirs.extend(files);
    dirs
}

struct SlashCommandEntry {
    name: &'static str,
    desc_key: &'static str,
    execute_immediately: bool,
}

const BUILTIN_SLASH_COMMANDS: &[SlashCommandEntry] = &[
    SlashCommandEntry { name: "compact", desc_key: "slash.compact", execute_immediately: true },
    SlashCommandEntry { name: "name", desc_key: "slash.name", execute_immediately: false },
    SlashCommandEntry { name: "session", desc_key: "slash.session", execute_immediately: true },
    SlashCommandEntry { name: "mcp", desc_key: "slash.mcp", execute_immediately: true },
    SlashCommandEntry { name: "reload", desc_key: "slash.reload", execute_immediately: true },
    SlashCommandEntry { name: "clear", desc_key: "slash.clear", execute_immediately: true },
];

#[derive(Clone, Debug)]
struct ModelOptionItem {
    provider: String,
    id: String,
    provider_name: String,
    display_name: String,
    value: SharedString,
}

impl SelectItem for ModelOptionItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        SharedString::from(format!("{} ({})", self.display_name, self.provider))
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        let q = query.to_lowercase();
        self.display_name.to_lowercase().contains(&q)
            || self.id.to_lowercase().contains(&q)
            || self.provider.to_lowercase().contains(&q)
            || self.provider_name.to_lowercase().contains(&q)
    }
}

struct ModelGroupDelegate {
    inner: SearchableVec<SelectGroup<ModelOptionItem>>,
}

impl ModelGroupDelegate {
    fn from_models(models: &[ModelInfo]) -> Self {
        let mut order: Vec<String> = Vec::new();
        let mut by_provider: BTreeMap<String, (String, Vec<ModelOptionItem>)> = BTreeMap::new();
        for m in models {
            let p_title = m
                .provider_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| m.provider.clone());
            if !by_provider.contains_key(&m.provider) {
                order.push(m.provider.clone());
            }
            let entry = by_provider.entry(m.provider.clone()).or_insert_with(|| (p_title, Vec::new()));
            entry.1.push(ModelOptionItem {
                provider: m.provider.clone(),
                id: m.id.clone(),
                provider_name: entry.0.clone(),
                display_name: m.name.clone().unwrap_or_else(|| m.id.clone()),
                value: SharedString::from(format!("{}:{}", m.provider, m.id)),
            });
        }
        let groups: Vec<SelectGroup<ModelOptionItem>> = order
            .into_iter()
            .filter_map(|p| by_provider.remove(&p).map(|(t, items)| SelectGroup::new(t).items(items)))
            .collect();
        Self { inner: SearchableVec::new(groups) }
    }
}

impl SelectDelegate for ModelGroupDelegate {
    type Item = ModelOptionItem;

    fn sections_count(&self, cx: &App) -> usize { self.inner.sections_count(cx) }
    fn items_count(&self, section: usize) -> usize { self.inner.items_count(section) }
    fn item(&self, ix: IndexPath) -> Option<&Self::Item> { self.inner.item(ix) }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SelectItem<Value = V>,
        V: PartialEq,
    {
        self.inner.position(value)
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        self.inner.perform_search(query, window, cx)
    }

    fn render_section_header(
        &self,
        section: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        #[allow(deprecated)]
        let title = self.inner.section(section)?;
        Some(
            div()
                .w_full()
                .pt_2()
                .pb_1()
                .px_2p5()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(title)
                .into_any_element(),
        )
    }

    fn render_item(
        &self,
        _ix: IndexPath,
        item: &Self::Item,
        checked: bool,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let mut row = h_flex()
            .w_full()
            .min_h(px(36.))
            .py_2()
            .px_2p5()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded_md()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .truncate()
                            .text_color(cx.theme().foreground)
                            .child(SharedString::from(item.display_name.clone())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(SharedString::from(item.id.clone())),
                    ),
            );
        if checked {
            row = row.child(Icon::new(IconName::Check).small().text_color(cx.theme().primary));
        }
        Some(row.into_any_element())
    }
}

pub struct ComposerView {
    focus_handle: FocusHandle,
    app_state: Entity<AppState>,
    textarea: Entity<TextareaState>,
    disabled_bottom_input: Entity<InputState>,
    model_select: Entity<SelectState<ModelGroupDelegate>>,
    synced_model_keys: Vec<String>,
    synced_selected_key: Option<(String, String)>,
    synced_send_shortcut: Option<SendShortcut>,
    synced_locale: AppLocale,
    bottom_slot_width: f32,
    last_measured_text: String,
    last_measured_slot_w: f32,
    is_promoted: bool,
    at_query: Option<String>,
    ignored_at_positions: HashSet<usize>,
    file_picker_open: bool,
    file_picker_dir: String,
    file_picker_entries: Vec<FileBrowserEntry>,
    file_picker_selected_idx: usize,
    file_picker_scroll: ScrollHandle,
    slash_query: Option<String>,
    slash_selected_idx: usize,
    slash_scroll: ScrollHandle,
    suppress_enter_until: Option<Instant>,
    session_drafts: HashMap<Option<String>, String>,
    last_rendered_session_id: Option<String>,
}

impl gpui_kit::Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_composer(window, cx)
    }
}

/// Composer placeholder, composed from the configured send shortcut so the hint
/// follows Settings › Send shortcut (and the platform's modifier) instead of
/// being baked into one string.
fn composer_placeholder(locale: AppLocale, shortcut: SendShortcut) -> String {
    let key = match shortcut {
        SendShortcut::Enter => "Enter",
        SendShortcut::CmdEnter => {
            #[cfg(target_os = "macos")]
            { "Cmd+Enter" }
            #[cfg(not(target_os = "macos"))]
            { "Ctrl+Enter" }
        }
        SendShortcut::ShiftEnter => "Shift+Enter",
    };
    format!(
        "{} {}, {}",
        tr(locale, "chat.placeholderBase"),
        tr(locale, "chat.placeholderKeys"),
        tr(locale, "chat.placeholderSend").replace("{shortcut}", key)
    )
}

fn clamp_char_boundary(text: &str, mut byte_idx: usize) -> usize {
    byte_idx = byte_idx.min(text.len());
    while byte_idx > 0 && !text.is_char_boundary(byte_idx) {
        byte_idx -= 1;
    }
    byte_idx
}

fn popup_shell(cx: &App) -> Div {
    v_flex()
        .w_full()
        .overflow_hidden()
        .p_1p5()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
}

fn picker_row(id: impl Into<gpui_kit::ElementId>, selected: bool, cx: &App) -> Stateful<Div> {
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .px_2p5()
        .py_1p5()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .bg(if selected { cx.theme().accent.opacity(0.18) } else { cx.theme().transparent })
        .hover(|s| s.bg(cx.theme().secondary))
}

fn circle_btn(id: impl Into<gpui_kit::ElementId>) -> Button {
    Button::new(id).w(px(36.)).h(px(36.)).rounded_full().flex_shrink_0()
}

fn menu_toggle_item(
    menu: PopupMenu,
    label: impl Into<SharedString>,
    checked: bool,
    app: Entity<AppState>,
    on_toggle: impl Fn(&mut AppState, &mut Context<AppState>) + 'static,
) -> PopupMenu {
    menu.item(
        PopupMenuItem::new(label)
            .checked(checked)
            .on_click(move |_, _, cx| app.update(cx, |s, cx| on_toggle(s, cx))),
    )
}

impl ComposerView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (initial_locale, initial_shortcut, initial_visible_models, synced_selected_key) = {
            let s = app_state.read(cx);
            (
                s.locale,
                s.send_shortcut,
                s.visible_picker_models(),
                s.selected_model.as_ref().map(|m| (m.provider.clone(), m.id.clone())),
            )
        };
        let textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .placeholder(composer_placeholder(initial_locale, initial_shortcut))
                .submit_on_enter(initial_shortcut == SendShortcut::Enter)
        });
        let disabled_bottom_input = cx.new(|cx| InputState::new(window, cx));

        let synced_model_keys: Vec<String> = initial_visible_models
            .iter()
            .map(|m| format!("{}:{}", m.provider, m.id))
            .collect();
        let initial_delegate = ModelGroupDelegate::from_models(&initial_visible_models);
        let initial_selected_ix = synced_selected_key.as_ref().and_then(|(p, id)| {
            let key = SharedString::from(format!("{p}:{id}"));
            initial_delegate.position(&key)
        });
        let model_select = cx.new(|cx| {
            SelectState::new(initial_delegate, initial_selected_ix, window, cx).searchable(true)
        });

        let app_sub = app_state.clone();
        cx.subscribe(&textarea, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.on_textarea_change(state, &app_sub, cx);
            }
        })
        .detach();

        let app_model = app_state.clone();
        cx.subscribe(
            &model_select,
            move |_, _, event: &SelectEvent<ModelGroupDelegate>, cx| {
                let SelectEvent::Confirm(Some(key_val)) = event else { return; };
                let target_key = key_val.clone();
                app_model.update(cx, |s, cx| {
                    if let Some(m) = s
                        .visible_picker_models()
                        .into_iter()
                        .find(|m| format!("{}:{}", m.provider, m.id) == target_key.as_ref())
                    {
                        s.select_model(m, cx);
                    }
                });
            },
        )
        .detach();

        cx.observe(&app_state, |_, _, cx| cx.notify()).detach();

        let weak_self = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let mods = &event.keystroke.modifiers;
            if !matches!(key, "up" | "down" | "left" | "right" | "enter" | "tab" | "escape")
                || mods.control
                || mods.alt
                || mods.platform
                || mods.function
            {
                return;
            }
            let Some(entity) = weak_self.upgrade() else { return; };
            let handled = entity.update(cx, |this, cx| this.handle_picker_key(key, window, cx));
            if handled {
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .detach();

        Self {
            focus_handle: cx.focus_handle(),
            app_state,
            textarea,
            disabled_bottom_input,
            model_select,
            synced_model_keys,
            synced_selected_key,
            synced_send_shortcut: Some(initial_shortcut),
            synced_locale: initial_locale,
            bottom_slot_width: 560.0,
            last_measured_text: String::new(),
            last_measured_slot_w: 560.0,
            is_promoted: false,
            at_query: None,
            ignored_at_positions: HashSet::new(),
            file_picker_open: false,
            file_picker_dir: String::new(),
            file_picker_entries: Vec::new(),
            file_picker_selected_idx: 0,
            file_picker_scroll: ScrollHandle::new(),
            slash_query: None,
            slash_selected_idx: 0,
            slash_scroll: ScrollHandle::new(),
            suppress_enter_until: None,
            session_drafts: HashMap::new(),
            last_rendered_session_id: None,
        }
    }

    fn on_textarea_change(
        &mut self,
        state: Entity<TextareaState>,
        app_sub: &Entity<AppState>,
        cx: &mut Context<Self>,
    ) {
        let text = state.read(cx).value().to_string();
        let next_slash = text.trim_start().strip_prefix('/').and_then(|after| {
            (!after.contains(char::is_whitespace)).then(|| after.to_lowercase())
        });
        if self.slash_query != next_slash {
            self.slash_selected_idx = 0;
            self.slash_scroll.scroll_to_item(0);
            self.slash_query = next_slash;
        }

        self.ignored_at_positions.retain(|&pos| text.as_bytes().get(pos) == Some(&b'@'));

        let cursor_byte = clamp_char_boundary(&text, state.read(cx).cursor());
        let before_cursor = &text[..cursor_byte];
        let active_at = before_cursor.rfind('@').and_then(|at_pos| {
            if self.ignored_at_positions.contains(&at_pos) {
                return None;
            }
            let preceded_by_boundary = at_pos == 0
                || before_cursor[..at_pos].chars().next_back().is_some_and(char::is_whitespace);
            let after = &before_cursor[at_pos + 1..];
            (preceded_by_boundary && !after.contains(char::is_whitespace)).then_some(after)
        });

        if let Some(after) = active_at {
            self.at_query = Some(after.to_string());
            if after.is_empty() {
                self.file_picker_open = true;
                self.file_picker_dir.clear();
                self.reload_file_browser(cx);
            } else {
                self.file_picker_open = false;
                let q = after.to_string();
                app_sub.update(cx, |s, cx| s.run_file_fuzzy_search(&q, cx));
            }
        } else {
            if self.at_query.is_some() {
                self.file_picker_open = false;
            }
            self.at_query = None;
        }
        cx.notify();
    }

    fn handle_picker_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (modal_open, is_chat_page) = {
            let s = self.app_state.read(cx);
            (s.settings_open || s.find_open, s.active_page == WorkspacePage::Chat)
        };
        if modal_open || !is_chat_page {
            return false;
        }

        if !self.file_picker_open && self.at_query.is_none() {
            if self.slash_query.is_none()
                || !matches!(key, "up" | "down" | "enter" | "tab" | "escape")
            {
                return false;
            }
            let slash_items = self.filtered_slash_items(cx);
            let slen = slash_items.len();
            match key {
                "up" | "down" => {
                    if slen > 0 {
                        self.slash_selected_idx = if key == "up" {
                            self.slash_selected_idx.saturating_sub(1)
                        } else {
                            (self.slash_selected_idx + 1).min(slen - 1)
                        };
                        self.slash_scroll.scroll_to_item(self.slash_selected_idx);
                        cx.notify();
                    }
                    return true;
                }
                "enter" | "tab" => {
                    if let Some((cmd_name, _, exec_now)) = slash_items.get(self.slash_selected_idx).cloned() {
                        self.apply_slash_selection(cmd_name, exec_now && key == "enter", true, window, cx);
                        return true;
                    } else if key == "enter" {
                        self.slash_query = None;
                        self.submit(window, cx);
                        return true;
                    }
                    return false;
                }
                "escape" => {
                    self.slash_query = None;
                    self.slash_selected_idx = 0;
                    self.textarea.update(cx, |st, cx| st.focus(window, cx));
                    cx.notify();
                    return true;
                }
                _ => return false,
            }
        }

        let is_dir_browser = self.is_dir_browser_mode();
        let file_matches = (!is_dir_browser)
            .then(|| self.app_state.read(cx).file_search_results.clone())
            .unwrap_or_default();
        let len = if is_dir_browser { self.file_picker_entries.len() } else { file_matches.len().min(40) };

        match key {
            "up" | "down" => {
                if len > 0 {
                    self.file_picker_selected_idx = if key == "up" {
                        self.file_picker_selected_idx.saturating_sub(1)
                    } else {
                        (self.file_picker_selected_idx + 1).min(len - 1)
                    };
                    if key == "down" && self.file_picker_selected_idx + 1 == len {
                        self.file_picker_scroll.scroll_to_bottom();
                    } else {
                        let offset = usize::from(is_dir_browser && !self.file_picker_dir.is_empty());
                        self.file_picker_scroll.scroll_to_item(self.file_picker_selected_idx + offset);
                    }
                    cx.notify();
                }
                true
            }
            "right" => {
                if is_dir_browser {
                    if let Some(e) = self.file_picker_entries.get(self.file_picker_selected_idx).cloned() {
                        if e.is_dir {
                            self.enter_file_picker_dir(e.relative_path, cx);
                        }
                    }
                }
                true
            }
            "left" => {
                if is_dir_browser && !self.file_picker_dir.is_empty() {
                    self.exit_file_picker_dir(cx);
                }
                true
            }
            "enter" | "tab" if key == "enter" || is_dir_browser => {
                if key == "enter" {
                    self.suppress_enter_until = Some(Instant::now() + Duration::from_millis(120));
                }
                let target = if is_dir_browser {
                    self.file_picker_entries.get(self.file_picker_selected_idx).map(|e| {
                        if e.is_dir { format!("{}/", e.relative_path) } else { e.relative_path.clone() }
                    })
                } else {
                    file_matches.get(self.file_picker_selected_idx).map(|m| m.relative_path.clone())
                };
                if let Some(target) = target {
                    self.insert_file_reference(&target, window, cx);
                    self.textarea.update(cx, |st, cx| st.focus(window, cx));
                    true
                } else {
                    key == "enter"
                }
            }
            "escape" => {
                self.dismiss_file_picker(cx);
                self.textarea.update(cx, |st, cx| st.focus(window, cx));
                true
            }
            _ => false,
        }
    }

    fn apply_slash_selection(
        &mut self,
        cmd_name: String,
        exec_now: bool,
        from_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slash_query = None;
        self.slash_selected_idx = 0;
        if exec_now {
            self.textarea.update(cx, |st, cx| st.set_value("", window, cx));
            self.app_state.update(cx, |s, cx| s.submit_prompt(cmd_name, cx));
        } else {
            let val = format!("{cmd_name} ");
            self.textarea.update(cx, |st, cx| st.set_value(&val, window, cx));
            if from_keyboard {
                self.suppress_enter_until = Some(Instant::now() + Duration::from_millis(120));
                self.textarea.update(cx, |st, cx| st.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn set_textarea_and_move_cursor_end(
        &self,
        text: &str,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = text.bytes().filter(|&b| b == b'\n').count() as u32;
        let col = text.rsplit('\n').next().map(|s| s.chars().count() as u32).unwrap_or(0);
        self.textarea.update(cx, |st, cx| {
            st.set_value(text, window, cx);
            if focus {
                st.focus(window, cx);
            }
        });
        let textarea = self.textarea.clone();
        window.defer(cx, move |window, cx| {
            textarea.update(cx, |st, cx| {
                st.set_cursor_position(Position::new(line, col), window, cx);
            });
        });
    }

    fn clear_pickers(&mut self) {
        self.at_query = None;
        self.ignored_at_positions.clear();
        self.file_picker_open = false;
        self.slash_query = None;
    }

    fn filtered_slash_items(&self, cx: &App) -> Vec<(String, String, bool)> {
        let Some(ref sq) = self.slash_query else { return Vec::new(); };
        let s = self.app_state.read(cx);
        let locale = s.locale;
        let mut items: Vec<(String, String, bool)> = BUILTIN_SLASH_COMMANDS
            .iter()
            .filter(|c| sq.is_empty() || c.name.contains(sq.as_str()))
            .map(|c| (format!("/{}", c.name), tr(locale, c.desc_key).to_string(), c.execute_immediately))
            .collect();
        for sk in &s.skills {
            if sk.enabled && (sq.is_empty() || sk.name.to_lowercase().contains(sq.as_str())) {
                items.push((format!("/skill:{}", sk.name), sk.description.clone(), false));
            }
        }
        items
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.textarea.read(cx).value().to_string();
        let has_images = !self.app_state.read(cx).pending_image_attachments.is_empty();
        if text.trim().is_empty() && !has_images {
            return;
        }
        self.textarea.update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_pickers();
        self.app_state.update(cx, |s, cx| s.submit_prompt(text, cx));
    }

    fn dismiss_file_picker(&mut self, cx: &mut Context<Self>) {
        if self.at_query.is_some() {
            let text = self.textarea.read(cx).value().to_string();
            let cursor_byte = clamp_char_boundary(&text, self.textarea.read(cx).cursor());
            if let Some(at_pos) = text[..cursor_byte].rfind('@') {
                self.ignored_at_positions.insert(at_pos);
            }
        }
        self.at_query = None;
        self.file_picker_open = false;
        cx.notify();
    }

    fn is_dir_browser_mode(&self) -> bool {
        self.file_picker_open && self.at_query.as_deref().map(str::is_empty).unwrap_or(true)
    }

    fn reload_file_browser(&mut self, cx: &App) {
        let root = self.app_state.read(cx).active_cwd.clone();
        self.file_picker_entries = list_workspace_directory(&root, &self.file_picker_dir);
        self.file_picker_selected_idx = 0;
    }

    fn enter_file_picker_dir(&mut self, rel_dir: String, cx: &mut Context<Self>) {
        self.file_picker_dir = rel_dir;
        self.reload_file_browser(cx);
        self.file_picker_scroll.scroll_to_item(0);
        cx.notify();
    }

    fn exit_file_picker_dir(&mut self, cx: &mut Context<Self>) {
        if self.file_picker_dir.is_empty() {
            return;
        }
        let prev_dir = self.file_picker_dir.clone();
        if let Some(slash) = self.file_picker_dir.rfind('/') {
            self.file_picker_dir.truncate(slash);
        } else {
            self.file_picker_dir.clear();
        }
        self.reload_file_browser(cx);
        if let Some(pos) = self.file_picker_entries.iter().position(|e| e.relative_path == prev_dir) {
            self.file_picker_selected_idx = pos;
            self.file_picker_scroll.scroll_to_item(pos);
        }
        cx.notify();
    }

    fn insert_file_reference(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.textarea.read(cx).value().to_string();
        let (updated, inserted_at_pos) = if self.at_query.is_some() {
            let cursor_byte = clamp_char_boundary(&cur, self.textarea.read(cx).cursor());
            if let Some(pos) = cur[..cursor_byte].rfind('@') {
                (format!("{}@{} {}", &cur[..pos], rel, &cur[cursor_byte..]), pos)
            } else {
                (format!("{cur}@{rel} "), cur.len())
            }
        } else {
            let sep = if cur.is_empty() || cur.ends_with(char::is_whitespace) { "" } else { " " };
            (format!("{cur}{sep}@{rel} "), cur.len() + sep.len())
        };
        self.ignored_at_positions.insert(inserted_at_pos);
        self.at_query = None;
        self.file_picker_open = false;
        self.set_textarea_and_move_cursor_end(&updated, false, window, cx);
        cx.notify();
    }

    fn sync_session_and_pending_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active_sid = self.app_state.read(cx).active_session_id.clone();
        if active_sid != self.last_rendered_session_id {
            let current_text = self.textarea.read(cx).value().to_string();
            if !current_text.trim().is_empty() {
                self.session_drafts.insert(self.last_rendered_session_id.clone(), current_text);
            } else {
                self.session_drafts.remove(&self.last_rendered_session_id);
            }
            self.last_rendered_session_id = active_sid.clone();
            let saved_draft = self.session_drafts.get(&active_sid).cloned().unwrap_or_default();
            self.textarea.update(cx, |st, cx| st.set_value(&saved_draft, window, cx));
            self.is_promoted = false;
            self.at_query = None;
            self.file_picker_open = false;
            self.slash_query = None;
        }

        let (restore, pending_paste, pending_mention) = self.app_state.update(cx, |s, _| {
            (
                s.draft_restore_text.take(),
                s.pending_composer_paste.take(),
                s.pending_composer_mention.take(),
            )
        });
        if let Some(restored) = restore {
            self.set_textarea_and_move_cursor_end(&restored, false, window, cx);
        }
        if let Some(paste_text) = pending_paste {
            let cur = self.textarea.read(cx).value().to_string();
            let sep = if cur.is_empty() || cur.ends_with('\n') || cur.ends_with(' ') { "" } else { "\n" };
            self.set_textarea_and_move_cursor_end(&format!("{cur}{sep}{paste_text}"), true, window, cx);
        }
        if let Some(mention) = pending_mention {
            let cur = self.textarea.read(cx).value().to_string();
            let sep = if cur.is_empty() || cur.ends_with(char::is_whitespace) { "" } else { " " };
            self.set_textarea_and_move_cursor_end(&format!("{cur}{sep}{mention} "), false, window, cx);
        }
    }

    fn sync_model_and_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (model_keys, models_snapshot, selected_key, send_shortcut, locale_now) = {
            let s = self.app_state.read(cx);
            let visible = s.visible_picker_models();
            let keys: Vec<String> = visible.iter().map(|m| format!("{}:{}", m.provider, m.id)).collect();
            let sel_key = s.selected_model.as_ref().map(|m| (m.provider.clone(), m.id.clone()));
            (keys, visible, sel_key, s.send_shortcut, s.locale)
        };
        let keys_changed = model_keys != self.synced_model_keys;
        let sel_changed = selected_key != self.synced_selected_key;
        if keys_changed || sel_changed {
            let delegate = ModelGroupDelegate::from_models(&models_snapshot);
            let sel_ix = selected_key.as_ref().and_then(|(p, id)| {
                let k = SharedString::from(format!("{p}:{id}"));
                delegate.position(&k)
            });
            self.synced_selected_key = selected_key;
            if keys_changed {
                self.synced_model_keys = model_keys;
                self.model_select.update(cx, |sel, cx| {
                    sel.set_items(delegate, window, cx);
                    sel.set_selected_index(sel_ix, window, cx);
                });
            } else {
                self.model_select.update(cx, |sel, cx| sel.set_selected_index(sel_ix, window, cx));
            }
        }

        let shortcut_changed = self.synced_send_shortcut != Some(send_shortcut);
        let locale_changed = self.synced_locale != locale_now;
        if shortcut_changed {
            self.synced_send_shortcut = Some(send_shortcut);
            self.textarea.update(cx, |st, cx| {
                st.set_submit_on_enter(send_shortcut == SendShortcut::Enter, cx);
            });
        }
        if shortcut_changed || locale_changed {
            self.synced_locale = locale_now;
            let placeholder = composer_placeholder(locale_now, send_shortcut);
            self.textarea.update(cx, |st, cx| st.set_placeholder(placeholder, window, cx));
        }
    }

    fn update_promotion_state(&mut self, current_text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let should_promote = if current_text.contains('\n') {
            true
        } else if current_text.is_empty() {
            false
        } else if current_text == self.last_measured_text
            && (self.bottom_slot_width - self.last_measured_slot_w).abs() < 1.0
        {
            self.is_promoted
        } else {
            self.last_measured_text.clear();
            self.last_measured_text.push_str(current_text);
            self.last_measured_slot_w = self.bottom_slot_width;
            let run = TextRun {
                len: current_text.len(),
                font: Font { family: cx.theme().font_family.clone(), ..Default::default() },
                color: cx.theme().foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let measured_w: f32 = window
                .text_system()
                .shape_line(SharedString::from(current_text.to_string()), px(14.), &[run], None)
                .width
                .into();
            let avail = (self.bottom_slot_width - 20.0).max(200.0);
            if self.is_promoted { measured_w > (avail - 24.0).max(160.0) } else { measured_w > avail }
        };
        if should_promote != self.is_promoted {
            self.is_promoted = should_promote;
            self.textarea.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn render_todos_card(
        &self,
        todos: Vec<TodoWidgetItem>,
        todos_expanded: bool,
        locale: AppLocale,
        cx: &Context<Self>,
    ) -> AnyElement {
        let done_count = todos.iter().filter(|t| t.done).count();
        let total_count = todos.len();
        let pct = (done_count as f32 / total_count as f32) * 100.0;
        let app_toggle = self.app_state.clone();
        let app_dismiss = self.app_state.clone();

        let todo_header = h_flex()
            .id("rpiv-todos-header")
            .w_full()
            .px_3()
            .py_2()
            .justify_between()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(cx.theme().background.opacity(0.45)))
            .on_click(move |_, _, cx| {
                app_toggle.update(cx, |s, cx| {
                    s.todos_expanded = !s.todos_expanded;
                    cx.notify();
                });
            })
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::CircleCheck).xsmall())
                    .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child("rpiv-todos"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{}/{} {}",
                                format_commas(done_count),
                                format_commas(total_count),
                                tr(locale, "chat.todosCompleted")
                            )),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .child(div().w(px(72.)).child(Progress::new("rpiv-todos-prog").value(pct)))
                    .child(
                        Icon::new(if todos_expanded { IconName::ChevronDown } else { IconName::ChevronUp })
                            .xsmall(),
                    )
                    .child(
                        div()
                            .id("rpiv-todos-dismiss")
                            .flex_shrink_0()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new("rpiv-todos-dismiss-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .tooltip(tr(locale, "chat.dismissTodos"))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        app_dismiss.update(cx, |s, cx| s.dismiss_todos(cx));
                                    }),
                            ),
                    ),
            );

        let mut card = v_flex()
            .w_full()
            .overflow_hidden()
            .rounded_xl()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(todo_header);

        if todos_expanded {
            card = card.child(
                v_flex()
                    .id("rpiv-todos-scroll")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .px_3()
                    .py_2()
                    .gap_1p5()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .children(todos.into_iter().enumerate().map(|(idx, item)| {
                        h_flex()
                            .id(("todo-item", idx))
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(if item.done { IconName::CircleCheck } else { IconName::Dash }).xsmall())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .truncate()
                                    .text_color(if item.done {
                                        cx.theme().muted_foreground
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .child(item.content),
                            )
                    })),
            );
        }
        card.into_any_element()
    }

    fn render_outbox(&self, outbox: Vec<QueuedPrompt>, locale: AppLocale, cx: &Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .p_2()
            .gap_1()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{} ({})", tr(locale, "chat.queued"), format_commas(outbox.len()))),
            )
            .children(outbox.into_iter().map(|item| {
                let qid = item.id;
                let (app_send, app_edit, app_edit_txt, app_rm) = (
                    self.app_state.clone(),
                    self.app_state.clone(),
                    self.app_state.clone(),
                    self.app_state.clone(),
                );
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id(("edit-queue-text", qid))
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .cursor_pointer()
                            .hover(|s| s.text_color(cx.theme().foreground))
                            .on_click(move |_, _, cx| {
                                app_edit_txt.update(cx, |s, cx| s.edit_queued_message(qid, cx));
                            })
                            .child(SharedString::from(item.text)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new(("send-queue-now", qid))
                                    .ghost()
                                    .xsmall()
                                    .h(px(24.))
                                    .icon(IconName::ArrowUp)
                                    .label(tr(locale, "chat.sendQueuedNow"))
                                    .tooltip(tr(locale, "chat.sendQueuedNow"))
                                    .on_click(move |_, _, cx| {
                                        app_send.update(cx, |s, cx| s.send_queued_now(qid, cx));
                                    }),
                            )
                            .child(
                                Button::new(("edit-queue", qid))
                                    .ghost()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .icon(IconName::Undo2)
                                    .tooltip(tr(locale, "chat.editQueuedMessage"))
                                    .on_click(move |_, _, cx| {
                                        app_edit.update(cx, |s, cx| s.edit_queued_message(qid, cx));
                                    }),
                            )
                            .child(
                                Button::new(("rm-queue", qid))
                                    .ghost()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .icon(Icon::new(TrashIcon))
                                    .tooltip(tr(locale, "chat.deleteQueuedMessage"))
                                    .on_click(move |_, _, cx| {
                                        app_rm.update(cx, |s, cx| s.delete_queued_message(qid, cx));
                                    }),
                            ),
                    )
            }))
            .into_any_element()
    }

    fn render_slash_popup(&mut self, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let items = self.filtered_slash_items(cx);
        if !items.is_empty() && self.slash_selected_idx >= items.len() {
            self.slash_selected_idx = items.len() - 1;
        }
        let selected_idx = self.slash_selected_idx;

        let mut popup = popup_shell(cx).max_h(px(260.)).gap_0p5().child(
            h_flex()
                .px_2p5()
                .py_1()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(locale, "chat.slashCommands")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} {}", format_commas(items.len()), tr(locale, "chat.available"))),
                ),
        );

        if items.is_empty() {
            popup = popup.child(
                div()
                    .px_2p5()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(locale, "chat.noCommands")),
            );
        } else {
            popup = popup.child(
                v_flex()
                    .id("slash-cmd-scroll")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .max_h(px(210.))
                    .overflow_y_scroll()
                    .track_scroll(&self.slash_scroll)
                    .gap_0p5()
                    .children(items.into_iter().enumerate().map(|(idx, (cmd_name, desc, exec_now))| {
                        let cmd_fill = cmd_name.clone();
                        picker_row(("slash-cmd-row", idx), idx == selected_idx, cx)
                            .gap_3()
                            .justify_start()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_slash_selection(cmd_fill.clone(), exec_now, false, window, cx);
                            }))
                            .child(
                                div()
                                    .w(px(140.))
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(SharedString::from(cmd_name)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(SharedString::from(desc)),
                            )
                    })),
            );
        }
        popup.into_any_element()
    }

    fn render_file_picker_popup(&mut self, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let is_dir_browser = self.is_dir_browser_mode();
        let file_matches = (!is_dir_browser)
            .then(|| self.app_state.read(cx).file_search_results.clone())
            .unwrap_or_default();
        let list_len = if is_dir_browser { self.file_picker_entries.len() } else { file_matches.len().min(40) };
        if list_len > 0 && self.file_picker_selected_idx >= list_len {
            self.file_picker_selected_idx = list_len - 1;
        }
        let selected_ix = self.file_picker_selected_idx;

        let mut list_scroll = v_flex()
            .id("at-file-scroll")
            .track_scroll(&self.file_picker_scroll)
            .w_full()
            .max_h(px(210.))
            .pb_1()
            .overflow_y_scroll()
            .cursor_pointer();

        if list_len == 0 {
            list_scroll = list_scroll.child(
                div()
                    .px_2p5()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(locale, "chat.noFiles")),
            );
        } else if is_dir_browser {
            if !self.file_picker_dir.is_empty() {
                list_scroll = list_scroll.child(
                    picker_row("at-file-parent-dir", false, cx)
                        .gap_2()
                        .on_click(cx.listener(|this, _, _, cx| this.exit_file_picker_dir(cx)))
                        .child(Icon::new(IconName::FolderOpen).xsmall().text_color(cx.theme().muted_foreground))
                        .child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child("...")),
                );
            }
            let entries = self.file_picker_entries.clone();
            list_scroll = list_scroll.children(entries.into_iter().enumerate().map(|(idx, entry)| {
                let rel = entry.relative_path.clone();
                let rel_pick_dir = entry.relative_path.clone();
                let is_dir = entry.is_dir;
                picker_row(("at-file-row", idx), idx == selected_ix, cx)
                    .gap_2()
                    .justify_between()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_dir {
                            this.enter_file_picker_dir(rel.clone(), cx);
                        } else {
                            this.insert_file_reference(&rel, window, cx);
                        }
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                Icon::new(if is_dir { IconName::Folder } else { IconName::FileText })
                                    .xsmall()
                                    .text_color(if is_dir {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().muted_foreground
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().foreground)
                                    .truncate()
                                    .child(SharedString::from(entry.name)),
                            ),
                    )
                    .children(is_dir.then(|| {
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new(("pick-dir-ref", idx))
                                    .ghost()
                                    .xsmall()
                                    .icon(AtSignIcon)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.insert_file_reference(&format!("{rel_pick_dir}/"), window, cx);
                                        this.textarea.update(cx, |st, cx| st.focus(window, cx));
                                    })),
                            )
                            .child(Icon::new(IconName::ChevronRight).xsmall().text_color(cx.theme().muted_foreground))
                    }))
            }));
        } else {
            list_scroll = list_scroll.children(file_matches.iter().take(40).enumerate().map(|(idx, m)| {
                let rel = m.relative_path.clone();
                picker_row(("at-file-row", idx), idx == selected_ix, cx)
                    .gap_2()
                    .justify_start()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_file_reference(&rel, window, cx);
                    }))
                    .child(Icon::new(IconName::FileText).xsmall())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(cx.theme().foreground)
                            .truncate()
                            .child(SharedString::from(m.relative_path.clone())),
                    )
            }));
        }

        let header_title = if is_dir_browser {
            if self.file_picker_dir.is_empty() { "/".to_string() } else { format!("/{}", self.file_picker_dir) }
        } else {
            tr(locale, "chat.projectFiles").to_string()
        };

        popup_shell(cx)
            .gap_1()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .children((is_dir_browser && !self.file_picker_dir.is_empty()).then(|| {
                                Button::new("file-picker-back")
                                    .ghost()
                                    .small()
                                    .h(px(26.))
                                    .w(px(26.))
                                    .icon(IconName::ChevronLeft)
                                    .on_click(cx.listener(|this, _, _, cx| this.exit_file_picker_dir(cx)))
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(SharedString::from(header_title)),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground.opacity(0.75))
                                    .child(if is_dir_browser {
                                        "↑↓ · ←/→ · Enter · Tab · Esc"
                                    } else {
                                        "↑↓ · Enter · Esc"
                                    }),
                            )
                            .child(
                                Button::new("close-at-popup")
                                    .ghost()
                                    .small()
                                    .h(px(28.))
                                    .w(px(28.))
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.dismiss_file_picker(cx);
                                        this.textarea.update(cx, |st, cx| st.focus(window, cx));
                                    })),
                            ),
                    ),
            )
            .child(list_scroll)
            .into_any_element()
    }

    fn render_pending_images_strip(
        &self,
        pending_images: &[AttachmentItem],
        cx: &Context<Self>,
    ) -> AnyElement {
        let app_rm = self.app_state.clone();
        h_flex()
            .id("composer-pending-images")
            .w_full()
            .overflow_x_scroll()
            .px_3()
            .pt_2p5()
            .pb_1()
            .gap_2()
            .items_center()
            .children(pending_images.iter().enumerate().map(|(idx, att)| {
                let app_del = app_rm.clone();
                let thumb_el = if let Some(ref path) = att.local_path {
                    gpui_kit::img(path.clone()).size_full().object_fit(ObjectFit::Cover).into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(att.name.clone())
                        .into_any_element()
                };
                div()
                    .id(("composer-img-thumb", idx))
                    .relative()
                    .flex_shrink_0()
                    .w(px(64.))
                    .h(px(64.))
                    .rounded_md()
                    .overflow_hidden()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .child(thumb_el)
                    .child(
                        div()
                            .id(("composer-img-remove", idx))
                            .absolute()
                            .top(px(2.))
                            .right(px(2.))
                            .w(px(18.))
                            .h(px(18.))
                            .rounded_full()
                            .bg(cx.theme().background.opacity(0.85))
                            .border_1()
                            .border_color(cx.theme().border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(cx.theme().danger).text_color(cx.theme().danger_foreground))
                            .on_click(move |_, _, cx| {
                                app_del.update(cx, |s, cx| s.remove_pending_image_attachment(idx, cx));
                            })
                            .child(Icon::new(IconName::Close).size(px(10.))),
                    )
            }))
            .into_any_element()
    }

    fn render_thinking_dropdown(&self, state: &AppState, locale: AppLocale) -> AnyElement {
        let thinking = state.thinking_level;
        let (supported_thinking, thinking_map): (Vec<String>, HashMap<String, String>) = state
            .selected_model
            .as_ref()
            .map(|m| (m.thinking_levels.clone(), m.thinking_level_map.clone()))
            .unwrap_or_default();

        let mut levels: Vec<String> = supported_thinking
            .into_iter()
            .filter(|l| parse_thinking_level_str_local(l).is_some())
            .collect();
        AppState::sanitize_thinking_levels(&mut levels, &thinking_map, &Default::default());
        if levels.is_empty() {
            return div().into_any_element();
        }

        let effective_level = levels
            .iter()
            .find(|l| parse_thinking_level_str_local(l) == Some(thinking))
            .or_else(|| {
                levels
                    .iter()
                    .find(|l| l.as_str() != "off" && parse_thinking_level_str_local(l) == Some(ThinkingLevel::Medium))
            })
            .or_else(|| levels.iter().find(|l| l.as_str() != "off"))
            .cloned()
            .unwrap_or_else(|| "off".to_string());
        let active_label = thinking_map.get(&effective_level).cloned().unwrap_or(effective_level);

        let btn = Button::new("thinking-menu-btn")
            .ghost()
            .small()
            .h(px(32.))
            .label(active_label.clone())
            .tooltip(format!("{}: {}", tr(locale, "chat.reasoningHeading"), active_label));

        if levels.len() <= 1 {
            return btn.disabled(true).into_any_element();
        }

        let app_think = self.app_state.clone();
        btn.dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, _| {
            menu = menu.label(tr(locale, "chat.reasoningHeading"));
            for lvl_str in &levels {
                let Some(lvl) = parse_thinking_level_str_local(lvl_str) else { continue; };
                let display_name = thinking_map.get(lvl_str.as_str()).map(String::as_str).unwrap_or(lvl_str);
                let desc = tr(locale, lvl.description_key());
                let label = if display_name != lvl_str {
                    format!("{display_name} ({lvl_str}) — {desc}")
                } else {
                    format!("{display_name} — {desc}")
                };
                menu = menu_toggle_item(menu, label, lvl == thinking, app_think.clone(), move |s, cx| {
                    s.set_thinking_level_choice(lvl, cx);
                });
            }
            menu
        })
        .into_any_element()
    }

    fn render_context_dropdown(&self, state: &AppState, locale: AppLocale, cx: &Context<Self>) -> AnyElement {
        let (has_ctx, ctx_tokens, ctx_window, ctx_pct, total_cost) = (
            state.stats.has_context_usage,
            state.stats.context_tokens,
            state.stats.context_window,
            state.stats.context_used_pct,
            state.stats.cost_usd,
        );
        let ctx_loading = state.is_context_window_loading();
        let ctx_ring_color = if ctx_loading || !has_ctx || ctx_tokens.is_none() {
            cx.theme().muted_foreground
        } else if ctx_pct >= 90.0 {
            cx.theme().danger
        } else if ctx_pct >= 75.0 {
            cx.theme().warning
        } else {
            cx.theme().foreground
        };
        let ctx_label = if ctx_loading {
            "…".to_string()
        } else if has_ctx && ctx_tokens.is_some() {
            format!("{ctx_pct:.0}%")
        } else {
            "—".to_string()
        };
        let mut parts = Vec::new();
        if ctx_loading {
            parts.push(tr(locale, "chat.loadingContextWindow").to_string());
            if let Some(tok) = ctx_tokens {
                parts.push(format!("{} / …", format_tokens_km(tok)));
            }
        } else if has_ctx && ctx_tokens.is_some() {
            parts.push(format!("{ctx_pct:.1}%"));
            if let (Some(tok), Some(win)) = (ctx_tokens, ctx_window) {
                parts.push(format!("{} / {}", format_tokens_km(tok), format_tokens_km(win)));
            }
        } else if let Some(win) = ctx_window {
            parts.push(format!("— / {}", format_tokens_km(win)));
        } else {
            parts.push(tr(locale, "chat.contextUsage").to_string());
        }
        if total_cost > 0.0 {
            parts.push(format!("${total_cost:.3}"));
        }

        let can_compact = state.active_session_id.is_some()
            && state.sidecar_connected
            && !state.is_compacting
            && !state.is_agent_running;
        let is_compacting = state.is_compacting;
        let app_compact = self.app_state.clone();
        let app_details = self.app_state.clone();

        Button::new("composer-ctx-usage")
            .ghost()
            .small()
            .h(px(32.))
            .px_2p5()
            .tooltip(parts.join(" · "))
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(if ctx_loading {
                        Spinner::new()
                            .icon(Icon::new(LoaderCircleIcon))
                            .xsmall()
                            .color(cx.theme().muted_foreground)
                            .into_any_element()
                    } else {
                        ProgressCircle::new("composer-ctx-circle")
                            .value(if has_ctx && ctx_tokens.is_some() { ctx_pct.max(4.0) } else { 0.0 })
                            .size(px(15.))
                            .color(ctx_ring_color)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().muted_foreground)
                            .child(ctx_label),
                    ),
            )
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let (app_c, app_d) = (app_compact.clone(), app_details.clone());
                menu.item(
                    PopupMenuItem::new(tr(locale, if is_compacting { "chat.compacting" } else { "chat.compactContext" }))
                        .icon(if is_compacting { IconName::LoaderCircle } else { IconName::Minimize })
                        .disabled(!can_compact)
                        .on_click(move |_, _, cx| app_c.update(cx, |s, cx| s.trigger_compact(cx))),
                )
                .item(
                    PopupMenuItem::new(tr(locale, "chat.viewSessionDetails"))
                        .icon(IconName::Inspector)
                        .on_click(move |_, _, cx| {
                            app_d.update(cx, |s, cx| s.open_right_tab(RightPanelTab::Inspector, cx));
                        }),
                )
            })
            .into_any_element()
    }

    fn render_controls_row(&self, state: &AppState, locale: AppLocale, cx: &Context<Self>) -> AnyElement {
        let preset = state.tool_preset;
        let (auto_compaction, auto_retry, steering_mode, follow_up_mode) = (
            state.auto_compaction,
            state.auto_retry,
            state.steering_mode,
            state.follow_up_mode,
        );
        let is_workspace_project = !state.active_is_temp_chat
            && !state.active_session_id.as_ref().is_some_and(|sid| state.temp_chat_ids.contains(sid))
            && state.active_workspace_kind != WorkspaceKind::Chat
            && !crate::client::local_store::is_chat_workspace_cwd(&state.active_cwd);
        let project_label = SharedString::from(
            state.active_cwd.file_name().and_then(|n| n.to_str()).unwrap_or("Workspace").to_string(),
        );
        let (app_proj, app_preset, app_auto) = (
            self.app_state.clone(),
            self.app_state.clone(),
            self.app_state.clone(),
        );

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .children(is_workspace_project.then(|| {
                        Button::new("composer-project-chip")
                            .ghost()
                            .small()
                            .h(px(32.))
                            .icon(IconName::Folder)
                            .label(project_label)
                            .tooltip(tr(locale, "panel.files"))
                            .on_click(move |_, _, cx| {
                                app_proj.update(cx, |s, cx| s.open_right_tab(RightPanelTab::Files, cx));
                            })
                    }))
                    .child(
                        div().w(px(210.)).child(
                            Select::new(&self.model_select)
                                .appearance(false)
                                .small()
                                .h(px(32.))
                                .menu_width(px(320.))
                                .menu_max_h(px(280.)),
                        ),
                    )
                    .child(self.render_thinking_dropdown(state, locale))
                    .child(self.render_context_dropdown(state, locale, cx)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        Button::new("tools-menu-btn")
                            .ghost()
                            .small()
                            .h(px(32.))
                            .icon(Icon::new(ShieldIcon))
                            .label(tr(locale, preset.label_key()))
                            .tooltip(format!(
                                "{}: {} — {}",
                                tr(locale, "chat.toolsHeading"),
                                tr(locale, preset.label_key()),
                                tr(locale, preset.description_key())
                            ))
                            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
                                menu = menu.label(tr(locale, "chat.toolsHeading"));
                                for &p in ToolPreset::all() {
                                    let label = format!("{} — {}", tr(locale, p.label_key()), tr(locale, p.description_key()));
                                    menu = menu_toggle_item(menu, label, p == preset, app_preset.clone(), move |s, cx| {
                                        s.set_tool_preset_choice(p, cx);
                                    });
                                }
                                menu
                            }),
                    )
                    .child(
                        Button::new("automation-menu-btn")
                            .ghost()
                            .w(px(32.))
                            .h(px(32.))
                            .icon(Icon::new(ZapIcon))
                            .tooltip(tr(locale, "chat.automationTooltip"))
                            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
                                let app_cmp = app_auto.clone();
                                menu = menu
                                    .label(tr(locale, "chat.automationHeading"))
                                    .item(
                                        PopupMenuItem::new(tr(locale, "chat.compactNow"))
                                            .icon(IconName::Minimize)
                                            .on_click(move |_, _, cx| app_cmp.update(cx, |s, cx| s.trigger_compact(cx))),
                                    )
                                    .separator();
                                menu = menu_toggle_item(menu, tr(locale, "chat.autoCompaction"), auto_compaction, app_auto.clone(), move |s, cx| {
                                    s.set_auto_compaction(!auto_compaction, cx);
                                });
                                menu = menu_toggle_item(menu, tr(locale, "chat.autoRetry"), auto_retry, app_auto.clone(), move |s, cx| {
                                    s.set_auto_retry(!auto_retry, cx);
                                });
                                menu = menu.separator().label(tr(locale, "chat.steeringMode"));
                                for (key, mode) in [("chat.steeringAll", SteeringMode::All), ("chat.steeringOne", SteeringMode::OneAtATime)] {
                                    menu = menu_toggle_item(menu, tr(locale, key), steering_mode == mode, app_auto.clone(), move |s, cx| {
                                        s.set_steering_mode(mode, cx);
                                    });
                                }
                                menu = menu.separator().label(tr(locale, "chat.followUpMode"));
                                for (key, mode) in [("chat.followUpAll", SteeringMode::All), ("chat.followUpOne", SteeringMode::OneAtATime)] {
                                    menu = menu_toggle_item(menu, tr(locale, key), follow_up_mode == mode, app_auto.clone(), move |s, cx| {
                                        s.set_follow_up_mode(mode, cx);
                                    });
                                }
                                menu
                            }),
                    ),
            )
            .into_any_element()
    }

    pub fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_session_and_pending_inputs(window, cx);
        self.sync_model_and_settings(window, cx);

        let current_text = self.textarea.read(cx).value().to_string();
        let has_text = !current_text.trim().is_empty();
        self.update_promotion_state(&current_text, window, cx);

        let (locale, send_shortcut, is_running, activity_hint, outbox, pending_images, todos, todos_expanded, todos_hidden, chat_content_width) = {
            let s = self.app_state.read(cx);
            (
                s.locale,
                s.send_shortcut,
                s.is_agent_running,
                compute_composer_activity_hint(s, s.locale),
                s.outbox.clone(),
                s.pending_image_attachments.clone(),
                s.todos.clone(),
                s.todos_expanded,
                s.todos_hidden,
                s.chat_content_width,
            )
        };
        let has_sendable = has_text || !pending_images.is_empty();

        let mut wrapper = v_flex()
            .w_full()
            .max_w(px(chat_content_width))
            .mx_auto()
            .gap_2()
            .track_focus(&self.focus_handle);

        if let Some(hint) = activity_hint {
            wrapper = wrapper.child(
                h_flex().w_full().px_2().pb_0p5().child(
                    div()
                        .max_w(px(400.))
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            ShimmerText::new(hint)
                                .id("composer-activity-shimmer")
                                .duration(Duration::from_millis(1400))
                                .text_xs(),
                        ),
                ),
            );
        }
        if !todos.is_empty() && !todos_hidden {
            wrapper = wrapper.child(self.render_todos_card(todos, todos_expanded, locale, cx));
        }
        if !outbox.is_empty() {
            wrapper = wrapper.child(self.render_outbox(outbox, locale, cx));
        }
        if self.slash_query.is_some() {
            wrapper = wrapper.child(self.render_slash_popup(locale, cx));
        }
        if self.at_query.is_some() || self.file_picker_open {
            wrapper = wrapper.child(self.render_file_picker_popup(locale, cx));
        }

        let app_stop = self.app_state.clone();
        let send_action_btn = if is_running && !has_sendable {
            circle_btn("composer-stop-btn")
                .danger()
                .icon(IconName::Square)
                .tooltip(tr(locale, "chat.stopAgent"))
                .on_click(move |_, _, cx| app_stop.update(cx, |s, cx| s.stop_running_agent(cx)))
                .into_any_element()
        } else {
            let send_tooltip = if is_running {
                tr(locale, "chat.queueMessage")
            } else {
                match send_shortcut {
                    SendShortcut::Enter => tr(locale, "chat.sendEnter"),
                    SendShortcut::CmdEnter => {
                        #[cfg(target_os = "macos")]
                        { tr(locale, "chat.sendCmdEnter") }
                        #[cfg(not(target_os = "macos"))]
                        { tr(locale, "chat.sendCtrlEnter") }
                    }
                    SendShortcut::ShiftEnter => tr(locale, "chat.sendShiftEnter"),
                }
            };
            circle_btn("composer-send-btn")
                .primary()
                .icon(IconName::ArrowUp)
                .tooltip(send_tooltip)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
                .into_any_element()
        };

        let build_active_textarea = || {
            div()
                .w_full()
                .min_w_0()
                .capture_key_down(cx.listener(move |this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if (this.file_picker_open || this.at_query.is_some())
                        && matches!(key, "up" | "down" | "left" | "right" | "enter" | "tab" | "escape")
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    if this.slash_query.is_some()
                        && matches!(key, "up" | "down" | "enter" | "tab" | "escape")
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    if key == "enter" {
                        if this.suppress_enter_until.is_some_and(|until| Instant::now() < until) {
                            window.prevent_default();
                            cx.stop_propagation();
                            return;
                        }
                        let sc = this.app_state.read(cx).send_shortcut;
                        let sec = event.keystroke.modifiers.secondary(cx);
                        let shift = event.keystroke.modifiers.shift;
                        let should_send = match sc {
                            SendShortcut::Enter => !shift && !sec,
                            SendShortcut::CmdEnter => sec && !shift,
                            SendShortcut::ShiftEnter => shift && !sec,
                        };
                        if should_send {
                            cx.stop_propagation();
                            this.submit(window, cx);
                        }
                    }
                }))
                .child(Textarea::new(&self.textarea).appearance(false))
        };

        let entity_for_bounds = cx.entity().clone();
        let promoted_top = self
            .is_promoted
            .then(|| div().w_full().px_4().pt_2p5().pb_0p5().child(build_active_textarea()));
        let bottom_middle_child = if self.is_promoted {
            Input::new(&self.disabled_bottom_input).appearance(false).disabled(true).into_any_element()
        } else {
            build_active_textarea().into_any_element()
        };
        let bottom_middle_slot = div()
            .flex_1()
            .min_w_0()
            .on_prepaint(move |bounds, _, cx| {
                let w: f32 = bounds.size.width.into();
                entity_for_bounds.update(cx, |this, _| {
                    if w > 80.0 {
                        this.bottom_slot_width = w;
                    }
                });
            })
            .child(bottom_middle_child);

        let app_inline_stop = self.app_state.clone();
        let bottom_row = h_flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_3()
            .py_2()
            .child(
                circle_btn("composer-attach-btn")
                    .ghost()
                    .icon(IconName::Plus)
                    .tooltip(tr(locale, "chat.referenceFiles"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.file_picker_open = !this.file_picker_open;
                        if this.file_picker_open {
                            this.at_query = None;
                            this.file_picker_dir.clear();
                            this.reload_file_browser(cx);
                            window.focus(&this.focus_handle, cx);
                        } else {
                            this.textarea.update(cx, |st, cx| st.focus(window, cx));
                        }
                        cx.notify();
                    })),
            )
            .child(bottom_middle_slot)
            .children(has_text.then(|| {
                circle_btn("composer-clear-btn")
                    .ghost()
                    .icon(Icon::new(TrashIcon))
                    .tooltip(tr(locale, "chat.clearDraft"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.textarea.update(cx, |st, cx| st.set_value("", window, cx));
                        this.clear_pickers();
                        cx.notify();
                    }))
            }))
            .children((is_running && has_text).then(|| {
                circle_btn("composer-stop-inline-btn")
                    .danger()
                    .icon(IconName::Square)
                    .tooltip(tr(locale, "chat.stopAgent"))
                    .on_click(move |_, _, cx| app_inline_stop.update(cx, |s, cx| s.stop_running_agent(cx)))
            }))
            .child(send_action_btn);

        let pending_images_strip =
            (!pending_images.is_empty()).then(|| self.render_pending_images_strip(&pending_images, cx));
        let composer_card = v_flex()
            .w_full()
            .rounded(if self.is_promoted || !pending_images.is_empty() { px(22.) } else { px(28.) })
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .children(pending_images_strip)
            .children(promoted_top)
            .child(bottom_row);

        let controls_row = {
            let state = self.app_state.read(cx);
            self.render_controls_row(state, locale, cx)
        };

        div()
            .w_full()
            .px_6()
            .pb_3()
            .pt_2()
            .bg(cx.theme().background)
            .child(wrapper.child(composer_card).child(controls_row))
    }
}

fn truncate_chars_ellipsis(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}

fn compute_composer_activity_hint(state: &AppState, locale: AppLocale) -> Option<String> {
    if state.is_compacting {
        return Some(truncate_chars_ellipsis(tr(locale, "chat.compacting"), 32));
    }
    if let Some(ref retry) = state.retry_status {
        let msg = format!("{} ({retry})...", tr(locale, "chat.phaseRetrying"));
        return Some(truncate_chars_ellipsis(&msg, 32));
    }
    if !state.is_agent_running {
        return None;
    }
    if let Some(last) = state.messages.last().filter(|m| m.role == MessageRole::Assistant) {
        if let Some(tc) = last.tool_calls.iter().rev().find(|t| t.is_running) {
            let name = tc.name.as_ref();
            let target = tc
                .arguments
                .iter()
                .find(|(k, _)| matches!(k.as_ref(), "path" | "file_path" | "command"))
                .map(|(_, v)| {
                    let s = v.as_ref().trim();
                    if name == "bash" || name == "command" {
                        s.lines().next().unwrap_or(s)
                    } else {
                        Path::new(s).file_name().and_then(|n| n.to_str()).unwrap_or(s)
                    }
                });
            let verb = match name {
                "read" => tr(locale, "chat.phaseReading"),
                "write" => tr(locale, "chat.phaseWriting"),
                "edit" => tr(locale, "chat.phaseEditing"),
                _ => tr(locale, "chat.phaseRunning"),
            };
            let raw = match target {
                Some(t) if !t.is_empty() => format!("{verb} {t}"),
                _ => format!("{verb} {name}"),
            };
            return Some(truncate_chars_ellipsis(&raw, 32));
        }
        let key = if last.content.trim().is_empty() { "chat.phaseThinking" } else { "chat.phaseGenerating" };
        return Some(truncate_chars_ellipsis(tr(locale, key), 32));
    }
    Some(truncate_chars_ellipsis(tr(locale, "chat.phaseThinking"), 32))
}

fn parse_thinking_level_str_local(raw: &str) -> Option<ThinkingLevel> {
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
