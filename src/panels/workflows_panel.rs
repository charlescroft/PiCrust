use crate::app_state::AppState;
use crate::client::workspace_extras::{
    WorkflowDef, WorkflowScope, WorkflowStep, build_workflow_execution_prompt, delete_workflow,
    list_workflows, project_notes_available, sanitize_workflow_name, save_workflow,
    serialize_workflow_md,
};
use crate::i18n::{AppLocale, tr};
use crate::icons::{PencilIcon, PlayIcon, TrashIcon};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectItem, SelectState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, StyledExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use std::path::PathBuf;

#[derive(Clone)]
struct WorkflowSelectItem {
    name: String,
    label: SharedString,
}

impl SelectItem for WorkflowSelectItem {
    type Value = String;
    fn title(&self) -> SharedString { self.label.clone() }
    fn value(&self) -> &Self::Value { &self.name }
}

struct StepEditorRow {
    title: Entity<InputState>,
    instruction: Entity<TextareaState>,
}

pub struct WorkflowsPanelView {
    app_state: Entity<AppState>,
    scope: WorkflowScope,
    workflows: Vec<WorkflowDef>,
    selected_name: Option<String>,
    select_state: Entity<SelectState<Vec<WorkflowSelectItem>>>,
    args_input: Entity<InputState>,
    editing: bool,
    source_mode: bool,
    edit_name_input: Entity<InputState>,
    edit_desc_input: Entity<InputState>,
    edit_source_input: Entity<TextareaState>,
    edit_steps: Vec<StepEditorRow>,
    editing_existing_path: Option<PathBuf>,
    last_cwd: PathBuf,
    last_locale: AppLocale,
    confirm_delete_name: Option<String>,
}

