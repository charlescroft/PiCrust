use crate::app_state::{AppState, RightPanelTab, WorkspacePage};
use crate::client::session_controller::format_compact_relative_time;
use crate::client::types::WorkspaceKind;
use crate::i18n::{AppLocale, format_commas, tr};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled, Window, div, px,
};
use std::path::PathBuf;

#[derive(Clone)]
struct DragProjectGroup {
    name: String,
}

impl Render for DragProjectGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .px_3().py_1p5().gap_2().items_center().rounded_md().border_1()
            .border_color(cx.theme().primary).bg(cx.theme().popover).shadow_md()
            .text_xs().font_medium().text_color(cx.theme().foreground)
            .child(Icon::new(IconName::Folder).xsmall().text_color(cx.theme().primary))
            .child(SharedString::from(self.name.clone()))
    }
}

pub struct InlineRenameState {
    pub session_id: String,
    pub input: Entity<InputState>,
}

struct SessionRowData {
    sid: String,
    title: SharedString,
    running: bool,
    unread: bool,
    is_pinned: bool,
    rel_time: SharedString,
}

struct SessionRowCtx<'a> {
    active_sid: Option<&'a str>,
    on_chat_page: bool,
    rename_state: Option<&'a InlineRenameState>,
    app_state: &'a Entity<AppState>,
    locale: AppLocale,
}

fn app_menu_item(
    label: &'static str,
    icon: impl Into<Icon>,
    app: &Entity<AppState>,
    f: impl Fn(&mut AppState, &mut Context<AppState>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label)
        .icon(icon)
        .on_click(move |_, _, cx| app.update(cx, |s, cx| f(s, cx)))
}

fn build_section_header(
    id: &'static str,
    collapsed: bool,
    label: String,
    actions: Option<AnyElement>,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    cx: &gpui_kit::App,
) -> AnyElement {
    h_flex()
        .id(id)
        .flex_shrink_0().w_full().h(px(30.)).px_2p5().mt_2()
        .items_center().justify_between().gap_1p5().rounded_md().cursor_pointer()
        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.6)))
        .group(id)
        .on_click(on_toggle)
        .child(
            h_flex()
                .flex_1().min_w_0().items_center().gap_2()
                .child(Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall())
                .child(div().text_sm().font_medium().text_color(cx.theme().muted_foreground).child(label)),
        )
        .children(actions)
        .into_any_element()
}

