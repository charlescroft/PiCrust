pub mod branch_nav;
pub mod composer;
pub mod find_bar;
pub mod message_row;
pub mod questionnaire;

use crate::actions::{SendPrompt, StopAgent};
use crate::app_state::AppState;
use crate::chat::branch_nav::render_branch_nav;
use crate::chat::composer::ComposerView;
use crate::chat::find_bar::ConversationCommandPalette;
use crate::chat::message_row::{CachedRowEntities, render_message_row};
use crate::chat::questionnaire::QuestionnaireView;
use crate::client::types::{ChatMessage, MessageRole, SubagentRunInfo, WorkspaceKind};
use crate::i18n::{AppLocale, format_commas, tr};
use gpui_kit::base::ScrollBounce;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    Anchor, AnyElement, AppContext as _, Context, Entity, FocusHandle, Focusable, FollowMode,
    InteractiveElement as _, IntoElement, ListAlignment, ListOffset, ListState, ParentElement,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, list, px,
    rems,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

const LIST_OVERDRAW: gpui_kit::Pixels = px(800.);

pub struct ConversationScrollerState {
    list_state: ListState,
    pub visible_top_ix: usize,
    pub is_scrolled_up: bool,
    last_scroll_notify_key: (bool, usize),
    last_scroll_key_cell: Rc<Cell<(bool, usize)>>,
    total_items_cell: Rc<Cell<usize>>,
}

impl ConversationScrollerState {
    fn build_list_state(
        item_count: usize,
        cx: &mut Context<Self>,
    ) -> (ListState, Rc<Cell<(bool, usize)>>, Rc<Cell<usize>>) {
        let list_state = ListState::new(item_count, ListAlignment::Top, LIST_OVERDRAW);
        list_state.set_follow_mode(FollowMode::Tail);

        let last_key_cell = Rc::new(Cell::new((false, item_count.saturating_sub(1))));
        let total_items_cell = Rc::new(Cell::new(item_count));
        let weak_state = cx.weak_entity();
        let (last_key_h, total_h) = (last_key_cell.clone(), total_items_cell.clone());

        list_state.set_scroll_handler(move |event, _, cx| {
            let top_ix = event.visible_range.start;
            let is_scrolled = !event.is_following_tail && total_h.get() > 1;
            let key = (is_scrolled, top_ix);
            if key != last_key_h.get() {
                last_key_h.set(key);
                let weak = weak_state.clone();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.visible_top_ix = top_ix;
                        this.is_scrolled_up = is_scrolled;
                        this.last_scroll_notify_key = key;
                        cx.notify();
                    });
                });
            }
        });

        (list_state, last_key_cell, total_items_cell)
    }

    fn set_scroll_pos(&mut self, top_ix: usize, is_scrolled: bool) {
        self.visible_top_ix = top_ix;
        self.is_scrolled_up = is_scrolled;
        self.last_scroll_notify_key = (is_scrolled, top_ix);
        self.last_scroll_key_cell.set((is_scrolled, top_ix));
    }

    pub fn new(item_count: usize, cx: &mut Context<Self>) -> Self {
        let (list_state, last_scroll_key_cell, total_items_cell) =
            Self::build_list_state(item_count, cx);
        let last_ix = item_count.saturating_sub(1);
        Self {
            list_state,
            visible_top_ix: last_ix,
            is_scrolled_up: false,
            last_scroll_notify_key: (false, last_ix),
            last_scroll_key_cell,
            total_items_cell,
        }
    }

    #[inline]
    pub fn is_scrolled_up(&self) -> bool {
        self.list_state.max_offset_for_scrollbar().y > px(0.)
            && !self.list_state.is_following_tail()
            && !self.list_state.is_scrolled_to_end().unwrap_or(false)
    }

    pub fn is_following_tail(&self) -> bool {
        self.list_state.is_following_tail()
    }

    pub fn live_top_ix(&self) -> usize {
        if self.is_scrolled_up() {
            self.list_state.logical_scroll_top().item_ix
        } else {
            self.list_state.item_count().saturating_sub(1)
        }
    }

    /// Replaces `list_state` with a fresh `ListState` instance instead of mutating
    /// the previous `Rc<RefCell<ListStateInner>>` in place. Required when switching
    /// sessions so previously cached `ListState` handles stay isolated.
    pub fn replace_fresh(&mut self, item_count: usize, cx: &mut Context<Self>) {
        let (list_state, last_key_cell, total_items_cell) = Self::build_list_state(item_count, cx);
        self.list_state = list_state;
        self.last_scroll_key_cell = last_key_cell;
        self.total_items_cell = total_items_cell;
        self.set_scroll_pos(item_count.saturating_sub(1), false);
        cx.notify();
    }

    pub fn splice(&mut self, old_range: Range<usize>, count: usize, cx: &mut Context<Self>) -> bool {
        let item_count = self.list_state.item_count();
        if old_range.start > old_range.end || old_range.end > item_count {
            return false;
        }
        let neighbor = old_range.start.checked_sub(1);
        let touches_start = old_range.start == 0;
        self.list_state.splice(old_range, count);
        let new_count = self.list_state.item_count();
        self.total_items_cell.set(new_count);

        // Edge rows carry first/last vertical padding or earlier-messages banner; remeasure them on boundary changes.
        if let Some(last) = new_count.checked_sub(1) {
            self.list_state.remeasure_items(last..last + 1);
            if let Some(prev) = neighbor.filter(|ix| *ix != last && *ix < new_count) {
                self.list_state.remeasure_items(prev..prev + 1);
            }
        }
        if touches_start {
            for ix in [0, count] {
                if ix < new_count {
                    self.list_state.remeasure_items(ix..ix + 1);
                }
            }
        }
        cx.notify();
        true
    }

    pub fn append(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let n = self.list_state.item_count();
        self.splice(n..n, count, cx)
    }

    pub fn prepend(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        self.splice(0..0, count, cx)
    }

    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        self.list_state.remeasure();
        cx.notify();
    }

    pub fn remeasure_items(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> bool {
        let item_count = self.list_state.item_count();
        if range.start > range.end || range.end > item_count {
            return false;
        }
        self.list_state.remeasure_items(range);
        cx.notify();
        true
    }

    pub fn scroll_to_item(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let count = self.list_state.item_count();
        if index >= count {
            return false;
        }
        self.list_state.set_follow_mode(FollowMode::Normal);
        self.list_state.scroll_to(ListOffset { item_ix: index, offset_in_item: px(0.) });
        self.set_scroll_pos(index, count > 1 && index + 1 < count);
        cx.notify();
        true
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.list_state.scroll_to_end();
        self.set_scroll_pos(self.list_state.item_count().saturating_sub(1), false);
        cx.notify();
    }
}

