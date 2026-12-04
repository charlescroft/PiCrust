use crate::app_state::{AppState, RightPanelTab};
use crate::client::session_controller::extract_artifacts_from_markdown;
use crate::client::types::{
    ChatMessage, CompactionStep, MessageRole, ProcessStep, ScheduledTask, ToolCallItem,
};
use crate::i18n::{AppLocale, format_commas, format_tokens_km, tr};
use crate::icons::{DatabaseIcon, PlayIcon};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::attachment::{Attachment, AttachmentContent, AttachmentTitle};
use gpui_kit::component::bubble::{Bubble, BubbleVariant};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::message::{Message, MessageAlignment, MessageContent, MessageFooter};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::shimmer::ShimmerText;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{RangeHighlight, TextView, TextViewState, TextViewStyle};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, ClipboardItem, Context, Div, ElementId, Entity,
    Hsla, InteractiveElement as _, IntoElement, MouseButton, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    rems,
};
use gpui_kit_markdown_extras::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct CachedRowEntities {
    pub text_state: Entity<TextViewState>,
    pub last_text_len: usize,
    pub last_text_snapshot: String,
    pub last_raw_content: String,
    pub last_find_query: String,
    pub diff_states: HashMap<SharedString, Entity<DiffState>>,
    pub compaction_states: HashMap<usize, (String, Entity<TextViewState>)>,
    pub thinking_states: HashMap<usize, (String, Entity<TextViewState>)>,
    pub compaction_files_open: HashMap<usize, bool>,
    pub tool_output_editors: HashMap<SharedString, (String, Entity<EditorState>)>,
    pub tool_output_markdowns: HashMap<SharedString, (String, Entity<TextViewState>)>,
    pub process_group_open: Option<bool>,
    pub expanded_thinking_steps: HashMap<usize, bool>,
    pub expanded_compactions: HashMap<usize, bool>,
    pub expanded_tools: HashMap<SharedString, bool>,
    pub modified_files_open: Option<bool>,
    pub error_expanded: Option<bool>,
    pub user_expanded: bool,
    pub subagent_notice_expanded: Option<bool>,
    pub hovered_file_link: Arc<Mutex<Option<(PathBuf, Instant)>>>,
}

#[derive(Clone, Debug)]
struct ModifiedFileSummary {
    path: String,
    added: usize,
    removed: usize,
    patch: Option<SharedString>,
}

// ── Shared UI & State Helpers ────────────────────────────────────────────────

fn copy_with_toast(text: String, locale: AppLocale, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    window.push_notification(Notification::success(tr(locale, "common.copied")), cx);
}

fn icon_box_16(child: AnyElement) -> Div {
    div()
        .w(px(16.))
        .h(px(16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(child)
}

fn chevron_icon(open: bool, up_down: bool) -> Icon {
    let name = match (open, up_down) {
        (true, true) => IconName::ChevronUp,
        (false, true) => IconName::ChevronDown,
        (true, false) => IconName::ChevronDown,
        (false, false) => IconName::ChevronRight,
    };
    Icon::new(name).xsmall()
}

fn card_shell(border: Hsla, bg: Hsla) -> Div {
    v_flex().w_full().overflow_hidden().rounded_md().border_1().border_color(border).bg(bg)
}

fn observe_text_view_remeasure(
    tv: &Entity<TextViewState>,
    msg_id: u64,
    app_state: &Entity<AppState>,
    cx: &mut Context<crate::chat::ChatPanel>,
) {
    let app_for_obs = app_state.clone();
    cx.observe(tv, move |panel, _, cx| {
        if let Some(idx) = app_for_obs.read(cx).messages.iter().position(|m| m.id == msg_id) {
            panel.scroller.update(cx, |s, cx| {
                let _ = s.remeasure_items(idx..idx + 1, cx);
            });
        }
        cx.notify();
    })
    .detach();
}

fn ensure_cached_markdown<K: Eq + Hash>(
    map: &mut HashMap<K, (String, Entity<TextViewState>)>,
    key: K,
    md: &str,
    observe: Option<(u64, &Entity<AppState>)>,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> Entity<TextViewState> {
    match map.get_mut(&key) {
        Some((prev, tv)) => {
            if prev.as_str() != md {
                tv.update(cx, |s, cx| s.set_text(md, cx));
                prev.clear();
                prev.push_str(md);
            }
            tv.clone()
        }
        None => {
            let tv = cx.new(|cx| TextViewState::markdown(md, cx).selectable(true));
            if let Some((msg_id, app_state)) = observe {
                observe_text_view_remeasure(&tv, msg_id, app_state, cx);
            }
            map.insert(key, (md.to_string(), tv.clone()));
            tv
        }
    }
}

fn compact_action_button(
    id: impl Into<ElementId>,
    is_compacting: bool,
    app_state: &Entity<AppState>,
    locale: AppLocale,
) -> Button {
    let app_cmp = app_state.clone();
    Button::new(id)
        .outline()
        .xsmall()
        .h(px(24.))
        .icon(if is_compacting { IconName::LoaderCircle } else { IconName::Minimize })
        .label(tr(locale, if is_compacting { "chat.compacting" } else { "chat.compactContext" }))
        .disabled(is_compacting)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            app_cmp.update(cx, |s, cx| s.trigger_compact(cx));
        })
}

fn plural_unit(
    locale: AppLocale,
    count: usize,
    zh_key: &'static str,
    en_one: &'static str,
    en_many: &'static str,
    use_commas: bool,
) -> String {
    let num = if use_commas { format_commas(count) } else { count.to_string() };
    if locale == AppLocale::ZhCn {
        format!("{num} {}", tr(locale, zh_key))
    } else if count == 1 {
        en_one.to_string()
    } else {
        format!("{num} {en_many}")
    }
}

fn styled_markdown_view(
    tv: &Entity<TextViewState>,
    raw_text: &str,
    font_px: f32,
    paragraph_gap_rems: f32,
    cx: &App,
) -> TextView {
    let mut style = TextViewStyle::default();
    style.heading_base_font_size = px(font_px);
    style.paragraph_gap = rems(paragraph_gap_rems);
    style.highlight_theme = cx.theme().highlight_theme.clone();
    let view = TextView::new(tv).style(style).selectable(true);
    if raw_text.contains('$') || raw_text.contains("mermaid") { with_plugins(view) } else { view }
}

// ── Top-level Row Dispatch ───────────────────────────────────────────────────

pub fn render_message_row(
    msg: &ChatMessage,
    cache: &mut HashMap<u64, CachedRowEntities>,
    find_query: &str,
    app_state: &Entity<AppState>,
    window: &mut Window,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let msg_id = msg.id;
    let mut newly_created = false;
    let row_cache = cache.entry(msg_id).or_insert_with(|| {
        newly_created = true;
        let initial_text = prepare_display_markdown(&msg.content, msg.is_streaming);
        let text_state = cx.new(|cx| TextViewState::markdown(&initial_text, cx).selectable(true));
        CachedRowEntities {
            text_state,
            last_text_len: msg.content.len(),
            last_text_snapshot: initial_text,
            last_raw_content: msg.content.clone(),
            last_find_query: String::new(),
            diff_states: HashMap::new(),
            compaction_states: HashMap::new(),
            thinking_states: HashMap::new(),
            compaction_files_open: HashMap::new(),
            tool_output_editors: HashMap::new(),
            tool_output_markdowns: HashMap::new(),
            process_group_open: None,
            expanded_thinking_steps: HashMap::new(),
            expanded_compactions: HashMap::new(),
            expanded_tools: HashMap::new(),
            modified_files_open: None,
            error_expanded: None,
            user_expanded: false,
            subagent_notice_expanded: None,
            hovered_file_link: Arc::new(Mutex::new(None)),
        }
    });
    if newly_created {
        observe_text_view_remeasure(&row_cache.text_state, msg_id, app_state, cx);
    }

    if !newly_created
        && (msg.content.len() != row_cache.last_text_len || msg.content != row_cache.last_raw_content)
    {
        let display_md = prepare_display_markdown(&msg.content, msg.is_streaming);
        row_cache.last_raw_content = msg.content.clone();
        row_cache.last_text_len = msg.content.len();
        if display_md != row_cache.last_text_snapshot {
            let prev = &row_cache.last_text_snapshot;
            if display_md.starts_with(prev.as_str()) {
                let delta = &display_md[prev.len()..];
                if !delta.is_empty() {
                    row_cache.text_state.update(cx, |s, cx| s.push_str(delta, cx));
                }
            } else {
                row_cache.text_state.update(cx, |s, cx| s.set_text(&display_md, cx));
            }
            row_cache.last_text_snapshot = display_md;
        }
    }

    if row_cache.last_find_query != find_query {
        row_cache.last_find_query = find_query.to_string();
        if !find_query.is_empty() {
            let warn_bg = cx.theme().warning.opacity(0.35);
            let q_lower = find_query.to_lowercase();
            row_cache.text_state.update(cx, |state, cx| {
                let lower = state.rendered_text().as_str().to_lowercase();
                let ranges: Vec<RangeHighlight> = lower
                    .match_indices(&q_lower)
                    .map(|(start, found)| RangeHighlight::new(start..start + found.len(), warn_bg))
                    .collect();
                let _ = state.set_range_highlights(ranges, cx);
            });
        } else {
            row_cache.text_state.update(cx, |state, cx| {
                let _ = state.set_range_highlights(Vec::new(), cx);
            });
        }
    }

    let (is_turn_live, is_last_turn, font_px, locale, user_collapse_chars, repeated_occ, max_w) = {
        let state = app_state.read(cx);
        let is_last = state.messages.last().map(|m| m.id) == Some(msg.id);
        let repeat_occ = repeated_scheduled_prompt_occurrence(msg, &state.messages, &state.scheduled_tasks);
        (
            msg.is_streaming || (is_last && (state.is_agent_running || state.is_compacting)),
            is_last,
            state.chat_font_size,
            state.locale,
            state.user_collapse_chars,
            repeat_occ,
            state.chat_content_width,
        )
    };

    let inner = if matches!(msg.role, MessageRole::User | MessageRole::Notice | MessageRole::System) {
        if let Some(parsed) = parse_subagent_notice(&msg.content) {
            render_subagent_notice_card(msg, parsed, row_cache, locale, cx)
        } else {
            match msg.role {
                MessageRole::User => match repeated_occ {
                    Some(n) if !row_cache.user_expanded => render_repeated_scheduled_divider(msg, n, locale, cx),
                    Some(n) => v_flex()
                        .gap_1p5()
                        .min_w_0()
                        .child(render_repeated_scheduled_expanded_header(msg.id, n, locale, cx))
                        .child(render_user_row(msg, row_cache, user_collapse_chars, font_px, locale, app_state, cx))
                        .into_any_element(),
                    None => render_user_row(msg, row_cache, user_collapse_chars, font_px, locale, app_state, cx),
                },
                MessageRole::System | MessageRole::Notice => render_notice_row(msg, row_cache, font_px, locale, cx),
                MessageRole::Assistant => unreachable!(),
            }
        }
    } else {
        render_assistant_row(msg, row_cache, font_px, is_turn_live, is_last_turn, locale, app_state, window, cx)
    };

    div()
        .w_full()
        .px_6()
        .py_1p5()
        .font_family(cx.theme().font_family.clone())
        .child(div().w_full().max_w(px(max_w)).mx_auto().child(inner))
        .into_any_element()
}

// ── User & Notice Rows ───────────────────────────────────────────────────────

fn render_user_row(
    msg: &ChatMessage,
    row_cache: &CachedRowEntities,
    user_collapse_chars: usize,
    font_px: f32,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let mut stack = v_flex().gap_2().min_w_0();

    if !msg.attachments.is_empty() {
        let img_paths: Vec<PathBuf> = msg
            .attachments
            .iter()
            .filter(|a| a.is_image())
            .filter_map(|a| a.local_path.clone())
            .collect();
        if !img_paths.is_empty() {
            stack = stack.child(render_image_gallery(msg.id, &img_paths, 200.0, app_state, cx));
        }
        let non_images: Vec<_> = msg
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, a)| !a.is_image() || a.local_path.is_none())
            .collect();
        if !non_images.is_empty() {
            stack = stack.child(
                h_flex().gap_2().flex_wrap().children(non_images.into_iter().map(|(i, att)| {
                    Attachment::new()
                        .id(("att", msg.id * 100 + i as u64))
                        .content(AttachmentContent::new().title(AttachmentTitle::new(att.name.clone())))
                })),
            );
        }
    }

    let total_chars = msg.content.chars().count();
    let can_collapse = user_collapse_chars > 0 && total_chars > user_collapse_chars;
    let is_expanded = row_cache.user_expanded;
    let shown_text = if can_collapse && !is_expanded {
        let mut s: String = msg.content.chars().take(user_collapse_chars).collect();
        s.push('…');
        s
    } else {
        msg.content.clone()
    };

    stack = stack.child(
        div()
            .text_size(px(font_px))
            .line_height(rems(1.65))
            .font_family(cx.theme().font_family.clone())
            .text_color(cx.theme().foreground)
            .child(SharedString::from(shown_text)),
    );

    if can_collapse {
        let msg_id = msg.id;
        let btn_label = if is_expanded {
            tr(locale, "chat.collapseUserMsg").to_string()
        } else {
            format!(
                "{} ({} {})",
                tr(locale, "chat.expandUserMsg"),
                format_commas(total_chars),
                tr(locale, "chat.charsSuffix")
            )
        };
        stack = stack.child(
            h_flex().justify_end().child(
                Button::new(("user-collapse", msg.id))
                    .ghost()
                    .xsmall()
                    .icon(if is_expanded { IconName::ChevronUp } else { IconName::ChevronDown })
                    .label(btn_label)
                    .on_click(cx.listener(move |panel, _, _, cx| panel.toggle_user_expanded(msg_id, cx))),
            ),
        );
    }

    let (copy_text, edit_text, entry_id_edit, app_edit) =
        (msg.content.clone(), msg.content.clone(), msg.entry_id.clone(), app_state.clone());
    let mut footer_row = h_flex()
        .items_center()
        .gap_1p5()
        .child(
            Button::new(("copy-user", msg.id))
                .ghost()
                .small()
                .h(px(24.))
                .icon(IconName::Copy)
                .label(tr(locale, "chat.copy"))
                .on_click(move |_, window, cx| copy_with_toast(copy_text.clone(), locale, window, cx)),
        )
        .child(
            Button::new(("edit-user", msg.id))
                .ghost()
                .small()
                .h(px(24.))
                .icon(IconName::Undo2)
                .label(tr(locale, "chat.edit"))
                .tooltip(tr(locale, "chat.editResendTooltip"))
                .on_click(move |_, _, cx| {
                    let (txt, eid) = (edit_text.clone(), entry_id_edit.clone());
                    app_edit.update(cx, |s, cx| s.edit_user_message(txt, eid, cx));
                }),
        );
    if !msg.timestamp.is_empty() {
        footer_row = footer_row.child(
            div().text_xs().text_color(cx.theme().muted_foreground).child(msg.timestamp.clone()),
        );
    }

    Message::new()
        .id(("msg", msg.id))
        .alignment(MessageAlignment::End)
        .content(MessageContent::new().bubble(Bubble::new().with_variant(BubbleVariant::Secondary).child(stack)))
        .footer(MessageFooter::new().content_inset(false).child(footer_row))
        .into_any_element()
}