pub fn render_sidebar(
    app_state: &Entity<AppState>,
    rename_state: &mut Option<InlineRenameState>,
    window: &mut Window,
    cx: &mut Context<crate::workspace::WorkspaceView>,
) -> impl IntoElement + use<> {
    let (active_page, active_sid, renaming_sid) = {
        let s = app_state.read(cx);
        (s.active_page.clone(), s.active_session_id.clone(), s.renaming_session_id.clone())
    };

    match (&renaming_sid, &rename_state) {
        (Some(sid), Some(existing)) if &existing.session_id == sid => {}
        (Some(sid), _) => {
            let initial = app_state
                .read(cx)
                .sessions
                .iter()
                .find(|s| &s.id == sid)
                .map(|s| s.display_title().to_string())
                .unwrap_or_default();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Session name...").default_value(initial));
            let (app_commit, sid_commit) = (app_state.clone(), sid.clone());
            cx.subscribe(&input, move |_, st, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    let val = st.read(cx).value().to_string();
                    app_commit.update(cx, |s, cx| s.rename_session_by_id(sid_commit.clone(), val, cx));
                }
            })
            .detach();
            *rename_state = Some(InlineRenameState { session_id: sid.clone(), input });
        }
        (None, Some(_)) => *rename_state = None,
        (None, None) => {}
    }

    let state = app_state.read(cx);
    let locale = state.locale;
    let projects_collapsed = state.projects_section_collapsed;
    let chats_collapsed = state.chats_section_collapsed;
    let archived_collapsed = state.archived_section_collapsed;
    let unread_ids = &state.unread_session_ids;
    let running_ids = &state.running_session_ids;
    let active_ws_kind = state.active_workspace_kind;
    let active_cwd = state.active_cwd.clone();

    let to_row = |s: &crate::client::types::SessionSummary| SessionRowData {
        sid: s.id.clone(),
        title: s.display_title(),
        running: s.is_running || running_ids.contains(&s.id),
        unread: unread_ids.contains(&s.id),
        is_pinned: s.pinned,
        rel_time: format_compact_relative_time(s.updated_at.as_deref()),
    };

    let is_archived = |s: &crate::client::types::SessionSummary| {
        s.archived || state.archived_session_ids.contains(&s.id)
    };
    let pinned: Vec<_> = state.sessions.iter()
        .filter(|s| s.pinned && !is_archived(s) && !s.is_subagent())
        .map(to_row)
        .collect();
    let chats: Vec<_> = state.sessions.iter()
        .filter(|s| s.workspace_kind == Some(WorkspaceKind::Chat) && !s.pinned && !is_archived(s) && !s.is_subagent())
        .map(to_row)
        .collect();
    let archived_list: Vec<_> = state.sessions.iter()
        .filter(|s| !s.is_subagent() && is_archived(s))
        .map(to_row)
        .collect();

    let mut project_groups: Vec<(String, bool, Option<PathBuf>, Vec<SessionRowData>)> = state
        .grouped_project_sessions()
        .into_iter()
        .map(|(proj, list)| {
            let collapsed = state.collapsed_projects.contains(&proj);
            let cwd = list
                .first()
                .and_then(|s| s.cwd.as_ref())
                .map(PathBuf::from)
                .or_else(|| {
                    state.extra_projects.iter().find(|p| {
                        p.file_name().and_then(|n| n.to_str()).unwrap_or("Workspace") == proj
                    }).cloned()
                });
            let rows = list.into_iter().map(to_row).collect();
            (proj, collapsed, cwd, rows)
        })
        .collect();
    if !state.project_order.is_empty() {
        let order = &state.project_order;
        project_groups.sort_by(|a, b| {
            let pos_a = order.iter().position(|n| n == &a.0).unwrap_or(usize::MAX);
            let pos_b = order.iter().position(|n| n == &b.0).unwrap_or(usize::MAX);
            pos_a.cmp(&pos_b).then_with(|| a.0.cmp(&b.0))
        });
    }

    let workflows_active = state.right_panel_open && state.right_panel_tab == RightPanelTab::Workflows;
    let has_unread_tasks = state.has_unread_completed_tasks;
    let row_ctx = SessionRowCtx {
        active_sid: active_sid.as_deref(),
        on_chat_page: active_page == WorkspacePage::Chat,
        rename_state: rename_state.as_ref(),
        app_state,
        locale,
    };

    let (app_tasks, app_sched, app_arts, app_wf) =
        (app_state.clone(), app_state.clone(), app_state.clone(), app_state.clone());
    let top_nav = v_flex()
        .flex_shrink_0().px_2().pb_2().gap_1()
        .border_b_1().border_color(cx.theme().sidebar_border)
        .child(build_nav_row("nav-tasks", Icon::new(IconName::CircleCheck).small(), tr(locale, "sidebar.tasks"), active_page == WorkspacePage::Tasks, has_unread_tasks, cx, move |_, _, cx| {
            app_tasks.update(cx, |s, cx| {
                s.active_page = WorkspacePage::Tasks;
                s.mark_tasks_read(cx);
                s.refresh_tasks_from_sidecar(cx);
            });
        }))
        .child(build_nav_row("nav-scheduled", Icon::new(IconName::Calendar).small(), tr(locale, "sidebar.scheduled"), active_page == WorkspacePage::Scheduled, false, cx, move |_, _, cx| {
            app_sched.update(cx, |s, cx| {
                s.active_page = WorkspacePage::Scheduled;
                s.refresh_scheduled_tasks(cx);
                cx.notify();
            });
        }))
        .child(build_nav_row("nav-artifacts", Icon::new(IconName::Frame).small(), tr(locale, "sidebar.artifacts"), active_page == WorkspacePage::Artifacts, false, cx, move |_, _, cx| {
            app_arts.update(cx, |s, cx| {
                s.active_page = WorkspacePage::Artifacts;
                s.refresh_artifacts_from_sidecar(cx);
                cx.notify();
            });
        }))
        .child(build_nav_row("nav-workflows", Icon::new(crate::icons::PlayIcon).small(), tr(locale, "sidebar.workflows"), workflows_active, false, cx, move |_, _, cx| {
            app_wf.update(cx, |s, cx| s.toggle_right_tab(RightPanelTab::Workflows, cx));
        }));

    let mut scroll_body = v_flex()
        .id("sidebar-tree-scroll")
        .flex_1().min_h_0().overflow_y_scroll().px_2().py_1().gap_1();

    if !pinned.is_empty() {
        scroll_body = scroll_body
            .child(div().px_2p5().pt_2().pb_0p5().text_sm().font_medium().text_color(cx.theme().muted_foreground).child(tr(locale, "sidebar.pinned")))
            .children(pinned.into_iter().enumerate().map(|(i, r)| build_session_row(("pinned", i), r, false, &row_ctx, false, cx)));
    }

    // Chats section
    let chats_label = if chats_collapsed && !chats.is_empty() {
        format!("{} ({})", tr(locale, "sidebar.chats"), format_commas(chats.len()))
    } else {
        tr(locale, "sidebar.chats").to_string()
    };
    let (app_chats_fold, app_chats_menu, app_new_chat) =
        (app_state.clone(), app_state.clone(), app_state.clone());
    let chats_actions = h_flex()
        .items_center().gap_0p5().opacity(0.)
        .group_hover("chats-section-hdr", |s| s.opacity(1.))
        .child(
            Button::new("chats-section-menu")
                .ghost().w(px(22.)).h(px(22.)).icon(IconName::Ellipsis)
                .tooltip(tr(locale, "sidebar.chatsMenu"))
                .dropdown_menu(move |menu, _, _| {
                    let (c1, c2) = (app_chats_menu.clone(), app_chats_menu.clone());
                    menu.item(PopupMenuItem::new(tr(locale, "sidebar.collapseChats")).disabled(chats_collapsed).on_click(move |_, _, cx| {
                        c1.update(cx, |s, cx| { s.chats_section_collapsed = true; cx.notify(); });
                    }))
                    .item(PopupMenuItem::new(tr(locale, "sidebar.expandChats")).disabled(!chats_collapsed).on_click(move |_, _, cx| {
                        c2.update(cx, |s, cx| { s.chats_section_collapsed = false; cx.notify(); });
                    }))
                }),
        )
        .child(
            Button::new("chats-section-add")
                .ghost().w(px(22.)).h(px(22.)).icon(IconName::Plus)
                .tooltip(tr(locale, "sidebar.newChat"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    app_new_chat.update(cx, |s, cx| {
                        s.chats_section_collapsed = false;
                        s.start_new_composer(WorkspaceKind::Chat, cx);
                    });
                }),
        )
        .into_any_element();

    scroll_body = scroll_body.child(build_section_header(
        "chats-section-hdr",
        chats_collapsed,
        chats_label,
        Some(chats_actions),
        move |_, _, cx| {
            app_chats_fold.update(cx, |s, cx| {
                s.chats_section_collapsed = !s.chats_section_collapsed;
                s.save_sidebar_collapse_state();
                cx.notify();
            });
        },
        cx,
    ));

    if !chats_collapsed {
        let mut chats_list = v_flex().w_full().gap_0p5();
        if chats.is_empty() {
            chats_list = chats_list.child(
                div().px_2p5().pl_6().py_1().text_sm().text_color(cx.theme().muted_foreground).child(tr(locale, "sidebar.noChats")),
            );
        } else {
            chats_list = chats_list.children(
                chats.into_iter().enumerate().map(|(i, r)| build_session_row(("chat-sess", i), r, false, &row_ctx, true, cx)),
            );
        }
        scroll_body = scroll_body.child(chats_list);
    }

    // Projects section
    let (app_proj_fold, app_proj_menu, app_proj_add) =
        (app_state.clone(), app_state.clone(), app_state.clone());
    let projects_actions = h_flex()
        .items_center().gap_0p5().opacity(0.)
        .group_hover("projects-section-hdr", |s| s.opacity(1.))
        .child(
            Button::new("projects-section-menu")
                .ghost().w(px(22.)).h(px(22.)).icon(IconName::Ellipsis)
                .tooltip(tr(locale, "sidebar.projectsMenu"))
                .dropdown_menu(move |menu, _, _| {
                    let (c, e) = (app_proj_menu.clone(), app_proj_menu.clone());
                    menu.item(PopupMenuItem::new(tr(locale, "sidebar.collapseAllProjects")).on_click(move |_, _, cx| {
                        c.update(cx, |s, cx| s.collapse_all_projects(cx));
                    }))
                    .item(PopupMenuItem::new(tr(locale, "sidebar.expandAllProjects")).on_click(move |_, _, cx| {
                        e.update(cx, |s, cx| { s.projects_section_collapsed = false; s.expand_all_projects(cx); });
                    }))
                }),
        )
        .child(
            Button::new("projects-section-add")
                .ghost().w(px(22.)).h(px(22.)).icon(IconName::Plus)
                .tooltip(tr(locale, "sidebar.addProject"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let rx = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: Some(tr(locale, "sidebar.selectProjectFolder").into()),
                    });
                    let app_p = app_proj_add.clone();
                    cx.spawn(async move |cx| {
                        if let Ok(Ok(Some(paths))) = rx.await {
                            if let Some(dir) = paths.into_iter().next() {
                                let _ = app_p.update(cx, |s, cx| s.add_project_path(dir, cx));
                            }
                        }
                    })
                    .detach();
                }),
        )
        .into_any_element();

    scroll_body = scroll_body.child(build_section_header(
        "projects-section-hdr",
        projects_collapsed,
        format!("{} ({})", tr(locale, "sidebar.projects"), format_commas(project_groups.len())),
        Some(projects_actions),
        move |_, _, cx| {
            app_proj_fold.update(cx, |s, cx| {
                s.projects_section_collapsed = !s.projects_section_collapsed;
                s.save_sidebar_collapse_state();
                cx.notify();
            });
        },
        cx,
    ));

    if !projects_collapsed {
        let mut projects_list = v_flex().w_full().gap_0p5();
        for (p_idx, (proj_name, proj_collapsed, proj_cwd, rows)) in project_groups.into_iter().enumerate() {
            let is_active_empty_proj = active_sid.is_none()
                && active_page == WorkspacePage::Chat
                && active_ws_kind == WorkspaceKind::Project
                && proj_cwd.as_ref() == Some(&active_cwd);
            projects_list = projects_list.child(build_project_row(
                p_idx,
                proj_name,
                proj_collapsed,
                proj_cwd,
                rows.len(),
                rows.iter().filter(|r| r.running).count(),
                rows.iter().filter(|r| r.unread).count(),
                is_active_empty_proj,
                app_state,
                locale,
                cx,
            ));
            if !proj_collapsed {
                projects_list = projects_list.child(
                    v_flex().w_full().gap_0p5().children(rows.into_iter().enumerate().map(|(s_idx, r)| {
                        build_session_row(("proj-sess", p_idx * 1000 + s_idx), r, false, &row_ctx, true, cx)
                    })),
                );
            }
        }
        scroll_body = scroll_body.child(projects_list);
    }

    // Archived section
    if !archived_list.is_empty() {
        let app_arch_toggle = app_state.clone();
        let mut archived_sec = v_flex().w_full().gap_1().pt_3().child(
            h_flex()
                .id("archived-section-header")
                .px_2p5().py_1().items_center().gap_1p5().rounded_md().cursor_pointer()
                .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.6)))
                .on_click(move |_, _, cx| {
                    app_arch_toggle.update(cx, |s, cx| {
                        s.archived_section_collapsed = !s.archived_section_collapsed;
                        s.save_sidebar_collapse_state();
                        cx.notify();
                    });
                })
                .child(Icon::new(if archived_collapsed { IconName::ChevronRight } else { IconName::ChevronDown }).xsmall().text_color(cx.theme().muted_foreground))
                .child(div().text_sm().font_medium().text_color(cx.theme().muted_foreground).child(format!(
                    "{} ({})",
                    tr(locale, "sidebar.archivedGroup"),
                    format_commas(archived_list.len())
                ))),
        );
        if !archived_collapsed {
            archived_sec = archived_sec.children(
                archived_list.into_iter().enumerate().map(|(i, r)| build_session_row(("arch-sess", i), r, true, &row_ctx, false, cx)),
            );
        }
        scroll_body = scroll_body.child(archived_sec);
    }

    let (app_main, app_notes, app_creds) = (app_state.clone(), app_state.clone(), app_state.clone());
    v_flex()
        .w(px(268.)).h_full().bg(cx.theme().sidebar)
        .border_r_1().border_color(cx.theme().sidebar_border)
        .child(
            div().px_3().pt_3().pb_2().child(
                Button::new("new-session-main")
                    .primary().small().w_full().icon(IconName::Plus)
                    .label(tr(locale, "sidebar.newSession"))
                    .on_click(move |_, _, cx| {
                        app_main.update(cx, |s, cx| { s.show_new_session_questionnaire = true; cx.notify(); });
                    }),
            ),
        )
        .child(top_nav)
        .child(scroll_body)
        .child(
            h_flex()
                .w_full().px_2().py_1p5().gap_1().items_center()
                .border_t_1().border_color(cx.theme().sidebar_border)
                .child(
                    Button::new("sidebar-notes-btn")
                        .ghost().small().flex_1().h(px(28.)).icon(IconName::FileText)
                        .label(tr(locale, "sidebar.notes")).tooltip(tr(locale, "sidebar.notesTooltip"))
                        .on_click(move |_, _, cx| app_notes.update(cx, |s, cx| s.open_notes_modal(cx))),
                )
                .child(
                    Button::new("sidebar-credentials-btn")
                        .ghost().small().flex_1().h(px(28.)).icon(Icon::new(crate::icons::KeyRoundIcon))
                        .label(tr(locale, "sidebar.credentials")).tooltip(tr(locale, "sidebar.credentialsTooltip"))
                        .on_click(move |_, _, cx| app_creds.update(cx, |s, cx| s.open_credentials_modal(cx))),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_project_row(
    p_idx: usize,
    proj_name: String,
    proj_collapsed: bool,
    proj_cwd: Option<PathBuf>,
    row_count: usize,
    running_count: usize,
    unread_count: usize,
    is_active_empty_proj: bool,
    app_state: &Entity<AppState>,
    locale: AppLocale,
    cx: &gpui_kit::App,
) -> AnyElement {
    let label = SharedString::from(proj_name.clone());
    let proj_tip = proj_cwd
        .as_ref()
        .map(|p| SharedString::from(p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| label.clone());
    let proj_group = SharedString::from(format!("proj-row-{p_idx}"));
    let (app_toggle, app_menu, app_ctx, app_drop) =
        (app_state.clone(), app_state.clone(), app_state.clone(), app_state.clone());
    let (proj_key, proj_drag, proj_drop, proj_menu, proj_ctx) =
        (proj_name.clone(), proj_name.clone(), proj_name.clone(), proj_name.clone(), proj_name);
    let (cwd_click, cwd_menu, cwd_ctx) = (proj_cwd.clone(), proj_cwd.clone(), proj_cwd);

    let mut row = h_flex()
        .id(("proj-row", p_idx))
        .w_full().h(px(30.)).px_2p5().items_center().justify_between().gap_1p5()
        .rounded_md().cursor_pointer()
        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.6)));
    if is_active_empty_proj {
        row = row.bg(cx.theme().sidebar_accent.opacity(0.45));
    }

    row.group(proj_group.clone())
        .on_drag(DragProjectGroup { name: proj_drag }, |drag, _, _, cx| {
            let d = drag.clone();
            cx.new(|_| d)
        })
        .drag_over::<DragProjectGroup>(|style, _, _, cx| style.border_t_2().border_color(cx.theme().primary))
        .on_drop(move |drag: &DragProjectGroup, _, cx| {
            let (from, to) = (drag.name.clone(), proj_drop.clone());
            app_drop.update(cx, |s, cx| s.reorder_project_group(&from, &to, cx));
        })
        .on_click(move |_, _, cx| {
            app_toggle.update(cx, |s, cx| {
                if row_count == 0 {
                    s.collapsed_projects.remove(&proj_key);
                    s.save_sidebar_collapse_state();
                    if let Some(c) = &cwd_click {
                        s.open_project_composer(c.clone(), cx);
                        return;
                    }
                } else if !s.collapsed_projects.remove(&proj_key) {
                    s.collapsed_projects.insert(proj_key.clone());
                }
                s.save_sidebar_collapse_state();
                cx.notify();
            });
        })
        .context_menu(move |menu, _, _| populate_project_popup_menu(menu, &app_ctx, &proj_ctx, &cwd_ctx, locale))
        .child(
            h_flex()
                .id(("proj-lbl", p_idx))
                .flex_1().min_w_0().items_center().gap_2()
                .tooltip(move |w, cx| {
                    let tip = proj_tip.clone();
                    Tooltip::element(move |_, _| div().max_w(px(240.)).whitespace_normal().text_xs().child(tip.clone()))
                        .build(w, cx)
                })
                .child(Icon::new(if proj_collapsed { IconName::FolderClosed } else { IconName::FolderOpen }).small())
                .child(div().flex_1().min_w_0().truncate().text_sm().font_medium().child(label)),
        )
        .when_proj_activity(proj_collapsed, running_count, unread_count, cx)
        .child(
            div()
                .flex_shrink_0().opacity(0.)
                .group_hover(proj_group, |s| s.opacity(1.))
                .child(
                    Button::new(("proj-menu-btn", p_idx))
                        .ghost().w(px(22.)).h(px(22.)).icon(IconName::Ellipsis)
                        .tooltip(tr(locale, "sidebar.projectActions"))
                        .dropdown_menu(move |menu, _, _| populate_project_popup_menu(menu, &app_menu, &proj_menu, &cwd_menu, locale)),
                ),
        )
        .into_any_element()
}

