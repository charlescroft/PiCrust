use crate::app_state::{AppState, SettingsAddKind};
use crate::client::types::{AgyLinkAccount, AgyLinkSettings};
use crate::i18n::{AppLocale, format_commas, tr};
use crate::settings::{SETTINGS_BTN_W, SETTINGS_DROPDOWN_W};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, ColorName, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use serde_json::json;

fn loading_spinner() -> Spinner { Spinner::new().xsmall().icon(Icon::new(crate::icons::LoaderCircleIcon)) }
fn tag_badge(label: impl Into<SharedString>) -> Tag { Tag::secondary().small().child(label.into()) }
fn color_tag(color: ColorName, label: impl Into<SharedString>) -> Tag { Tag::color(color).small().child(label.into()) }

fn deleting_badge(is_zh: bool, cx: &App) -> impl IntoElement {
    h_flex().items_center().gap_1p5().px_2().child(loading_spinner())
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(if is_zh { "删除中…" } else { "Deleting…" }))
}

fn empty_count_item(locale: AppLocale) -> SettingItem {
    SettingItem::new(tr(locale, "settings.emptySidecar"), SettingField::render(|_, _, _| tag_badge("0")))
}

fn add_button(id: &'static str, locale: AppLocale, app: &Entity<AppState>, kind: SettingsAddKind) -> Button {
    let app = app.clone();
    Button::new(id).primary().small().h(px(28.)).w(SETTINGS_BTN_W).icon(IconName::Plus)
        .label(tr(locale, "settings.add"))
        .on_click(move |_, _, cx| {
            let k = kind.clone();
            app.update(cx, |s, cx| { s.settings_add_kind = Some(k); cx.notify(); });
        })
}

fn info_icon_btn(id: impl Into<ElementId>, locale: AppLocale, app: &Entity<AppState>, kind: SettingsAddKind) -> Button {
    let app = app.clone();
    Button::new(id).ghost().xsmall().h(px(22.)).w(px(22.)).icon(IconName::Info).tooltip(tr(locale, "settings.details"))
        .on_click(move |_, _, cx| {
            let k = kind.clone();
            app.update(cx, |st, cx| { st.settings_add_kind = Some(k); cx.notify(); });
        })
}

fn finish_ext_op(s: &mut AppState, op: &str, cx: &mut Context<AppState>) {
    s.end_async_op(op, cx);
    let msg = tr(s.locale, "toast.extensionUpdated");
    s.show_success_toast(msg, cx);
}

fn async_toggle_switch(
    id: impl Into<ElementId>, checked: bool, pending: bool, disabled: bool,
    on_click: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex().items_center().gap_1p5()
        .when(pending, |el| el.child(loading_spinner()))
        .child(Switch::new(id).checked(checked).disabled(disabled || pending).on_click(on_click))
}

fn run_ext_toggle<F, Fut>(
    app: &Entity<AppState>, op: String,
    mutate_local: impl FnOnce(&mut AppState) -> Option<F>,
    remote: impl FnOnce(crate::client::PiDaemonClient, F) -> Fut + 'static,
    cx: &mut App,
) where
    F: 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    app.update(cx, |s, cx| {
        if !s.begin_async_op(op.clone(), cx) { return; }
        let payload = mutate_local(s);
        if s.sidecar_connected {
            if let Some(p) = payload {
                let (client, entity) = (s.client.clone(), cx.entity().clone());
                cx.spawn(async move |_, cx| {
                    remote(client, p).await;
                    let _ = entity.update(cx, |s, cx| finish_ext_op(s, &op, cx));
                }).detach();
                cx.notify();
                return;
            }
        }
        finish_ext_op(s, &op, cx);
        cx.notify();
    });
}

pub fn subagents_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let (profiles, max_conc) = { let s = app_state.read(cx); (s.subagents.clone(), s.subagent_max_concurrent) };
    let (app_builtin, app_add_sub) = (app_state.clone(), app_state.clone());

    let settings_group = SettingGroup::new().title(tr(locale, "settings.subagents"))
        .item(SettingItem::new(tr(locale, "settings.builtInSubagents"), SettingField::render(move |_, _, cx| {
            let (checked, is_pending) = { let s = app_builtin.read(cx); (s.subagent_built_in_enabled, s.is_async_op_pending("subagent:builtin")) };
            let app_w = app_builtin.clone();
            async_toggle_switch("subagent-builtin-switch", checked, is_pending, false, move |val, _, cx| {
                let val = *val;
                run_ext_toggle(&app_w, "subagent:builtin".into(), |s| {
                    s.subagent_built_in_enabled = val;
                    let _ = crate::client::local_store::save_subagent_settings_local(val, s.subagent_max_concurrent, None);
                    Some(val)
                }, |c, v| async move { let _ = c.set_subagent_settings(json!({ "enabled": v })).await; }, cx);
            })
        })))
        .item(SettingItem::new(tr(locale, "settings.maxConcurrentSubagents"), SettingField::render(move |_, _, _| tag_badge(format_commas(max_conc)))))
        .item(SettingItem::new(tr(locale, "settings.addSubagent"), SettingField::render(move |_, _, _| add_button("add-subagent-btn", locale, &app_add_sub, SettingsAddKind::SubagentProfile))));

    let mut group = SettingGroup::new().title(tr(locale, "settings.subagentProfiles"));
    if profiles.is_empty() {
        group = group.item(empty_count_item(locale));
    } else {
        for p in profiles {
            let (name, scope, model_str) = (p.name.clone(), p.scope.clone(), p.model.clone().unwrap_or_default());
            let title = p.display_name.clone().unwrap_or_else(|| name.clone());
            let desc_search = format!("{scope} · {model_str} · {}", p.description);
            let desc = if model_str.is_empty() { scope.clone() } else { model_str };
            let app = app_state.clone();
            group = group.item(SettingItem::new(SharedString::from(title), SettingField::render(move |_, _, cx| {
                let op = format!("subagent:toggle:{scope}:{name}");
                let (checked, is_pending) = {
                    let s = app.read(cx);
                    (s.subagents.iter().find(|x| x.name == name && x.scope == scope).map(|x| x.enabled).unwrap_or(true), s.is_async_op_pending(&op))
                };
                let (n, sc, app_w) = (name.clone(), scope.clone(), app.clone());
                async_toggle_switch(SharedString::from(format!("subagent-sw-{scope}-{name}")), checked, is_pending, false, move |val, _, cx| {
                    let (val, n, sc) = (*val, n.clone(), sc.clone());
                    run_ext_toggle(&app_w, op.clone(), |s| {
                        if let Some(t) = s.subagents.iter_mut().find(|x| x.name == n && x.scope == sc) { t.enabled = val; }
                        let cwd = s.active_cwd.to_string_lossy().into_owned();
                        let payload = json!({ "cwd": cwd, "scope": sc, "name": n, "enabled": val });
                        let _ = crate::client::local_store::save_subagent_profile_local(Some(&cwd), &payload);
                        Some(payload)
                    }, |c, payload| async move { let _ = c.toggle_subagent_profile(payload).await; }, cx);
                })
            })).description(desc).keywords([desc_search]));
        }
    }
    SettingPage::new(tr(locale, "settings.subagents")).icon(IconName::Bot).group(settings_group).group(group)
}

pub fn skills_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let skills = app_state.read(cx).skills.clone();
    let app_add_skill = app_state.clone();
    let mut group = SettingGroup::new().title(tr(locale, "settings.skillsTitle"))
        .item(SettingItem::new(tr(locale, "settings.installSkill"), SettingField::render(move |_, _, _| add_button("add-skill-btn", locale, &app_add_skill, SettingsAddKind::Skill))));

    if skills.is_empty() {
        group = group.item(empty_count_item(locale));
    } else {
        for s in skills {
            let (desc, source_search, app) = (s.description.clone(), s.source.clone(), app_state.clone());
            group = group.item(SettingItem::render(move |_, _, cx| {
                let op = format!("skill:toggle:{}", s.name);
                let (enabled, is_pending) = {
                    let st = app.read(cx);
                    (st.skills.iter().find(|x| x.name == s.name).map(|x| x.enabled).unwrap_or(true), st.is_async_op_pending(&op))
                };
                let (app_w, n, fp) = (app.clone(), s.name.clone(), s.file_path.clone());
                h_flex().w_full().items_center().justify_between().gap_2()
                    .child(h_flex().items_center().gap_1p5()
                        .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(SharedString::from(s.name.clone())))
                        .child(info_icon_btn(SharedString::from(format!("skill-info-{}", s.name)), locale, &app, SettingsAddKind::SkillInfo(s.clone()))))
                    .child(h_flex().items_center().gap_2()
                        .child(tag_badge(s.source.clone()))
                        .child(async_toggle_switch(SharedString::from(format!("skill-switch-{}", s.name)), enabled, is_pending, false, move |checked, _, cx| {
                            let (val, n, fp) = (*checked, n.clone(), fp.clone());
                            run_ext_toggle(&app_w, op.clone(), |st| {
                                if let Some(t) = st.skills.iter_mut().find(|x| x.name == n) { t.enabled = val; t.disable_model_invocation = !val; }
                                if !fp.is_empty() { let _ = crate::client::local_store::toggle_skill_file_local(std::path::Path::new(&fp), !val); }
                                (!fp.is_empty()).then_some((fp, !val))
                            }, |c, (fp, dis)| async move { let _ = c.toggle_skill(&fp, dis).await; }, cx);
                        })))
            }).keywords([desc, source_search]));
        }
    }
    SettingPage::new(tr(locale, "settings.skills")).icon(IconName::BookOpen).group(group)
}