fn extract_markdown_local_images(md: &str) -> Vec<PathBuf> {
    if !md.contains("![") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let bytes = md.as_bytes();
    let mut i = 0;
    while i + 4 < bytes.len() {
        if bytes[i] == b'!' && bytes[i + 1] == b'[' {
            if let Some(close_br) = md[i + 2..].find("](") {
                let url_start = i + 2 + close_br + 2;
                if let Some(close_p) = md[url_start..].find(')') {
                    let raw_url = md[url_start..url_start + close_p].trim();
                    let candidate = if let Some(rest) = raw_url.strip_prefix("file://") {
                        PathBuf::from(rest.replace("%20", " "))
                    } else if raw_url.starts_with('/') {
                        PathBuf::from(raw_url)
                    } else {
                        PathBuf::new()
                    };
                    if !candidate.as_os_str().is_empty()
                        && crate::client::session_controller::image_mime_for_path(&candidate).is_some()
                        && candidate.exists()
                        && !out.contains(&candidate)
                    {
                        out.push(candidate);
                    }
                    i = url_start + close_p + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn render_image_gallery(
    msg_id: u64,
    image_paths: &[PathBuf],
    max_height_px: f32,
    app_state: &Entity<AppState>,
    cx: &App,
) -> AnyElement {
    let row = h_flex().gap_2p5().items_end().children(image_paths.iter().enumerate().map(|(idx, path)| {
        let (p_click, app_click) = (path.clone(), app_state.clone());
        div()
            .id(("msg-img-card", msg_id * 100 + idx as u64))
            .flex_shrink_0()
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.4))
            .cursor_pointer()
            .hover(|s| s.border_color(cx.theme().primary))
            .on_click(move |_, _, cx| {
                app_click.update(cx, |s, cx| s.preview_file_in_sidebar(p_click.clone(), cx));
            })
            .child(
                gpui_kit::img(path.clone())
                    .max_h(px(max_height_px))
                    .max_w(px(520.))
                    .object_fit(ObjectFit::Contain),
            )
    }));

    div()
        .id(("msg-img-gallery", msg_id))
        .w_full()
        .overflow_x_scrollbar()
        .pb_2()
        .child(row)
        .into_any_element()
}

fn render_notice_row(
    msg: &ChatMessage,
    row_cache: &mut CachedRowEntities,
    font_px: f32,
    locale: AppLocale,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    if let Some((step_idx, ProcessStep::Compaction(c))) = msg
        .process_steps
        .iter()
        .enumerate()
        .find(|(_, s)| matches!(s, ProcessStep::Compaction(_)))
    {
        return div()
            .id(("compaction-notice", msg.id))
            .w_full()
            .py_1()
            .child(render_compaction_step_card(msg.id, step_idx, c, row_cache, font_px, locale, false, cx))
            .into_any_element();
    }
    div()
        .id(("notice", msg.id))
        .w_full()
        .py_1()
        .child(
            div()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(msg.content.clone())),
        )
        .into_any_element()
}

// ── Compaction Card ──────────────────────────────────────────────────────────

fn render_compaction_file_list(
    title: String,
    files: &[String],
    icon: IconName,
    icon_color: Hsla,
    cx: &App,
) -> Div {
    v_flex()
        .gap_1()
        .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child(title))
        .children(files.iter().map(|f| {
            h_flex()
                .gap_1p5()
                .items_center()
                .child(Icon::new(icon.clone()).xsmall().text_color(icon_color))
                .child(
                    div()
                        .text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground)
                        .child(SharedString::from(f.clone())),
                )
        }))
}

#[allow(clippy::too_many_arguments)]
fn render_compaction_step_card(
    msg_id: u64,
    step_idx: usize,
    c: &CompactionStep,
    row_cache: &mut CachedRowEntities,
    font_px: f32,
    locale: AppLocale,
    default_open: bool,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let is_open = row_cache.expanded_compactions.get(&step_idx).copied().unwrap_or(default_open);
    if is_open && !c.summary_markdown.trim().is_empty() {
        ensure_cached_markdown(&mut row_cache.compaction_states, step_idx, &c.summary_markdown, None, cx);
    }

    let title_label = tr(locale, if c.is_running { "chat.compacting" } else { "chat.compaction" });
    let tok_badge = c.tokens_before.map(|t| format!("{} tok", format_tokens_km(t)));

    let header = h_flex()
        .id(("compact-hdr", msg_id * 1000 + step_idx as u64))
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2p5()
        .py_1p5()
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().secondary))
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.toggle_compaction_step(msg_id, step_idx, default_open, cx);
            cx.notify();
        }))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(icon_box_16(if c.is_running {
                    Spinner::new().xsmall().into_any_element()
                } else {
                    Icon::new(IconName::Minimize).xsmall().into_any_element()
                }))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .line_height(px(16.))
                        .text_color(cx.theme().foreground)
                        .child(title_label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(tr(locale, "chat.compactionHint")),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .children(tok_badge.map(|b| Tag::secondary().small().child(SharedString::from(b))))
                .child(icon_box_16(chevron_icon(is_open, false).into_any_element())),
        );

    let mut card = card_shell(cx.theme().primary.opacity(0.35), cx.theme().background).child(header);

    if is_open && !c.summary_markdown.trim().is_empty() {
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2p5()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border);

        if let Some((_, tv)) = row_cache.compaction_states.get(&step_idx) {
            let sub_font = (font_px - 1.0).max(11.0);
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .font_family(cx.theme().font_family.clone())
                    .text_size(px(sub_font))
                    .line_height(rems(1.55))
                    .text_color(cx.theme().muted_foreground)
                    .child(styled_markdown_view(tv, &c.summary_markdown, sub_font, 0.75, cx)),
            );
        }

        if !c.read_files.is_empty() || !c.modified_files.is_empty() {
            let files_open = row_cache.compaction_files_open.get(&step_idx).copied().unwrap_or(false);
            let mut meta_parts = Vec::new();
            if !c.modified_files.is_empty() {
                meta_parts.push(format!("{} modified", c.modified_files.len()));
            }
            if !c.read_files.is_empty() {
                meta_parts.push(format!("{} read", c.read_files.len()));
            }
            let mut files_section = v_flex()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border.opacity(0.6))
                .child(
                    h_flex()
                        .id(("compact-files-hdr", msg_id * 1000 + step_idx as u64))
                        .w_full()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .p_1()
                        .rounded_sm()
                        .hover(|s| s.bg(cx.theme().secondary))
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            panel.toggle_compaction_files(msg_id, step_idx, cx);
                            cx.notify();
                        }))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(Icon::new(IconName::Folder).xsmall().text_color(cx.theme().muted_foreground))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child(format!("{} ({})", tr(locale, "chat.fileContext"), meta_parts.join(", "))),
                                ),
                        )
                        .child(chevron_icon(files_open, false).text_color(cx.theme().muted_foreground)),
                );

            if files_open {
                let mut files_body = v_flex().w_full().gap_2().pt_1().pl_4();
                if !c.modified_files.is_empty() {
                    files_body = files_body.child(render_compaction_file_list(
                        format!("{} ({})", tr(locale, "chat.modifiedFiles"), c.modified_files.len()),
                        &c.modified_files,
                        IconName::File,
                        cx.theme().primary,
                        cx,
                    ));
                }
                if !c.read_files.is_empty() {
                    files_body = files_body.child(render_compaction_file_list(
                        format!("{} ({})", tr(locale, "chat.readFiles"), c.read_files.len()),
                        &c.read_files,
                        IconName::FileText,
                        cx.theme().muted_foreground,
                        cx,
                    ));
                }
                files_section = files_section.child(files_body);
            }
            body = body.child(files_section);
        }
        card = card.child(body);
    }
    card.into_any_element()
}