fn build_nav_row(
    id: &'static str,
    leading: impl IntoElement,
    label: &'static str,
    active: bool,
    has_unread: bool,
    cx: &gpui_kit::App,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    h_flex()
        .id(id)
        .flex_shrink_0().w_full().h(px(30.)).px_2p5().gap_2().items_center().rounded_md().cursor_pointer()
        .bg(if active { cx.theme().sidebar_accent } else { cx.theme().transparent })
        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.75)))
        .on_click(on_click)
        .child(leading)
        .child(
            div()
                .flex_1().min_w_0().truncate().text_sm()
                .text_color(if active { cx.theme().sidebar_accent_foreground } else { cx.theme().sidebar_foreground })
                .child(label),
        )
        .children(has_unread.then(|| div().w(px(6.)).h(px(6.)).flex_shrink_0().rounded_full().bg(cx.theme().success)))
        .into_any_element()
}

fn populate_project_popup_menu(
    menu: PopupMenu,
    app_state: &Entity<AppState>,
    proj_name: &str,
    proj_cwd: &Option<PathBuf>,
    locale: AppLocale,
) -> PopupMenu {
    let (cwd_new, cwd_term, cwd_open) = (proj_cwd.clone(), proj_cwd.clone(), proj_cwd.clone());
    let p_arch = proj_name.to_string();
    menu.item(app_menu_item(tr(locale, "sidebar.newSessionInProject"), IconName::Plus, app_state, move |s, cx| {
        if let Some(c) = &cwd_new { s.open_project_composer(c.clone(), cx); } else { s.start_new_composer(WorkspaceKind::Project, cx); }
    }))
    .item(app_menu_item(tr(locale, "sidebar.openTerminal"), IconName::SquareTerminal, app_state, move |s, cx| {
        if let Some(c) = &cwd_term { s.active_cwd = c.clone(); }
        s.open_right_tab(RightPanelTab::Terminal, cx);
    }))
    .item(PopupMenuItem::new(tr(locale, "sidebar.revealFinder")).icon(IconName::ExternalLink).on_click(move |_, _, _| {
        if let Some(c) = &cwd_open { let _ = open::that(c); }
    }))
    .separator()
    .item(app_menu_item(tr(locale, "sidebar.archiveProject"), IconName::FolderClosed, app_state, move |s, cx| {
        s.archive_project(p_arch.clone(), cx);
    }))
}