type TailSig = Option<(u64, usize, usize, usize, bool)>;

fn compute_tail_sig(state: &AppState) -> TailSig {
    state.messages.last().map(|m| {
        (
            m.id,
            m.content.len(),
            m.process_steps.len(),
            m.thinking.len(),
            m.is_streaming || state.is_agent_running || state.is_compacting,
        )
    })
}

struct SessionPanelCache {
    row_cache: HashMap<u64, CachedRowEntities>,
    msg_ids: Vec<u64>,
    list_state: ListState,
    last_scroll_key_cell: Rc<Cell<(bool, usize)>>,
    total_items_cell: Rc<Cell<usize>>,
    visible_top_ix: usize,
    was_following: bool,
    turns: Vec<TurnLocation>,
    tail_sig: TailSig,
    font_size: f32,
}

pub struct ChatPanel {
    focus_handle: FocusHandle,
    app_state: Entity<AppState>,
    pub(crate) scroller: Entity<ConversationScrollerState>,
    composer: Entity<ComposerView>,
    palette: Entity<ConversationCommandPalette>,
    questionnaire: Option<Entity<QuestionnaireView>>,
    row_cache: HashMap<u64, CachedRowEntities>,
    last_message_count: usize,
    last_session_id: Option<String>,
    last_font_size: f32,
    last_tail_sig: TailSig,
    hovered_turn_idx: Option<usize>,
    nav_window_start: usize,
    show_all_turns: bool,
    cached_turns: Vec<TurnLocation>,
    cached_msg_ids: Vec<u64>,
    session_caches: HashMap<String, SessionPanelCache>,
    session_cache_order: Vec<String>,
    sub_stream_scroll: gpui_kit::ScrollHandle,
}

impl Focusable for ChatPanel {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ChatPanel {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (count, last_font_size, init_msg_ids) = {
            let st = app_state.read(cx);
            (st.messages.len(), st.chat_font_size, st.messages.iter().map(|m| m.id).collect())
        };
        let scroller = cx.new(|cx| ConversationScrollerState::new(count, cx));
        cx.observe(&scroller, |_, _, cx| cx.notify()).detach();
        cx.observe(&app_state, |this, app, cx| {
            this.sync_scroller_with_messages(&app, cx);
            cx.notify();
        })
        .detach();

        let composer = cx.new(|cx| ComposerView::new(app_state.clone(), window, cx));
        let scroller_for_find = scroller.clone();
        let palette = cx.new(|cx| ConversationCommandPalette::new(app_state.clone(), scroller_for_find, window, cx));