pub fn plugins_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let plugins = app_state.read(cx).plugins.clone();
    let app_mgmt = app_state.clone();
    let mut group = SettingGroup::new().title(tr(locale, "settings.pluginsTitle"))
        .item(SettingItem::new(tr(locale, "settings.pluginManagement"), SettingField::render(move |_, _, cx| {
            let is_upd = app_mgmt.read(cx).plugins_updating;
            let app_upd = app_mgmt.clone();
            h_flex().w_full().justify_end().gap_2()
                .child(add_button("add-plugin-btn", locale, &app_mgmt, SettingsAddKind::Plugin))
                .child(
                    Button::new("update-all-plugins-btn").outline().small().h(px(28.)).w(SETTINGS_BTN_W)
                        .disabled(is_upd).loading(is_upd).loading_icon(Icon::new(crate::icons::LoaderCircleIcon)).icon(IconName::RefreshCw)
                        .label(if is_upd { tr(locale, "settings.updating") } else { tr(locale, "settings.updateAll") })
                        .on_click(move |_, _, cx| app_upd.update(cx, |s, cx| {
                            if s.sidecar_connected && !s.plugins_updating {
                                s.plugins_updating = true;
                                cx.notify();
                                let (client, entity, cwd) = (s.client.clone(), cx.entity().clone(), s.active_cwd.to_string_lossy().into_owned());
                                cx.spawn(async move |_, cx| {
                                    let res = client.plugin_action(json!({ "cwd": cwd, "action": "update" })).await;
                                    let _ = entity.update(cx, |s, cx| {
                                        s.plugins_updating = false;
                                        if let Ok(val) = res { s.apply_plugins_response(&val); }
                                        cx.notify();
                                    });
                                }).detach();
                            }
                        })),
                )
        })));

    if plugins.is_empty() {
        group = group.item(if app_state.read(cx).settings_loading {
            SettingItem::new(tr(locale, "settings.loadingPlugins"), SettingField::render(|_, _, _| Spinner::new().icon(Icon::new(crate::icons::LoaderCircleIcon))))
        } else {
            empty_count_item(locale)
        });
    } else {
        for (idx, p) in plugins.into_iter().enumerate() {
            let mut desc_parts = vec![p.scope.clone()];
            if !p.resource_summary.is_empty() { desc_parts.push(p.resource_summary.clone()); }
            if let Some(ref d) = p.description { if !d.is_empty() { desc_parts.push(d.clone()); } }
            let app = app_state.clone();
            group = group.item(SettingItem::render(move |_, _, cx| {
                let del_key = format!("plugin:{}", p.source);
                let plug_op = format!("plugin:toggle:{}:{}", p.scope, p.source);
                let (enabled_now, is_updating, is_deleting, is_toggling) = {
                    let st = app.read(cx);
                    let en = st.plugins.iter().find(|x| x.source == p.source && x.scope == p.scope).map(|x| x.enabled).unwrap_or(true);
                    (en, st.plugins_updating, st.settings_deleting_keys.contains(&del_key), st.is_async_op_pending(&plug_op))
                };
                let src_kind = if p.source.starts_with("npm:") { "npm" }
                    else if p.source.starts_with("git:") || p.source.starts_with("http") || p.source.ends_with(".git") { "git" }
                    else { "local" };
                let (app_sw, src_sw, sc_sw) = (app.clone(), p.source.clone(), p.scope.clone());
                let (app_del, src_del, sc_del, pname_del) = (app.clone(), p.source.clone(), p.scope.clone(), p.name.clone());

                h_flex().w_full().items_center().justify_between().gap_2()
                    .child(h_flex().items_center().gap_1p5()
                        .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(SharedString::from(p.name.clone())))
                        .child(info_icon_btn(("plugin-info-btn", idx), locale, &app, SettingsAddKind::PluginInfo(p.clone())))
                        .children(is_updating.then(|| loading_spinner().color(cx.theme().primary))))
                    .child(h_flex().flex_wrap().justify_end().gap_2().items_center()
                        .child(tag_badge(src_kind))
                        .child(tag_badge(format!("v{}", p.version)))
                        .when(is_deleting, |el| el.child(deleting_badge(locale == AppLocale::ZhCn, cx)))
                        .child(async_toggle_switch(SharedString::from(format!("plugin-sw-{idx}")), enabled_now, is_toggling, is_deleting, move |checked, _, cx| {
                            let (next, src, sc, op) = (*checked, src_sw.clone(), sc_sw.clone(), plug_op.clone());
                            app_sw.update(cx, |s, cx| {
                                if !s.begin_async_op(op.clone(), cx) { return; }
                                if let Some(t) = s.plugins.iter_mut().find(|x| x.source == src && x.scope == sc) {
                                    t.enabled = next;
                                    t.status = if next { "loaded" } else { "disabled" }.to_string();
                                }
                                if s.sidecar_connected {
                                    let (client, entity, cwd) = (s.client.clone(), cx.entity().clone(), s.active_cwd.to_string_lossy().into_owned());
                                    cx.spawn(async move |_, cx| {
                                        let res = client.plugin_action(json!({ "cwd": cwd, "action": if next { "enable" } else { "disable" }, "source": src, "scope": sc })).await;
                                        let _ = entity.update(cx, |s, cx| { if let Ok(r) = res { s.apply_plugins_response(&r); } finish_ext_op(s, &op, cx); });
                                    }).detach();
                                } else {
                                    finish_ext_op(s, &op, cx);
                                }
                                cx.notify();
                            });
                        }))
                        .child(
                            Button::new(("del-plugin", idx)).ghost().small().h(px(28.)).w(px(28.))
                                .icon(Icon::new(crate::icons::TrashIcon)).text_color(cx.theme().danger)
                                .disabled(is_deleting || is_updating).tooltip(tr(locale, "settings.deleteGroup"))
                                .on_click(move |_, _, cx| {
                                    let (src, sc, pname, dk) = (src_del.clone(), sc_del.clone(), pname_del.clone(), del_key.clone());
                                    app_del.update(cx, |s, cx| {
                                        if s.sidecar_connected && !s.plugins_updating {
                                            s.plugins_updating = true;
                                            s.settings_deleting_keys.insert(dk.clone());
                                            s.status_banner = Some(SharedString::from(format!("Removing {pname}…")));
                                            cx.notify();
                                            let (client, entity, cwd) = (s.client.clone(), cx.entity().clone(), s.active_cwd.to_string_lossy().into_owned());
                                            cx.spawn(async move |_, cx| {
                                                let res = client.plugin_action(json!({ "cwd": cwd, "action": "remove", "source": src, "scope": sc })).await;
                                                let _ = entity.update(cx, |s, cx| {
                                                    s.plugins_updating = false;
                                                    s.settings_deleting_keys.remove(&dk);
                                                    match res {
                                                        Ok(val) => { s.apply_plugins_response(&val); s.show_success_toast(format!("Removed plugin: {pname}"), cx); }
                                                        Err(err) => s.show_error_toast(format!("Failed to remove {pname}: {err}"), cx),
                                                    }
                                                    cx.notify();
                                                });
                                            }).detach();
                                        }
                                    });
                                }),
                        ))
            }).keywords([desc_parts.join(" · ")]));
        }
    }
    SettingPage::new(tr(locale, "settings.plugins")).icon(IconName::HardDrive).group(group)
}

