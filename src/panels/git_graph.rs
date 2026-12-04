//! Native Git Graph panel (`src/panels/git_graph.rs`).

use std::path::Path;

use chrono::{Local, TimeZone};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, ElementId, Entity, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, PathBuilder, Pixels,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, hsla,
    point, px,
};

use crate::app_state::AppState;
use crate::i18n::{AppLocale, format_commas, tr};

pub fn lane_color(idx: usize) -> Hsla {
    const COLORS: [(f32, f32, f32); 8] = [
        (217.0, 0.91, 0.60), (160.0, 0.84, 0.39), (38.0, 0.92, 0.50), (262.0, 0.83, 0.58),
        (330.0, 0.81, 0.60), (189.0, 0.94, 0.43), (25.0, 0.95, 0.53), (84.0, 0.81, 0.44),
    ];
    let (h, s, l) = COLORS[idx % COLORS.len()];
    hsla(h / 360.0, s, l, 1.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRefBadge {
    pub name: String,
    pub is_head: bool,
    pub is_tag: bool,
    pub is_remote: bool,
}

#[derive(Debug, Clone)]
pub struct RawGitCommit {
    pub hash: String,
    pub short_hash: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    pub timestamp: i64,
    pub subject: String,
    pub body: String,
    pub refs: Vec<GitRefBadge>,
}

#[derive(Debug, Clone)]
pub struct GitCommitRow {
    pub hash: String,
    pub short_hash: String,
    pub author_name: String,
    pub author_email: String,
    pub date_str: String,
    pub subject: String,
    pub body: String,
    pub refs: Vec<GitRefBadge>,
    pub col: usize,
    pub color_idx: usize,
    pub max_lanes: usize,
    pub incoming_connections: Vec<(usize, usize, usize)>,
    pub passing_lanes: Vec<(usize, usize)>,
    pub outgoing_connections: Vec<(usize, usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct GitFileChange {
    pub path: String,
    pub added: usize,
    pub deleted: usize,
}

fn run_git(cwd: &Path, args: &[&str], err_prefix: &str) -> Result<std::process::Output, String> {
    crate::client::hidden_command("git").current_dir(cwd).args(args).output().map_err(|e| format!("{err_prefix}: {e}"))
}

fn run_git_action(cwd: &Path, args: &[&str], err_prefix: &str, ok_msg: Option<String>) -> Result<String, String> {
    let out = run_git(cwd, args, err_prefix)?;
    if out.status.success() {
        Ok(ok_msg.unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).to_string()))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

pub fn parse_git_decorations(decorations: &str) -> Vec<GitRefBadge> {
    let trimmed = decorations.trim();
    if trimmed.is_empty() { return Vec::new(); }
    let inner = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(trimmed);
    inner.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| {
        if let Some(target) = p.strip_prefix("HEAD -> ") {
            GitRefBadge { name: target.trim().to_string(), is_head: true, is_tag: false, is_remote: false }
        } else if p == "HEAD" {
            GitRefBadge { name: "HEAD".to_string(), is_head: true, is_tag: false, is_remote: false }
        } else if let Some(tag_name) = p.strip_prefix("tag: ") {
            GitRefBadge { name: tag_name.trim().to_string(), is_head: false, is_tag: true, is_remote: false }
        } else {
            GitRefBadge { name: p.to_string(), is_head: false, is_tag: false, is_remote: p.contains('/') && !p.starts_with("refs/") }
        }
    }).collect()
}

pub fn parse_raw_git_log(log_output: &str) -> Vec<RawGitCommit> {
    log_output.split('\x1f').map(str::trim).filter(|r| !r.is_empty()).filter_map(|record| {
        let f: Vec<&str> = record.split('\0').collect();
        (f.len() >= 7).then(|| RawGitCommit {
            hash: f[0].trim().to_string(),
            short_hash: f[1].trim().to_string(),
            parents: f[2].split_whitespace().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            author_name: f[3].trim().to_string(),
            author_email: f[4].trim().to_string(),
            timestamp: f[5].trim().parse::<i64>().unwrap_or(0),
            subject: f[6].trim().to_string(),
            refs: parse_git_decorations(f.get(7).copied().unwrap_or("")),
            body: f.get(8).copied().unwrap_or("").trim().to_string(),
        })
    }).collect()
}

fn alloc_lane(active_lanes: &mut Vec<Option<(String, usize)>>, hash: String, color: usize) -> usize {
    if let Some(pos) = active_lanes.iter().position(|l| l.is_none()) {
        active_lanes[pos] = Some((hash, color));
        pos
    } else {
        active_lanes.push(Some((hash, color)));
        active_lanes.len() - 1
    }
}

pub fn compute_git_graph_dag(raw_commits: Vec<RawGitCommit>) -> Vec<GitCommitRow> {
    let mut active_lanes: Vec<Option<(String, usize)>> = Vec::new();
    let mut next_color_idx: usize = 0;
    let mut rows = Vec::with_capacity(raw_commits.len());

    for raw in raw_commits {
        let matching: Vec<(usize, usize)> = active_lanes.iter().enumerate()
            .filter_map(|(i, l)| l.as_ref().filter(|(h, _)| h == &raw.hash).map(|(_, c)| (i, *c))).collect();
        let mut incoming_connections = Vec::new();
        let (col, color_idx) = if let Some(&(first_col, first_color)) = matching.first() {
            incoming_connections.push((first_col, first_col, first_color));
            for &(dup_col, dup_color) in &matching[1..] {
                incoming_connections.push((dup_col, first_col, dup_color));
                active_lanes[dup_col] = None;
            }
            (first_col, first_color)
        } else {
            let c_idx = next_color_idx % 8;
            next_color_idx += 1;
            (alloc_lane(&mut active_lanes, raw.hash.clone(), c_idx), c_idx)
        };

        let passing_lanes: Vec<(usize, usize)> = active_lanes.iter().enumerate()
            .filter_map(|(i, l)| (i != col).then(|| l.as_ref().map(|(_, c)| (i, *c))).flatten()).collect();
        let mut outgoing_connections = Vec::new();
        active_lanes[col] = None;

        if let Some((p0, rest)) = raw.parents.split_first() {
            if let Some(existing_col) = active_lanes.iter().position(|l| l.as_ref().is_some_and(|(h, _)| h == p0)) {
                outgoing_connections.push((col, existing_col, color_idx));
            } else {
                active_lanes[col] = Some((p0.clone(), color_idx));
                outgoing_connections.push((col, col, color_idx));
            }
            for p in rest {
                if let Some(existing_col) = active_lanes.iter().position(|l| l.as_ref().is_some_and(|(h, _)| h == p)) {
                    let existing_color = active_lanes[existing_col].as_ref().map_or(color_idx, |(_, c)| *c);
                    outgoing_connections.push((col, existing_col, existing_color));
                } else {
                    let branch_color = next_color_idx % 8;
                    next_color_idx += 1;
                    let p_col = alloc_lane(&mut active_lanes, p.clone(), branch_color);
                    outgoing_connections.push((col, p_col, branch_color));
                }
            }
        }

        while active_lanes.last().is_some_and(|l| l.is_none()) { active_lanes.pop(); }
        let date_str = Local.timestamp_opt(raw.timestamp, 0).single()
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "Unknown date".to_string());
        let max_lanes = (col + 1).max(active_lanes.len()).max(1);

        rows.push(GitCommitRow {
            hash: raw.hash, short_hash: raw.short_hash, author_name: raw.author_name,
            author_email: raw.author_email, date_str, subject: raw.subject, body: raw.body,
            refs: raw.refs, col, color_idx, max_lanes, incoming_connections, passing_lanes, outgoing_connections,
        });
    }
    rows
}

pub fn load_git_graph_commits(cwd: &Path, branch_filter: Option<&str>, max_count: usize) -> Result<Vec<GitCommitRow>, String> {
    let target = branch_filter.filter(|b| *b != "all" && !b.is_empty()).unwrap_or("--all");
    let limit = format!("-n{}", max_count.clamp(10, 1000));
    let out = run_git(
        cwd,
        &["log", target, "--date-order", &limit, "--format=%H%x00%h%x00%P%x00%an%x00%ae%x00%at%x00%s%x00%d%x00%b%x1f"],
        "Failed to run git log",
    )?;
    if !out.status.success() {
        return Err(format!("git log error: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(compute_git_graph_dag(parse_raw_git_log(&String::from_utf8_lossy(&out.stdout))))
}

pub fn load_commit_files(cwd: &Path, hash: &str) -> Vec<GitFileChange> {
    let Ok(out) = run_git(cwd, &["show", "--numstat", "--format=", hash], "git show") else { return Vec::new() };
    if !out.status.success() { return Vec::new(); }
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|line| {
        let p: Vec<&str> = line.split('\t').collect();
        (p.len() >= 3).then(|| GitFileChange {
            path: p[2].trim().to_string(),
            added: p[0].trim().parse().unwrap_or(0),
            deleted: p[1].trim().parse().unwrap_or(0),
        })
    }).collect()
}

pub fn load_commit_file_diff(cwd: &Path, hash: &str, file_path: &str) -> String {
    match run_git(cwd, &["show", "--format=", hash, "--", file_path], "Failed to load diff") {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
        Ok(o) => String::from_utf8_lossy(&o.stderr).to_string(),
        Err(e) => e,
    }
}

pub fn git_checkout_target(cwd: &Path, target: &str) -> Result<String, String> {
    run_git_action(cwd, &["checkout", target], "Failed to checkout", None)
}

pub fn git_create_branch(cwd: &Path, branch_name: &str, target_hash: &str) -> Result<String, String> {
    run_git_action(cwd, &["branch", branch_name, target_hash], "Failed to create branch", Some(format!("Created branch {branch_name}")))
}

pub fn git_create_tag(cwd: &Path, tag_name: &str, target_hash: &str) -> Result<String, String> {
    run_git_action(cwd, &["tag", tag_name, target_hash], "Failed to create tag", Some(format!("Created tag {tag_name}")))
}

pub fn git_fetch_all(cwd: &Path) -> Result<String, String> {
    run_git_action(cwd, &["fetch", "--all", "--prune"], "Failed to fetch", None)
}

pub struct CommitFilePreview {
    pub commit_hash: String,
    pub file_path: String,
    pub patch: String,
    pub diff_state: Option<Entity<DiffState>>,
    pub diff_mode: DiffMode,
}

pub struct GitGraphView {
    focus_handle: FocusHandle,
    app_state: Entity<AppState>,
    commits: Vec<GitCommitRow>,
    branches: Vec<String>,
    selected_branch: String,
    search_input: Entity<InputState>,
    search_query: String,
    selected_commit: Option<GitCommitRow>,
    commit_files: Vec<GitFileChange>,
    file_preview: Option<CommitFilePreview>,
    is_loading: bool,
    is_fetching: bool,
    new_branch_input: Entity<InputState>,
    new_tag_input: Entity<InputState>,
    dialog_mode: Option<GitGraphDialog>,
    last_loaded_cwd: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitGraphDialog {
    CreateBranch(String),
    CreateTag(String),
}

impl Focusable for GitGraphView {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle { self.focus_handle.clone() }
}

fn ref_badge_tag(r: &GitRefBadge) -> Tag {
    if r.is_head { Tag::primary().small().child(format!("HEAD: {}", r.name)) }
    else if r.is_tag { Tag::warning().small().child(format!("tag: {}", r.name)) }
    else if r.is_remote { Tag::secondary().small().child(r.name.clone()) }
    else { Tag::success().small().child(r.name.clone()) }
}

fn paint_curve(window: &mut Window, x1: Pixels, y1: Pixels, x2: Pixels, y2: Pixels, color: Hsla) {
    let mut pb = PathBuilder::stroke(px(2.0));
    pb.move_to(point(x1, y1));
    if x1 == x2 { pb.line_to(point(x2, y2)); }
    else { pb.cubic_bezier_to(point(x2, y2), point(x1, y1 + px(8.0)), point(x2, y2 - px(8.0))); }
    if let Ok(path) = pb.build() { window.paint_path(path, color); }
}

fn copy_with_toast(text: String, locale: AppLocale, window: &mut Window, cx: &mut gpui_kit::App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    window.push_notification(Notification::success(tr(locale, "common.copied")), cx);
}

impl GitGraphView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter commits (hash, author, message)..."));
        let new_branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name"));
        let new_tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("Tag name (e.g. v1.0.0)"));

        let search_sync = search_input.clone();
        cx.subscribe(&search_input, move |this, _, ev: &gpui_kit::component::input::InputEvent, cx| {
            if matches!(ev, gpui_kit::component::input::InputEvent::Change) {
                this.search_query = search_sync.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        }).detach();

        let app_obs = app_state.clone();
        cx.observe(&app_state, move |this, _, cx| {
            let (cur_cwd, has_git, is_visible) = {
                let s = app_obs.read(cx);
                (s.active_cwd.clone(), s.active_branch.is_some(), s.right_panel_open && s.right_panel_tab == crate::app_state::RightPanelTab::GitGraph)
            };
            if this.last_loaded_cwd.as_ref() != Some(&cur_cwd) {
                this.clear_selection();
                if is_visible {
                    this.last_loaded_cwd = Some(cur_cwd);
                    this.reload_graph(cx);
                } else {
                    this.last_loaded_cwd = None;
                    this.commits.clear();
                    this.branches.clear();
                }
            } else if !has_git && !this.commits.is_empty() {
                this.commits.clear();
                this.branches.clear();
                this.clear_selection();
                cx.notify();
            }
        }).detach();

        Self {
            focus_handle: cx.focus_handle(), app_state, commits: Vec::new(), branches: Vec::new(),
            selected_branch: "all".to_string(), search_input, search_query: String::new(),
            selected_commit: None, commit_files: Vec::new(), file_preview: None,
            is_loading: false, is_fetching: false, new_branch_input, new_tag_input,
            dialog_mode: None, last_loaded_cwd: None,
        }
    }

    fn clear_selection(&mut self) {
        self.selected_commit = None;
        self.commit_files.clear();
        self.file_preview = None;
    }

    fn notify_git_result(&mut self, res: Result<String, String>, window: &mut Window, cx: &mut Context<Self>) {
        match res {
            Ok(msg) => { window.push_notification(Notification::success(msg), cx); self.reload_graph(cx); }
            Err(e) => window.push_notification(Notification::error(e), cx),
        }
        cx.notify();
    }

    pub fn reload_graph(&mut self, cx: &mut Context<Self>) {
        let (cwd, is_git) = { let s = self.app_state.read(cx); (s.active_cwd.clone(), s.active_branch.is_some()) };
        if !is_git {
            self.commits.clear(); self.branches.clear(); self.clear_selection();
            self.is_loading = false; cx.notify(); return;
        }
        self.last_loaded_cwd = Some(cwd.clone());
        let branch_filter = (self.selected_branch != "all").then(|| self.selected_branch.clone());
        self.is_loading = true;
        cx.spawn(async move |this, cx| {
            let (branches, res) = smol::unblock(move || {
                (crate::workspace::status_bar::get_local_git_branches(&cwd), load_git_graph_commits(&cwd, branch_filter.as_deref(), 300))
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.is_loading = false;
                this.branches = branches;
                if let Ok(list) = res {
                    this.commits = list;
                    if let Some(ref sel) = this.selected_commit.clone() { this.select_commit(&sel.hash, cx); }
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn toggle_commit(&mut self, hash: &str, cx: &mut Context<Self>) {
        if self.selected_commit.as_ref().is_some_and(|sc| sc.hash == hash) {
            self.clear_selection(); cx.notify(); return;
        }
        self.select_commit(hash, cx);
    }

    pub fn open_file_preview(&mut self, hash: &str, file_path: &str, cx: &mut Context<Self>) {
        let cwd = self.app_state.read(cx).active_cwd.clone();
        let patch = load_commit_file_diff(&cwd, hash, file_path);
        let diff_state = DiffFile::parse(&patch).ok().map(|files| {
            cx.new(|cx| { let mut state = DiffState::new(files, cx); state.set_mode(DiffMode::Unified, cx); state })
        });
        self.file_preview = Some(CommitFilePreview {
            commit_hash: hash.to_string(), file_path: file_path.to_string(), patch, diff_state, diff_mode: DiffMode::Unified,
        });
        cx.notify();
    }

    pub fn select_commit(&mut self, hash: &str, cx: &mut Context<Self>) {
        let Some(c) = self.commits.iter().find(|c| c.hash == hash).cloned() else {
            self.selected_commit = None; self.commit_files.clear(); return;
        };
        self.selected_commit = Some(c);
        let (cwd, hash_s) = (self.app_state.read(cx).active_cwd.clone(), hash.to_string());
        cx.spawn(async move |this, cx| {
            let files = load_commit_files(&cwd, &hash_s);
            let _ = this.update(cx, |this, cx| { this.commit_files = files; cx.notify(); });
        }).detach();
        cx.notify();
    }

    pub fn fetch_all(&mut self, cx: &mut Context<Self>) {
        let cwd = self.app_state.read(cx).active_cwd.clone();
        self.is_fetching = true;
        cx.spawn(async move |this, cx| {
            let _ = git_fetch_all(&cwd);
            let _ = this.update(cx, |this, cx| { this.is_fetching = false; this.reload_graph(cx); cx.notify(); });
        }).detach();
        cx.notify();
    }

    pub fn checkout_ref(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (cwd, locale) = { let s = self.app_state.read(cx); (s.active_cwd.clone(), s.locale) };
        let res = git_checkout_target(&cwd, target).map(|_| format!("{}: {target}", tr(locale, "git.checkedOut")));
        self.notify_git_result(res, window, cx);
    }

    pub fn submit_create_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(GitGraphDialog::CreateBranch(hash)) = self.dialog_mode.take() else { return };
        let name = self.new_branch_input.read(cx).value().trim().to_string();
        if name.is_empty() { return; }
        let cwd = self.app_state.read(cx).active_cwd.clone();
        self.notify_git_result(git_create_branch(&cwd, &name, &hash), window, cx);
    }

    pub fn submit_create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(GitGraphDialog::CreateTag(hash)) = self.dialog_mode.take() else { return };
        let name = self.new_tag_input.read(cx).value().trim().to_string();
        if name.is_empty() { return; }
        let cwd = self.app_state.read(cx).active_cwd.clone();
        self.notify_git_result(git_create_tag(&cwd, &name, &hash), window, cx);
    }

    fn render_toolbar(&self, locale: AppLocale, commit_count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let branch_label = if self.selected_branch == "all" { tr(locale, "git.allBranches").to_string() } else { self.selected_branch.clone() };
        let (entity_branch, cur_branch, branches) = (cx.entity().clone(), self.selected_branch.clone(), self.branches.clone());
        let branch_dropdown = Button::new("git-graph-branch-btn").outline().small().h(px(28.))
            .icon(Icon::new(crate::icons::GitBranchIcon)).dropdown_caret(true).label(branch_label)
            .dropdown_menu(move |mut menu, _, _| {
                let e_all = entity_branch.clone();
                menu = menu.item(PopupMenuItem::new(tr(locale, "git.allBranches")).checked(cur_branch == "all").on_click(move |_, _, cx| {
                    e_all.update(cx, |this, cx| { this.selected_branch = "all".to_string(); this.reload_graph(cx); });
                }));
                for b in &branches {
                    let (e_b, b_name) = (entity_branch.clone(), b.clone());
                    menu = menu.item(PopupMenuItem::new(b.clone()).checked(cur_branch == *b).on_click(move |_, _, cx| {
                        e_b.update(cx, |this, cx| { this.selected_branch = b_name.clone(); this.reload_graph(cx); });
                    }));
                }
                menu
            });

        h_flex().w_full().px_3().py_2().gap_2().items_center().justify_between()
            .border_b_1().border_color(cx.theme().border).bg(cx.theme().background)
            .child(h_flex().gap_2().items_center().child(branch_dropdown)
                .child(div().w(px(220.)).child(Input::new(&self.search_input).small().h(px(28.)))))
            .child(
                h_flex().gap_2().items_center()
                    .child(Tag::secondary().small().child(format!("{} {}", format_commas(commit_count), tr(locale, "git.commits"))))
                    .child(
                        Button::new("git-graph-fetch-btn").outline().small().h(px(28.))
                            .icon(if self.is_fetching { IconName::LoaderCircle } else { IconName::ArrowDown })
                            .disabled(self.is_fetching).label(tr(locale, "git.fetch")).tooltip(tr(locale, "git.fetchTooltip"))
                            .on_click(cx.listener(|this, _, _, cx| this.fetch_all(cx))),
                    )
                    .child(
                        Button::new("git-graph-refresh-btn").outline().small().h(px(28.))
                            .icon(if self.is_loading { IconName::LoaderCircle } else { IconName::RotateCw })
                            .disabled(self.is_loading).tooltip(tr(locale, "git.refresh"))
                            .on_click(cx.listener(|this, _, _, cx| this.reload_graph(cx))),
                    ),
            )
    }

    fn render_commit_row(&self, commit: &GitCommitRow, graph_col_w: Pixels, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_selected = self.selected_commit.as_ref().is_some_and(|sc| sc.hash == commit.hash);
        let (incoming, passing, outgoing) = (commit.incoming_connections.clone(), commit.passing_lanes.clone(), commit.outgoing_connections.clone());
        let graph_canvas = canvas(|_, _, _| (), move |bounds, _, window, _| {
            let (top, bottom, mid_y, left) = (bounds.top(), bounds.bottom(), bounds.top() + px(16.0), bounds.left());
            let lane_x = |col: usize| left + px(col as f32 * 16.0 + 8.0);
            for &(c, ci) in &passing { paint_curve(window, lane_x(c), top, lane_x(c), bottom, lane_color(ci).opacity(0.85)); }
            for &(f, t, ci) in &incoming { paint_curve(window, lane_x(f), top, lane_x(t), mid_y, lane_color(ci)); }
            for &(f, t, ci) in &outgoing { paint_curve(window, lane_x(f), mid_y, lane_x(t), bottom, lane_color(ci)); }
        }).size_full();

        let is_head = commit.refs.iter().any(|r| r.is_head);
        let graph_box = div().relative().h(px(32.)).w(graph_col_w).flex_shrink_0().overflow_hidden()
            .child(graph_canvas)
            .child(
                div().absolute().left(px(commit.col as f32 * 16.0 + 3.0)).top(px(11.0)).w(px(10.0)).h(px(10.0))
                    .rounded_full().border_2().border_color(if is_head { cx.theme().primary } else { cx.theme().background })
                    .bg(lane_color(commit.color_idx)),
            );

        let mut refs_stack = h_flex().gap_1().items_center().flex_shrink_0();
        for r in commit.refs.iter().take(2) { refs_stack = refs_stack.child(div().flex_shrink_0().child(ref_badge_tag(r))); }
        if commit.refs.len() > 2 {
            refs_stack = refs_stack.child(div().flex_shrink_0().child(Tag::secondary().small().child(format!("+{}", commit.refs.len() - 2))));
        }

        let (hash_c, hash_copy) = (commit.hash.clone(), commit.hash.clone());
        let row_id: ElementId = SharedString::from(format!("git-row-{}", commit.hash)).into();
        let btn_hash_id: ElementId = SharedString::from(format!("git-btn-{}", commit.hash)).into();

        h_flex()
            .id(row_id).w_full().h(px(32.)).flex_shrink_0().px_2().gap_2().items_center().justify_between()
            .overflow_hidden().cursor_pointer()
            .bg(if is_selected { cx.theme().selection.opacity(0.35) } else { cx.theme().transparent })
            .hover(|s| s.bg(cx.theme().secondary.opacity(0.5)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_commit(&hash_c, cx)))
            .child(
                h_flex().flex_1().min_w_0().gap_2().items_center().overflow_hidden()
                    .child(graph_box)
                    .children((!commit.refs.is_empty()).then(|| refs_stack))
                    .child(
                        div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_xs()
                            .text_color(if is_selected { cx.theme().foreground } else { cx.theme().foreground.opacity(0.9) })
                            .child(SharedString::from(commit.subject.clone())),
                    ),
            )
            .child(
                h_flex().gap_2().items_center().flex_shrink_0()
                    .child(div().max_w(px(72.)).overflow_hidden().whitespace_nowrap().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(commit.author_name.clone())))
                    .child(
                        Button::new(btn_hash_id).ghost().xsmall().label(commit.short_hash.clone()).tooltip(tr(locale, "git.copyHash"))
                            .on_click(move |_, window, cx| { cx.stop_propagation(); copy_with_toast(hash_copy.clone(), locale, window, cx); }),
                    ),
            )
    }

    fn render_commit_modal(&self, commit: &GitCommitRow, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let (h_co, h_br, h_tag, h_copy) = (commit.hash.clone(), commit.hash.clone(), commit.hash.clone(), commit.hash.clone());
        let modal_refs = h_flex().gap_1().flex_wrap().items_center().children(commit.refs.iter().map(ref_badge_tag));

        let actions_bar = h_flex().gap_2().items_center().flex_wrap()
            .child(Button::new("btn-co-commit").outline().small().icon(IconName::Check).label(tr(locale, "git.checkout"))
                .on_click(cx.listener(move |this, _, window, cx| this.checkout_ref(&h_co, window, cx))))
            .child(Button::new("btn-new-branch").outline().small().icon(Icon::new(crate::icons::GitBranchIcon)).label(tr(locale, "git.createBranch"))
                .on_click(cx.listener(move |this, _, _, cx| { this.dialog_mode = Some(GitGraphDialog::CreateBranch(h_br.clone())); cx.notify(); })))
            .child(Button::new("btn-new-tag").outline().small().icon(IconName::Info).label(tr(locale, "git.createTag"))
                .on_click(cx.listener(move |this, _, _, cx| { this.dialog_mode = Some(GitGraphDialog::CreateTag(h_tag.clone())); cx.notify(); })))
            .child(Button::new("btn-copy-commit-sha-modal").outline().small().icon(IconName::Copy).label(tr(locale, "chat.copy"))
                .on_click(move |_, window, cx| copy_with_toast(h_copy.clone(), locale, window, cx)));

        let files_list = v_flex().w_full().gap_1().children(self.commit_files.iter().enumerate().map(|(f_ix, f)| {
            let (p_clone, h_for_preview) = (f.path.clone(), commit.hash.clone());
            let f_row_id: ElementId = SharedString::from(format!("git-file-{f_ix}-{}", f.path)).into();
            h_flex().id(f_row_id).w_full().h(px(30.)).flex_shrink_0().px_2p5().rounded_md().justify_between().items_center()
                .hover(|s| s.bg(cx.theme().secondary)).cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.open_file_preview(&h_for_preview, &p_clone, cx)))
                .child(
                    h_flex().flex_1().min_w_0().gap_2().items_center()
                        .child(Icon::new(IconName::FileText).xsmall().text_color(cx.theme().muted_foreground))
                        .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_xs().child(SharedString::from(f.path.clone()))),
                )
                .child(
                    h_flex().gap_1p5().flex_shrink_0()
                        .child(div().text_xs().text_color(cx.theme().success).child(format!("+{}", f.added)))
                        .child(div().text_xs().text_color(cx.theme().danger).child(format!("-{}", f.deleted))),
                )
        }));

        let modal_card = v_flex()
            .id("commit-details-modal").w_full().max_w(px(660.)).max_h_full().rounded_xl()
            .border_1().border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg().p_4().gap_3()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex().justify_between().items_center().gap_2()
                    .child(
                        h_flex().flex_1().min_w_0().gap_2().items_center()
                            .child(Icon::new(crate::icons::GitBranchIcon).small().text_color(cx.theme().primary))
                            .child(div().text_sm().font_semibold().flex_shrink_0().child(SharedString::from(commit.short_hash.clone())))
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_xs().text_color(cx.theme().muted_foreground)
                                .font_family(cx.theme().font_family.clone()).child(SharedString::from(commit.hash.clone()))),
                    )
                    .child(Button::new("btn-close-commit-modal").ghost().small().icon(IconName::Close)
                        .on_click(cx.listener(|this, _, _, cx| { this.clear_selection(); cx.notify(); }))),
            )
            .children((!commit.refs.is_empty()).then(|| modal_refs))
            .child(
                v_flex().gap_1()
                    .child(div().text_sm().font_semibold().text_color(cx.theme().foreground).child(SharedString::from(commit.subject.clone())))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{} <{}> · {}", commit.author_name, commit.author_email, commit.date_str))),
            )
            .children((!commit.body.is_empty()).then(|| {
                div().id("commit-body-scroll").w_full().max_h(px(120.)).overflow_y_scroll().p_2p5().rounded_md()
                    .bg(cx.theme().secondary.opacity(0.45)).text_xs().text_color(cx.theme().foreground)
                    .child(SharedString::from(commit.body.clone()))
            }))
            .child(actions_bar)
            .child(
                v_flex().gap_1p5().w_full()
                    .child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(format!("{} ({})", tr(locale, "git.changedFiles"), self.commit_files.len())))
                    .child(div().id("git-commit-files-scroll").w_full().h(px(200.)).flex_shrink_0().rounded_lg()
                        .border_1().border_color(cx.theme().border).bg(cx.theme().background.opacity(0.6)).p_1p5().overflow_y_scroll().child(files_list)),
            );

        div().id("commit-modal-backdrop").occlude().absolute().inset_0().flex().items_center().justify_center().p_5()
            .bg(cx.theme().background.opacity(0.75))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.clear_selection(); cx.notify(); }))
            .child(modal_card)
    }

    fn render_file_preview_modal(&self, preview: &CommitFilePreview, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let patch_for_copy = preview.patch.clone();
        let short_sha: String = preview.commit_hash.chars().take(8).collect();
        let diff_mode = preview.diff_mode;

        let diff_body = if let Some(ref ds) = preview.diff_state {
            div().flex_1().min_h_0().w_full()
                .child(Diff::new(ds).header_visible(false).line_number(true).size_full()).into_any_element()
        } else {
            div().id("git-raw-patch-scroll").flex_1().min_h_0().w_full().overflow_y_scroll().p_3().text_xs()
                .font_family(cx.theme().font_family.clone()).child(SharedString::from(preview.patch.clone())).into_any_element()
        };

        let preview_card = v_flex()
            .id("git-file-preview-modal").size_full().max_w(px(900.)).max_h(px(680.)).rounded_xl()
            .border_1().border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg().overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                h_flex().w_full().px_4().py_2p5().justify_between().items_center().gap_2().border_b_1().border_color(cx.theme().border)
                    .child(
                        h_flex().flex_1().min_w_0().gap_2().items_center()
                            .child(Icon::new(IconName::FileText).small().text_color(cx.theme().primary))
                            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_sm().font_semibold().child(SharedString::from(preview.file_path.clone())))
                            .child(Tag::secondary().small().child(short_sha)),
                    )
                    .child(
                        h_flex().gap_2().items_center().flex_shrink_0()
                            .children(preview.diff_state.is_some().then(|| {
                                Button::new("btn-preview-diff-mode").outline().small()
                                    .label(tr(locale, if diff_mode == DiffMode::Unified { "chat.splitView" } else { "chat.unifiedView" }))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ref mut pv) = this.file_preview {
                                            let next = if pv.diff_mode == DiffMode::Unified { DiffMode::Split } else { DiffMode::Unified };
                                            pv.diff_mode = next;
                                            if let Some(ref ds) = pv.diff_state { ds.update(cx, |d, cx| d.set_mode(next, cx)); }
                                        }
                                        cx.notify();
                                    }))
                            }))
                            .child(Button::new("btn-copy-file-patch").outline().small().icon(IconName::Copy).label(tr(locale, "chat.copy"))
                                .on_click(move |_, window, cx| copy_with_toast(patch_for_copy.clone(), locale, window, cx)))
                            .child(Button::new("btn-close-file-preview").ghost().small().icon(IconName::Close)
                                .on_click(cx.listener(|this, _, _, cx| { this.file_preview = None; cx.notify(); }))),
                    ),
            )
            .child(diff_body);

        div().id("git-file-preview-backdrop").occlude().absolute().inset_0().flex().items_center().justify_center().p_6()
            .bg(cx.theme().background.opacity(0.8))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.file_preview = None; cx.notify(); }))
            .child(preview_card)
    }

    fn render_input_dialog(&self, dialog: &GitGraphDialog, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let (is_branch, hash) = match dialog {
            GitGraphDialog::CreateBranch(h) => (true, h),
            GitGraphDialog::CreateTag(h) => (false, h),
        };
        let (title, subtitle, input, cancel_id, confirm_id) = if is_branch {
            (tr(locale, "git.createBranch"), format!("Create new branch from {hash}"), &self.new_branch_input, "btn-cancel-create-branch", "btn-confirm-create-branch")
        } else {
            (tr(locale, "git.createTag"), format!("Create new tag on {hash}"), &self.new_tag_input, "btn-cancel-create-tag", "btn-confirm-create-tag")
        };

        div().absolute().inset_0().flex().items_center().justify_center().bg(cx.theme().background.opacity(0.75))
            .child(
                v_flex().w(px(360.)).p_4().gap_3().rounded_xl().border_1().border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg()
                    .child(div().text_sm().font_semibold().child(title))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(subtitle))
                    .child(Input::new(input).h(px(32.)))
                    .child(
                        h_flex().justify_end().gap_2()
                            .child(Button::new(cancel_id).outline().small().label(tr(locale, "common.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| { this.dialog_mode = None; cx.notify(); })))
                            .child(Button::new(confirm_id).primary().small().label(tr(locale, "common.create"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if is_branch { this.submit_create_branch(window, cx); } else { this.submit_create_tag(window, cx); }
                                }))),
                    ),
            )
    }
}