        Self {
            focus_handle: cx.focus_handle(),
            app_state,
            scroller,
            composer,
            palette,
            questionnaire: None,
            row_cache: HashMap::new(),
            last_message_count: count,
            last_session_id: None,
            last_font_size,
            last_tail_sig: None,
            hovered_turn_idx: None,
            nav_window_start: 0,
            show_all_turns: false,
            cached_turns: Vec::new(),
            cached_msg_ids: init_msg_ids,
            session_caches: HashMap::new(),
            session_cache_order: Vec::new(),
            sub_stream_scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    pub(crate) fn remeasure_row_by_msg_id(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        let idx_opt = self.app_state.read(cx).messages.iter().position(|m| m.id == msg_id);
        self.scroller.update(cx, |s, cx| {
            if !idx_opt.is_some_and(|idx| s.remeasure_items(idx..idx + 1, cx)) {
                s.remeasure(cx);
            }
        });
    }

    pub fn toggle_process_group(&mut self, msg_id: u64, default_open: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            e.process_group_open = Some(!e.process_group_open.unwrap_or(default_open));
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_thinking_step(&mut self, msg_id: u64, step_idx: usize, default_open: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            let cur = e.expanded_thinking_steps.get(&step_idx).copied().unwrap_or(default_open);
            e.expanded_thinking_steps.insert(step_idx, !cur);
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_compaction_step(&mut self, msg_id: u64, step_idx: usize, default_open: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            let cur = e.expanded_compactions.get(&step_idx).copied().unwrap_or(default_open);
            e.expanded_compactions.insert(step_idx, !cur);
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_compaction_files(&mut self, msg_id: u64, step_idx: usize, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            let cur = e.compaction_files_open.get(&step_idx).copied().unwrap_or(false);
            e.compaction_files_open.insert(step_idx, !cur);
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_tool(&mut self, msg_id: u64, tool_id: SharedString, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            let cur = e.expanded_tools.get(&tool_id).copied().unwrap_or(false);
            e.expanded_tools.insert(tool_id, !cur);
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_modified_files(&mut self, msg_id: u64, default_open: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            e.modified_files_open = Some(!e.modified_files_open.unwrap_or(default_open));
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_error_expanded(&mut self, msg_id: u64, default_open: bool, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            e.error_expanded = Some(!e.error_expanded.unwrap_or(default_open));
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_user_expanded(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            e.user_expanded = !e.user_expanded;
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    pub fn toggle_subagent_notice_expanded(&mut self, msg_id: u64, cx: &mut Context<Self>) {
        if let Some(e) = self.row_cache.get_mut(&msg_id) {
            e.subagent_notice_expanded = Some(!e.subagent_notice_expanded.unwrap_or(true));
        }
        self.remeasure_row_by_msg_id(msg_id, cx);
    }

    fn sync_scroller_with_messages(&mut self, app: &Entity<AppState>, cx: &mut Context<Self>) {
        // Zero-allocation fast path when nothing in message list, session, or font changed
        {
            let state = app.read(cx);
            if state.active_session_id == self.last_session_id
                && state.messages.len() == self.last_message_count
                && state.chat_font_size == self.last_font_size
                && compute_tail_sig(state) == self.last_tail_sig
                && self.row_cache.len() <= 300
            {
                return;
            }
        }
        let (new_count, sid, font_sz, tail_sig, keep_ids, next_turns, next_msg_ids) = {
            let state = app.read(cx);
            let new_count = state.messages.len();
            let sid = state.active_session_id.clone();
            let font_sz = state.chat_font_size;
            let tail_sig = compute_tail_sig(state);
            let top_ix = self.scroller.read(cx).live_top_ix();
            let keep_ids: Option<HashSet<u64>> = (self.row_cache.len() > 300).then(|| {
                let mut ids = HashSet::new();
                let tail_from = new_count.saturating_sub(60);
                let win_from = top_ix.saturating_sub(50);
                let win_to = (top_ix + 70).min(new_count);
                for m in state.messages[tail_from..].iter().chain(&state.messages[win_from..win_to]) {
                    ids.insert(m.id);
                }
                ids
            });
            let first_id_changed = sid == self.last_session_id
                && new_count == self.last_message_count
                && state.messages.first().map(|m| m.id) != self.cached_msg_ids.first().copied();
            let structure_changed = sid != self.last_session_id
                || new_count != self.last_message_count
                || first_id_changed;
            let next_turns = structure_changed.then(|| collect_turn_locations(&state.messages));
            let next_msg_ids = structure_changed.then(|| state.messages.iter().map(|m| m.id).collect::<Vec<_>>());
            (new_count, sid, font_sz, tail_sig, keep_ids, next_turns, next_msg_ids)
        };

        if font_sz != self.last_font_size {
            self.last_font_size = font_sz;
            self.scroller.update(cx, |s, cx| s.remeasure(cx));
        }

        if sid != self.last_session_id {
            if let Some(prev_sid) = self.last_session_id.take() {
                let sc = self.scroller.read(cx);
                self.session_caches.insert(
                    prev_sid.clone(),
                    SessionPanelCache {
                        row_cache: std::mem::take(&mut self.row_cache),
                        msg_ids: std::mem::take(&mut self.cached_msg_ids),
                        list_state: sc.list_state.clone(),
                        last_scroll_key_cell: sc.last_scroll_key_cell.clone(),
                        total_items_cell: sc.total_items_cell.clone(),
                        visible_top_ix: sc.live_top_ix(),
                        was_following: sc.is_following_tail() || !sc.is_scrolled_up(),
                        turns: std::mem::take(&mut self.cached_turns),
                        tail_sig: self.last_tail_sig,
                        font_size: self.last_font_size,
                    },
                );
                self.session_cache_order.retain(|s| s != &prev_sid);
                self.session_cache_order.push(prev_sid);
                while self.session_cache_order.len() > 6 {
                    let evicted = self.session_cache_order.remove(0);
                    self.session_caches.remove(&evicted);
                }
            }

            self.last_session_id = sid.clone();
            self.nav_window_start = usize::MAX;
            self.show_all_turns = false;
            let msg_ids = next_msg_ids.unwrap_or_default();

            if let Some(mut cached) = sid.as_ref().and_then(|id| self.session_caches.remove(id)) {
                if cached.msg_ids.len() == new_count && cached.list_state.item_count() == new_count {
                    let mut remapped_rows = HashMap::with_capacity(cached.row_cache.len());
                    for (old_id, new_id) in cached.msg_ids.iter().zip(msg_ids.iter()) {
                        if let Some(entry) = cached.row_cache.remove(old_id) {
                            remapped_rows.insert(*new_id, entry);
                        }
                    }
                    let tail_changed = cached.tail_sig != tail_sig;
                    let keep_at_tail = cached.was_following || cached.list_state.is_following_tail();
                    self.row_cache = remapped_rows;
                    self.cached_msg_ids = msg_ids;
                    self.cached_turns = cached.turns;
                    self.last_message_count = new_count;
                    self.last_tail_sig = tail_sig;
                    self.scroller.update(cx, |s, cx| {
                        s.list_state = cached.list_state;
                        s.last_scroll_key_cell = cached.last_scroll_key_cell;
                        s.total_items_cell = cached.total_items_cell;
                        let count = s.list_state.item_count();
                        s.total_items_cell.set(count);
                        if cached.font_size != font_sz {
                            s.remeasure(cx);
                        } else if tail_changed && count > 0 {
                            let _ = s.remeasure_items(count - 1..count, cx);
                        }
                        if keep_at_tail {
                            s.scroll_to_end(cx);
                        } else {
                            s.set_scroll_pos(cached.visible_top_ix.min(count.saturating_sub(1)), s.is_scrolled_up());
                            cx.notify();
                        }
                    });
                    return;
                }
            }

            self.row_cache.clear();
            self.cached_msg_ids = msg_ids;
            self.last_message_count = new_count;
            self.last_tail_sig = tail_sig;
            if let Some(t) = next_turns {
                self.cached_turns = t;
            }
            self.scroller.update(cx, |s, cx| s.replace_fresh(new_count, cx));
            return;
        }

        if new_count != self.last_message_count {
            let old_count = self.last_message_count;
            let new_ids = next_msg_ids.unwrap_or_default();
            let is_prepend = old_count > 0 && new_count > old_count && new_ids.ends_with(&self.cached_msg_ids);
            self.last_message_count = new_count;
            self.last_tail_sig = tail_sig;
            if let Some(t) = next_turns {
                self.cached_turns = t;
            }
            self.cached_msg_ids = new_ids;
            if new_count > old_count {
                let added = new_count - old_count;
                let is_new_turn_start = !is_prepend && app.read(cx).messages.last().is_some_and(|m| {
                    m.role == MessageRole::User
                        || (m.role == MessageRole::Assistant && m.is_streaming && m.content.is_empty() && m.thinking.is_empty())
                });
                self.scroller.update(cx, |s, cx| {
                    let was_following = s.is_following_tail() || !s.is_scrolled_up();
                    if is_prepend {
                        let _ = s.prepend(added, cx);
                    } else {
                        let _ = s.append(added, cx);
                        if is_new_turn_start || was_following {
                            s.scroll_to_end(cx);
                        }
                    }
                });
            } else {
                self.scroller.update(cx, |s, cx| {
                    let was_following = s.is_following_tail() || !s.is_scrolled_up();
                    let _ = s.splice(new_count..old_count, 0, cx);
                    if new_count > 0 {
                        let _ = s.remeasure_items(new_count - 1..new_count, cx);
                    }
                    if was_following {
                        s.scroll_to_end(cx);
                    }
                });
            }
        } else if let Some(new_ids) = next_msg_ids {
            self.cached_msg_ids = new_ids;
            if let Some(t) = next_turns {
                self.cached_turns = t;
            }
            self.last_tail_sig = tail_sig;
            let valid_ids: HashSet<u64> = self.cached_msg_ids.iter().copied().collect();
            self.row_cache.retain(|id, _| valid_ids.contains(id));
            self.scroller.update(cx, |s, cx| {
                let was_following = s.is_following_tail() || !s.is_scrolled_up();
                let _ = s.remeasure_items(0..new_count, cx);
                if was_following {
                    s.scroll_to_end(cx);
                }
            });
        } else if new_count > 0 && tail_sig != self.last_tail_sig {
            self.last_tail_sig = tail_sig;
            let idx = new_count - 1;
            self.scroller.update(cx, |s, cx| {
                let was_following = s.is_following_tail() || !s.is_scrolled_up();
                let _ = s.remeasure_items(idx..idx + 1, cx);
                if was_following {
                    s.scroll_to_end(cx);
                }
            });
        }

        if let Some(ids) = keep_ids {
            self.row_cache.retain(|id, _| ids.contains(id));
        }
    }

    fn render_navigator_gutter(
        &mut self,
        turns: &[TurnLocation],
        has_gutter_space: bool,
        locale: AppLocale,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let total_turns = turns.len();
        let (top_item_ix, is_at_tail) = {
            let s = self.scroller.read(cx);
            (s.live_top_ix(), !s.is_scrolled_up())
        };
        let active_turn = if is_at_tail && total_turns > 0 {
            total_turns - 1
        } else {
            turns.iter().rposition(|t| t.msg_index <= top_item_ix).unwrap_or(0)
        };
        if is_at_tail || active_turn + 1 >= total_turns {
            self.show_all_turns = false;
        }
        let (nav_start, nav_end) = if self.show_all_turns || total_turns <= MAX_NAV_TICKS {
            (0, total_turns)
        } else {
            let initial_start = total_turns.saturating_sub(MAX_NAV_TICKS);
            if active_turn < initial_start {
                self.show_all_turns = true;
                (0, total_turns)
            } else {
                (initial_start, total_turns)
            }
        };
        if !has_gutter_space || total_turns < 2 {
            return None;
        }

        let visible_count = nav_end - nav_start;
        let (tick_h, gap_px) = if visible_count <= 8 {
            (8.0f32, 8.0f32)
        } else {
            let t = ((visible_count - 8) as f32 / 32.0).clamp(0.0, 1.0);
            let th = 8.0 - 4.5 * t;
            let rem = (260.0 - visible_count as f32 * th).max(0.0);
            let gap = if visible_count > 1 { (rem / (visible_count - 1) as f32).clamp(1.5, 8.0) } else { 8.0 };
            (th, gap)
        };
        let actual_rail_h = visible_count as f32 * tick_h + visible_count.saturating_sub(1) as f32 * gap_px;
        let hovered_turn = self.hovered_turn_idx.filter(|&ix| ix >= nav_start && ix < nav_end);

        let mut ticks = v_flex().w(px(32.)).h(px(actual_rail_h)).gap(px(gap_px)).justify_center().items_start();
        for (t_idx, turn) in turns.iter().enumerate().skip(nav_start).take(visible_count) {
            let is_active = t_idx == active_turn;
            let is_hovered = hovered_turn == Some(t_idx);
            let msg_idx = turn.msg_index;
            let (is_first, is_last) = (t_idx == 0, t_idx + 1 == total_turns);
            let scroller_ref = self.scroller.clone();

            ticks = ticks.child(
                div()
                    .id(("turn-tick", t_idx))
                    .w(px(30.)).h(px(tick_h)).flex().items_center().cursor_pointer()
                    .on_hover(cx.listener(move |panel, &hovered, _, cx| {
                        if hovered {
                            panel.hovered_turn_idx = Some(t_idx);
                        } else if panel.hovered_turn_idx == Some(t_idx) {
                            panel.hovered_turn_idx = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        scroller_ref.update(cx, |s, cx| {
                            if is_last { s.scroll_to_end(cx); }
                            else if is_first { let _ = s.scroll_to_item(0, cx); }
                            else { let _ = s.scroll_to_item(msg_idx, cx); }
                        });
                        cx.notify();
                    }))
                    .child(
                        div()
                            .h(px(if is_active || is_hovered { (tick_h * 0.55).max(3.0) } else { (tick_h * 0.35).max(2.0) }))
                            .w(px(if is_active { 24. } else if is_hovered { 18. } else { 12. }))
                            .rounded_full()
                            .bg(if is_active || is_hovered { cx.theme().foreground } else { cx.theme().foreground.opacity(0.28) }),
                    ),
            );
        }

        let preview_card = hovered_turn.and_then(|ix| turns.get(ix).map(|t| (ix, t))).map(|(t_idx, turn)| {
            v_flex()
                .w(px(340.)).p_3().gap_1p5().rounded_xl().border_1()
                .border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg()
                .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child(SharedString::from(turn.question.clone())))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(turn.answer.clone().unwrap_or_else(|| "…".to_string()))))
                .child(div().text_xs().text_color(cx.theme().muted_foreground.opacity(0.75)).child(format!(
                    "{} {} / {}",
                    tr(locale, "chat.clickJumpTurn"),
                    format_commas(t_idx + 1),
                    format_commas(total_turns)
                )))
        });

        Some(
            h_flex()
                .absolute().left(px(10.)).top_0().bottom_0().items_center().gap_3()
                .child(ticks)
                .children(preview_card)
                .into_any_element(),
        )
    }

    fn render_focused_sub_stream(
        &self,
        focused_run: &SubagentRunInfo,
        focused_sub_messages: &[ChatMessage],
        focused_sub_log_lines: &[String],
        locale: AppLocale,
        cx: &gpui_kit::App,
    ) -> AnyElement {
        let mut stream_body = v_flex().w_full().gap_2().p_4();
        if !focused_sub_messages.is_empty() {
            stream_body = stream_body.children(focused_sub_messages.iter().map(|m| {
                let role_lbl = match m.role {
                    MessageRole::User => "User",
                    MessageRole::Assistant => "Assistant",
                    MessageRole::System => "System",
                    MessageRole::Notice => "Notice",
                };
                v_flex()
                    .w_full().gap_1().p_3().rounded_md().border_1()
                    .border_color(cx.theme().border).bg(cx.theme().secondary.opacity(0.25))
                    .child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(role_lbl))
                    .children((!m.thinking.is_empty()).then(|| div().text_xs().text_color(cx.theme().muted_foreground).child(m.thinking.clone())))
                    .children((!m.content.is_empty()).then(|| div().text_sm().text_color(cx.theme().foreground).child(m.content.clone())))
            }));
        } else {
            let lines: Vec<String> = if !focused_sub_log_lines.is_empty() {
                focused_sub_log_lines.to_vec()
            } else if !focused_run.output_tail.is_empty() {
                focused_run.output_tail.clone()
            } else if let Some(ref p) = focused_run.progress_text {
                vec![p.clone()]
            } else {
                Vec::new()
            };
            if lines.is_empty() {
                stream_body = stream_body.child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "subagents.noOutputYet")));
            } else {
                stream_body = stream_body.child(
                    v_flex()
                        .w_full().p_3().gap_0p5().rounded_md().border_1()
                        .border_color(cx.theme().border).bg(cx.theme().secondary.opacity(0.35))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs().text_color(cx.theme().foreground)
                        .children(lines.into_iter().map(|line| div().w_full().child(line))),
                );
            }
        }
        div()
            .relative().flex_1().min_h_0().w_full()
            .child(
                div()
                    .id("focused-sub-stream-scroll")
                    .size_full().overflow_y_scroll().track_scroll(&self.sub_stream_scroll)
                    .child(stream_body),
            )
            .vertical_scrollbar(&self.sub_stream_scroll)
            .into_any_element()
    }
}

fn subagent_state_glyph(state: &str) -> &'static str {
    match state {
        "running" => "●",
        "queued" | "pending" => "◦",
        "complete" | "completed" => "✓",
        "failed" | "rejected" => "✗",
        _ => "■",
    }
}

fn truncated_menu_item(text: String, max_w: f32) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| div().max_w(px(max_w)).min_w_0().truncate().child(text.clone()))
}

fn render_subagent_dropdown(
    subagent_runs: Vec<SubagentRunInfo>,
    subagent_status_text: Option<String>,
    app_state: &Entity<AppState>,
    locale: AppLocale,
    cx: &gpui_kit::App,
) -> AnyElement {
    let active_subagents = subagent_runs.iter().filter(|r| r.is_active()).count();
    let btn_label = if active_subagents > 0 {
        format!("{} · {} {}", tr(locale, "subagents.label"), format_commas(active_subagents), tr(locale, "subagents.running"))
    } else if !subagent_runs.is_empty() {
        format!("{} ({})", tr(locale, "subagents.label"), format_commas(subagent_runs.len()))
    } else {
        format!("{} (0)", tr(locale, "subagents.label"))
    };

    let mut btn = Button::new("conv-subagents-btn")
        .ghost().small().h(px(26.)).label(btn_label).tooltip(tr(locale, "subagents.label"));
    btn = if active_subagents > 0 {
        btn.child(Spinner::new().xsmall().color(cx.theme().primary))
    } else {
        btn.icon(IconName::Bot)
    };

    let app_for_subagents = app_state.clone();
    btn.dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
        let header = if active_subagents > 0 {
            format!("{} · {} {}", tr(locale, "subagents.label"), format_commas(active_subagents), tr(locale, "subagents.running"))
        } else {
            format!("{} · {}", tr(locale, "subagents.label"), tr(locale, "subagents.idle"))
        };
        menu = menu.min_w(px(280.)).max_w(px(380.)).label(header);

        if let Some(status_text) = subagent_status_text.as_ref().filter(|s| !s.trim().is_empty()).cloned() {
            menu = menu.item(
                PopupMenuItem::element(move |_, cx| {
                    div().max_w(px(340.)).min_w_0().truncate().text_xs().text_color(cx.theme().muted_foreground).child(status_text.clone())
                })
                .disabled(true),
            );
        }

        if subagent_runs.is_empty() {
            menu = menu.item(PopupMenuItem::new(tr(locale, "subagents.noneRunning")).disabled(true));
        } else {
            for run in &subagent_runs {
                let mut details = Vec::new();
                if let Some(ref m) = run.model {
                    details.push(run.thinking.as_ref().map_or_else(|| m.clone(), |th| format!("{m} ({th})")));
                }
                if let Some(ref t) = run.current_tool { details.push(format!("tool: {t}")); }
                if let Some(tc) = run.tool_count { details.push(format!("{} tools", format_commas(tc))); }
                if let Some(turns) = run.turn_count { details.push(format!("{} turns", format_commas(turns))); }
                if details.is_empty() {
                    details.push(run.progress_text.clone().unwrap_or_else(|| run.state.clone()));
                }
                let kind_prefix = if run.is_background_task() { tr(locale, "subagents.backgroundTask") } else { run.kind.as_str() };
                let line = format!("{} [{kind_prefix}] {} — {}", subagent_state_glyph(&run.state), run.label, details.join(" · "));
                let (run_id, app_focus) = (run.id.clone(), app_for_subagents.clone());
                menu = menu.item(
                    truncated_menu_item(line, 316.)
                        .icon(if run.is_background_task() { IconName::SquareTerminal } else { IconName::ExternalLink })
                        .on_click(move |_, _, cx| app_focus.update(cx, |s, cx| s.focus_sub_run(run_id.clone(), cx))),
                );

                for child in &run.children {
                    let c_name = child.agent.as_deref().unwrap_or(&child.label);
                    let c_extra = child.current_tool.as_ref().map(|t| format!(" · tool: {t}"))
                        .or_else(|| child.progress_text.as_ref().map(|p| format!(" · {p}")))
                        .unwrap_or_else(|| format!(" · {}", child.state));
                    let c_line = format!("   {} {c_name}{c_extra}", subagent_state_glyph(&child.state));
                    if let Some(child_sid) = child.session_id.clone() {
                        let app_open = app_for_subagents.clone();
                        menu = menu.item(
                            truncated_menu_item(c_line, 316.)
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, cx| app_open.update(cx, |s, cx| s.select_session(child_sid.clone(), cx))),
                        );
                    } else {
                        menu = menu.item(truncated_menu_item(c_line, 340.).disabled(true));
                    }
                }
            }
        }