// ── Assistant Row & Section Helpers ──────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn render_process_group(
    msg: &ChatMessage,
    row_cache: &mut CachedRowEntities,
    font_px: f32,
    is_turn_live: bool,
    thinking_expanded_default: bool,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    window: &mut Window,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let default_process_open = thinking_expanded_default || is_turn_live;
    let process_open = row_cache.process_group_open.unwrap_or(default_process_open);
    let msg_id = msg.id;
    let msg_count = msg.process_message_count.max(1);
    let tool_count = msg.tool_calls.len();
    let compaction_count = msg
        .process_steps
        .iter()
        .filter(|s| matches!(s, ProcessStep::Compaction(_)))
        .count();

    let mut summary_parts = vec![
        tr(locale, "chat.processDetails").to_string(),
        plural_unit(locale, msg_count, "chat.messagesUnit", "1 message", "messages", true),
    ];
    if tool_count > 0 {
        summary_parts.push(plural_unit(locale, tool_count, "chat.toolCallsUnit", "1 tool call", "tool calls", true));
    }
    if compaction_count > 0 {
        summary_parts.push(plural_unit(
            locale,
            compaction_count,
            "chat.compactionsSuffix",
            "1 compaction",
            "compactions",
            false,
        ));
    }

    let waiting = is_turn_live
        && msg.process_steps.is_empty()
        && msg.thinking.is_empty()
        && msg.tool_calls.is_empty()
        && msg.content.is_empty();
    let process_label = if waiting {
        let sending = msg.timestamp.as_ref() == "sending" || app_state.read(cx).controller.send_in_flight;
        tr(locale, if sending { "chat.sendingStatus" } else { "chat.connectingStatus" }).to_string()
    } else {
        summary_parts.join(" · ")
    };

    let trigger = h_flex()
        .id(("process-group-trigger", msg_id))
        .w_full()
        .h(px(26.))
        .gap_2()
        .items_center()
        .cursor_pointer()
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.toggle_process_group(msg_id, default_process_open, cx);
            cx.notify();
        }))
        .child(icon_box_16(chevron_icon(process_open, false).into_any_element()))
        .child(icon_box_16(Icon::new(IconName::Bot).xsmall().into_any_element()))
        .child(if is_turn_live {
            ShimmerText::new(process_label)
                .id(("proc-shimmer", msg_id))
                .text_color(cx.theme().muted_foreground)
                .highlight_color(cx.theme().primary)
                .duration(Duration::from_millis(1400))
                .spread(0.4)
                .text_xs()
                .into_any_element()
        } else {
            div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(process_label)).into_any_element()
        });

    let mut container = v_flex().w_full().gap_2().child(trigger);
    if !process_open {
        return container.into_any_element();
    }

    let fallback_steps: Vec<ProcessStep>;
    let steps_to_render: &[ProcessStep] = if !msg.process_steps.is_empty() {
        &msg.process_steps
    } else {
        let mut fallback = Vec::new();
        if !msg.thinking.is_empty() {
            fallback.push(ProcessStep::Thinking(msg.thinking.clone()));
        }
        fallback.extend(msg.tool_calls.iter().cloned().map(ProcessStep::ToolCall));
        fallback_steps = fallback;
        &fallback_steps
    };
    let last_compaction_idx = steps_to_render.iter().rposition(|s| matches!(s, ProcessStep::Compaction(_)));
    let mut steps_stack = v_flex().w_full().gap_2().pl_3().border_l_1().border_color(cx.theme().border);

    for (step_idx, step) in steps_to_render.iter().enumerate() {
        let is_pre = last_compaction_idx.is_some_and(|c_idx| step_idx < c_idx);
        let el = match step {
            ProcessStep::Thinking(think_text) => {
                let step_open = row_cache.expanded_thinking_steps.get(&step_idx).copied().unwrap_or(thinking_expanded_default);
                let mut lines = think_text.lines().map(str::trim).filter(|l| !l.is_empty());
                let first_line = lines.next().unwrap_or("");
                let has_more_lines = lines.next().is_some();
                let mut chars = first_line.chars();
                let head: String = chars.by_ref().take(80).collect();
                let preview = if head.is_empty() {
                    tr(locale, "chat.thinkingLabel").to_string()
                } else if chars.next().is_some() || has_more_lines {
                    format!("{head}…")
                } else {
                    head
                };

                let header = h_flex()
                    .id(("think-step", msg_id * 1000 + step_idx as u64))
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_1p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(cx.theme().secondary))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.toggle_thinking_step(msg_id, step_idx, thinking_expanded_default, cx);
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .child(icon_box_16(Icon::new(IconName::Bot).xsmall().into_any_element()))
                            .child(if step_open {
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .line_height(px(16.))
                                    .text_color(cx.theme().foreground)
                                    .child(tr(locale, "chat.thinkingLabel"))
                                    .into_any_element()
                            } else {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .line_height(px(16.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(SharedString::from(preview))
                                    .into_any_element()
                            }),
                    )
                    .child(chevron_icon(step_open, false).text_color(cx.theme().muted_foreground));

                let mut card = card_shell(cx.theme().border, cx.theme().background).child(header);
                if step_open {
                    let tv = ensure_cached_markdown(
                        &mut row_cache.thinking_states,
                        step_idx,
                        think_text.as_ref(),
                        Some((msg_id, app_state)),
                        cx,
                    );
                    let sub_font = (font_px - 1.0).max(11.0);
                    card = card.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .px_3()
                            .py_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .font_family(cx.theme().font_family.clone())
                            .text_size(px(sub_font))
                            .line_height(rems(1.5))
                            .text_color(cx.theme().muted_foreground)
                            .child(styled_markdown_view(&tv, think_text.as_ref(), sub_font, 0.5, cx)),
                    );
                }
                card.into_any_element()
            }
            ProcessStep::Compaction(c) => {
                steps_stack = steps_stack.child(render_compaction_step_card(
                    msg_id, step_idx, c, row_cache, font_px, locale, false, cx,
                ));
                continue;
            }
            ProcessStep::ToolCall(tc) => render_tool_call_card(msg.id, step_idx, tc, row_cache, locale, window, cx),
        };
        steps_stack = steps_stack.child(if is_pre { div().w_full().opacity(0.75).child(el).into_any_element() } else { el });
    }
    container = container.child(steps_stack);
    container.into_any_element()
}

fn render_assistant_markdown(
    msg: &ChatMessage,
    row_cache: &CachedRowEntities,
    font_px: f32,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &App,
) -> AnyElement {
    let mut tv_style = TextViewStyle::default();
    tv_style.heading_base_font_size = px(font_px);
    tv_style.paragraph_gap = rems(1.05);
    tv_style.highlight_theme = cx.theme().highlight_theme.clone();

    let app_for_link = app_state.clone();
    let hovered_for_tip = row_cache.hovered_file_link.clone();
    let hovered_for_ctx = row_cache.hovered_file_link.clone();
    let view = TextView::new(&row_cache.text_state)
        .style(tv_style)
        .stream_fade(msg.is_streaming)
        .selectable(true)
        .on_link_click(move |url, ev, _, cx| {
            if matches!(ev, gpui_kit::ClickEvent::Mouse(m) if m.down.button != MouseButton::Left) {
                return;
            }
            if let Some(path) = parse_file_uri_to_path(url.as_ref()) {
                if app_for_link.read(cx).file_link_click_action == "open_default" {
                    let _ = open::that(&path);
                } else {
                    app_for_link.update(cx, |s, cx| s.preview_file_in_sidebar(path, cx));
                }
            } else {
                cx.open_url(url.as_ref());
            }
        })
        .link_tooltip(move |url, _, cx| {
            let hovered_ref = hovered_for_tip.clone();
            let (tip_text, link_path) = if let Some(path) = parse_file_uri_to_path(url.as_ref()) {
                if let Ok(mut slot) = hovered_for_tip.lock() {
                    *slot = Some((path.clone(), Instant::now()));
                }
                (SharedString::from(path.to_string_lossy().into_owned()), Some(path))
            } else {
                if let Ok(mut slot) = hovered_for_tip.lock() {
                    *slot = None;
                }
                (url.clone(), None)
            };
            cx.new(|_| LinkHoverTooltip { text: tip_text, path: link_path, hovered_slot: hovered_ref }).into()
        })
        .code_block_actions(move |code_block, _, cx| {
            let code_str = code_block.code().to_string();
            let lang_label = code_block.lang().unwrap_or_else(|| SharedString::from("code"));
            let btn_id = SharedString::from(format!(
                "copy-code-{}-{}",
                code_block.span.as_ref().map(|s| s.start).unwrap_or(0),
                code_str.len()
            ));
            h_flex()
                .items_center()
                .gap_2()
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(lang_label))
                .child(
                    Button::new(btn_id)
                        .outline()
                        .xsmall()
                        .icon(IconName::Copy)
                        .label("Copy")
                        .on_click(move |_, window, cx| copy_with_toast(code_str.clone(), locale, window, cx)),
                )
        });
    let view = if msg.content.contains('$') || msg.content.contains("mermaid") { with_plugins(view) } else { view };

    let parse_pending = row_cache.text_state.read(cx).rendered_text().source().is_empty()
        && !row_cache.last_text_snapshot.trim().is_empty();
    let body_content = if parse_pending {
        div()
            .w_full()
            .whitespace_normal()
            .child(SharedString::from(row_cache.last_text_snapshot.clone()))
            .into_any_element()
    } else {
        view.into_any_element()
    };

    let app_paste = app_state.clone();
    let text_state_for_ctx = row_cache.text_state.clone();
    div()
        .id(("assistant-body-ctx", msg.id))
        .w_full()
        .min_w_0()
        .font_family(cx.theme().font_family.clone())
        .text_size(px(font_px))
        .line_height(rems(1.65))
        .context_menu(move |menu, _, cx| {
            let app_p = app_paste.clone();
            let selected = text_state_for_ctx.read(cx).selected_text();
            let hovered_file = hovered_for_ctx.lock().ok().and_then(|g| {
                g.as_ref().and_then(|(p, ts)| (ts.elapsed() < Duration::from_millis(1500)).then(|| p.clone()))
            });
            if let Some(file_path) = hovered_file {
                let (p_open, p_prev, p_rev) = (file_path.clone(), file_path.clone(), file_path);
                menu.item(
                    PopupMenuItem::new(tr(locale, "chat.fileLinkOpenDefault"))
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, _| { let _ = open::that(&p_open); }),
                )
                .item(
                    PopupMenuItem::new(tr(locale, "chat.fileLinkPreviewSidebar"))
                        .icon(IconName::PanelRightOpen)
                        .on_click(move |_, _, cx| app_p.update(cx, |s, cx| s.preview_file_in_sidebar(p_prev.clone(), cx))),
                )
                .item(
                    PopupMenuItem::new(tr(locale, "chat.fileLinkRevealManager"))
                        .icon(IconName::FolderOpen)
                        .on_click(move |_, _, _| reveal_path_in_finder(&p_rev)),
                )
            } else if !selected.trim().is_empty() {
                let (c_txt, p_txt) = (selected.clone(), selected);
                menu.item(
                    PopupMenuItem::new(tr(locale, "chat.copyContent"))
                        .icon(IconName::Copy)
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(c_txt.clone()))),
                )
                .item(
                    PopupMenuItem::new(tr(locale, "chat.pasteToInput"))
                        .icon(IconName::Plus)
                        .on_click(move |_, _, cx| {
                            app_p.update(cx, |s, cx| {
                                s.pending_composer_paste = Some(p_txt.clone());
                                cx.notify();
                            });
                        }),
                )
            } else {
                menu
            }
        })
        .child(body_content)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_turn_error_or_truncation(
    msg: &ChatMessage,
    row_cache: &CachedRowEntities,
    has_answer_text: bool,
    is_turn_live: bool,
    is_last_turn: bool,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> Option<AnyElement> {
    let err_text = msg.error_message.clone().or_else(|| {
        (msg.stop_reason.as_deref() == Some("error")).then(|| SharedString::from("Model request failed"))
    });
    if let Some(err) = err_text {
        let (code_opt, clean_summary) = parse_error_summary(err.as_ref());
        let err_copy = clean_summary.clone();
        let msg_id = msg.id;
        let is_ctx_limit = is_context_limit_error(err.as_ref()) || is_context_limit_error(&clean_summary);
        let default_err_open = is_ctx_limit && is_last_turn;
        let is_err_open = row_cache.error_expanded.unwrap_or(default_err_open);
        let (is_compacting, is_agent_running_now) = {
            let s = app_state.read(cx);
            (s.is_compacting, s.is_agent_running)
        };
        let has_partial = has_answer_text || !msg.tool_calls.is_empty() || !msg.process_steps.is_empty();
        let can_retry = !is_turn_live && !is_agent_running_now && !is_ctx_limit && !has_partial && is_last_turn;
        let app_retry = app_state.clone();
        let header_title = if is_ctx_limit {
            tr(locale, "chat.contextLimitTitle").to_string()
        } else {
            match &code_opt {
                Some(code) => format!("{} {code}", tr(locale, "chat.errorPrefix")),
                None => tr(locale, "chat.errorPrefix").to_string(),
            }
        };

        let card = card_shell(cx.theme().danger.opacity(0.45), cx.theme().danger.opacity(0.1))
            .child(
                h_flex()
                    .id(("err-toggle-hdr", msg_id))
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.toggle_error_expanded(msg_id, default_err_open, cx);
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(Icon::new(IconName::TriangleAlert).small().text_color(cx.theme().danger))
                            .child(div().text_xs().font_semibold().text_color(cx.theme().danger).child(SharedString::from(header_title)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .truncate()
                                    .text_color(cx.theme().danger.opacity(0.8))
                                    .child(if is_ctx_limit {
                                        SharedString::from(clean_summary.clone())
                                    } else {
                                        SharedString::from(tr(locale, "chat.errorDetailsToggle"))
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1p5()
                            .children(can_retry.then(|| {
                                Button::new(("err-retry-btn", msg_id))
                                    .outline()
                                    .xsmall()
                                    .h(px(24.))
                                    .icon(Icon::new(PlayIcon))
                                    .label(tr(locale, "chat.retryFailedTurn"))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        app_retry.update(cx, |s, cx| s.retry_failed_turn(msg_id, cx));
                                    })
                            }))
                            .children(is_ctx_limit.then(|| compact_action_button(("err-compact-btn", msg_id), is_compacting, app_state, locale)))
                            .child(
                                Button::new(("copy-err", msg.id))
                                    .ghost()
                                    .xsmall()
                                    .h(px(24.))
                                    .icon(IconName::Copy)
                                    .label(tr(locale, "chat.copy"))
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        copy_with_toast(err_copy.clone(), locale, window, cx);
                                    }),
                            )
                            .child(chevron_icon(is_err_open, false).text_color(cx.theme().danger)),
                    ),
            )
            .children(is_err_open.then(|| {
                v_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(cx.theme().danger.opacity(0.25))
                    .text_xs()
                    .line_height(rems(1.5))
                    .text_color(cx.theme().danger)
                    .children(is_ctx_limit.then(|| {
                        div().font_medium().text_color(cx.theme().foreground).child(tr(locale, "chat.contextLimitHint"))
                    }))
                    .child(SharedString::from(clean_summary))
            }));
        return Some(card.into_any_element());
    }

    if msg.stop_reason.as_deref() == Some("length") {
        let is_unanswered = !has_answer_text;
        let is_compacting = app_state.read(cx).is_compacting;
        let notice = tr(locale, if is_unanswered { "chat.truncatedWithoutAnswer" } else { "chat.truncatedByOutputLimit" });
        return Some(
            v_flex()
                .w_full()
                .p_2p5()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().warning.opacity(0.45))
                .bg(cx.theme().warning.opacity(0.1))
                .text_xs()
                .text_color(cx.theme().warning)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(IconName::TriangleAlert).xsmall())
                                .child(div().flex_1().min_w_0().child(notice)),
                        )
                        .children(is_unanswered.then(|| compact_action_button(("trunc-compact-btn", msg.id), is_compacting, app_state, locale))),
                )
                .into_any_element(),
        );
    }

    if !is_turn_live && !has_answer_text && msg.stop_reason.as_deref() == Some("aborted") {
        return Some(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(tr(locale, "chat.stoppedNotice"))
                .into_any_element(),
        );
    }
    None
}