fn render_agy_quota_bar(
    idx: usize, qidx: usize, series: &'static str, window_label: &'static str,
    pct_opt: Option<i32>, reset_opt: Option<String>, cx: &App,
) -> impl IntoElement {
    let pct = pct_opt.unwrap_or(0).clamp(0, 100);
    let pct_text = pct_opt.map(|p| format!("{p}%")).unwrap_or_else(|| "—".to_string());
    let reset_text = reset_opt.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("—").to_string();
    let bar_color = if pct >= 66 { cx.theme().success } else if pct >= 33 { cx.theme().warning } else { cx.theme().danger };

    v_flex().w_full().gap_1()
        .child(h_flex().w_full().items_center().justify_between().text_xs()
            .child(h_flex().items_center().gap_2()
                .child(div().font_medium().text_color(cx.theme().foreground).child(series))
                .child(tag_badge(window_label))
                .child(h_flex().items_center().gap_1().text_color(cx.theme().muted_foreground).child(Icon::new(crate::icons::ClockIcon).xsmall()).child(reset_text)))
            .child(div().font_medium().text_color(cx.theme().foreground).child(pct_text)))
        .child(Progress::new(("agy-quota-bar", idx * 10 + qidx)).value(pct as f32).color(bar_color))
}

fn render_agy_account_card(
    idx: usize, acc: AgyLinkAccount, is_duplicate_email: bool, is_details_open: bool,
    agy_loading: bool, agy_copy_pending: bool, is_zh: bool, app: Entity<AppState>,
) -> SettingItem {
    SettingItem::render(move |_, _, cx| {
        let email = acc.email.clone().unwrap_or_else(|| acc.alias.clone());
        let (is_active, is_disabled, is_cooldown, is_reauth, is_system_home) =
            (acc.active, acc.disabled, acc.cooldown_until.is_some(), acc.auth_required, acc.system_home);
        let (is_acc_deleting, is_toggling) = {
            let keys = &app.read(cx).settings_deleting_keys;
            (keys.contains(&format!("agy:{}", acc.id)), keys.contains(&format!("agy:toggle:{}", acc.id)))
        };

        let tier_tag = {
            let lower = acc.tier.to_lowercase();
            if lower.contains("pro") || lower.contains("ultra") {
                color_tag(ColorName::Purple, if acc.tier.is_empty() { "Pro" } else { acc.tier.as_str() }.to_string())
            } else {
                let lbl = if acc.tier.is_empty() || acc.tier.eq_ignore_ascii_case("free") || acc.tier.eq_ignore_ascii_case("standard") {
                    if is_zh { "免费" } else { "Free" }
                } else { acc.tier.as_str() };
                color_tag(ColorName::Gray, lbl.to_string())
            }
        };

        let mut quota_bars = vec![
            ("Gemini", "5H", acc.five_hour_pct, acc.five_hour_reset.clone()),
            ("Gemini", "7D", acc.weekly_pct, acc.weekly_reset.clone()),
        ];
        if acc.argon_pct.is_some() || acc.argon_reset.is_some() {
            quota_bars.push(("Argon", "7D", acc.argon_pct, acc.argon_reset.clone()));
        }

        let (plan_label, next_plan) = match acc.plan_tier_override.as_deref().unwrap_or("auto").to_ascii_lowercase().as_str() {
            "pro" => (if is_zh { "套餐: PRO" } else { "Plan: PRO" }, "ultra"),
            "ultra" => (if is_zh { "套餐: ULTRA" } else { "Plan: ULTRA" }, "free"),
            "free" => (if is_zh { "套餐: 免费" } else { "Plan: FREE" }, "enterprise"),
            "enterprise" => (if is_zh { "套餐: 企业" } else { "Plan: ENT" }, "auto"),
            _ => (if is_zh { "套餐: 自动" } else { "Plan: Auto" }, "pro"),
        };

        let (app_use, app_plan, app_det, app_tog, app_rm) = (app.clone(), app.clone(), app.clone(), app.clone(), app.clone());
        let (id_use, id_plan, id_det, id_tog, id_rm) = (acc.id.clone(), acc.id.clone(), acc.id.clone(), acc.id.clone(), acc.id.clone());

        let mut tags_row = h_flex().flex_1().min_w_0().items_center().gap_1p5().flex_wrap()
            .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(email))
            .child(tier_tag);
        for (cond, color, zh, en) in [
            (is_active, ColorName::Green, "激活", "Active"),
            (is_disabled, ColorName::Orange, "停用", "Disabled"),
            (!is_disabled && is_cooldown, ColorName::Amber, "冷却中", "Cooldown"),
            (is_reauth, ColorName::Red, "被封禁", "Banned"),
            (is_duplicate_email, ColorName::Yellow, "重复登录", "Duplicate Login"),
        ] {
            if cond { tags_row = tags_row.child(color_tag(color, if is_zh { zh } else { en })); }
        }

        let details_btn = Button::new(("settings-agy-details", idx)).small().h(px(28.)).disabled(is_acc_deleting).label(if is_zh { "模型" } else { "Models" })
            .on_click(move |_, _, cx| {
                let id = id_det.clone();
                app_det.update(cx, |s, cx| {
                    s.agy_link_details_account_id = (s.agy_link_details_account_id.as_deref() != Some(id.as_str())).then_some(id);
                    cx.notify();
                });
            });

        let account_models_panel = is_details_open.then(|| {
            let models = acc.models.clone();
            v_flex()
                .w_full()
                .gap_1p5()
                .pt_2()
                .mt_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).child(
                            if is_zh { format!("账号模型配额 ({})", models.len()) } else { format!("Account Models ({})", models.len()) }
                        )),
                )
                .when(models.is_empty(), |el| {
                    el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                        if is_zh { "暂无该账号的模型配额数据，请点击上方刷新。" } else { "No model quotas reported for this account yet. Click Refresh above." }
                    ))
                })
                .children(models.into_iter().map(|m| {
                    let pct = m.percentage.clamp(0, 100);
                    let pct_color = if pct >= 66 { ColorName::Green } else if pct >= 33 { ColorName::Amber } else { ColorName::Red };
                    let reset = m.reset_time.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("—").to_string();
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .child(div().flex_1().min_w_0().text_xs().font_medium().truncate().text_color(cx.theme().foreground).child(m.name))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .child(h_flex().items_center().gap_1().text_xs().text_color(cx.theme().muted_foreground)
                                    .child(Icon::new(crate::icons::ClockIcon).xsmall())
                                    .child(reset))
                                .child(color_tag(pct_color, format!("{pct}%"))),
                        )
                }))
        });

        v_flex().w_full().gap_2().px_3().py_2p5().rounded_md().border_1()
            .border_color(if is_active { cx.theme().primary } else { cx.theme().border }).bg(cx.theme().background)
            .child(h_flex().w_full().justify_between().items_center().gap_3()
                .child(tags_row)
                .when(is_acc_deleting, |el| el.child(deleting_badge(is_zh, cx)))
                .child(h_flex().items_center().gap_1p5().flex_shrink_0()
                    .when(is_reauth || (is_system_home && is_duplicate_email), |el| {
                        let (app_re, app_rc, id_rc) = (app.clone(), app.clone(), acc.id.clone());
                        let relogin_cmd = if is_system_home { "/agy primary".to_string() } else { format!("/agy reauth {}", acc.id) };
                        el.child(Button::new(("settings-agy-reauth-primary", idx)).outline().small().h(px(28.)).disabled(is_acc_deleting)
                            .label(if is_zh { "重新登录" } else { "Re-login" })
                            .tooltip(if is_zh { "重新认证此账号 (Google OAuth)" } else { "Re-authenticate this account (Google OAuth)" })
                            .on_click(move |_, _, cx| { let cmd = relogin_cmd.clone(); app_re.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }))
                            .child(Button::new(("settings-agy-reauth-copy", idx)).outline().small().h(px(28.)).disabled(is_acc_deleting || agy_copy_pending).loading(agy_copy_pending)
                                .icon(IconName::Copy)
                                .tooltip(if is_zh { "复制重新登录链接（在其他浏览器打开）" } else { "Copy Re-login Link (open in another browser)" })
                                .on_click(move |_, _, cx| { let id = id_rc.clone(); app_rc.update(cx, |s, cx| s.copy_agy_relogin_url(&id, is_system_home, cx)); }))
                    })
                    .when(!is_active && !is_disabled, |el| {
                        el.child(Button::new(("settings-agy-use", idx)).outline().small().h(px(28.)).disabled(is_acc_deleting)
                            .label(if is_zh { "使用" } else { "Use" })
                            .on_click(move |_, _, cx| { let cmd = format!("/agy switch {id_use}"); app_use.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }))
                    })
                    .child(Button::new(("settings-agy-plan", idx)).outline().small().h(px(28.)).disabled(is_acc_deleting).label(plan_label)
                        .tooltip(if is_zh { "点击切换套餐级别覆盖（自动 → Pro → Ultra → 免费 → 企业）" } else { "Click to cycle plan tier override (Auto → Pro → Ultra → Free → Enterprise)" })
                        .on_click(move |_, _, cx| { let cmd = format!("/agy plan {id_plan} {next_plan}"); app_plan.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }))
                    .child(if is_details_open { details_btn.primary() } else { details_btn.outline() })
                    .child(async_toggle_switch(("settings-agy-sw", idx), !is_disabled, is_toggling, is_acc_deleting || agy_loading, move |checked, _, cx| {
                        let id = id_tog.clone();
                        let cmd = format!("/agy {} {id}", if *checked { "enable" } else { "disable" });
                        app_tog.update(cx, |s, cx| { s.settings_deleting_keys.insert(format!("agy:toggle:{id}")); s.send_agy_command(cmd, cx); });
                    }))
                    .child(Button::new(("settings-agy-remove", idx)).ghost().small().h(px(28.)).w(px(28.)).disabled(is_acc_deleting)
                        .icon(Icon::new(crate::icons::TrashIcon)).text_color(cx.theme().danger)
                        .tooltip(if is_zh { "删除账号" } else { "Remove account" })
                        .on_click(move |_, _, cx| {
                            let id = id_rm.clone();
                            app_rm.update(cx, |s, cx| { s.settings_deleting_keys.insert(format!("agy:{id}")); s.send_agy_command(format!("/agy remove {id}"), cx); });
                        }))))
            .child(v_flex().w_full().gap_2().pt_1().children(quota_bars.into_iter().enumerate().map(|(qidx, (s, w, p, r))| render_agy_quota_bar(idx, qidx, s, w, p, r, cx))))
            .children(account_models_panel)
    })
}