impl Render for GitGraphView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (locale, is_git, cur_cwd) = {
            let s = self.app_state.read(cx);
            (s.locale, s.active_branch.is_some(), s.active_cwd.clone())
        };
        if is_git && !self.is_loading && self.last_loaded_cwd.as_ref() != Some(&cur_cwd) { self.reload_graph(cx); }
        if !is_git {
            return div().size_full().flex().items_center().justify_center().p_6().child(
                Empty::new().header(
                    EmptyHeader::new()
                        .media(EmptyMedia::new().child(Icon::new(crate::icons::GitBranchIcon)))
                        .title(EmptyTitle::new().child(tr(locale, "git.notRepo")))
                        .description(EmptyDescription::new().child(tr(locale, "git.notRepoDesc"))),
                ),
            ).into_any_element();
        }

        let filtered: Vec<GitCommitRow> = self.commits.iter().filter(|c| {
            self.search_query.is_empty()
                || c.subject.to_lowercase().contains(&self.search_query)
                || c.short_hash.to_lowercase().contains(&self.search_query)
                || c.hash.to_lowercase().contains(&self.search_query)
                || c.author_name.to_lowercase().contains(&self.search_query)
        }).cloned().collect();

        let toolbar = self.render_toolbar(locale, filtered.len(), cx);
        let graph_col_w = px(filtered.iter().map(|c| c.max_lanes).max().unwrap_or(1).clamp(2, 20) as f32 * 16.0 + 12.0);
        let mut commit_rows = Vec::with_capacity(filtered.len());
        for c in &filtered {
            commit_rows.push(self.render_commit_row(c, graph_col_w, locale, cx));
        }
        let list_inner = v_flex().w_full().children(commit_rows);
        let mut root = v_flex().relative().size_full().child(toolbar)
            .child(div().id("git-graph-list").flex_1().min_h_0().w_full().overflow_y_scroll().child(list_inner));

        if let Some(ref commit) = self.selected_commit.clone() { root = root.child(self.render_commit_modal(commit, locale, cx)); }
        if let Some(preview) = self.file_preview.as_ref() {
            let modal = self.render_file_preview_modal(preview, locale, cx);
            root = root.child(modal);
        }
        if let Some(ref dialog) = self.dialog_mode.clone() { root = root.child(self.render_input_dialog(dialog, locale, cx)); }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_log_output_and_computes_lanes() {
        let fake_log = "c1\0c1short\0\0Alice\0alice@example.com\01700000000\0Initial commit\0(HEAD -> main, tag: v1.0)\0First commit body\x1f\
                        c2\0c2short\0c1\0Bob\0bob@example.com\01700001000\0Feature A\0(feature/a)\0\x1f\
                        c3\0c3short\0c1 c2\0Charlie\0charlie@example.com\01700002000\0Merge branch feature/a\0\0Merge body\x1f";

        let raw = parse_raw_git_log(fake_log);
        assert_eq!(raw.len(), 3);
        assert_eq!(raw[0].hash, "c1");
        assert_eq!(raw[0].refs.len(), 2);
        assert!(raw[0].refs[0].is_head);
        assert_eq!(raw[0].refs[0].name, "main");
        assert!(raw[0].refs[1].is_tag);
        assert_eq!(raw[0].refs[1].name, "v1.0");

        let graph = compute_git_graph_dag(raw);
        assert_eq!(graph.len(), 3);
        assert_eq!(graph[0].col, 0);
    }
}