fn render_artifact_card(
    msg_id: u64,
    idx: usize,
    art: crate::client::types::ArtifactRecord,
    active_cwd: &Path,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &App,
) -> AnyElement {
    let (app_open, app_open_menu) = (app_state.clone(), app_state.clone());
    let (art_id, art_id_menu) = (art.identifier.clone(), art.identifier.clone());
    let (art_title, art_title_copy) = (art.title.clone(), art.title.clone());
    let cwd_for_reveal = active_cwd.to_path_buf();

    h_flex()
        .w_full()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(Icon::new(IconName::Frame).small())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().font_medium().truncate().child(art_title))
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{} Artifact", art.kind.label()))),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2p5()
                .child(
                    Button::new(("open-art", msg_id * 100 + idx as u64))
                        .outline()
                        .small()
                        .icon(IconName::Eye)
                        .label(tr(locale, "chat.preview"))
                        .on_click(move |_, _, cx| {
                            app_open.update(cx, |s, cx| {
                                s.active_artifact_id = Some(art_id.clone());
                                s.open_right_tab(RightPanelTab::Artifact, cx);
                            });
                        }),
                )
                .child(
                    Button::new(("art-actions", msg_id * 100 + idx as u64))
                        .ghost()
                        .small()
                        .icon(IconName::Ellipsis)
                        .tooltip(tr(locale, "chat.artifactActions"))
                        .dropdown_menu(move |menu, _, _| {
                            let (app_p, aid, title_cp, cwd_rev) = (
                                app_open_menu.clone(),
                                art_id_menu.clone(),
                                art_title_copy.clone(),
                                cwd_for_reveal.clone(),
                            );
                            menu.item(
                                PopupMenuItem::new(tr(locale, "chat.openPreview"))
                                    .icon(IconName::Eye)
                                    .on_click(move |_, _, cx| {
                                        app_p.update(cx, |s, cx| {
                                            s.active_artifact_id = Some(aid.clone());
                                            s.open_right_tab(RightPanelTab::Artifact, cx);
                                        });
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(tr(locale, "chat.openFileLocation"))
                                    .icon(IconName::FolderOpen)
                                    .on_click(move |_, _, _| reveal_path_in_finder(&cwd_rev)),
                            )
                            .item(
                                PopupMenuItem::new(tr(locale, "chat.copyTitle"))
                                    .icon(IconName::Copy)
                                    .on_click(move |_, window, cx| copy_with_toast(title_cp.clone(), locale, window, cx)),
                            )
                        }),
                ),
        )
        .into_any_element()
}

fn render_modified_files_card(
    msg: &ChatMessage,
    mf_count: usize,
    row_cache: &CachedRowEntities,
    is_last_turn: bool,
    active_cwd: &Path,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let mf_open = row_cache.modified_files_open.unwrap_or(is_last_turn);
    let msg_id = msg.id;
    let (count, total_added, total_removed, modified_files_opt) = if mf_open {
        let files = collect_modified_files(&msg.tool_calls);
        let added = files.iter().map(|f| f.added).sum();
        let removed = files.iter().map(|f| f.removed).sum();
        (files.len(), added, removed, Some(files))
    } else {
        (mf_count, 0, 0, None)
    };

    let mut header_left = h_flex()
        .gap_2()
        .items_center()
        .child(Icon::new(IconName::FileText).xsmall())
        .child(div().text_xs().font_medium().child(if count == 1 {
            tr(locale, "chat.fileModifiedOne").to_string()
        } else {
            format!("{} {}", format_commas(count), tr(locale, "chat.filesModified"))
        }));
    if mf_open {
        header_left = header_left
            .child(div().text_xs().text_color(cx.theme().success).child(format!("+{}", format_commas(total_added))))
            .child(div().text_xs().text_color(cx.theme().danger).child(format!("-{}", format_commas(total_removed))));
    }

    let mf_header = h_flex()
        .id(("mod-files-hdr", msg_id))
        .w_full()
        .px_3()
        .py_2()
        .justify_between()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().background.opacity(0.45)))
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.toggle_modified_files(msg_id, is_last_turn, cx);
            cx.notify();
        }))
        .child(header_left)
        .child(chevron_icon(mf_open, true));

    let mut card = card_shell(cx.theme().border, cx.theme().secondary).child(mf_header);
    if let Some(modified_files) = modified_files_opt {
        card = card.child(
            v_flex()
                .border_t_1()
                .border_color(cx.theme().border)
                .children(modified_files.into_iter().enumerate().map(|(f_idx, mf)| {
                    let resolved = resolve_against_cwd(active_cwd, &mf.path);
                    let (p_open, p_reveal, copy_path) = (
                        resolved.clone(),
                        resolved.clone(),
                        resolved.to_string_lossy().into_owned(),
                    );
                    let (patch_open, patch_menu) = (mf.patch.clone(), mf.patch.clone());
                    let (app_open, app_menu) = (app_state.clone(), app_state.clone());

                    h_flex()
                        .px_3()
                        .py_1p5()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .hover(|s| s.bg(cx.theme().background.opacity(0.45)))
                        .child(
                            h_flex()
                                .id(("mod-file-open", msg_id * 100 + f_idx as u64))
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    let (p, dp) = (p_open.clone(), patch_open.clone());
                                    app_open.update(cx, |s, cx| s.open_file_with_diff(p, dp, cx));
                                })
                                .child(Icon::new(IconName::File).xsmall())
                                .child(div().flex_1().min_w_0().text_xs().truncate().child(SharedString::from(mf.path))),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().text_xs().text_color(cx.theme().success).child(format!("+{}", format_commas(mf.added))))
                                .child(div().text_xs().text_color(cx.theme().danger).child(format!("-{}", format_commas(mf.removed))))
                                .child(
                                    Button::new(("mod-file-menu", msg_id * 100 + f_idx as u64))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::Ellipsis)
                                        .tooltip(tr(locale, "chat.fileActions"))
                                        .dropdown_menu(move |menu, _, _| {
                                            let (app_v, p_v, p_l, p_cp, dp_m) = (
                                                app_menu.clone(),
                                                p_reveal.clone(),
                                                p_reveal.clone(),
                                                copy_path.clone(),
                                                patch_menu.clone(),
                                            );
                                            menu.item(
                                                PopupMenuItem::new(tr(locale, "chat.openDiffPreview"))
                                                    .icon(IconName::FileText)
                                                    .on_click(move |_, _, cx| {
                                                        let (p, dp) = (p_v.clone(), dp_m.clone());
                                                        app_v.update(cx, |s, cx| s.open_file_with_diff(p, dp, cx));
                                                    }),
                                            )
                                            .item(
                                                PopupMenuItem::new(tr(locale, "chat.openFileLocation"))
                                                    .icon(IconName::FolderOpen)
                                                    .on_click(move |_, _, _| reveal_path_in_finder(&p_l)),
                                            )
                                            .item(
                                                PopupMenuItem::new(tr(locale, "chat.copyPath"))
                                                    .icon(IconName::Copy)
                                                    .on_click(move |_, window, cx| copy_with_toast(p_cp.clone(), locale, window, cx)),
                                            )
                                        }),
                                ),
                        )
                })),
        );
    }
    card.into_any_element()
}