        let app_settings = app_for_subagents.clone();
        menu.separator().item(
            PopupMenuItem::new(tr(locale, "subagents.manageProfiles"))
                .icon(IconName::Settings)
                .on_click(move |_, _, cx| app_settings.update(cx, |s, cx| s.open_settings(cx))),
        )
    })
    .into_any_element()
}

fn render_conversation_header(
    focused_sub_run: Option<&SubagentRunInfo>,
    subagent_dropdown: AnyElement,
    is_temp_chat: bool,
    session_title: SharedString,
    app_state: &Entity<AppState>,
    locale: AppLocale,
    cx: &gpui_kit::App,
) -> AnyElement {
    let base = h_flex()
        .w_full().h(px(36.)).px_4().items_center().justify_between().gap_3()
        .border_b_1().border_color(cx.theme().border);

    if let Some(focused_run) = focused_sub_run {
        let app_back = app_state.clone();
        let prefix = if focused_run.is_background_task() { tr(locale, "subagents.backgroundTask") } else { tr(locale, "subagents.label") };
        let focused_title = format!("[{prefix}] {}", focused_run.label);
        let log_path_btn = focused_run.log_path.clone().map(|lp| {
            let app_open_log = app_state.clone();
            Button::new("focused-sub-open-log")
                .ghost().small().h(px(24.)).icon(IconName::ExternalLink)
                .tooltip(tr(locale, "panel.openFile"))
                .on_click(move |_, _, cx| app_open_log.update(cx, |s, cx| s.preview_file_in_sidebar(std::path::PathBuf::from(&lp), cx)))
        });
        base.child(
            h_flex().flex_shrink_0().items_center().gap_1p5()
                .child(
                    Button::new("conv-sub-back-btn")
                        .ghost().small().h(px(26.)).icon(IconName::ArrowLeft)
                        .label(tr(locale, "subagents.backToMain"))
                        .on_click(move |_, _, cx| app_back.update(cx, |s, cx| s.exit_focused_sub_run(cx))),
                )
                .child(subagent_dropdown),
        )
        .child(
            h_flex().flex_1().min_w_0().items_center().justify_center().gap_1p5()
                .children(focused_run.is_active().then(|| Spinner::new().xsmall().color(cx.theme().primary)))
                .child(div().truncate().text_xs().font_medium().text_color(cx.theme().foreground).child(focused_title)),
        )
        .child(h_flex().flex_shrink_0().items_center().children(log_path_btn))
        .into_any_element()
    } else {
        let full_title = session_title.clone();
        base.child(div().flex_shrink_0().child(subagent_dropdown))
            .child(
                div().flex_1().min_w_0().overflow_hidden().flex().items_center().justify_center().child(
                    h_flex().max_w_full().min_w_0().items_center().gap_1p5()
                        .children(is_temp_chat.then(|| {
                            div()
                                .id("conv-header-temp-clock")
                                .flex_shrink_0().cursor_default()
                                .tooltip(move |w, cx| Tooltip::new(tr(locale, "status.tempChatWorkspace")).build(w, cx))
                                .child(Icon::new(crate::icons::ClockIcon).xsmall().text_color(cx.theme().muted_foreground))
                        }))
                        .child(
                            div()
                                .id("conv-header-title")
                                .flex_1().min_w_0().max_w(px(580.)).truncate()
                                .text_xs().font_medium().text_color(cx.theme().muted_foreground)
                                .tooltip(move |w, cx| Tooltip::new(full_title.clone()).max_w(px(480.)).build(w, cx))
                                .child(session_title),
                        ),
                ),
            )
            .child(div().w(px(32.)).flex_shrink_0())
            .into_any_element()
    }
}