fn build_session_row(
    id_prefix: (&'static str, usize),
    row: SessionRowData,
    is_archived: bool,
    ctx: &SessionRowCtx<'_>,
    indented: bool,
    cx: &gpui_kit::App,
) -> AnyElement {
    let SessionRowData { sid, title, running, unread, is_pinned, rel_time } = row;
    let is_active = ctx.active_sid == Some(sid.as_str()) && ctx.on_chat_page;
    let is_temp = ctx.app_state.read(cx).is_session_temp_chat(&sid);

    if let Some(ren) = ctx.rename_state.filter(|r| r.session_id == sid) {
        let input_entity = ren.input.clone();
        let (app_save, app_cancel) = (ctx.app_state.clone(), ctx.app_state.clone());
        let (sid_save, input_for_save) = (sid, input_entity.clone());
        return h_flex()
            .id(("sess-ren", id_prefix.1))
            .w_full().h(px(30.)).px_2p5().when_indented(indented)
            .items_center().gap_1().rounded_md().bg(cx.theme().sidebar_accent)
            .child(div().flex_1().min_w_0().child(Input::new(&input_entity).xsmall()))
            .child(
                Button::new((id_prefix.0, id_prefix.1 * 10 + 1)).ghost().xsmall().icon(IconName::Check).on_click(move |_, _, cx| {
                    let val = input_for_save.read(cx).value().to_string();
                    app_save.update(cx, |s, cx| s.rename_session_by_id(sid_save.clone(), val, cx));
                }),
            )
            .child(
                Button::new((id_prefix.0, id_prefix.1 * 10 + 2)).ghost().xsmall().icon(IconName::Close).on_click(move |_, _, cx| {
                    app_cancel.update(cx, |s, cx| { s.renaming_session_id = None; cx.notify(); });
                }),
            )
            .into_any_element();
    }

    let (app_sel, app_menu, app_ctx) = (ctx.app_state.clone(), ctx.app_state.clone(), ctx.app_state.clone());
    let (sid_click, sid_ctx, sid_m) = (sid.clone(), sid.clone(), sid);
    let full_title = title.clone();
    let sess_group = SharedString::from(format!("sess-row-{}-{}", id_prefix.0, id_prefix.1));
    let (sess_group_hover, sess_group_time) = (sess_group.clone(), sess_group.clone());
    let has_time = !rel_time.is_empty();
    let locale = ctx.locale;

    h_flex()
        .id((id_prefix.0, id_prefix.1 * 100 + 7))
        .w_full().h(px(30.)).px_2p5().when_indented(indented)
        .items_center().justify_between().gap_2().rounded_md().cursor_pointer()
        .bg(if is_active { cx.theme().sidebar_accent } else { cx.theme().transparent })
        .hover(|s| s.bg(cx.theme().sidebar_accent.opacity(0.75)))
        .group(sess_group)
        .on_click(move |_, _, cx| {
            app_sel.update(cx, |s, cx| {
                if s.active_session_id.as_deref() != Some(sid_click.as_str()) || s.active_page != WorkspacePage::Chat {
                    s.select_session(sid_click.clone(), cx);
                }
            });
        })
        .context_menu(move |menu, _, _| populate_session_popup_menu(menu, &app_ctx, &sid_ctx, is_pinned, is_archived, is_temp, locale))
        .when_session_status_badge(running, unread, cx)
        .children(is_temp.then(|| {
            h_flex()
                .id((id_prefix.0, id_prefix.1 * 100 + 8))
                .w(px(14.)).h(px(14.)).flex_shrink_0().items_center().justify_center()
                .tooltip(move |w, cx| Tooltip::new(tr(locale, "status.tempChatWorkspace")).build(w, cx))
                .child(Icon::new(crate::icons::ClockIcon).xsmall().text_color(cx.theme().primary.opacity(0.85)))
        }))
        .child(
            div()
                .id(("sess-title", id_prefix.1))
                .flex_1().min_w_0().truncate().text_sm()
                .text_color(if is_active { cx.theme().sidebar_accent_foreground } else { cx.theme().sidebar_foreground })
                .tooltip(move |w, cx| {
                    let tip = full_title.clone();
                    Tooltip::element(move |_, _| div().max_w(px(240.)).whitespace_normal().text_xs().child(tip.clone()))
                        .build(w, cx)
                })
                .child(title),
        )
        .child(
            div()
                .relative().flex_shrink_0().min_w(px(32.)).h(px(24.)).flex().items_center().justify_end()
                .when_rel_time(has_time, rel_time, sess_group_time, cx)
                .child(
                    div()
                        .opacity(0.)
                        .group_hover(sess_group_hover, |s| s.opacity(1.))
                        .child(
                            Button::new((id_prefix.0, id_prefix.1))
                                .ghost().w(px(22.)).h(px(22.)).icon(IconName::Ellipsis)
                                .tooltip(tr(locale, "sidebar.sessionActions"))
                                .dropdown_menu(move |menu, _, _| {
                                    populate_session_popup_menu(menu, &app_menu, &sid_m, is_pinned, is_archived, is_temp, locale)
                                }),
                        ),
                ),
        )
        .into_any_element()
}

trait SidebarActivityExt {
    fn when_indented(self, indented: bool) -> Self;
    fn when_session_status_badge(self, running: bool, unread: bool, cx: &gpui_kit::App) -> Self;
    fn when_proj_activity(self, collapsed: bool, running_count: usize, unread_count: usize, cx: &gpui_kit::App) -> Self;
    fn when_rel_time(self, show: bool, time: SharedString, group: SharedString, cx: &gpui_kit::App) -> Self;
}

impl<E: ParentElement + Styled> SidebarActivityExt for E {
    fn when_indented(self, indented: bool) -> Self {
        if indented { self.pl(px(22.)) } else { self }
    }

    fn when_session_status_badge(self, running: bool, unread: bool, cx: &gpui_kit::App) -> Self {
        if running {
            self.child(div().flex_shrink_0().child(Spinner::new().icon(Icon::new(crate::icons::LoaderCircleIcon)).xsmall().color(cx.theme().primary)))
        } else if unread {
            self.child(div().flex_shrink_0().w(px(7.)).h(px(7.)).rounded_full().bg(cx.theme().primary))
        } else {
            self
        }
    }

    fn when_proj_activity(self, collapsed: bool, running_count: usize, unread_count: usize, cx: &gpui_kit::App) -> Self {
        if !collapsed || (running_count == 0 && unread_count == 0) {
            return self;
        }
        let mut row = h_flex().items_center().gap_1p5().flex_shrink_0();
        if running_count > 0 {
            row = row.child(
                h_flex().items_center().gap_0p5().text_xs().text_color(cx.theme().primary)
                    .child(Spinner::new().icon(Icon::new(crate::icons::LoaderCircleIcon)).xsmall().color(cx.theme().primary))
                    .child(running_count.to_string()),
            );
        }
        if unread_count > 0 {
            row = row.child(
                h_flex().items_center().gap_0p5().text_xs().text_color(cx.theme().primary)
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(cx.theme().primary))
                    .child(unread_count.to_string()),
            );
        }
        self.child(row)
    }

    fn when_rel_time(self, show: bool, time: SharedString, group: SharedString, cx: &gpui_kit::App) -> Self {
        if !show { return self; }
        self.child(
            div()
                .absolute().right_0().whitespace_nowrap().text_xs().text_color(cx.theme().muted_foreground)
                .group_hover(group, |s| s.opacity(0.))
                .child(time),
        )
    }
}