fn render_assistant_footer(
    msg: &ChatMessage,
    has_answer_text: bool,
    can_continue_interrupted: bool,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    cx: &App,
) -> AnyElement {
    let mut left = h_flex().items_center().gap_2p5();
    if has_answer_text {
        let (copy_md, note_md, app_note) = (msg.content.clone(), msg.content.clone(), app_state.clone());
        left = left
            .child(
                Button::new(("copy-assistant", msg.id))
                    .ghost()
                    .small()
                    .h(px(28.))
                    .icon(IconName::Copy)
                    .label(tr(locale, "chat.copy"))
                    .on_click(move |_, window, cx| copy_with_toast(copy_md.clone(), locale, window, cx)),
            )
            .child(
                Button::new(("take-note-assistant", msg.id))
                    .ghost()
                    .small()
                    .h(px(28.))
                    .icon(IconName::FileText)
                    .label(tr(locale, "chat.takeNote"))
                    .tooltip(tr(locale, "chat.takeNoteTooltip"))
                    .on_click(move |_, _, cx| app_note.update(cx, |s, cx| s.take_note_from_message(note_md.clone(), cx))),
            );
    }

    let (app_fork, entry_id_fork) = (app_state.clone(), msg.entry_id.clone());
    let forking_id = app_state.read(cx).forking_entry_id.clone();
    let is_forking = match (&forking_id, &entry_id_fork) {
        (Some(fid), Some(eid)) => fid == eid.as_ref(),
        (Some(fid), None) => fid == "__session__",
        _ => false,
    };
    left = left.child(
        Button::new(("fork-assistant", msg.id))
            .ghost()
            .small()
            .h(px(28.))
            .icon(IconName::Redo2)
            .label(tr(locale, "chat.fork"))
            .loading(is_forking)
            .disabled(forking_id.is_some())
            .tooltip(tr(locale, "chat.forkFromHereTooltip"))
            .on_click(move |_, _, cx| {
                let eid = entry_id_fork.clone();
                app_fork.update(cx, |s, cx| {
                    if let Some(sid) = s.active_session_id.clone() {
                        if let Some(target_eid) = eid {
                            s.fork_session_from_entry(sid, target_eid.to_string(), cx);
                        } else {
                            s.fork_session_by_id(sid, cx);
                        }
                    }
                });
            }),
    );

    if let Some(ref u) = msg.turn_usage {
        let u_clone = u.clone();
        let model_name = msg
            .model_label
            .clone()
            .unwrap_or_else(|| SharedString::from(tr(locale, "chat.assistantLabel")));
        left = left.child(
            Button::new(("turn-usage-btn", msg.id))
                .ghost()
                .small()
                .h(px(28.))
                .icon(Icon::new(DatabaseIcon))
                .label(format_tokens_km(u.total_tokens))
                .tooltip(tr(locale, "chat.turnUsageTitle"))
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                    let (u_item, m_name) = (u_clone.clone(), model_name.clone());
                    menu.label(tr(locale, "chat.turnUsageTitle")).item(PopupMenuItem::element(move |_, cx| {
                        let mut card = v_flex()
                            .w(px(260.))
                            .p_1p5()
                            .gap_1p5()
                            .text_xs()
                            .child(usage_row(tr(locale, "chat.turnUsageModel"), m_name.clone(), cx))
                            .child(usage_row(tr(locale, "chat.turnUsageUncachedInput"), format_tokens_km(u_item.input_tokens).into(), cx))
                            .child(usage_row(tr(locale, "chat.turnUsageOutput"), format_tokens_km(u_item.output_tokens).into(), cx));
                        if u_item.cache_read_tokens > 0 {
                            card = card.child(usage_row(tr(locale, "chat.turnUsageCacheRead"), format_tokens_km(u_item.cache_read_tokens).into(), cx));
                        }
                        if u_item.cache_write_tokens > 0 {
                            card = card.child(usage_row(tr(locale, "panel.cacheWrite"), format_tokens_km(u_item.cache_write_tokens).into(), cx));
                        }
                        card = card.child(usage_row(tr(locale, "chat.turnUsageTotal"), format_tokens_km(u_item.total_tokens).into(), cx));
                        if u_item.cost_usd > 0.0 {
                            card = card.child(usage_row(tr(locale, "chat.turnUsageCost"), format!("${:.4}", u_item.cost_usd).into(), cx));
                        }
                        card
                    }))
                }),
        );
    }

    if let Some(ms) = msg.turn_duration_ms {
        left = left.child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{:.2}s", ms as f64 / 1000.0)));
    }
    if let Some(tok) = &msg.token_summary {
        left = left.child(div().text_xs().text_color(cx.theme().muted_foreground).child(tok.clone()));
    }
    if can_continue_interrupted {
        let (app_cont, cont_id) = (app_state.clone(), msg.id);
        left = left.child(
            Button::new(("continue-interrupted-btn", msg.id))
                .ghost()
                .small()
                .h(px(28.))
                .icon(Icon::new(PlayIcon))
                .tooltip(tr(locale, "chat.continueFromError"))
                .on_click(move |_, _, cx| app_cont.update(cx, |s, cx| s.continue_interrupted_turn(cont_id, cx))),
        );
    }

    h_flex()
        .w_full()
        .pt_2()
        .mt_1()
        .border_t_1()
        .border_color(cx.theme().border)
        .justify_between()
        .items_center()
        .child(left)
        .when_some_time(&msg.timestamp, cx)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_assistant_row(
    msg: &ChatMessage,
    row_cache: &mut CachedRowEntities,
    font_px: f32,
    is_turn_live: bool,
    is_last_turn: bool,
    locale: AppLocale,
    app_state: &Entity<AppState>,
    window: &mut Window,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let mut stack = v_flex().gap_3().w_full().min_w_0();
    let has_answer_text = !row_cache.last_text_snapshot.trim().is_empty();
    let (active_cwd, thinking_expanded_default, is_agent_running) = {
        let s = app_state.read(cx);
        (s.active_cwd.clone(), s.thinking_expanded_default, s.is_agent_running)
    };

    let header_label = msg
        .model_label
        .clone()
        .unwrap_or_else(|| SharedString::from(tr(locale, "chat.assistantLabel")));
    stack = stack.child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child(header_label));

    if !msg.process_steps.is_empty() || !msg.thinking.is_empty() || !msg.tool_calls.is_empty() || is_turn_live {
        stack = stack.child(render_process_group(
            msg, row_cache, font_px, is_turn_live, thinking_expanded_default, locale, app_state, window, cx,
        ));
    }

    if has_answer_text {
        stack = stack.child(render_assistant_markdown(msg, row_cache, font_px, locale, app_state, cx));
    }

    // Multimodal image gallery
    let mut gallery_paths: Vec<PathBuf> = msg
        .attachments
        .iter()
        .filter(|a| a.is_image())
        .filter_map(|a| a.local_path.clone())
        .collect();
    for p in extract_markdown_local_images(&msg.content) {
        if !gallery_paths.contains(&p) {
            gallery_paths.push(p);
        }
    }
    if !gallery_paths.is_empty() {
        stack = stack.child(render_image_gallery(msg.id, &gallery_paths, 320.0, app_state, cx));
    }

    if let Some(alert) = render_turn_error_or_truncation(
        msg, row_cache, has_answer_text, is_turn_live, is_last_turn, locale, app_state, cx,
    ) {
        stack = stack.child(alert);
    }

    if msg.content.contains(":::artifact") {
        for (idx, art) in extract_artifacts_from_markdown(&msg.content, None).into_iter().enumerate() {
            stack = stack.child(render_artifact_card(msg.id, idx, art, &active_cwd, locale, app_state, cx));
        }
    }

    let mf_count = if !is_turn_live { count_modified_file_paths(&msg.tool_calls) } else { 0 };
    if mf_count > 0 {
        stack = stack.child(render_modified_files_card(
            msg, mf_count, row_cache, is_last_turn, &active_cwd, locale, app_state, cx,
        ));
    }

    let has_partial = has_answer_text || !msg.tool_calls.is_empty() || !msg.process_steps.is_empty();
    let ended_abnormally = msg.error_message.is_some()
        || matches!(msg.stop_reason.as_deref().unwrap_or(""), "error" | "aborted" | "length" | "toolUse")
        || msg.tool_calls.iter().any(|tc| tc.is_running)
        || !has_answer_text;
    let can_continue = !is_turn_live && !is_agent_running && has_partial && is_last_turn && ended_abnormally;

    if !is_turn_live && (has_answer_text || can_continue) {
        stack = stack.child(render_assistant_footer(msg, has_answer_text, can_continue, locale, app_state, cx));
    }

    stack.into_any_element()
}