impl Render for ChatPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app_for_sync = self.app_state.clone();
        self.sync_scroller_with_messages(&app_for_sync, cx);

        let pending_req = self.app_state.read(cx).pending_ui_request.clone();
        match (pending_req, &self.questionnaire) {
            (Some(req), Some(existing)) if existing.read(cx).request_id() == req.request_id => {}
            (Some(req), _) => {
                let app = self.app_state.clone();
                self.questionnaire = Some(cx.new(|cx| QuestionnaireView::new(app, req, window, cx)));
            }
            (None, Some(_)) => self.questionnaire = None,
            (None, None) => {}
        }

        let (
            find_query, locale, messages_empty, has_selected_model, right_w, sidebar_w, chat_width,
            turns, is_temp_chat, session_title, subagent_runs, subagent_status_text,
            focused_sub_run, focused_sub_messages, focused_sub_log_lines, is_archived_session,
            active_sid,
        ) = {
            let s = self.app_state.read(cx);
            let locale = s.locale;
            let messages_empty = s.messages.is_empty();
            let is_temp_chat = s.is_active_temp_chat();
            let session_title = s
                .active_session_id
                .as_ref()
                .and_then(|sid| s.sessions.iter().find(|sess| &sess.id == sid))
                .map(|sess| sess.display_title())
                .unwrap_or_else(|| {
                    SharedString::from(if is_temp_chat {
                        tr(locale, "status.tempChatWorkspace")
                    } else if s.active_workspace_kind == WorkspaceKind::Chat {
                        tr(locale, "sidebar.newStandaloneChat")
                    } else {
                        tr(locale, "chat.newSession")
                    })
                });
            let turns = if self.cached_turns.is_empty() && !messages_empty {
                collect_turn_locations(&s.messages)
            } else {
                self.cached_turns.clone()
            };
            let is_archived = s.active_session_id.as_ref().is_some_and(|sid| {
                s.archived_session_ids.contains(sid) || s.sessions.iter().any(|sess| &sess.id == sid && sess.archived)
            });
            (
                s.find_query.clone(),
                locale,
                messages_empty,
                s.selected_model.is_some() || s.pending_preferred_model.is_some(),
                if s.right_panel_open { s.right_panel_width } else { px(0.) },
                if s.sidebar_collapsed { px(0.) } else { px(268.) },
                s.chat_content_width,
                turns,
                is_temp_chat,
                session_title,
                s.active_subagent_runs(),
                s.subagent_status_text.clone(),
                s.focused_sub_run(),
                s.focused_sub_messages.clone(),
                s.focused_sub_log_lines.clone(),
                is_archived,
                s.active_session_id.clone(),
            )
        };

        let has_gutter_space = (window.viewport_size().width - sidebar_w - right_w) >= px(chat_width + 88.);
        let navigator_gutter = self.render_navigator_gutter(&turns, has_gutter_space, locale, cx);

        let body_area = if messages_empty {
            let app_empty = self.app_state.clone();
            let mut header = EmptyHeader::new()
                .media(EmptyMedia::new().child(Icon::new(IconName::Bot)))
                .title(EmptyTitle::new().child(tr(locale, if has_selected_model { "chat.emptyTitle" } else { "chat.noModelTitle" })));
            if !has_selected_model {
                header = header.description(EmptyDescription::new().child(tr(locale, "chat.noModelDesc")));
            }
            let mut empty = Empty::new().header(header);
            if !has_selected_model {
                empty = empty.child(
                    Button::new("empty-open-model-settings")
                        .primary().small().h(px(32.)).icon(IconName::Settings)
                        .label(tr(locale, "chat.configureModel"))
                        .on_click(move |_, _, cx| app_empty.update(cx, |s, cx| s.open_model_settings(cx))),
                );
            }
            empty.into_any_element()
        } else {
            let (list_state, scrolled_up) = {
                let s = self.scroller.read(cx);
                (s.list_state.clone(), s.is_scrolled_up())
            };
            let item_count = list_state.item_count();
            let (panel_entity, app_state, q_for_list) = (cx.entity().clone(), self.app_state.clone(), find_query);
            let list_el = list(list_state.clone(), move |index, window, cx| {
                let Some(msg_clone) = app_state.read(cx).messages.get(index).cloned() else {
                    return div().into_any_element();
                };
                let q_str = q_for_list.to_string();
                let app = app_state.clone();
                let row = panel_entity.update(cx, |this, cx| {
                    render_message_row(&msg_clone, &mut this.row_cache, &q_str, &app, window, cx)
                });
                let (has_earlier, is_loading_earlier) = {
                    let s = app.read(cx);
                    (s.has_earlier_messages, s.is_loading_earlier)
                };
                let earlier_banner = (index == 0 && has_earlier).then(|| {
                    let app_load = app.clone();
                    div()
                        .id("chat-load-earlier-banner")
                        .w_full().pb_3().flex().justify_center()
                        .child(
                            Button::new("btn-load-earlier-top")
                                .ghost().small().h(px(28.))
                                .icon(IconName::RotateCw)
                                .loading(is_loading_earlier)
                                .label(tr(locale, "chat.loadEarlier"))
                                .disabled(is_loading_earlier)
                                .on_click(move |_, _, cx| app_load.update(cx, |s, cx| s.load_earlier_messages(cx))),
                        )
                });
                div()
                    .id(("chat-row", msg_clone.id))
                    .w_full().min_w_0()
                    .pt(if index == 0 { px(12.) } else { px(0.) })
                    .pb(if index + 1 == item_count { px(12.) } else { px(16.) })
                    .children(earlier_banner)
                    .child(row)
                    .into_any_element()
            })
            .size_full().min_h_0();

            let (scroller_for_bounce, scroller_for_jump) = (self.scroller.downgrade(), self.scroller.clone());
            div()
                .relative().flex_1().min_h_0().w_full().overflow_hidden()
                .child(
                    div()
                        .id("conversation-viewport")
                        .size_full().min_h_0()
                        .child(
                            ScrollBounce::new("conversation-bounce", &list_state, list_el)
                                .on_scroll(move |_, cx| {
                                    let _ = scroller_for_bounce.update(cx, |_, cx| cx.notify());
                                }),
                        )
                        .vertical_scrollbar(&list_state),
                )
                .children(scrolled_up.then(|| {
                    div()
                        .absolute().left_0().right_0().bottom(rems(0.75)).flex().justify_center()
                        .child(
                            Button::new("conv-jump-latest")
                                .secondary().icon(IconName::ArrowDown).tooltip(tr(locale, "chat.jumpLatest"))
                                .rounded_full().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                                .on_click(move |_, _, cx| scroller_for_jump.update(cx, |s, cx| s.scroll_to_end(cx))),
                        )
                }))
                .children(navigator_gutter)
                .into_any_element()
        };

        let subagent_dropdown = render_subagent_dropdown(subagent_runs, subagent_status_text, &self.app_state, locale, cx);
        let conversation_header = render_conversation_header(
            focused_sub_run.as_ref(),
            subagent_dropdown,
            is_temp_chat,
            session_title,
            &self.app_state,
            locale,
            cx,
        );
        let effective_body_area = match focused_sub_run.as_ref() {
            Some(run) => self.render_focused_sub_stream(run, &focused_sub_messages, &focused_sub_log_lines, locale, cx),
            None => body_area,
        };

        let bottom_composer_el = if focused_sub_run.is_some() {
            div().into_any_element()
        } else if is_archived_session {
            let app_unarch = self.app_state.clone();
            h_flex()
                .w_full().px_4().py_2p5().border_t_1().border_color(cx.theme().border)
                .bg(cx.theme().secondary.opacity(0.45)).items_center().justify_between().gap_3()
                .child(
                    h_flex().items_center().gap_2()
                        .child(Icon::new(crate::icons::ArchiveIcon).xsmall().text_color(cx.theme().muted_foreground))
                        .child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child(tr(locale, "sidebar.archived"))),
                )
                .children(active_sid.map(|sid| {
                    Button::new("unarchive-active-session")
                        .outline().small().h(px(28.)).label(tr(locale, "sidebar.unarchiveSession"))
                        .on_click(move |_, _, cx| app_unarch.update(cx, |s, cx| s.toggle_archive_session(sid.clone(), cx)))
                }))
                .into_any_element()
        } else {
            div().key_context("Composer").child(self.composer.clone()).into_any_element()
        };

        let q_overlay = self.questionnaire.as_ref().map(|view| {
            div().w_full().px_4().pb_2().child(div().w_full().max_w(px(chat_width)).mx_auto().child(view.clone()))
        });

        v_flex()
            .id("chat-panel-root")
            .relative().key_context("ChatPanel").track_focus(&self.focus_handle).size_full()
            .font_family(cx.theme().font_family.clone())
            .on_drop(cx.listener(|this, paths: &gpui_kit::ExternalPaths, _, cx| {
                this.app_state.update(cx, |s, cx| s.handle_dropped_paths(paths.paths(), cx));
            }))
            .on_action(cx.listener(|this, _: &StopAgent, _, cx| {
                this.app_state.update(cx, |s, cx| s.stop_running_agent(cx));
            }))
            .on_action(cx.listener(|this, _: &SendPrompt, window, cx| {
                this.composer.update(cx, |c, cx| c.submit(window, cx));
            }))
            .child(conversation_header)
            .child(render_branch_nav(&self.app_state, window, cx))
            .child(effective_body_area)
            .children(q_overlay)
            .child(bottom_composer_el)
            .child(self.palette.clone())
    }
}