impl WorkflowsPanelView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (locale, last_cwd) = {
            let s = app_state.read(cx);
            (s.locale, s.active_cwd.clone())
        };
        let mut this = Self {
            app_state,
            scope: WorkflowScope::Global,
            workflows: Vec::new(),
            selected_name: None,
            select_state: cx.new(|cx| SelectState::new(Vec::<WorkflowSelectItem>::new(), None, window, cx)),
            args_input: cx.new(|cx| InputState::new(window, cx).placeholder(tr(locale, "workflows.argsPlaceholder"))),
            editing: false,
            source_mode: false,
            edit_name_input: cx.new(|cx| InputState::new(window, cx).placeholder(tr(locale, "workflows.namePlaceholder"))),
            edit_desc_input: cx.new(|cx| InputState::new(window, cx).placeholder(tr(locale, "workflows.descPlaceholder"))),
            edit_source_input: cx.new(|cx| TextareaState::new(window, cx).rows(14).placeholder(tr(locale, "workflows.sourcePlaceholder"))),
            edit_steps: Vec::new(),
            editing_existing_path: None,
            last_cwd,
            last_locale: locale,
            confirm_delete_name: None,
        };
        this.reload(window, cx);
        this
    }

    fn new_step_row(title_val: &str, inst_val: &str, locale: AppLocale, window: &mut Window, cx: &mut Context<Self>) -> StepEditorRow {
        let title = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr(locale, "workflows.stepTitle"));
            if !title_val.is_empty() { s.set_value(title_val, window, cx); }
            s
        });
        let instruction = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).rows(3).placeholder(tr(locale, "workflows.stepInstruction"));
            if !inst_val.is_empty() { s.set_value(inst_val, window, cx); }
            s
        });
        StepEditorRow { title, instruction }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (cwd, kind) = {
            let st = self.app_state.read(cx);
            (st.active_cwd.clone(), st.active_workspace_kind)
        };
        self.last_cwd = cwd.clone();
        self.workflows = list_workflows(self.scope, &cwd, kind);
        let items: Vec<WorkflowSelectItem> = self.workflows.iter()
            .map(|w| WorkflowSelectItem { name: w.name.clone(), label: SharedString::from(w.name.clone()) })
            .collect();
        if self.selected_name.as_ref().is_none_or(|n| !self.workflows.iter().any(|w| &w.name == n)) {
            self.selected_name = self.workflows.first().map(|w| w.name.clone());
        }
        let sel_idx = self.selected_name.as_ref()
            .and_then(|n| items.iter().position(|it| &it.name == n))
            .map(|i| IndexPath::default().row(i));
        self.select_state.update(cx, |ss, cx| {
            ss.set_items(items, window, cx);
            ss.set_selected_index(sel_idx, window, cx);
        });
    }

    fn current_workflow(&self) -> Option<&WorkflowDef> {
        self.selected_name.as_ref().and_then(|n| self.workflows.iter().find(|w| &w.name == n))
    }

    fn enter_new_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = self.app_state.read(cx).locale;
        self.editing = true;
        self.source_mode = false;
        self.editing_existing_path = None;
        self.edit_name_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.edit_desc_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.edit_steps = vec![Self::new_step_row("", "", locale, window, cx)];
        self.sync_source_from_steps(window, cx);
    }

    fn enter_edit_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wf) = self.current_workflow().cloned() else { return };
        let locale = self.app_state.read(cx).locale;
        self.editing = true;
        self.source_mode = false;
        self.editing_existing_path = Some(wf.path.clone());
        self.edit_name_input.update(cx, |s, cx| s.set_value(&wf.name, window, cx));
        self.edit_desc_input.update(cx, |s, cx| s.set_value(&wf.description, window, cx));
        self.edit_source_input.update(cx, |s, cx| s.set_value(&wf.raw_content, window, cx));
        self.edit_steps = if wf.steps.is_empty() {
            vec![Self::new_step_row("", "", locale, window, cx)]
        } else {
            wf.steps.iter().map(|st| Self::new_step_row(&st.title, &st.instruction, locale, window, cx)).collect()
        };
    }

    fn collect_steps(&self, cx: &gpui_kit::App) -> Vec<WorkflowStep> {
        let fallback = tr(self.last_locale, "workflows.stepLabel");
        self.edit_steps.iter().filter_map(|row| {
            let t = row.title.read(cx).value().trim().to_string();
            let inst = row.instruction.read(cx).value().trim().to_string();
            (!t.is_empty() || !inst.is_empty()).then(|| WorkflowStep {
                title: if t.is_empty() { fallback.to_string() } else { t },
                instruction: inst,
            })
        }).collect()
    }

    fn sync_source_from_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let desc = self.edit_desc_input.read(cx).value().to_string();
        let md = serialize_workflow_md(&desc, &self.collect_steps(cx));
        self.edit_source_input.update(cx, |s, cx| s.set_value(&md, window, cx));
    }

    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let safe_name = sanitize_workflow_name(&self.edit_name_input.read(cx).value());
        let content = if self.source_mode {
            self.edit_source_input.read(cx).value().to_string()
        } else {
            serialize_workflow_md(&self.edit_desc_input.read(cx).value(), &self.collect_steps(cx))
        };
        let (locale, cwd, kind) = {
            let st = self.app_state.read(cx);
            (st.locale, st.active_cwd.clone(), st.active_workspace_kind)
        };
        match save_workflow(self.scope, &cwd, kind, &safe_name, &content) {
            Ok(saved_path) => {
                if let Some(old_path) = self.editing_existing_path.take().filter(|p| p != &saved_path) {
                    let _ = delete_workflow(&old_path);
                }
                self.selected_name = Some(safe_name);
                self.editing = false;
                self.reload(window, cx);
                self.app_state.update(cx, |s, cx| {
                    if s.sidecar_connected { s.refresh_from_sidecar(cx); }
                    s.show_success_toast(tr(locale, "workflows.saved"), cx);
                });
            }
            Err(err) => self.app_state.update(cx, |s, cx| s.show_error_toast(err, cx)),
        }
        cx.notify();
    }

    fn delete_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wf) = self.current_workflow().cloned() else { return };
        if let Err(err) = delete_workflow(&wf.path) {
            self.app_state.update(cx, |s, cx| s.show_error_toast(err, cx));
            return;
        }
        self.selected_name = None;
        self.editing = false;
        self.reload(window, cx);
        self.app_state.update(cx, |s, cx| {
            let msg = tr(s.locale, "toast.workflowDeleted");
            s.show_success_toast(msg, cx);
        });
    }

    fn run_current(&mut self, cx: &mut Context<Self>) {
        let Some(wf) = self.current_workflow().cloned() else { return };
        let prompt = build_workflow_execution_prompt(&wf, &self.args_input.read(cx).value());
        self.app_state.update(cx, |s, cx| {
            s.submit_prompt(prompt, cx);
            let msg = tr(s.locale, "toast.workflowStarted");
            s.show_success_toast(msg, cx);
        });
    }

    fn sync_locale_placeholders(&mut self, locale: AppLocale, window: &mut Window, cx: &mut Context<Self>) {
        self.last_locale = locale;
        self.args_input.update(cx, |s, cx| s.set_placeholder(tr(locale, "workflows.argsPlaceholder"), window, cx));
        self.edit_name_input.update(cx, |s, cx| s.set_placeholder(tr(locale, "workflows.namePlaceholder"), window, cx));
        self.edit_desc_input.update(cx, |s, cx| s.set_placeholder(tr(locale, "workflows.descPlaceholder"), window, cx));
        self.edit_source_input.update(cx, |s, cx| s.set_placeholder(tr(locale, "workflows.sourcePlaceholder"), window, cx));
        let (title_ph, inst_ph) = (tr(locale, "workflows.stepTitle"), tr(locale, "workflows.stepInstruction"));
        for row in &self.edit_steps {
            row.title.update(cx, |s, cx| s.set_placeholder(title_ph, window, cx));
            row.instruction.update(cx, |s, cx| s.set_placeholder(inst_ph, window, cx));
        }
    }

    fn render_editor(&self, locale: AppLocale, cx: &mut Context<Self>) -> AnyElement {
        let title_key = if self.editing_existing_path.is_some() { "workflows.edit" } else { "workflows.new" };
        let step_count = self.edit_steps.len();

        let body = if self.source_mode {
            Textarea::new(&self.edit_source_input).h(px(320.)).into_any_element()
        } else {
            v_flex()
                .gap_2()
                .children(self.edit_steps.iter().enumerate().map(|(idx, row)| {
                    v_flex()
                        .p_2p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary.opacity(0.3)).gap_2()
                        .child(
                            h_flex().items_center().justify_between().gap_2()
                                .child(div().text_xs().font_medium().text_color(cx.theme().muted_foreground).child(format!("{} {}", tr(locale, "workflows.stepLabel"), idx + 1)))
                                .child(
                                    h_flex().gap_1()
                                        .child(
                                            Button::new(("wf-step-up", idx)).ghost().xsmall().h(px(24.)).w(px(24.)).icon(IconName::ArrowUp).disabled(idx == 0)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if idx > 0 { this.edit_steps.swap(idx, idx - 1); cx.notify(); }
                                                })),
                                        )
                                        .child(
                                            Button::new(("wf-step-dn", idx)).ghost().xsmall().h(px(24.)).w(px(24.)).icon(IconName::ArrowDown).disabled(idx + 1 >= step_count)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if idx + 1 < this.edit_steps.len() { this.edit_steps.swap(idx, idx + 1); cx.notify(); }
                                                })),
                                        )
                                        .child(
                                            Button::new(("wf-step-del", idx)).ghost().xsmall().h(px(24.)).w(px(24.)).icon(Icon::new(TrashIcon)).text_color(cx.theme().danger).disabled(step_count <= 1)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if this.edit_steps.len() > 1 { this.edit_steps.remove(idx); cx.notify(); }
                                                })),
                                        ),
                                ),
                        )
                        .child(Input::new(&row.title).small())
                        .child(Textarea::new(&row.instruction).h(px(76.)))
                        .into_any_element()
                }))
                .child(
                    Button::new("wf-add-step").outline().small().h(px(28.)).icon(IconName::Plus).label(tr(locale, "workflows.addStep"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let loc = this.app_state.read(cx).locale;
                            let row = Self::new_step_row("", "", loc, window, cx);
                            this.edit_steps.push(row);
                            cx.notify();
                        })),
                )
                .into_any_element()
        };

        v_flex()
            .size_full().p_3().gap_3()
            .child(
                h_flex().w_full().items_center().justify_between()
                    .child(div().text_sm().font_semibold().text_color(cx.theme().foreground).child(tr(locale, title_key)))
                    .child(
                        TabBar::new("wf-edit-mode-tabs").segmented().small().selected_index(usize::from(self.source_mode))
                            .on_click(cx.listener(|this, idx: &usize, window, cx| {
                                let want_source = *idx == 1;
                                if want_source && !this.source_mode { this.sync_source_from_steps(window, cx); }
                                this.source_mode = want_source;
                                cx.notify();
                            }))
                            .child(Tab::new().label(tr(locale, "workflows.stepsMode")))
                            .child(Tab::new().label(tr(locale, "workflows.sourceMode"))),
                    ),
            )
            .child(
                v_flex().gap_2()
                    .child(labeled_input(tr(locale, "workflows.name"), &self.edit_name_input, cx))
                    .when(!self.source_mode, |el| el.child(labeled_input(tr(locale, "workflows.description"), &self.edit_desc_input, cx))),
            )
            .child(div().id("wf-edit-scroll").flex_1().min_h_0().overflow_y_scroll().child(body))
            .child(
                h_flex().w_full().justify_end().gap_2().pt_2().border_t_1().border_color(cx.theme().border)
                    .child(
                        Button::new("wf-edit-cancel").outline().h(px(32.)).label(tr(locale, "workflows.discard"))
                            .on_click(cx.listener(|this, _, _, cx| { this.editing = false; cx.notify(); })),
                    )
                    .child(
                        Button::new("wf-edit-save").primary().h(px(32.)).label(tr(locale, "workflows.save"))
                            .on_click(cx.listener(|this, _, window, cx| this.save_edit(window, cx))),
                    ),
            )
            .into_any_element()
    }
}