// ── Tool Call Card ───────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn render_tool_call_card(
    msg_id: u64,
    idx: usize,
    tc: &ToolCallItem,
    row_cache: &mut CachedRowEntities,
    locale: AppLocale,
    window: &mut Window,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let tc_open = row_cache.expanded_tools.get(&tc.id).copied().unwrap_or(tc.expanded);
    let tc_id = tc.id.clone();
    let name = tc.name.as_ref();
    let is_bash = matches!(name, "bash" | "bash (local)");
    let is_write = name == "write";
    let is_edit = matches!(name, "edit" | "apply_patch");
    let is_subagent = matches!(name, "subagent" | "agent");

    let bash_cmd = is_bash
        .then(|| tc.arguments.iter().find(|(k, _)| k.as_ref() == "command").map(|(_, v)| v.clone()))
        .flatten();

    let preview_summary = if let Some(ref cmd) = bash_cmd {
        SharedString::from(format!("$ {}", cmd.lines().next().unwrap_or("")))
    } else if is_subagent {
        let agent = tc.arguments.iter().find(|(k, _)| matches!(k.as_ref(), "agent" | "subagent_type")).map(|(_, v)| v.as_ref()).unwrap_or("");
        let task = tc.arguments.iter().find(|(k, _)| matches!(k.as_ref(), "task" | "description" | "prompt")).and_then(|(_, v)| v.lines().next()).unwrap_or("");
        match (agent.is_empty(), task.is_empty()) {
            (false, false) => SharedString::from(format!("{agent} · {task}")),
            (false, true) => SharedString::from(agent.to_string()),
            (true, false) => SharedString::from(task.to_string()),
            (true, true) => SharedString::default(),
        }
    } else {
        SharedString::from(
            tc.arguments
                .first()
                .map(|(k, v)| format!("{k}: {}", v.lines().next().unwrap_or("")))
                .unwrap_or_default(),
        )
    };

    let status_icon = if tc.is_running {
        IconName::LoaderCircle
    } else if is_bash {
        IconName::SquareTerminal
    } else if tc.is_error {
        IconName::CircleX
    } else {
        IconName::CircleCheck
    };
    let status_tag = if tc.is_running { "running" } else if tc.is_error { "error" } else { "done" };

    let header_row = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .id(("tool-hdr", msg_id * 1000 + idx as u64))
                .flex_1()
                .min_w_0()
                .px_3()
                .py_1p5()
                .gap_2()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().background.opacity(0.45)))
                .on_click(cx.listener(move |panel, _, _, cx| {
                    panel.toggle_tool(msg_id, tc_id.clone(), cx);
                    cx.notify();
                }))
                .child(Icon::new(status_icon).xsmall())
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(if tc.is_error { cx.theme().danger } else { cx.theme().foreground })
                        .child(tc.name.clone()),
                )
                .child(div().flex_1().min_w_0().text_xs().text_color(cx.theme().muted_foreground).truncate().child(preview_summary))
                .child(Tag::secondary().small().child(status_tag))
                .child(chevron_icon(tc_open, true)),
        )
        .children(tc.subagent_session_id.as_ref().map(|child_sid| {
            let sid_str = child_sid.to_string();
            div()
                .flex_shrink_0()
                .pr_1p5()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new(("tool-open-subagent", msg_id * 1000 + idx as u64))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ExternalLink)
                        .tooltip(tr(locale, "subagents.openSession"))
                        .on_click(cx.listener(move |panel, _, _, cx| {
                            cx.stop_propagation();
                            let sid = sid_str.clone();
                            panel.app_state.update(cx, |s, cx| s.select_session(sid, cx));
                        })),
                )
        }));

    let mut card = card_shell(
        if tc.is_error { cx.theme().danger } else { cx.theme().border },
        cx.theme().secondary,
    )
    .child(header_row);

    if !tc_open {
        return card.into_any_element();
    }

    let mut body = v_flex().gap_2().p_3().border_t_1().border_color(cx.theme().border);
    let mut full_bleed_diff: Option<AnyElement> = None;

    if let Some(ref cmd) = bash_cmd {
        let cmd_copy = cmd.to_string();
        body = body.child(
            h_flex()
                .p_2()
                .rounded_sm()
                .bg(cx.theme().background)
                .justify_between()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .id(("bash-cmd-text", msg_id * 1000 + idx as u64))
                        .flex_1()
                        .min_w_0()
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .child(SharedString::from(format!("$ {cmd}"))),
                )
                .child(
                    div().flex_shrink_0().child(
                        Button::new(("copy-bash-body", msg_id * 1000 + idx as u64))
                            .outline()
                            .xsmall()
                            .icon(IconName::Copy)
                            .label(tr(locale, "chat.copy"))
                            .on_click(move |_, window, cx| copy_with_toast(cmd_copy.clone(), locale, window, cx)),
                    ),
                ),
        );
    } else {
        for (k, v) in &tc.arguments {
            if (is_write || is_edit)
                && matches!(k.as_ref(), "content" | "oldText" | "newText" | "old_string" | "new_string" | "edits")
            {
                continue;
            }
            body = body.child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(div().w(px(96.)).font_medium().text_color(cx.theme().muted_foreground).child(k.clone()))
                    .child(div().flex_1().min_w_0().truncate().child(v.clone())),
            );
        }
    }

    if is_edit && !row_cache.diff_states.contains_key(&tc.id) {
        if let Some(files) = tc.diff_patch.as_ref().and_then(|p| DiffFile::parse(p.as_ref()).ok()) {
            let ds = cx.new(|cx| DiffState::new(files, cx));
            cx.observe(&ds, |_, _, cx| cx.notify()).detach();
            row_cache.diff_states.insert(tc.id.clone(), ds);
        }
    }

    if let Some(diff_state) = row_cache.diff_states.get(&tc.id) {
        let mode = diff_state.read(cx).mode();
        let ds_toggle = diff_state.clone();
        body = body.child(
            h_flex().justify_end().child(
                Button::new(("diff-mode", msg_id * 1000 + idx as u64))
                    .ghost()
                    .small()
                    .icon(IconName::LayoutDashboard)
                    .label(tr(locale, if mode == DiffMode::Unified { "chat.splitView" } else { "chat.unifiedView" }))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        ds_toggle.update(cx, |s, cx| {
                            let next = if s.mode() == DiffMode::Unified { DiffMode::Split } else { DiffMode::Unified };
                            s.set_mode(next, cx);
                        });
                        panel.scroller.update(cx, |sc, cx| sc.remeasure(cx));
                        cx.notify();
                    })),
            ),
        );
        full_bleed_diff = Some(
            div()
                .w_full()
                .h(px(220.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(Diff::new(diff_state).header_visible(false).line_number(true).size_full())
                .into_any_element(),
        );
    } else if tc.is_error && !tc.output.is_empty() {
        let (code_opt, clean_err) = parse_error_summary(tc.output.as_ref());
        let err_line = match code_opt {
            Some(code) => format!("{} {code}: {clean_err}", tr(locale, "chat.errorPrefix")),
            None => clean_err,
        };
        body = body.child(
            div()
                .p_2()
                .rounded_sm()
                .bg(cx.theme().danger.opacity(0.08))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.35))
                .text_xs()
                .text_color(cx.theme().danger)
                .child(SharedString::from(err_line)),
        );
    } else if is_subagent && !tc.output.is_empty() {
        let output_text = tc.output.to_string();
        let md_state = ensure_cached_markdown(&mut row_cache.tool_output_markdowns, tc.id.clone(), &output_text, None, cx);
        body = body.child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child(tr(locale, "subagents.output")))
                        .child(
                            Button::new(("copy-subagent-out", msg_id * 1000 + idx as u64))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Copy)
                                .label(tr(locale, "chat.copy"))
                                .on_click(move |_, window, cx| copy_with_toast(output_text.clone(), locale, window, cx)),
                        ),
                )
                .child(
                    div()
                        .id(("subagent-out-scroll", msg_id * 1000 + idx as u64))
                        .w_full()
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .p_2p5()
                        .rounded_sm()
                        .bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(TextView::new(&md_state).style(TextViewStyle::default().paragraph_gap(rems(0.45)))),
                ),
        );
    } else {
        let editor_text: String = if is_write {
            tc.arguments
                .iter()
                .find(|(k, _)| k.as_ref() == "content")
                .map(|(_, v)| v.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tc.output.to_string())
        } else {
            tc.output.to_string()
        };
        if !editor_text.is_empty() {
            let lang = infer_tool_output_language(tc, &editor_text);
            match row_cache.tool_output_editors.get_mut(&tc.id) {
                Some((prev, ed)) if *prev != editor_text => {
                    ed.update(cx, |s, cx| s.set_value(&editor_text, window, cx));
                    *prev = editor_text.clone();
                }
                None => {
                    let ed = cx.new(|cx| EditorState::new(window, cx).language(lang));
                    ed.update(cx, |s, cx| s.set_value(&editor_text, window, cx));
                    row_cache.tool_output_editors.insert(tc.id.clone(), (editor_text.clone(), ed));
                }
                _ => {}
            }
            if let Some((_, ed_state)) = row_cache.tool_output_editors.get(&tc.id) {
                let height_px = ((editor_text.lines().count().max(1) * 18) + 18).clamp(72, 220) as f32;
                body = body.child(
                    div()
                        .w_full()
                        .h(px(height_px))
                        .child(Editor::new(ed_state).readonly(true).bordered(true).h(px(height_px)).w_full()),
                );
            }
        }
    }

    card = card.child(body);
    if let Some(surface) = full_bleed_diff {
        card = card.child(surface);
    }
    card.into_any_element()
}

// ── File / Diff / Error / Markdown Utilities ─────────────────────────────────

fn count_modified_file_paths(tool_calls: &[ToolCallItem]) -> usize {
    let mut seen: HashSet<&str> = HashSet::new();
    for tc in tool_calls {
        if tc.is_error || !matches!(tc.name.as_ref(), "edit" | "write" | "apply_patch") {
            continue;
        }
        if let Some((_, v)) = tc.arguments.iter().find(|(k, _)| matches!(k.as_ref(), "path" | "file_path")) {
            seen.insert(v.as_ref());
        }
    }
    seen.len()
}

fn collect_modified_files(tool_calls: &[ToolCallItem]) -> Vec<ModifiedFileSummary> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, (usize, usize, Option<String>)> = HashMap::new();

    for tc in tool_calls {
        if tc.is_error || !matches!(tc.name.as_ref(), "edit" | "write" | "apply_patch") {
            continue;
        }
        let Some(path) = tc
            .arguments
            .iter()
            .find(|(k, _)| matches!(k.as_ref(), "path" | "file_path"))
            .map(|(_, v)| v.to_string())
        else {
            continue;
        };

        let (mut added, mut removed, mut call_patch) = (0usize, 0usize, None::<String>);
        if let Some(patch) = &tc.diff_patch {
            call_patch = Some(patch.to_string());
            for line in patch.lines() {
                if line.starts_with('+') && !line.starts_with("+++") {
                    added += 1;
                } else if line.starts_with('-') && !line.starts_with("---") {
                    removed += 1;
                }
            }
        } else if tc.name.as_ref() == "write" {
            if let Some((_, content)) = tc.arguments.iter().find(|(k, _)| k.as_ref() == "content") {
                let lines: Vec<&str> = content.as_ref().split('\n').collect();
                let count = if lines.last() == Some(&"") { lines.len().saturating_sub(1) } else { lines.len() };
                added = count;
                let mut p = format!("--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n", count.max(1));
                for line in lines.iter().take(count) {
                    p.push('+');
                    p.push_str(line.strip_suffix('\r').unwrap_or(line));
                    p.push('\n');
                }
                call_patch = Some(p);
            }
        }

        if let Some(entry) = map.get_mut(&path) {
            entry.0 += added;
            entry.1 += removed;
            if let Some(cp) = call_patch {
                match &mut entry.2 {
                    Some(existing) => {
                        existing.push('\n');
                        existing.push_str(&cp);
                    }
                    slot => *slot = Some(cp),
                }
            }
        } else {
            order.push(path.clone());
            map.insert(path, (added, removed, call_patch));
        }
    }

    order
        .into_iter()
        .map(|path| {
            let (added, removed, patch) = map.remove(&path).unwrap_or((0, 0, None));
            ModifiedFileSummary { path, added, removed, patch: patch.map(SharedString::from) }
        })
        .collect()
}

fn resolve_against_cwd(cwd: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) }
}

fn reveal_path_in_finder(path: &Path) {
    #[cfg(target_os = "macos")]
    if path.exists() {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        return;
    }
    #[cfg(target_os = "windows")]
    if path.exists() {
        let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn();
        return;
    }
    let fallback = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    let _ = open::that(fallback);
}

fn strip_artifact_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input[cursor..].find(":::artifact{") {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        if let Some(rel_end) = input[start..].find("\n:::") {
            cursor = start + rel_end + 4;
        } else {
            out.push_str(&input[start..]);
            return out;
        }
    }
    out.push_str(&input[cursor..]);
    out.trim().to_string()
}

fn infer_tool_output_language(tc: &ToolCallItem, output: &str) -> &'static str {
    if matches!(tc.name.as_ref(), "bash" | "bash (local)") {
        return "bash";
    }
    if let Some((_, path)) = tc.arguments.iter().find(|(k, _)| matches!(k.as_ref(), "path" | "file_path")) {
        if let Some(ext) = Path::new(path.as_ref()).extension().and_then(|e| e.to_str()) {
            return match ext.to_ascii_lowercase().as_str() {
                "rs" => "rust",
                "ts" | "tsx" => "typescript",
                "js" | "jsx" | "mjs" | "cjs" => "javascript",
                "json" => "json",
                "toml" => "toml",
                "md" | "markdown" => "markdown",
                "css" => "css",
                "html" => "html",
                "py" => "python",
                "sh" | "bash" | "zsh" => "bash",
                "yaml" | "yml" => "yaml",
                _ => "text",
            };
        }
    }
    let t = output.trim_start();
    if t.starts_with('{') || t.starts_with('[') { "json" } else { "text" }
}