fn agy_cmd_btn(id: &'static str, label: &'static str, tooltip: Option<&'static str>, cmd: &'static str, app: &Entity<AppState>) -> Button {
    let app = app.clone();
    let mut b = Button::new(id).outline().small().label(label).on_click(move |_, _, cx| app.update(cx, |s, cx| s.send_agy_command(cmd.into(), cx)));
    if let Some(tip) = tooltip { b = b.tooltip(tip); }
    b
}

fn agy_switch(app: &Entity<AppState>, title: &'static str, desc: &'static str, default: bool, read: fn(&AgyLinkSettings) -> bool, cmd_prefix: &'static str) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    SettingItem::new(title, SettingField::switch(
        move |cx: &App| ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or(default),
        move |val: bool, cx: &mut App| aw.update(cx, |s, cx| s.send_agy_command(format!("{cmd_prefix} {}", if val { "on" } else { "off" }), cx)),
    )).description(desc)
}

fn agy_dropdown(app: &Entity<AppState>, title: &'static str, desc: impl Into<SharedString>, options: Vec<(SharedString, SharedString)>, read: fn(&AgyLinkSettings) -> SharedString, default: &'static str, cmd_prefix: &'static str) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    SettingItem::new(title, SettingField::dropdown(
        options,
        move |cx: &App| ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or_else(|| SharedString::from(default)),
        move |val: SharedString, cx: &mut App| aw.update(cx, |s, cx| s.send_agy_command(format!("{cmd_prefix} {val}"), cx)),
    ).w(SETTINGS_DROPDOWN_W)).description(desc.into())
}

fn agy_switch_btn(app: &Entity<AppState>, title: &'static str, desc: &'static str, btn_id: &'static str, btn_label: &'static str, btn_tip: Option<&'static str>, btn_cmd: &'static str, sw_id: &'static str, read: fn(&AgyLinkSettings) -> bool, sw_cmd_prefix: &'static str) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    SettingItem::new(title, SettingField::render(move |_, _, cx| {
        let on = ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or(false);
        let app_sw = aw.clone();
        h_flex().items_center().gap_2()
            .child(agy_cmd_btn(btn_id, btn_label, btn_tip, btn_cmd, &aw))
            .child(Switch::new(sw_id).checked(on).on_click(move |val, _, cx| {
                let cmd = format!("{sw_cmd_prefix} {}", if *val { "on" } else { "off" });
                app_sw.update(cx, |s, cx| s.send_agy_command(cmd, cx));
            }))
    })).description(desc)
}

fn agy_input(app: &Entity<AppState>, title: &'static str, desc: &'static str, key: &'static str, placeholder: &'static str, read: fn(&AgyLinkSettings) -> String, cmd_prefix: &'static str, empty_arg: &'static str) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    SettingItem::new(title, SettingField::render(move |_, window, cx| {
        struct AgyTextFieldState { input: Entity<InputState>, last_synced: String, _sub: gpui_kit::Subscription }
        let current_val = ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or_default();
        let state_entity = window.use_keyed_state(SharedString::from(key), cx, {
            let (initial, app_w) = (current_val.clone(), aw.clone());
            move |window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()).placeholder(placeholder));
                let _sub = cx.subscribe(&input, move |_, inp, ev: &InputEvent, cx| {
                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        let val = inp.read(cx).value().trim().to_string();
                        let arg = if val.is_empty() { empty_arg } else { val.as_str() };
                        app_w.update(cx, |s, cx| s.send_agy_command(format!("{cmd_prefix} {arg}"), cx));
                    }
                });
                AgyTextFieldState { input, last_synced: initial, _sub }
            }
        });
        state_entity.update(cx, |st, cx| {
            if !st.input.read(cx).focus_handle(cx).is_focused(window) && st.last_synced != current_val {
                st.last_synced = current_val.clone();
                st.input.update(cx, |inp, cx| inp.set_value(current_val.clone(), window, cx));
            }
        });
        Input::new(&state_entity.read(cx).input).small().w(SETTINGS_DROPDOWN_W)
    })).description(desc)
}