#[derive(Clone)]
struct TurnLocation {
    msg_index: usize,
    question: String,
    answer: Option<String>,
}

fn first_nonempty_line(s: &str, max_chars: usize) -> String {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(max_chars)
        .collect()
}

fn collect_turn_locations(messages: &[ChatMessage]) -> Vec<TurnLocation> {
    let mut turns = Vec::new();
    for (idx, m) in messages.iter().enumerate() {
        if m.role != MessageRole::User {
            continue;
        }
        let preview = first_nonempty_line(&m.content, 80);
        let mut answer = None;
        for next_msg in &messages[idx + 1..] {
            if next_msg.role == MessageRole::User {
                break;
            }
            if next_msg.role == MessageRole::Assistant {
                let ans = first_nonempty_line(&next_msg.content, 120);
                if !ans.is_empty() {
                    answer = Some(ans);
                }
            }
        }
        turns.push(TurnLocation {
            msg_index: idx,
            question: if preview.is_empty() { format!("Turn {}", turns.len() + 1) } else { preview },
            answer,
        });
    }
    turns
}

const MAX_NAV_TICKS: usize = 8;

/// Sliding 8-tick window for ConversationNavigator:
/// - Shows at most 8 ticks
/// - When scrolling up to/past the top tick (or down to the 8th tick), shifts the window
///   so the active turn becomes the 8th (last) tick and earlier turns load above it.
#[allow(dead_code)]
fn compute_nav_window(total: usize, active_turn: usize, prev_start: usize) -> (usize, usize) {
    if total <= MAX_NAV_TICKS {
        return (0, total);
    }
    let max_start = total - MAX_NAV_TICKS;
    let start = if prev_start == usize::MAX { max_start } else { prev_start.min(max_start) };
    if (active_turn <= start && start > 0) || active_turn >= start + MAX_NAV_TICKS - 1 {
        let end = (active_turn + 1).max(MAX_NAV_TICKS).min(total);
        (end - MAX_NAV_TICKS, end)
    } else {
        (start, start + MAX_NAV_TICKS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_window_caps_at_eight_and_loads_earlier_on_scroll() {
        assert_eq!(compute_nav_window(5, 4, 0), (0, 5));
        assert_eq!(compute_nav_window(20, 19, usize::MAX), (12, 20));
        assert_eq!(compute_nav_window(20, 15, 12), (12, 20));
        assert_eq!(compute_nav_window(20, 12, 12), (5, 13));
    }

    #[test]
    fn list_state_tail_follow_and_prepend_anchor_preserve_position() {
        let state = ListState::new(10, ListAlignment::Top, LIST_OVERDRAW);
        state.set_follow_mode(FollowMode::Tail);
        assert!(state.is_following_tail());

        // Single-row remeasure preserves tail-following instead of stopping or resetting anchor.
        state.remeasure_items(9..10);
        assert!(state.is_following_tail());

        // Prepending earlier items shifts a manually scrolled anchor forward cleanly.
        state.set_follow_mode(FollowMode::Normal);
        state.scroll_to(ListOffset { item_ix: 3, offset_in_item: px(12.) });
        state.splice(0..0, 5);
        assert_eq!(state.item_count(), 15);
        assert_eq!(state.logical_scroll_top().item_ix, 8);
    }
}