pub fn parse_error_summary(raw: &str) -> (Option<String>, String) {
    let trimmed = raw.trim();
    let mut code_opt = trimmed
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|t| t.len() == 3 && t.bytes().all(|b| b.is_ascii_digit()) && matches!(t.as_bytes()[0], b'4' | b'5'))
        .map(str::to_string);

    if let Some(brace) = trimmed.find('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&trimmed[brace..]) {
            if code_opt.is_none() {
                code_opt = val
                    .get("error")
                    .and_then(|e| e.get("code"))
                    .or_else(|| val.get("code"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
            }
            if let Some(msg) = val
                .get("error")
                .and_then(|e| e.get("message"))
                .or_else(|| val.get("message"))
                .or_else(|| val.get("error"))
                .and_then(serde_json::Value::as_str)
            {
                return (code_opt, msg.trim().to_string());
            }
        }
    }

    if trimmed.contains("<html") || trimmed.contains("<HTML") || trimmed.contains("<title") {
        let mut plain = String::new();
        let mut in_tag = false;
        for ch in trimmed.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => { in_tag = false; plain.push(' '); }
                _ if !in_tag => plain.push(ch),
                _ => {}
            }
        }
        return (code_opt, plain.split_whitespace().collect::<Vec<_>>().join(" "));
    }

    (code_opt, trimmed.to_string())
}

pub fn is_context_limit_error(err: &str) -> bool {
    let l = err.to_lowercase();
    (l.contains("context") && ["length", "window", "limit", "exceed", "full", "overflow"].iter().any(|k| l.contains(k)))
        || (l.contains("token") && ["limit", "exceed", "maximum", "too many", "too long"].iter().any(|k| l.contains(k)))
        || ["prompt is too long", "prompt_error", "context_length_exceeded", "max_tokens"].iter().any(|k| l.contains(k))
        || (l.contains("达到") && l.contains("上限"))
        || (l.contains("超出") && l.contains("限制"))
}

fn usage_row(label: &'static str, value: SharedString, cx: &App) -> impl IntoElement {
    h_flex()
        .w_full()
        .justify_between()
        .gap_3()
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(div().font_medium().text_color(cx.theme().foreground).child(value))
}

trait EntryExt {
    fn when_some_time(self, timestamp: &SharedString, cx: &App) -> Self;
}

impl<T: ParentElement> EntryExt for T {
    fn when_some_time(self, timestamp: &SharedString, cx: &App) -> Self {
        if timestamp.is_empty() || timestamp.as_ref() == "streaming" {
            return self;
        }
        self.child(div().text_xs().text_color(cx.theme().muted_foreground).child(timestamp.clone()))
    }
}

// ── Subagent Notice Card ─────────────────────────────────────────────────────

struct ParsedSubagentNotice {
    title: String,
    is_failed: bool,
    body_markdown: String,
}

fn parse_subagent_notice(raw: &str) -> Option<ParsedSubagentNotice> {
    let start = raw.find("<pi_subagents_notice")?;
    let after_open = raw[start..].find('>')? + start + 1;
    let end = raw[after_open..].find("</pi_subagents_notice>")? + after_open;
    let inner = raw[after_open..end].trim();
    if inner.is_empty() {
        return None;
    }

    let mut lines = inner.lines().peekable();
    let mut title = String::new();
    while let Some(line) = lines.peek() {
        let t = line.trim();
        lines.next();
        if !t.is_empty() {
            title = t.replace("**", "");
            break;
        }
    }
    let lower = title.to_lowercase();
    let is_failed = lower.contains("failed") || lower.contains("error");
    let body_markdown = lines
        .filter(|line| !line.trim().starts_with("Parent action:"))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    Some(ParsedSubagentNotice { title, is_failed, body_markdown })
}

fn render_subagent_notice_card(
    msg: &ChatMessage,
    parsed: ParsedSubagentNotice,
    row_cache: &mut CachedRowEntities,
    locale: AppLocale,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let msg_id = msg.id;
    let expanded = row_cache.subagent_notice_expanded.unwrap_or(true);
    let md_state = ensure_cached_markdown(
        &mut row_cache.tool_output_markdowns,
        "__subagent_notice".into(),
        &parsed.body_markdown,
        None,
        cx,
    );
    let copy_body = if parsed.body_markdown.is_empty() {
        parsed.title.clone()
    } else {
        format!("{}\n\n{}", parsed.title, parsed.body_markdown)
    };

    let mut meta_row = h_flex().flex_shrink_0().items_center().gap_1p5();
    if !msg.timestamp.is_empty() {
        meta_row = meta_row.child(div().text_xs().text_color(cx.theme().muted_foreground).child(msg.timestamp.clone()));
    }
    meta_row = meta_row
        .child(
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new(("copy-subagent-notice", msg_id))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .tooltip(tr(locale, "chat.copy"))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            copy_with_toast(copy_body.clone(), locale, window, cx);
                        }),
                ),
        )
        .child(chevron_icon(expanded, true));

    let header = h_flex()
        .id(("subagent-notice-hdr", msg_id))
        .w_full()
        .items_center()
        .justify_between()
        .px_3()
        .py_2()
        .gap_2()
        .cursor_pointer()
        .hover(|s| s.bg(cx.theme().background.opacity(0.45)))
        .on_click(cx.listener(move |panel, _, _, cx| panel.toggle_subagent_notice_expanded(msg_id, cx)))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(if parsed.is_failed { IconName::CircleX } else { IconName::CircleCheck })
                        .xsmall()
                        .text_color(if parsed.is_failed { cx.theme().danger } else { cx.theme().accent }),
                )
                .child(Tag::secondary().small().child(tr(locale, "subagents.noticeTitle")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .font_semibold()
                        .text_color(if parsed.is_failed { cx.theme().danger } else { cx.theme().foreground })
                        .truncate()
                        .child(SharedString::from(parsed.title)),
                ),
        )
        .child(meta_row);

    let mut card = card_shell(
        if parsed.is_failed { cx.theme().danger.opacity(0.5) } else { cx.theme().border },
        cx.theme().secondary,
    )
    .id(("subagent-notice-card", msg_id))
    .child(header);

    if expanded && !parsed.body_markdown.is_empty() {
        card = card.child(
            div()
                .id(("subagent-notice-body", msg_id))
                .w_full()
                .max_h(px(420.))
                .overflow_y_scroll()
                .p_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(TextView::new(&md_state).style(TextViewStyle::default().paragraph_gap(rems(0.5)))),
        );
    }
    card.into_any_element()
}

// ── Markdown Normalization & File Linkification ──────────────────────────────

fn prepare_display_markdown(content: &str, is_streaming: bool) -> String {
    let raw_md = if content.contains(":::artifact") { strip_artifact_blocks(content) } else { content.to_string() };
    let normalized = normalize_cjk_bold_markdown(&raw_md);
    if is_streaming { normalized } else { linkify_file_paths(&normalized) }
}

fn is_cjk_or_ascii_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '“' | '”' | '‘' | '’' | '（' | '）' | '【' | '】' | '《' | '》' | '「' | '」' | '『' | '』'
                | '、' | '。' | '，' | '：' | '；' | '！' | '？' | '—' | '…' | '·'
        )
}

fn is_double_star(line: &str, bytes: &[u8], i: usize) -> bool {
    line[i..].starts_with("**")
        && !line[i..].starts_with("***")
        && (i == 0 || (bytes[i - 1] != b'*' && bytes[i - 1] != b'\\'))
}

fn normalize_cjk_bold_markdown(md: &str) -> String {
    if !md.contains("**") {
        return md.to_string();
    }
    let mut out = String::with_capacity(md.len() + 16);
    let mut in_fence = false;

    for line in md.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence || !line.contains("**") {
            out.push_str(line);
            continue;
        }

        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                if let Some(ct) = line[i + 1..].find('`') {
                    let end = i + 2 + ct;
                    out.push_str(&line[i..end]);
                    i = end;
                    continue;
                }
            }
            if is_double_star(line, bytes, i) {
                let after_open = i + 2;
                let mut j = after_open;
                let mut found_close = None;
                while j < bytes.len() {
                    if bytes[j] == b'`' {
                        if let Some(ct) = line[j + 1..].find('`') {
                            j += 2 + ct;
                            continue;
                        }
                    }
                    if is_double_star(line, bytes, j) {
                        found_close = Some(j);
                        break;
                    }
                    j += line[j..].chars().next().map(char::len_utf8).unwrap_or(1);
                }
                if let Some(close_idx) = found_close {
                    let inner = line[after_open..close_idx].trim_matches(|c| c == ' ' || c == '\t');
                    if !inner.is_empty() && !inner.contains('\n') {
                        let need_left = line[..i].chars().next_back().is_some_and(|p| !p.is_whitespace() && !is_cjk_or_ascii_punct(p))
                            && inner.chars().next().is_some_and(is_cjk_or_ascii_punct);
                        let need_right = inner.chars().next_back().is_some_and(is_cjk_or_ascii_punct)
                            && line[close_idx + 2..].chars().next().is_some_and(|n| !n.is_whitespace() && !is_cjk_or_ascii_punct(n));
                        out.push_str("**");
                        if need_left { out.push('\u{200B}'); }
                        out.push_str(inner);
                        if need_right { out.push('\u{200B}'); }
                        out.push_str("**");
                        i = close_idx + 2;
                        continue;
                    }
                }
            }
            let ch_len = line[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            out.push_str(&line[i..i + ch_len]);
            i += ch_len;
        }
    }
    out
}

fn linkify_file_paths(md: &str) -> String {
    if !md.contains('/') && !md.contains(":\\") {
        return md.to_string();
    }
    let mut out = String::with_capacity(md.len());
    let mut in_fence = false;

    for line in md.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }

        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'[' {
                if let Some(close_br) = line[i + 1..].find(']') {
                    let after_br = i + 2 + close_br;
                    if bytes.get(after_br) == Some(&b'(') {
                        if let Some(close_par) = line[after_br + 1..].find(')') {
                            let end = after_br + 2 + close_par;
                            out.push_str(&line[i..end]);
                            i = end;
                            continue;
                        }
                    }
                }
            }
            if bytes[i] == b'`' {
                if let Some(close_tick) = line[i + 1..].find('`') {
                    let inner = &line[i + 1..i + 1 + close_tick];
                    if is_linkable_abs_file_path(inner) {
                        out.push_str(&format!("[`{inner}`]({})", path_to_file_uri(inner)));
                    } else {
                        out.push_str(&line[i..i + 2 + close_tick]);
                    }
                    i += 2 + close_tick;
                    continue;
                }
            }
            let rest = &line[i..];
            let at_boundary = i == 0
                || line[..i]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\'' | '：' | ':'));
            if at_boundary
                && ["/Users/", "/Volumes/", "/Applications/", "/tmp/", "/home/"]
                    .iter()
                    .any(|p| rest.starts_with(p))
            {
                let end = rest
                    .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '\'' | '`' | '，' | '。' | ',' | ';'))
                    .unwrap_or(rest.len());
                let cand = rest[..end].trim_end_matches('.');
                if is_linkable_abs_file_path(cand) {
                    out.push_str(&format!("[{cand}]({})", path_to_file_uri(cand)));
                    i += cand.len();
                    continue;
                }
            }
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_line_spec(s: &str) -> bool {
    !s.is_empty()
        && s.split([':', '-']).all(|part| {
            let d = part.strip_prefix(['L', 'l']).unwrap_or(part);
            !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
        })
}

fn strip_file_line_suffix(path: &str) -> &str {
    let clean = path.split('#').next().unwrap_or(path).split('?').next().unwrap_or(path);
    let after_sep = clean.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    if let Some(colon_rel) = clean[after_sep..].find(':') {
        if is_line_spec(&clean[after_sep + colon_rel + 1..]) {
            return &clean[..after_sep + colon_rel];
        }
    }
    clean
}