fn labeled_input(label: &'static str, state: &Entity<InputState>, cx: &gpui_kit::App) -> impl IntoElement {
    v_flex().gap_1()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label))
        .child(Input::new(state).small())
}

fn render_step_item(idx: usize, step: &WorkflowStep, step_count: usize, cx: &gpui_kit::App) -> AnyElement {
    v_flex().items_center().gap_1()
        .child(
            v_flex().w_full().p_2p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary.opacity(0.35)).gap_1()
                .child(
                    h_flex().gap_2().items_center()
                        .child(
                            div().px_1p5().py_0p5().rounded_sm().bg(cx.theme().primary.opacity(0.15))
                                .text_xs().font_semibold().text_color(cx.theme().primary).child(format!("{}", idx + 1)),
                        )
                        .child(div().text_xs().font_medium().text_color(cx.theme().foreground).child(SharedString::from(step.title.clone()))),
                )
                .when(!step.instruction.is_empty(), |el| {
                    el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(step.instruction.clone())))
                }),
        )
        .when(idx + 1 < step_count, |el| el.child(Icon::new(IconName::ArrowDown).xsmall().text_color(cx.theme().muted_foreground)))
        .into_any_element()
}

impl Render for WorkflowsPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (locale, proj_ok, cwd_changed, is_running) = {
            let st = self.app_state.read(cx);
            (st.locale, project_notes_available(st.active_workspace_kind, &st.active_cwd), st.active_cwd != self.last_cwd, st.is_agent_running)
        };
        if cwd_changed { self.reload(window, cx); }
        if locale != self.last_locale { self.sync_locale_placeholders(locale, window, cx); }
        if self.scope == WorkflowScope::Project && !proj_ok {
            self.scope = WorkflowScope::Global;
            self.reload(window, cx);
        }
        if let Some(val) = self.select_state.read(cx).selected_value().cloned() {
            if self.selected_name.as_ref() != Some(&val) { self.selected_name = Some(val); }
        }
        if self.editing {
            return self.render_editor(locale, cx);
        }

        let current = self.current_workflow().cloned();
        let (has_current, has_args) = (current.is_some(), current.as_ref().is_some_and(|w| w.has_args));
        let steps_content = match current {
            None => div().py_6().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "workflows.empty")).into_any_element(),
            Some(wf) => {
                let count = wf.steps.len();
                v_flex().gap_2()
                    .when(!wf.description.is_empty(), |el| {
                        el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(wf.description.clone())))
                    })
                    .children(wf.steps.iter().enumerate().map(|(i, s)| render_step_item(i, s, count, cx)))
                    .into_any_element()
            }
        };

        v_flex()
            .size_full().p_3().gap_3()
            .child(
                h_flex().w_full().items_center().justify_between()
                    .child(div().text_sm().font_semibold().text_color(cx.theme().foreground).child(tr(locale, "workflows.title")))
                    .child(
                        TabBar::new("wf-scope-tabs").segmented().small().selected_index(usize::from(self.scope != WorkflowScope::Global))
                            .on_click(cx.listener(|this, idx: &usize, window, cx| {
                                let next = if *idx == 1 { WorkflowScope::Project } else { WorkflowScope::Global };
                                if next == WorkflowScope::Project {
                                    let st = this.app_state.read(cx);
                                    if !project_notes_available(st.active_workspace_kind, &st.active_cwd) { return; }
                                }
                                this.scope = next;
                                this.reload(window, cx);
                                cx.notify();
                            }))
                            .child(Tab::new().label(tr(locale, "workflows.global")))
                            .child(Tab::new().label(tr(locale, "workflows.project")).disabled(!proj_ok)),
                    ),
            )
            .child(
                h_flex().w_full().gap_2().items_center()
                    .child(div().flex_1().min_w_0().child(Select::new(&self.select_state).small().placeholder(tr(locale, "workflows.selectPlaceholder"))))
                    .child(
                        Button::new("wf-new-btn").outline().small().h(px(28.)).w(px(28.)).icon(IconName::Plus).tooltip(tr(locale, "workflows.new"))
                            .on_click(cx.listener(|this, _, window, cx| { this.enter_new_mode(window, cx); cx.notify(); })),
                    )
                    .child(
                        Button::new("wf-edit-btn").outline().small().h(px(28.)).w(px(28.)).icon(Icon::new(PencilIcon)).tooltip(tr(locale, "workflows.edit")).disabled(!has_current)
                            .on_click(cx.listener(|this, _, window, cx| { this.enter_edit_mode(window, cx); cx.notify(); })),
                    )
                    .child({
                        let armed = self.selected_name.is_some() && self.confirm_delete_name == self.selected_name;
                        let btn = Button::new("wf-del-btn").small().h(px(28.)).disabled(!has_current);
                        let btn = if armed {
                            btn.danger().label(if locale == AppLocale::ZhCn { "确认?" } else { "Sure?" })
                        } else {
                            btn.ghost().w(px(28.)).icon(Icon::new(TrashIcon)).text_color(cx.theme().danger).tooltip(tr(locale, "workflows.delete"))
                        };
                        btn.on_click(cx.listener(|this, _, window, cx| {
                            if this.selected_name.is_some() && this.confirm_delete_name == this.selected_name {
                                this.confirm_delete_name = None;
                                this.delete_current(window, cx);
                            } else {
                                this.confirm_delete_name = this.selected_name.clone();
                                let armed_for = this.confirm_delete_name.clone();
                                cx.spawn(async move |weak, cx| {
                                    smol::Timer::after(std::time::Duration::from_secs(3)).await;
                                    let _ = weak.update(cx, |this, cx| {
                                        if this.confirm_delete_name == armed_for {
                                            this.confirm_delete_name = None;
                                            cx.notify();
                                        }
                                    });
                                }).detach();
                                cx.notify();
                            }
                        }))
                    }),
            )
            .child(div().id("wf-steps-scroll").flex_1().min_h_0().overflow_y_scroll().child(steps_content))
            .when(has_args, |el| el.child(Input::new(&self.args_input).small()))
            .child(
                Button::new("wf-run-btn").primary().w_full().h(px(32.)).icon(Icon::new(PlayIcon))
                    .label(tr(locale, "workflows.run")).disabled(!has_current || is_running).loading(is_running)
                    .on_click(cx.listener(|this, _, _, cx| this.run_current(cx))),
            )
            .into_any_element()
    }
}