fn populate_session_popup_menu(
    menu: PopupMenu,
    app_state: &Entity<AppState>,
    sid: &str,
    is_pinned: bool,
    is_archived: bool,
    is_temp: bool,
    locale: AppLocale,
) -> PopupMenu {
    let (s_ren, s_fork, s_pin, s_arch, s_del) =
        (sid.to_string(), sid.to_string(), sid.to_string(), sid.to_string(), sid.to_string());
    let mut menu = menu
        .item(app_menu_item(tr(locale, "sidebar.rename"), IconName::Settings2, app_state, move |s, cx| {
            s.renaming_session_id = Some(s_ren.clone());
            cx.notify();
        }))
        .item(app_menu_item(tr(locale, "sidebar.fork"), IconName::Copy, app_state, move |s, cx| {
            s.fork_session_by_id(s_fork.clone(), cx);
        }))
        .item(app_menu_item(
            tr(locale, if is_pinned { "sidebar.unpin" } else { "sidebar.pin" }),
            if is_pinned { IconName::StarOff } else { IconName::Star },
            app_state,
            move |s, cx| s.toggle_pin_session(s_pin.clone(), cx),
        ))
        .separator()
        .item(app_menu_item(
            tr(locale, if is_archived { "sidebar.unarchiveSession" } else { "sidebar.archiveSession" }),
            Icon::new(crate::icons::ArchiveIcon),
            app_state,
            move |s, cx| s.toggle_archive_session(s_arch.clone(), cx),
        ))
        .item(app_menu_item(tr(locale, "sidebar.delete"), Icon::new(crate::icons::TrashIcon), app_state, move |s, cx| {
            s.delete_session_by_id(s_del.clone(), cx);
        }));
    if is_temp {
        let (s_keep, s_rel) = (sid.to_string(), sid.to_string());
        menu = menu
            .separator()
            .item(app_menu_item(tr(locale, "sidebar.keepTempChat"), IconName::Check, app_state, move |s, cx| {
                s.promote_temp_chat(s_keep.clone(), cx);
            }))
            .item(app_menu_item(tr(locale, "sidebar.releaseTempChat"), Icon::new(crate::icons::TrashIcon), app_state, move |s, cx| {
                s.release_temp_chat(s_rel.clone(), cx);
            }));
    }
    menu
}