fn is_linkable_abs_file_path(s: &str) -> bool {
    if s.contains("://") || s.contains('\n') || s.len() < 4 {
        return false;
    }
    let clean = strip_file_line_suffix(s);
    let is_abs = clean.starts_with('/')
        || (clean.len() >= 3 && clean.as_bytes()[1] == b':' && matches!(clean.as_bytes()[2], b'\\' | b'/'));
    let last_seg = clean.rsplit(['/', '\\']).next().unwrap_or("");
    is_abs && last_seg.contains('.') && !last_seg.ends_with('.')
}

fn path_to_file_uri(path: &str) -> String {
    let encoded = path.replace('\\', "/").replace(' ', "%20");
    if encoded.starts_with('/') { format!("file://{encoded}") } else { format!("file:///{encoded}") }
}

struct LinkHoverTooltip {
    text: SharedString,
    path: Option<PathBuf>,
    hovered_slot: Arc<Mutex<Option<(PathBuf, Instant)>>>,
}

impl gpui_kit::Render for LinkHoverTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(ref p) = self.path {
            if let Ok(mut slot) = self.hovered_slot.lock() {
                *slot = Some((p.clone(), Instant::now()));
            }
        }
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_xs()
            .text_color(cx.theme().popover_foreground)
            .shadow_md()
            .child(self.text.clone())
    }
}

fn parse_file_uri_to_path(url: &str) -> Option<PathBuf> {
    let raw = if let Some(rest) = url.strip_prefix("file:///") {
        if rest.len() >= 2 && rest.as_bytes()[1] == b':' { rest.to_string() } else { format!("/{rest}") }
    } else if let Some(rest) = url.strip_prefix("file://") {
        rest.to_string()
    } else if is_linkable_abs_file_path(url) {
        url.to_string()
    } else {
        return None;
    };
    Some(PathBuf::from(strip_file_line_suffix(&raw).replace("%20", " ")))
}

// ── Repeated Scheduled Prompt Collapse ───────────────────────────────────────

fn repeated_scheduled_prompt_occurrence(
    msg: &ChatMessage,
    messages: &[ChatMessage],
    scheduled_tasks: &[ScheduledTask],
) -> Option<usize> {
    if msg.role != MessageRole::User || !msg.attachments.is_empty() {
        return None;
    }
    let normalized = msg.content.trim();
    if normalized.is_empty() {
        return None;
    }
    let is_scheduled = scheduled_tasks.iter().any(|t| t.prompt.trim() == normalized)
        || normalized.starts_with("[Scheduled")
        || normalized.starts_with("/schedule");
    if !is_scheduled {
        return None;
    }
    let mut count = 0usize;
    for m in messages {
        if m.role == MessageRole::User && m.attachments.is_empty() && m.content.trim() == normalized {
            count += 1;
        }
        if m.id == msg.id {
            break;
        }
    }
    (count >= 2).then_some(count)
}

fn render_repeated_scheduled_divider(
    msg: &ChatMessage,
    repeat_n: usize,
    locale: AppLocale,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    let msg_id = msg.id;
    let first_line = msg.content.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let preview: String = if first_line.chars().count() > 48 {
        let mut s: String = first_line.chars().take(48).collect();
        s.push('…');
        s
    } else {
        first_line.to_string()
    };

    let mut pill = h_flex()
        .id(("scheduled-repeat-pill", msg_id))
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border.opacity(0.8))
        .bg(cx.theme().secondary.opacity(0.55))
        .hover(|s| s.bg(cx.theme().secondary.opacity(0.85)))
        .cursor_pointer()
        .on_click(cx.listener(move |panel, _, _, cx| panel.toggle_user_expanded(msg_id, cx)))
        .child(Icon::new(IconName::Calendar).xsmall().text_color(cx.theme().muted_foreground))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!("{} #{repeat_n}", tr(locale, "chat.scheduledRunDivider"))),
        );

    if !msg.timestamp.is_empty() {
        pill = pill.child(div().text_xs().text_color(cx.theme().muted_foreground).child(msg.timestamp.clone()));
    }
    if !preview.is_empty() {
        pill = pill.child(div().max_w(px(220.)).text_xs().text_color(cx.theme().muted_foreground).truncate().child(preview));
    }
    pill = pill.child(Icon::new(IconName::ChevronDown).xsmall().text_color(cx.theme().muted_foreground));

    div()
        .id(("scheduled-repeat-divider", msg_id))
        .w_full()
        .my_1()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().h(px(1.)).bg(cx.theme().border.opacity(0.6)))
        .child(pill)
        .child(div().flex_1().h(px(1.)).bg(cx.theme().border.opacity(0.6)))
        .into_any_element()
}

fn render_repeated_scheduled_expanded_header(
    msg_id: u64,
    repeat_n: usize,
    locale: AppLocale,
    cx: &mut Context<crate::chat::ChatPanel>,
) -> AnyElement {
    h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(cx.theme().secondary.opacity(0.45))
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .child(Icon::new(IconName::Calendar).xsmall().text_color(cx.theme().muted_foreground))
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} #{repeat_n}", tr(locale, "chat.scheduledRunDivider"))),
                ),
        )
        .child(
            Button::new(("scheduled-repeat-collapse", msg_id))
                .ghost()
                .xsmall()
                .icon(IconName::ChevronUp)
                .label(tr(locale, "chat.collapseUserMsg"))
                .on_click(cx.listener(move |panel, _, _, cx| panel.toggle_user_expanded(msg_id, cx))),
        )
        .into_any_element()
}

// ── Unit Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod modified_files_tests {
    use super::collect_modified_files;
    use crate::client::session_controller::parse_session_messages;

    #[test]
    fn write_and_edit_calls_become_modified_file_rows() {
        let payload = serde_json::json!({
            "messages": [
                { "role": "user", "content": "change files" },
                {
                    "role": "assistant",
                    "content": [
                        { "type": "text", "text": "done" },
                        {
                            "type": "toolCall",
                            "id": "c1",
                            "name": "write",
                            "arguments": { "path": "src/a.rs", "content": "fn a() {}\n" }
                        },
                        {
                            "type": "toolCall",
                            "id": "c2",
                            "name": "edit",
                            "arguments": {
                                "path": "src/b.rs",
                                "oldText": "let x = 1;",
                                "newText": "let x = 2;"
                            }
                        }
                    ]
                }
            ]
        });
        let mut next_id = 1u64;
        let messages = parse_session_messages(&payload, &mut next_id);
        let assistant = messages
            .iter()
            .find(|m| m.role == crate::client::types::MessageRole::Assistant)
            .expect("assistant message parsed");
        assert_eq!(assistant.tool_calls.len(), 2, "both tool calls carried arguments");

        let files = collect_modified_files(&assistant.tool_calls);
        assert_eq!(files.len(), 2, "two files summarised: {files:?}");
        assert!(files.iter().any(|f| f.path.ends_with("a.rs") && f.added > 0));
        assert!(files.iter().any(|f| f.path.ends_with("b.rs")));
    }

    #[test]
    fn identifies_context_window_and_token_limit_errors() {
        use super::is_context_limit_error;

        assert!(is_context_limit_error("This model's maximum context length is 128000 tokens. However, your messages resulted in 135000 tokens."));
        assert!(is_context_limit_error("prompt is too long: 205000 tokens > 200000 maximum"));
        assert!(is_context_limit_error("Input tokens exceed context window limit: 128000"));
        assert!(is_context_limit_error("400 Bad Request: context_length_exceeded"));
        assert!(is_context_limit_error("prompt_error: context window overflow"));
        assert!(is_context_limit_error("输入 token 达到模型上限"));

        assert!(!is_context_limit_error("401 Unauthorized: Invalid API key"));
        assert!(!is_context_limit_error("404 Not Found"));
        assert!(!is_context_limit_error("500 Internal Server Error"));
        assert!(!is_context_limit_error("Connection closed"));
    }

    #[test]
    fn linkifies_file_paths_outside_code_blocks_and_existing_links() {
        let input = "See `/Users/charles/test.rs` and [already](file:///tmp/a.txt) and /Volumes/Ext/app.md.\n```\n/Users/charles/in_code.rs\n```";
        let out = super::linkify_file_paths(input);
        assert!(out.contains("[`/Users/charles/test.rs`](file:///Users/charles/test.rs)"));
        assert!(out.contains("[already](file:///tmp/a.txt)"));
        assert!(out.contains("[/Volumes/Ext/app.md](file:///Volumes/Ext/app.md)"));
        assert!(out.contains("```\n/Users/charles/in_code.rs\n```"));
    }

    #[test]
    fn parses_file_uris_with_line_numbers_and_fragments() {
        use std::path::PathBuf;
        assert_eq!(
            super::parse_file_uri_to_path("file:///Users/charles/app.rs#L10-L20"),
            Some(PathBuf::from("/Users/charles/app.rs"))
        );
        assert_eq!(
            super::parse_file_uri_to_path("file:///Users/charles/app.rs#L42"),
            Some(PathBuf::from("/Users/charles/app.rs"))
        );
        assert_eq!(
            super::parse_file_uri_to_path("file:///Users/charles/app.rs:42:10"),
            Some(PathBuf::from("/Users/charles/app.rs"))
        );
        assert_eq!(
            super::parse_file_uri_to_path("file:///Users/charles/my%20file.md#L5"),
            Some(PathBuf::from("/Users/charles/my file.md"))
        );
        assert_eq!(
            super::parse_file_uri_to_path("file:///C:/dev/app.rs:42-50"),
            Some(PathBuf::from("C:/dev/app.rs"))
        );
        assert_eq!(
            super::parse_file_uri_to_path("/Users/charles/app.rs:12"),
            Some(PathBuf::from("/Users/charles/app.rs"))
        );
    }

    #[test]
    fn normalizes_cjk_bold_delimiters_outside_code() {
        let input = "这是**“重要”**内容和**（说明）**继续，还有** 加粗 **以及`**raw**`。";
        let out = super::normalize_cjk_bold_markdown(input);
        assert!(out.contains("**\u{200B}“重要”\u{200B}**"));
        assert!(out.contains("**\u{200B}（说明）\u{200B}**"));
        assert!(out.contains("**加粗**"));
        assert!(out.contains("`**raw**`"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_msg(id: u64, content: &str) -> ChatMessage {
        ChatMessage {
            id,
            entry_id: None,
            role: MessageRole::User,
            model_label: None,
            timestamp: SharedString::default(),
            thinking: SharedString::default(),
            process_steps: Vec::new(),
            process_message_count: 1,
            thinking_ms: None,
            thinking_expanded: false,
            content: content.to_string(),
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

    #[test]
    fn repeated_scheduled_prompt_collapses_after_first() {
        let prompt = "[Scheduled] Check the build status and summarize any new errors.";
        let m1 = user_msg(1, prompt);
        let m2 = user_msg(2, prompt);
        let m3 = user_msg(3, prompt);
        let msgs = vec![m1.clone(), m2.clone(), m3.clone()];
        assert_eq!(repeated_scheduled_prompt_occurrence(&m1, &msgs, &[]), None);
        assert_eq!(repeated_scheduled_prompt_occurrence(&m2, &msgs, &[]), Some(2));
        assert_eq!(repeated_scheduled_prompt_occurrence(&m3, &msgs, &[]), Some(3));
    }

    #[test]
    fn short_non_scheduled_reply_is_not_collapsed() {
        let m1 = user_msg(1, "帮我把这张图的 fuchun 改为中文的富春小笼包");
        let m2 = user_msg(2, "帮我把这张图的 fuchun 改为中文的富春小笼包");
        let msgs = vec![m1.clone(), m2.clone()];
        assert_eq!(repeated_scheduled_prompt_occurrence(&m2, &msgs, &[]), None);
    }
}