pub fn antigravity_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let is_zh = locale == AppLocale::ZhCn;
    let t = move |en: &'static str, zh: &'static str| if is_zh { zh } else { en };
    let opts = move |pairs: &[(&str, &str, &str)]| -> Vec<(SharedString, SharedString)> {
        pairs.iter().map(|(k, en, zh)| (SharedString::from((*k).to_string()), SharedString::from(if is_zh { *zh } else { *en }.to_string()))).collect()
    };
    let (agy_state, agy_loading, agy_copy_pending, agy_auth_copied, details_id) = {
        let s = app_state.read(cx);
        (s.agy_link_state.clone(), s.agy_link_loading, s.agy_link_copy_auth_url_pending, s.agy_link_auth_copied, s.agy_link_details_account_id.clone())
    };

    let app_actions = app_state.clone();
    let mut pool_group = SettingGroup::new().title(t("Account Pool & Quotas", "账号池与配额"))
        .item(SettingItem::new(t("Account Actions", "账号操作"), SettingField::render(move |_, _, _| {
            let app_cp = app_actions.clone();
            let app_rf = app_actions.clone();
            h_flex().w_full().justify_end().gap_2().flex_wrap().items_center()
                .child(agy_cmd_btn("settings-agy-add-oauth", t("Add Account", "添加账号"), None, "/agy add", &app_actions).primary().icon(IconName::Plus))
                .child(Button::new("settings-agy-copy-auth-url").outline().small().icon(if agy_auth_copied { IconName::Check } else { IconName::Copy })
                    .loading(agy_copy_pending).disabled(agy_copy_pending)
                    .label(if agy_auth_copied { t("Copied Link", "已复制链接") } else { t("Copy Login Link", "复制登录链接") })
                    .tooltip(t("Copy Google OAuth login URL to open in another browser", "复制 Google OAuth 登录链接以在其他浏览器打开"))
                    .on_click(move |_, _, cx| app_cp.update(cx, |s, cx| s.copy_agy_auth_url(cx))))
                .child(Button::new("settings-agy-refresh").outline().small().icon(IconName::RefreshCw).loading(agy_loading).disabled(agy_loading)
                    .label(tr(locale, "common.refresh"))
                    .on_click(move |_, _, cx| app_rf.update(cx, |s, cx| s.send_agy_command("/agy refresh".into(), cx))))
                .child(agy_cmd_btn("settings-agy-clear-cd", t("Clear Cooldowns", "清除冷却"), None, "/agy clear-cooldown", &app_actions))
        })));

    if let Some(ref st) = agy_state {
        if let Some(ref reason) = st.dormant_reason {
            pool_group = pool_group.item(SettingItem::new(
                if is_zh { "扩展已休眠" } else { "Extension Dormant" },
                SettingField::render(move |_, _, _| color_tag(ColorName::Red, if is_zh { "被封禁/休眠" } else { "Dormant" })),
            ).description(reason.clone()));
        }
        if st.accounts.is_empty() {
            pool_group = pool_group.item(SettingItem::new(
                if is_zh { "暂无账号" } else { "No Accounts" },
                SettingField::render(move |_, _, _| color_tag(ColorName::Gray, if is_zh { "空" } else { "Empty" })),
            ));
        } else {
            for (idx, acc) in st.accounts.iter().enumerate() {
                let is_dup = acc.email.as_deref().is_some_and(|e| {
                    let norm = e.trim().to_lowercase();
                    !norm.is_empty() && st.accounts.iter().filter(|o| o.email.as_deref().is_some_and(|oe| oe.trim().to_lowercase() == norm)).count() > 1
                });
                let is_details_open = details_id.as_deref() == Some(acc.id.as_str());
                pool_group = pool_group.item(render_agy_account_card(idx, acc.clone(), is_dup, is_details_open, agy_loading, agy_copy_pending, is_zh, app_state.clone()));
            }
        }
    } else {
        pool_group = pool_group.item(SettingItem::new(
            if is_zh { "正在加载 Antigravity 账号池" } else { "Loading Antigravity Pool" },
            SettingField::render(move |_, _, _| {
                h_flex().gap_2().items_center().child(loading_spinner()).child(div().text_xs().child(
                    if agy_loading {
                        if is_zh { "刷新中…" } else { "Refreshing…" }
                    } else if is_zh {
                        "连接中…"
                    } else {
                        "Connecting…"
                    },
                ))
            }),
        ).description(if is_zh {
            "正在等待 pi-agy-link 扩展上报账号池与配额信息…"
        } else {
            "Waiting for pi-agy-link extension to report account pool and quotas…"
        }));
    }

    let rotation_group = SettingGroup::new().title(t("Auto-Switch & Pool Rotation", "自动切换与账号池轮询"))
        .item(agy_dropdown(&app_state, t("Pool Rotation Mode", "账号池轮询模式"), t("Sequential sticks to primary until 429/quota depletion; Round-Robin rotates across ready accounts.", "顺序模式优先使用主账号直到限流或配额耗尽；轮询模式在可用账号间均衡切换。"), opts(&[("sequential", "Sequential (Primary + Fallback)", "顺序（主账号优先 + 故障切换）"), ("round-robin", "Round-Robin (Load Balance)", "轮询（负载均衡）")]), |s| SharedString::from(s.mode.clone()), "sequential", "/agy mode"))
        .item(agy_switch(&app_state, t("Auto Fallback Model", "自动回退模型"), t("Automatically fall back to an available lower-tier model when the active model is exhausted.", "当前模型配额耗尽时自动回退到可用的低一档模型。"), false, |s| s.auto_fallback_model, "/agy auto-fallback"))
        .item(agy_switch_btn(&app_state, t("Auto 7-Day Quota Warmup", "自动 7 天配额预热"), t("Send a minimal probe on cold start or reset window to activate the upstream quota timer.", "冷启动或配额重置窗口时发送轻量探测以激活上游配额计时器。"), "agy-warmup-run-now", t("Run Now", "立即执行"), Some(t("Trigger a manual warmup probe across accounts (/agy warmup run)", "手动触发所有账号的预热探测 (/agy warmup run)")), "/agy warmup run", "agy-warmup-switch", |s| s.auto_warmup, "/agy warmup"))
        .item(agy_dropdown(&app_state, t("Warmup Windows", "预热配额窗口"), t("Which quota windows automatic warmup probes should target.", "自动预热探测所针对的配额时间窗口。"), opts(&[("weekly", "Weekly (7d)", "7 天周期 (Weekly)"), ("5h", "5-Hour Window", "5 小时窗口"), ("both", "Both (Weekly + 5h)", "全部（7 天 + 5 小时）")]), |s| SharedString::from(if s.warmup_windows.is_empty() { "weekly" } else { s.warmup_windows.as_str() }.to_string()), "weekly", "/agy warmup windows"))
        .item(agy_dropdown(&app_state, t("Warmup Fixed Interval", "固定预热间隔"), t("Optional periodic warmup interval in hours (4–168h, or Off).", "可选定时预热间隔（4–168 小时或关闭）。"), opts(&[("off", "Off", "关闭"), ("4", "Every 4h", "每 4 小时"), ("6", "Every 6h", "每 6 小时"), ("8", "Every 8h", "每 8 小时"), ("12", "Every 12h", "每 12 小时"), ("24", "Every 24h", "每 24 小时")]), |s| SharedString::from(if s.warmup_interval_hours == 0 { "off".into() } else { s.warmup_interval_hours.to_string() }), "off", "/agy warmup interval"))
        .item(agy_dropdown(&app_state, t("Warmup Max Probes / Run", "单次最大预热探测数"), t("Maximum number of warmup probes sent in a single sweep (0 = unlimited).", "单次扫描最多发送的预热探测请求数（0 = 不限制）。"), opts(&[("0", "Unlimited", "不限"), ("4", "4 probes", "4 次探测"), ("8", "8 probes", "8 次探测"), ("12", "12 probes", "12 次探测"), ("24", "24 probes", "24 次探测"), ("50", "50 probes", "50 次探测")]), |s| SharedString::from(s.warmup_max_probes_per_run.to_string()), "12", "/agy warmup max-probes"))
        .item(agy_input(&app_state, t("Warmup Daily Time (HH:MM)", "每日定时预热 (HH:MM)"), t("Optional 24-hour daily warmup schedule (e.g. 08:30). Clear to disable.", "可选 24 小时制每日预热时间（例如 08:30），清空即关闭。"), "agy-warmup-daily-input", t("08:30 (leave empty for off)", "08:30（留空关闭）"), |s| s.warmup_daily_time.clone(), "/agy warmup daily", "off"))
        .item(agy_input(&app_state, t("Warmup Timezone (IANA)", "每日预热时区 (IANA)"), t("Optional IANA timezone for daily warmup (e.g. Asia/Shanghai, UTC). Empty uses local timezone.", "每日预热使用的 IANA 时区（如 Asia/Shanghai、UTC），留空使用本地时区。"), "agy-warmup-tz-input", t("Asia/Shanghai (empty = local)", "Asia/Shanghai（留空为本地时区）"), |s| s.warmup_timezone.clone(), "/agy warmup timezone", "local"));

    let model_group = SettingGroup::new().title(t("Model Display & Thinking", "模型显示与思考"))
        .item(agy_switch(&app_state, t("Pool-Wide Model Catalog", "跨账号池模型目录"), t("Show the union of models supported by all enabled pool accounts in the model picker.", "在模型选择器中展示所有已启用账号支持模型的并集。"), false, |s| s.pool_wide_catalog, "/agy pool-wide"))
        .item(agy_dropdown(&app_state, t("Default Thinking Effort", "默认思考强度"), t("Default reasoning effort level passed to effort-capable Antigravity models.", "传递给支持思考档位的 Antigravity 模型的默认推理强度。"), opts(&[("default", "Model Default", "跟随模型默认"), ("low", "Low", "低"), ("medium", "Medium", "中"), ("high", "High", "高")]), |s| SharedString::from(if s.default_effort.is_empty() { "default" } else { s.default_effort.as_str() }.to_string()), "default", "/agy effort"));

    let visibility_models = agy_state.as_ref().map(|s| s.available_models.clone()).unwrap_or_default();
    let hidden_models_snapshot = agy_state.as_ref().map(|s| s.settings.hidden_models.clone()).unwrap_or_default();
    let (all_enabled_in_pi, pi_enabled_agy_ids) = {
        let s = app_state.read(cx);
        let has_agy_group = s.enabled_models_overview.providers.iter().any(|p| p.id == "agy-link");
        let enabled_ids: std::collections::HashSet<String> = s
            .enabled_models_overview
            .providers
            .iter()
            .find(|p| p.id == "agy-link")
            .map(|p| {
                p.models
                    .iter()
                    .filter(|m| m.enabled)
                    .map(|m| m.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        (s.enabled_models_overview.all_enabled || !has_agy_group, enabled_ids)
    };
    let app_hm_w = app_state.clone();
    let visibility_group = SettingGroup::new().title(t("Model Visibility", "模型可见性")).item(SettingItem::render(move |_, _, cx| {
        let (models, hidden, pi_enabled, app_hm_w) = (visibility_models.clone(), hidden_models_snapshot.clone(), pi_enabled_agy_ids.clone(), app_hm_w.clone());
        v_flex().w_full().rounded_md().border_1().border_color(cx.theme().border).overflow_hidden()
            .child(h_flex().w_full().px_3().py_1p5().bg(cx.theme().muted).border_b_1().border_color(cx.theme().border).text_xs().font_semibold().text_color(cx.theme().muted_foreground)
                .child(div().flex_1().child(if is_zh { "模型 ID" } else { "Model ID" }))
                .child(div().w(px(84.)).child(if is_zh { "状态" } else { "Status" }))
                .child(div().w(px(64.)).text_right().child(if is_zh { "显示" } else { "Visible" })))
            .child(v_flex().id("agy-model-visibility-table").w_full()
                .when(models.is_empty(), |el| el.child(div().px_3().py_4().text_xs().text_color(cx.theme().muted_foreground).child(
                    if is_zh { "暂未发现模型，请点击上方刷新账号池。" } else { "No models discovered yet. Refresh the account pool above." }
                )))
                .children(models.into_iter().enumerate().map(|(idx, model_id)| {
                    let is_hidden = hidden.iter().any(|h| h == &model_id);
                    let disabled_by_pi = !all_enabled_in_pi && !pi_enabled.contains(&model_id);
                    let is_visible = !is_hidden && !disabled_by_pi;
                    let (mid_write, app_hm_w) = (model_id.clone(), app_hm_w.clone());
                    h_flex().w_full().items_center().px_3().py_2().when(idx > 0, |el| el.border_t_1().border_color(cx.theme().border))
                        .child(div().flex_1().min_w_0().text_xs().font_medium().text_color(cx.theme().foreground).child(model_id))
                        .child(h_flex().w(px(84.)).items_center().child(
                            if is_hidden { Tag::secondary().small().child(if is_zh { "已隐藏" } else { "Hidden" }) }
                            else if disabled_by_pi { Tag::warning().small().child(if is_zh { "未启用" } else { "Disabled" }) }
                            else { Tag::primary().small().child(if is_zh { "已显示" } else { "Shown" }) }
                        ))
                        .child(h_flex().w(px(64.)).justify_end().child(Switch::new(("settings-agy-vis-sw", idx)).checked(is_visible).on_click(move |visible, _, cx| {
                            let mid = mid_write.clone();
                            app_hm_w.update(cx, |s, cx| {
                                let mut list = s.agy_link_state.as_ref().map(|st| st.settings.hidden_models.clone()).unwrap_or_default();
                                let was_hidden = list.iter().any(|h| h == &mid);
                                if *visible {
                                    if was_hidden {
                                        list.retain(|h| h != &mid);
                                        if let Some(st) = s.agy_link_state.as_mut() { st.settings.hidden_models = list.clone(); }
                                        s.sync_agy_selected_model_visibility(cx);
                                        s.send_agy_command(format!("/agy hidden-models {}", if list.is_empty() { "clear".into() } else { list.join(",") }), cx);
                                    }
                                    if !s.enabled_models_overview.all_enabled {
                                        let needs_enable = s
                                            .enabled_models_overview
                                            .providers
                                            .iter()
                                            .find(|p| p.id == "agy-link")
                                            .is_some_and(|p| {
                                                p.models
                                                    .iter()
                                                    .find(|m| m.id == mid)
                                                    .is_none_or(|m| !m.enabled)
                                            });
                                        if needs_enable {
                                            s.set_model_enabled(format!("agy-link/{mid}"), true, cx);
                                        }
                                    }
                                } else {
                                    if !was_hidden {
                                        list.push(mid);
                                        if let Some(st) = s.agy_link_state.as_mut() { st.settings.hidden_models = list.clone(); }
                                        s.sync_agy_selected_model_visibility(cx);
                                        s.send_agy_command(format!("/agy hidden-models {}", if list.is_empty() { "clear".into() } else { list.join(",") }), cx);
                                    }
                                }
                            });
                        })))
                })))
    }));

    let mut img_model_options = opts(&[("default", "Default (Gemini Flash)", "默认 (Gemini Flash)")]);
    if let Some(ref st) = agy_state {
        img_model_options.extend(st.available_models.iter().map(|m| (SharedString::from(m.clone()), SharedString::from(m.clone()))));
    }
    let image_group = SettingGroup::new().title(t("Image Generation", "图像生成"))
        .item(agy_dropdown(&app_state, t("Image Generation Model", "生图模型"), t("Model that drives generate_image calls.", "用于执行图像生成调用的模型。"), img_model_options, |s| SharedString::from(if s.image_model.is_empty() { "default" } else { s.image_model.as_str() }.to_string()), "default", "/agy image-model"))
        .item(agy_dropdown(&app_state, t("Image Thinking Effort", "生图思考强度"), t("Reasoning effort used for the image generation prompt hop.", "生图提示词阶段的推理思考强度。"), opts(&[("low", "Low (Fast)", "低（快速）"), ("medium", "Medium", "中"), ("high", "High", "高")]), |s| SharedString::from(s.image_effort.clone()), "low", "/agy image-effort"))
        .item(agy_dropdown(&app_state, t("Image Generation Timeout", "生图超时时间"), t("Wall-clock timeout cap for a single image generation run.", "单次图像生成任务的挂钟超时上限。"), opts(&[("120", "120 seconds", "120 秒"), ("240", "240 seconds", "240 秒"), ("360", "360 seconds", "360 秒"), ("600", "600 seconds", "600 秒")]), |s| SharedString::from((s.image_timeout_ms / 1000).max(10).to_string()), "240", "/agy image-timeout"))
        .item(agy_dropdown(&app_state, t("Image Generation Retries", "生图重试次数"), t("Extra retry attempts after a retryable image generation failure.", "遇到可重试的生图错误后的额外重试次数。"), opts(&[("0", "0 retries", "不重试"), ("1", "1 retry", "1 次重试"), ("2", "2 retries", "2 次重试"), ("3", "3 retries", "3 次重试")]), |s| SharedString::from(s.image_retries.to_string()), "1", "/agy image-retries"))
        .item(agy_switch(&app_state, t("In-Session agy_image Tool", "会话内 agy_image 工具"), t("Expose the agy_image tool to Pi models so they can generate or edit images mid-conversation.", "向 Pi 模型暴露 agy_image 工具以便在对话中生成或编辑图片。"), false, |s| s.image_tool, "/agy image-tool"));

    let acp_desc = agy_state.as_ref().filter(|st| st.settings.transport == "acp").map(|st| {
        let mut extra = Vec::new();
        for (lbl, n) in [
            (if is_zh { "排空中" } else { "draining" }, st.settings.acp_draining_processes),
            (if is_zh { "游离" } else { "stray" }, st.settings.acp_stray_processes),
            (if is_zh { "槽位覆盖" } else { "slot overwrites" }, st.settings.acp_slot_overwrite_detected_count),
        ] {
            if n > 0 { extra.push(format!("{lbl}: {n}")); }
        }
        let suffix = if extra.is_empty() { String::new() } else { format!(", {}", extra.join(", ")) };
        if is_zh {
            format!("选择每轮独立启动 CLI 或复用常驻 ACP 会话池（活跃进程: {}，会话: {}{suffix}）。", st.settings.acp_active_processes, st.settings.acp_sessions)
        } else {
            format!("Choose between per-turn CLI spawns and persistent ACP sessions (active processes: {}, sessions: {}{suffix}).", st.settings.acp_active_processes, st.settings.acp_sessions)
        }
    }).unwrap_or_else(|| t("Choose between per-turn CLI spawns and persistent ACP sessions (reduces turn startup latency).", "选择每轮启动 CLI 或使用常驻 ACP 会话（可降低首字延迟）。").to_string());

    let cache_desc = agy_state.as_ref().and_then(|s| s.settings.cache_stats.as_ref()).map(|cs| {
        if cs.today.turns > 0 {
            let rate = cs.today.hit_percent.map(|r| format!("{r:.1}%")).unwrap_or_else(|| "—".into());
            let last_str = cs.last.as_ref().and_then(|l| l.hit_percent).map(|r| {
                if is_zh { format!("，上一轮: {r:.1}%") } else { format!(", last turn: {r:.1}%") }
            }).unwrap_or_default();
            if is_zh {
                format!("今日共统计 {} 次 ACP 对话轮次 — 缓存命中率: {rate}{last_str}。", cs.today.turns)
            } else {
                format!("Prompt cache telemetry today across {} ACP turn(s) — hit rate: {rate}{last_str}.", cs.today.turns)
            }
        } else {
            t("Prompt cache telemetry for persistent ACP turns (no turns recorded today).", "常驻 ACP 会话提示词缓存统计（今日暂无记录）。").into()
        }
    }).unwrap_or_else(|| t("Prompt cache telemetry for persistent ACP turns.", "常驻 ACP 会话提示词缓存统计。").into());

    let app_cache = app_state.clone();
    let exec_group = SettingGroup::new().title(t("Proxy & Execution", "代理与执行"))
        .item(agy_dropdown(&app_state, t("Transport Mode", "传输模式"), acp_desc, opts(&[("cli", "CLI (Per-Turn Spawn)", "CLI（每轮拉起进程）"), ("acp", "ACP (Persistent Pool)", "ACP（常驻进程池）")]), |s| SharedString::from(s.transport.clone()), "cli", "/agy transport"))
        .item(SettingItem::new(t("ACP Cache Metrics", "ACP 缓存统计"), SettingField::render(move |_, _, _| {
            h_flex().items_center().gap_2()
                .child(agy_cmd_btn("agy-cache-status-btn", t("Report", "查看报告"), Some(t("Print detailed ACP cache metrics (/agy cache-status)", "输出详细 ACP 缓存指标 (/agy cache-status)")), "/agy cache-status", &app_cache))
                .child(agy_cmd_btn("agy-cache-reset-btn", t("Reset", "重置"), Some(t("Reset ACP cache metrics (/agy cache reset)", "重置 ACP 缓存统计 (/agy cache reset)")), "/agy cache reset", &app_cache))
        })).description(cache_desc))
        .item(agy_switch(&app_state, t("Terminal Sandbox", "终端沙盒"), t("Pass --sandbox to agy CLI turns to isolate shell tool execution.", "为 agy CLI 传递 --sandbox 以隔离 Shell 工具执行。"), false, |s| s.sandbox, "/agy sandbox"))
        .item(agy_switch_btn(&app_state, t("Sync Account Customizations", "同步账号自定义配置"), t("Mirror primary home plugins, skills, and agents into isolated pool accounts.", "将主目录的插件、技能与子代理镜像到隔离的账号槽位。"), "agy-sync-eco-now-btn", t("Sync Now", "立即同步"), None, "/agy sync-ecosystem run", "agy-sync-eco-sw", |s| s.sync_account_customizations, "/agy sync-ecosystem"))
        .item(agy_input(&app_state, t("Global Upstream Proxy", "全局上游代理"), t("Global HTTP/SOCKS5 proxy URL or IP:port for agy spawns and Google quota API calls (leave empty for direct).", "用于 agy 与 Google 配额接口的全局 HTTP/SOCKS5 代理（留空直连）。"), "agy-global-proxy-input", "http://127.0.0.1:7890", |s| s.proxy_url.clone(), "/agy proxy-global", "clear"))
        .item(agy_dropdown(&app_state, t("Permission Mode", "权限模式"), t("Tool permission mode passed to agy CLI turns.", "传递给 agy CLI 对话轮次的工具权限模式。"), opts(&[("skip", "skip (Full Auto)", "skip（全自动）"), ("accept-edits", "accept-edits", "accept-edits（自动接受编辑）"), ("plan", "plan (Read-Only)", "plan（只读规划）")]), |s| SharedString::from(s.permission_mode.clone()), "skip", "/agy permission"))
        .item(agy_switch(&app_state, t("Same-Account Parallel Sessions", "同账号并发会话"), t("Allow multiple sessions sharing the same account to run agy in parallel.", "允许共享同一账号的多个会话并行运行 agy。"), false, |s| s.parallel_same_account, "/agy parallel"))
        .item(agy_dropdown(&app_state, t("Max Concurrent Streams", "最大并发流数"), t("Cap concurrent agy request streams across sessions.", "限制跨会话同时进行的 agy 请求流数量。"), opts(&[("0", "Unlimited", "不限"), ("2", "2 streams", "2 路并发"), ("4", "4 streams", "4 路并发"), ("8", "8 streams", "8 路并发")]), |s| SharedString::from(s.max_concurrent.to_string()), "0", "/agy max-concurrent"))
        .item(agy_switch(&app_state, t("Suppress agy CLI Auto-Update", "禁止 agy CLI 自动更新"), t("Prevent agy CLI background auto-updater from spawning extra child processes.", "阻止 agy CLI 后台自动更新器拉起额外子进程。"), false, |s| s.suppress_agy_auto_update, "/agy suppress-update"));

    let mut agy_plugins_group = SettingGroup::new().title(t("AGY Plugins", "AGY 插件")).item({
        let app_inst = app_state.clone();
        SettingItem::new(tr(locale, "settings.pluginManagement"), SettingField::render(move |_, window, cx| {
            let is_busy = app_inst.read(cx).agy_link_loading;
            let show_input = window.use_keyed_state(SharedString::from("agy-plugin-show-install-row"), cx, |_, _| false);
            let input_state = window.use_keyed_state(SharedString::from("agy-plugin-install-input"), cx, |window, cx| {
                cx.new(|cx| InputState::new(window, cx).placeholder(if is_zh { "Git 仓库地址或本地插件目录…" } else { "Git URL or local plugin directory…" }))
            });
            let is_open = *show_input.read(cx);
            let inp_entity = input_state.read(cx).clone();
            let (inp_for_btn, app_for_btn, app_for_ref) = (inp_entity.clone(), app_inst.clone(), app_inst.clone());
            let (show_for_toggle, show_for_submit) = (show_input.clone(), show_input.clone());
            h_flex().w_full().justify_end().items_center().gap_2()
                .when(is_open, |el| {
                    el.child(Input::new(&inp_entity).small().w(px(220.))).child(
                        Button::new("agy-plugin-install-submit").primary().small().h(px(28.)).label(if is_zh { "安装" } else { "Install" }).loading(is_busy).disabled(is_busy).on_click(move |_, window, cx| {
                            let val = inp_for_btn.read(cx).value().trim().to_string();
                            if val.is_empty() { return; }
                            app_for_btn.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command(format!("/agy plugin install {val}"), cx); });
                            inp_for_btn.update(cx, |st, cx| st.set_value("", window, cx));
                            show_for_submit.update(cx, |v, _| *v = false);
                        }),
                    )
                })
                .when(!is_open, |el| {
                    el.child(Button::new("agy-plugin-add-btn").primary().small().h(px(28.)).w(SETTINGS_BTN_W).icon(IconName::Plus).label(tr(locale, "settings.add")).disabled(is_busy).on_click(move |_, _, cx| {
                        show_for_toggle.update(cx, |v, cx| { *v = true; cx.notify(); });
                    }))
                })
                .child(Button::new("agy-plugin-refresh-btn").outline().small().h(px(28.)).w(SETTINGS_BTN_W).disabled(is_busy).loading(is_busy).loading_icon(Icon::new(crate::icons::LoaderCircleIcon)).icon(IconName::RefreshCw).label(tr(locale, "common.refresh")).on_click(move |_, _, cx| {
                    app_for_ref.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command("/agy refresh".into(), cx); });
                }))
        }))
    });

    let all_agy_plugins = agy_state.as_ref().map(|s| s.settings.plugins.clone()).unwrap_or_default();
    if all_agy_plugins.is_empty() {
        agy_plugins_group = agy_plugins_group.item(empty_count_item(locale));
    } else {
        for (idx, plugin) in all_agy_plugins.into_iter().enumerate() {
            let pname = plugin.name.clone();
            let display = plugin.display_name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| plugin.name.clone());
            let source_tag = match plugin.source.as_deref() {
                Some("bundled") => t("Bundled", "内置"),
                Some("github") => "GitHub",
                Some("external") => t("Local", "本地"),
                _ => t("Plugin", "插件"),
            };
            let (is_external, is_installed, desc, app_btn) = (plugin.source.as_deref() == Some("external"), plugin.installed || plugin.enabled, plugin.description.clone(), app_state.clone());
            agy_plugins_group = agy_plugins_group.item(SettingItem::render(move |_, _, cx| {
                let is_busy = app_btn.read(cx).agy_link_loading;
                let (app_click, target_name, display, desc) = (app_btn.clone(), pname.clone(), display.clone(), desc.clone());
                h_flex().w_full().items_center().justify_between().gap_3().py_1()
                    .child(v_flex().flex_1().min_w_0().gap_1()
                        .child(h_flex().items_center().gap_1p5()
                            .child(div().text_sm().font_medium().text_color(cx.theme().foreground).truncate().child(SharedString::from(display)))
                            .child(Tag::secondary().xsmall().child(source_tag))
                            .child(if is_installed {
                                Tag::success().xsmall().child(if plugin.enabled { if is_zh { "已安装" } else { "Installed" } } else if is_zh { "已禁用" } else { "Disabled" })
                            } else {
                                Tag::secondary().xsmall().child(if is_zh { "未安装" } else { "Not Installed" })
                            }))
                        .when(!desc.trim().is_empty(), |el| el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(desc)))))
                    .child(if is_installed {
                        Button::new(("agy-plugin-uninstall", idx)).ghost().small().h(px(28.)).icon(Icon::new(crate::icons::TrashIcon)).text_color(cx.theme().danger)
                            .tooltip(if is_zh { "卸载" } else { "Uninstall" }).disabled(is_busy)
                            .on_click(move |_, _, cx| { let n = target_name.clone(); app_click.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command(format!("/agy plugin disable {n}"), cx); }); }).into_any_element()
                    } else if !is_external {
                        Button::new(("agy-plugin-install", idx)).primary().small().h(px(28.)).icon(IconName::Plus)
                            .label(if is_zh { "安装" } else { "Install" }).loading(is_busy).disabled(is_busy)
                            .on_click(move |_, _, cx| { let n = target_name.clone(); app_click.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command(format!("/agy plugin enable {n}"), cx); }); }).into_any_element()
                    } else { div().into_any_element() })
            }));
        }
    }

    let agy_cli_group = SettingGroup::new().title(t("agy-cli settings", "agy-cli 设置"))
        .item(agy_dropdown(&app_state, t("Auto-Compact Threshold", "自动压缩阈值"), t("Override agy's internal 256K auto-compaction budget via AGY_CLI_AUTO_COMPACT_OVERRIDE (also updates Pi's reported context window).", "通过 AGY_CLI_AUTO_COMPACT_OVERRIDE 覆盖 agy 内置 256K 自动压缩阈值（同步更新 Pi 上报的上下文窗口）。"), opts(&[("default", "Default (256K)", "默认 (256K)"), ("512k", "512K", "512K"), ("850k", "850K", "850K"), ("900k", "900K (Recommended)", "900K（推荐）"), ("1m", "1M", "1M")]), |s| SharedString::from(match s.auto_compact_override { 512_000 => "512k", 850_000 => "850k", 900_000 => "900k", 1_000_000 => "1m", _ => "default" }), "default", "/agy compact-limit"))
        .item(agy_dropdown(&app_state, t("Prompt Max Bytes", "提示词最大字节数"), t("Maximum UTF-8 byte budget for agy prompts before trimming/spilling context (/agy prompt-max-bytes; 0 = unlimited).", "触发裁剪或溢写前的 agy 提示词最大 UTF-8 字节预算 (/agy prompt-max-bytes；0 = 不限制)。"), opts(&[("default", "Default (150 KB)", "默认 (150 KB)"), ("300k", "300 KB", "300 KB"), ("512k", "512 KB", "512 KB"), ("1m", "1 MB", "1 MB"), ("2m", "2 MB", "2 MB"), ("0", "Unlimited (0)", "不限 (0)")]), |s| SharedString::from(match s.prompt_max_bytes { 0 => "0", 300_000 | 307_200 => "300k", 512_000 | 524_288 => "512k", 1_000_000 | 1_048_576 => "1m", 2_000_000 | 2_097_152 => "2m", _ => "default" }), "default", "/agy prompt-max-bytes"))
        .item(agy_dropdown(&app_state, t("Model API Max Retries", "模型 API 最大重试次数"), t("Inject AGY_CLI_MODEL_API_MAX_RETRIES to improve resilience against transient network failures.", "注入 AGY_CLI_MODEL_API_MAX_RETRIES 以提升瞬时网络故障下的重试容错能力。"), opts(&[("0", "0 (agy default)", "0（agy 默认）"), ("1", "1", "1"), ("3", "3 (Recommended)", "3（推荐）"), ("5", "5", "5"), ("8", "8", "8"), ("10", "10", "10")]), |s| SharedString::from(s.model_api_max_retries.to_string()), "3", "/agy net retries"))
        .item(agy_switch(&app_state, t("Slim Execution Guardrails", "精简执行护栏"), t("Pass --disable-slash-commands in print mode and prepend concise execution guardrails.", "Print 模式下传入 --disable-slash-commands 并注入精简执行护栏。"), true, |s| s.slim_prompt_rules, "/agy slim"))
        .item(agy_input(&app_state, t("Custom Agent (--agent)", "自定义代理 (--agent)"), t("Optional custom agy agent profile name passed via --agent (leave blank for default).", "通过 --agent 传入的可选自定义代理配置名（留空使用默认）。"), "agy-custom-agent-input", t("default", "默认"), |s| s.agent.clone(), "/agy agent", "clear"))
        .item(agy_input(&app_state, t("CLI Settings Override (--settings)", "CLI 设置覆盖 (--settings)"), t("Optional path or inline JSON object forwarded via --settings.", "通过 --settings 传入的可选文件路径或内联 JSON 对象。"), "agy-cli-settings-input", t("path or JSON", "路径或 JSON"), |s| s.agy_settings.clone(), "/agy settings", "clear"));

    let mut orch_model_options = opts(&[("auto", "Auto (agy default)", "自动（agy 默认）")]);
    if let Some(ref st) = agy_state {
        orch_model_options.extend(st.available_models.iter().map(|m| (SharedString::from(m.clone()), SharedString::from(m.clone()))));
    }
    let orch_effort_options = opts(&[("default", "Default", "默认"), ("minimal", "Minimal", "极简"), ("low", "Low", "低"), ("medium", "Medium", "中"), ("high", "High", "高"), ("max", "Max", "最高")]);
    let app_orch_clear = app_state.clone();
    let orchestrator_group = SettingGroup::new().title(t("Orchestrator Overrides", "编排器模型覆盖"))
        .item(agy_dropdown(&app_state, t("Planner Model", "规划模型 (Planner)"), t("Override the planner model used by Antigravity orchestrator models.", "覆盖 Antigravity 编排模型所使用的规划器模型。"), orch_model_options.clone(), |s| SharedString::from(if s.orchestrator_planner_model.is_empty() { "auto" } else { s.orchestrator_planner_model.as_str() }.to_string()), "auto", "/agy orchestrator planner"))
        .item(agy_dropdown(&app_state, t("Planner Thinking Effort", "规划思考强度"), t("Thinking effort for the orchestrator planner stage.", "编排器规划阶段的思考强度。"), orch_effort_options.clone(), |s| SharedString::from(if s.orchestrator_planner_effort.is_empty() { "default" } else { s.orchestrator_planner_effort.as_str() }.to_string()), "default", "/agy orchestrator planner-effort"))
        .item(agy_dropdown(&app_state, t("Executor Model", "执行模型 (Executor)"), t("Override the executor model used by Antigravity orchestrator models.", "覆盖 Antigravity 编排模型所使用的执行器模型。"), orch_model_options, |s| SharedString::from(if s.orchestrator_executor_model.is_empty() { "auto" } else { s.orchestrator_executor_model.as_str() }.to_string()), "auto", "/agy orchestrator executor"))
        .item(agy_dropdown(&app_state, t("Executor Thinking Effort", "执行思考强度"), t("Thinking effort for the orchestrator executor stage.", "编排器执行阶段的思考强度。"), orch_effort_options, |s| SharedString::from(if s.orchestrator_executor_effort.is_empty() { "default" } else { s.orchestrator_executor_effort.as_str() }.to_string()), "default", "/agy orchestrator executor-effort"))
        .item(SettingItem::new(t("Reset Orchestrator Overrides", "重置编排器覆盖"), SettingField::render(move |_, _, _| {
            agy_cmd_btn("agy-orch-clear-btn", t("Reset to Default", "恢复默认"), None, "/agy orchestrator clear", &app_orch_clear)
        })));

    SettingPage::new("Antigravity").icon(IconName::Bot)
        .group(pool_group).group(rotation_group).group(model_group).group(orchestrator_group)
        .group(visibility_group).group(image_group).group(exec_group).group(agy_cli_group).group(agy_plugins_group)
}
