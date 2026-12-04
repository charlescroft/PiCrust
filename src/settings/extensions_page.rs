use crate::app_state::{AppState, SettingsAddKind};
use crate::client::types::AgyLinkAccount;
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
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use serde_json::json;

fn loading_spinner() -> Spinner {
    Spinner::new().xsmall().icon(Icon::new(crate::icons::LoaderCircleIcon))
}

fn tag_badge(label: impl Into<SharedString>) -> Tag { Tag::secondary().small().child(label.into()) }

fn color_tag(color: ColorName, label: impl Into<SharedString>) -> Tag {
    Tag::color(color).small().child(label.into())
}

fn deleting_badge(cx: &App) -> impl IntoElement {
    h_flex().items_center().gap_1p5().px_2().child(loading_spinner())
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("删除中…"))
}

fn empty_count_item(locale: AppLocale) -> SettingItem {
    SettingItem::new(tr(locale, "settings.emptySidecar"), SettingField::render(|_, _, _| tag_badge("0")))
}

fn add_button(id: &'static str, locale: AppLocale, app: &Entity<AppState>, kind: SettingsAddKind) -> Button {
    let app = app.clone();
    Button::new(id).primary().small().h(px(28.)).w(SETTINGS_BTN_W).icon(IconName::Plus)
        .label(tr(locale, "settings.add"))
        .on_click(move |_, _, cx| {
            let kind = kind.clone();
            app.update(cx, |s, cx| { s.settings_add_kind = Some(kind); cx.notify(); });
        })
}

fn info_icon_btn(id: impl Into<ElementId>, locale: AppLocale, app: &Entity<AppState>, kind: SettingsAddKind) -> Button {
    let app = app.clone();
    Button::new(id).ghost().xsmall().h(px(22.)).w(px(22.)).icon(IconName::Info)
        .tooltip(tr(locale, "settings.details"))
        .on_click(move |_, _, cx| {
            let kind = kind.clone();
            app.update(cx, |st, cx| { st.settings_add_kind = Some(kind); cx.notify(); });
        })
}

fn finish_ext_op(s: &mut AppState, op: &str, cx: &mut Context<AppState>) {
    s.end_async_op(op, cx);
    let msg = tr(s.locale, "toast.extensionUpdated");
    s.show_success_toast(msg, cx);
}

fn async_toggle_switch(
    id: impl Into<ElementId>,
    checked: bool,
    pending: bool,
    disabled: bool,
    on_click: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex().items_center().gap_1p5()
        .when(pending, |el| el.child(loading_spinner()))
        .child(Switch::new(id).checked(checked).disabled(disabled || pending).on_click(on_click))
}

pub fn subagents_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let state = app_state.read(cx);
    let profiles = state.subagents.clone();
    let max_conc = state.subagent_max_concurrent;
    let (app_builtin, app_add_sub) = (app_state.clone(), app_state.clone());

    let settings_group = SettingGroup::new()
        .title(tr(locale, "settings.subagents"))
        .item(SettingItem::new(
            tr(locale, "settings.builtInSubagents"),
            SettingField::render(move |_, _, cx| {
                let (checked, is_pending) = {
                    let s = app_builtin.read(cx);
                    (s.subagent_built_in_enabled, s.is_async_op_pending("subagent:builtin"))
                };
                let app_w = app_builtin.clone();
                async_toggle_switch("subagent-builtin-switch", checked, is_pending, false, move |val, _, cx| {
                    let val = *val;
                    app_w.update(cx, |s, cx| {
                        if !s.begin_async_op("subagent:builtin", cx) { return; }
                        s.subagent_built_in_enabled = val;
                        let _ = crate::client::local_store::save_subagent_settings_local(val, s.subagent_max_concurrent, None);
                        if s.sidecar_connected {
                            let (client, entity) = (s.client.clone(), cx.entity().clone());
                            cx.spawn(async move |_, cx| {
                                let _ = client.set_subagent_settings(json!({ "enabled": val })).await;
                                let _ = entity.update(cx, |s, cx| finish_ext_op(s, "subagent:builtin", cx));
                            }).detach();
                        } else {
                            finish_ext_op(s, "subagent:builtin", cx);
                        }
                        cx.notify();
                    });
                })
            }),
        ))
        .item(SettingItem::new(
            tr(locale, "settings.maxConcurrentSubagents"),
            SettingField::render(move |_, _, _| tag_badge(format_commas(max_conc))),
        ))
        .item(SettingItem::new(
            tr(locale, "settings.addSubagent"),
            SettingField::render(move |_, _, _| add_button("add-subagent-btn", locale, &app_add_sub, SettingsAddKind::SubagentProfile)),
        ));

    let mut group = SettingGroup::new().title(tr(locale, "settings.subagentProfiles"));
    if profiles.is_empty() {
        group = group.item(empty_count_item(locale));
    } else {
        for p in profiles {
            let (name, scope) = (p.name.clone(), p.scope.clone());
            let title = p.display_name.clone().unwrap_or_else(|| p.name.clone());
            let model_str = p.model.clone().unwrap_or_default();
            let desc_for_search = format!("{scope} · {model_str} · {}", p.description);
            let desc = if model_str.is_empty() { scope.clone() } else { model_str };
            let app = app_state.clone();

            group = group.item(
                SettingItem::new(
                    SharedString::from(title),
                    SettingField::render(move |_, _, cx| {
                        let op_key = format!("subagent:toggle:{scope}:{name}");
                        let (checked, is_pending) = {
                            let s = app.read(cx);
                            let en = s.subagents.iter().find(|x| x.name == name && x.scope == scope).map(|x| x.enabled).unwrap_or(true);
                            (en, s.is_async_op_pending(&op_key))
                        };
                        let (n, sc, app_w) = (name.clone(), scope.clone(), app.clone());
                        async_toggle_switch(
                            SharedString::from(format!("subagent-sw-{scope}-{name}")),
                            checked, is_pending, false,
                            move |val, _, cx| {
                                let (val, n, sc, op) = (*val, n.clone(), sc.clone(), op_key.clone());
                                app_w.update(cx, |s, cx| {
                                    if !s.begin_async_op(op.clone(), cx) { return; }
                                    if let Some(t) = s.subagents.iter_mut().find(|x| x.name == n && x.scope == sc) { t.enabled = val; }
                                    let cwd = s.active_cwd.to_string_lossy().into_owned();
                                    let payload = json!({ "cwd": cwd, "scope": sc, "name": n, "enabled": val });
                                    let _ = crate::client::local_store::save_subagent_profile_local(Some(&cwd), &payload);
                                    if s.sidecar_connected {
                                        let (client, entity) = (s.client.clone(), cx.entity().clone());
                                        cx.spawn(async move |_, cx| {
                                            let _ = client.toggle_subagent_profile(payload).await;
                                            let _ = entity.update(cx, |s, cx| finish_ext_op(s, &op, cx));
                                        }).detach();
                                    } else {
                                        finish_ext_op(s, &op, cx);
                                    }
                                    cx.notify();
                                });
                            },
                        )
                    }),
                )
                .description(desc)
                .keywords([desc_for_search]),
            );
        }
    }

    SettingPage::new(tr(locale, "settings.subagents")).icon(IconName::Bot).group(settings_group).group(group)
}

pub fn skills_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let skills = app_state.read(cx).skills.clone();
    let app_add_skill = app_state.clone();
    let mut group = SettingGroup::new()
        .title(tr(locale, "settings.skillsTitle"))
        .item(SettingItem::new(
            tr(locale, "settings.installSkill"),
            SettingField::render(move |_, _, _| add_button("add-skill-btn", locale, &app_add_skill, SettingsAddKind::Skill)),
        ));

    if skills.is_empty() {
        group = group.item(empty_count_item(locale));
    } else {
        for s in skills {
            let (desc, source_for_search, app) = (s.description.clone(), s.source.clone(), app_state.clone());
            group = group.item(
                SettingItem::render(move |_, _, cx| {
                    let skill_op = format!("skill:toggle:{}", s.name);
                    let (enabled, is_pending) = {
                        let st = app.read(cx);
                        let en = st.skills.iter().find(|x| x.name == s.name).map(|x| x.enabled).unwrap_or(true);
                        (en, st.is_async_op_pending(&skill_op))
                    };
                    let (app_w, n, fp) = (app.clone(), s.name.clone(), s.file_path.clone());
                    h_flex().w_full().items_center().justify_between().gap_2()
                        .child(
                            h_flex().items_center().gap_1p5()
                                .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(SharedString::from(s.name.clone())))
                                .child(info_icon_btn(SharedString::from(format!("skill-info-{}", s.name)), locale, &app, SettingsAddKind::SkillInfo(s.clone()))),
                        )
                        .child(
                            h_flex().items_center().gap_2()
                                .child(tag_badge(s.source.clone()))
                                .child(async_toggle_switch(
                                    SharedString::from(format!("skill-switch-{}", s.name)),
                                    enabled, is_pending, false,
                                    move |checked, _, cx| {
                                        let (val, n, fp, op) = (*checked, n.clone(), fp.clone(), skill_op.clone());
                                        app_w.update(cx, |st, cx| {
                                            if !st.begin_async_op(op.clone(), cx) { return; }
                                            if let Some(t) = st.skills.iter_mut().find(|x| x.name == n) {
                                                t.enabled = val;
                                                t.disable_model_invocation = !val;
                                            }
                                            if !fp.is_empty() {
                                                let _ = crate::client::local_store::toggle_skill_file_local(std::path::Path::new(&fp), !val);
                                            }
                                            if st.sidecar_connected && !fp.is_empty() {
                                                let (client, entity) = (st.client.clone(), cx.entity().clone());
                                                cx.spawn(async move |_, cx| {
                                                    let _ = client.toggle_skill(&fp, !val).await;
                                                    let _ = entity.update(cx, |s, cx| finish_ext_op(s, &op, cx));
                                                }).detach();
                                            } else {
                                                finish_ext_op(st, &op, cx);
                                            }
                                            cx.notify();
                                        });
                                    },
                                )),
                        )
                }).keywords([desc, source_for_search]),
            );
        }
    }

    SettingPage::new(tr(locale, "settings.skills")).icon(IconName::BookOpen).group(group)
}

pub fn plugins_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let plugins = app_state.read(cx).plugins.clone();
    let app_mgmt = app_state.clone();
    let mut group = SettingGroup::new()
        .title(tr(locale, "settings.pluginsTitle"))
        .item(SettingItem::new(
            tr(locale, "settings.pluginManagement"),
            SettingField::render(move |_, _, cx| {
                let is_upd = app_mgmt.read(cx).plugins_updating;
                let app_upd = app_mgmt.clone();
                h_flex().w_full().justify_end().gap_2()
                    .child(add_button("add-plugin-btn", locale, &app_mgmt, SettingsAddKind::Plugin))
                    .child(
                        Button::new("update-all-plugins-btn").outline().small().h(px(28.)).w(SETTINGS_BTN_W)
                            .disabled(is_upd).loading(is_upd).loading_icon(Icon::new(crate::icons::LoaderCircleIcon))
                            .icon(IconName::RefreshCw)
                            .label(if is_upd { tr(locale, "settings.updating") } else { tr(locale, "settings.updateAll") })
                            .on_click(move |_, _, cx| {
                                app_upd.update(cx, |s, cx| {
                                    if s.sidecar_connected && !s.plugins_updating {
                                        s.plugins_updating = true;
                                        cx.notify();
                                        let (client, entity) = (s.client.clone(), cx.entity().clone());
                                        let cwd = s.active_cwd.to_string_lossy().into_owned();
                                        cx.spawn(async move |_, cx| {
                                            let res = client.plugin_action(json!({ "cwd": cwd, "action": "update" })).await;
                                            let _ = entity.update(cx, |s, cx| {
                                                s.plugins_updating = false;
                                                if let Ok(val) = res { s.apply_plugins_response(&val); }
                                                cx.notify();
                                            });
                                        }).detach();
                                    }
                                });
                            }),
                    )
            }),
        ));

    if plugins.is_empty() {
        if app_state.read(cx).settings_loading {
            group = group.item(SettingItem::new(
                "Loading plugins…",
                SettingField::render(|_, _, _| Spinner::new().icon(Icon::new(crate::icons::LoaderCircleIcon))),
            ));
        } else {
            group = group.item(empty_count_item(locale));
        }
    } else {
        for (idx, p) in plugins.into_iter().enumerate() {
            let mut desc_parts = vec![p.scope.clone()];
            if !p.resource_summary.is_empty() { desc_parts.push(p.resource_summary.clone()); }
            if let Some(ref d) = p.description { if !d.is_empty() { desc_parts.push(d.clone()); } }
            let app = app_state.clone();
            group = group.item(
                SettingItem::render(move |_, _, cx| {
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
                        .child(
                            h_flex().items_center().gap_1p5()
                                .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(SharedString::from(p.name.clone())))
                                .child(info_icon_btn(("plugin-info-btn", idx), locale, &app, SettingsAddKind::PluginInfo(p.clone())))
                                .children(is_updating.then(|| loading_spinner().color(cx.theme().primary))),
                        )
                        .child(
                            h_flex().flex_wrap().justify_end().gap_2().items_center()
                                .child(tag_badge(src_kind))
                                .child(tag_badge(format!("v{}", p.version)))
                                .when(is_deleting, |el| el.child(deleting_badge(cx)))
                                .child(async_toggle_switch(
                                    SharedString::from(format!("plugin-sw-{idx}")),
                                    enabled_now, is_toggling, is_deleting,
                                    move |checked, _, cx| {
                                        let (next, src, sc, op) = (*checked, src_sw.clone(), sc_sw.clone(), plug_op.clone());
                                        app_sw.update(cx, |s, cx| {
                                            if !s.begin_async_op(op.clone(), cx) { return; }
                                            if let Some(t) = s.plugins.iter_mut().find(|x| x.source == src && x.scope == sc) {
                                                t.enabled = next;
                                                t.status = if next { "loaded" } else { "disabled" }.to_string();
                                            }
                                            if s.sidecar_connected {
                                                let (client, entity) = (s.client.clone(), cx.entity().clone());
                                                let cwd = s.active_cwd.to_string_lossy().into_owned();
                                                cx.spawn(async move |_, cx| {
                                                    let res = client.plugin_action(json!({
                                                        "cwd": cwd, "action": if next { "enable" } else { "disable" }, "source": src, "scope": sc,
                                                    })).await;
                                                    let _ = entity.update(cx, |s, cx| {
                                                        if let Ok(res) = res { s.apply_plugins_response(&res); }
                                                        finish_ext_op(s, &op, cx);
                                                    });
                                                }).detach();
                                            } else {
                                                finish_ext_op(s, &op, cx);
                                            }
                                            cx.notify();
                                        });
                                    },
                                ))
                                .child(
                                    Button::new(("del-plugin", idx)).ghost().small().h(px(26.)).w(px(26.))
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
                                                    let (client, entity) = (s.client.clone(), cx.entity().clone());
                                                    let cwd = s.active_cwd.to_string_lossy().into_owned();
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
                                ),
                        )
                }).keywords([desc_parts.join(" · ")]),
            );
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
        .child(
            h_flex().w_full().items_center().justify_between().text_xs()
                .child(
                    h_flex().items_center().gap_2()
                        .child(div().font_medium().text_color(cx.theme().foreground).child(series))
                        .child(tag_badge(window_label))
                        .child(h_flex().items_center().gap_1().text_color(cx.theme().muted_foreground)
                            .child(Icon::new(crate::icons::ClockIcon).xsmall()).child(reset_text)),
                )
                .child(div().font_medium().text_color(cx.theme().foreground).child(pct_text)),
        )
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

        let mut quota_bars: Vec<(&'static str, &'static str, Option<i32>, Option<String>)> = vec![
            ("Gemini", "5H", acc.five_hour_pct, acc.five_hour_reset.clone()),
            ("Gemini", "7D", acc.weekly_pct, acc.weekly_reset.clone()),
        ];
        if acc.argon_pct.is_some() || acc.argon_reset.is_some() {
            quota_bars.push(("Argon", "7D", acc.argon_pct, acc.argon_reset.clone()));
        }

        let (plan_label, next_plan) = match acc.plan_tier_override.as_deref().unwrap_or("auto").to_ascii_lowercase().as_str() {
            "pro" => ("Plan: PRO", "ultra"),
            "ultra" => ("Plan: ULTRA", "free"),
            "free" => ("Plan: FREE", "enterprise"),
            "enterprise" => ("Plan: ENT", "auto"),
            _ => ("Plan: Auto", "pro"),
        };

        let (app_use, app_plan, app_det, app_tog, app_rm) = (app.clone(), app.clone(), app.clone(), app.clone(), app.clone());
        let (id_use, id_plan, id_det, id_tog, id_rm) = (acc.id.clone(), acc.id.clone(), acc.id.clone(), acc.id.clone(), acc.id.clone());

        let details_btn = Button::new(("settings-agy-details", idx)).small().disabled(is_acc_deleting).label("Models")
            .on_click(move |_, _, cx| {
                let id = id_det.clone();
                app_det.update(cx, |s, cx| {
                    s.agy_link_details_account_id = (s.agy_link_details_account_id.as_deref() != Some(id.as_str())).then_some(id);
                    cx.notify();
                });
            });

        v_flex()
            .w_full().gap_2().px_3().py_2p5().rounded_md().border_1()
            .border_color(if is_active { cx.theme().primary } else { cx.theme().border }).bg(cx.theme().background)
            .child(
                h_flex().w_full().justify_between().items_center().gap_3()
                    .child(
                        h_flex().flex_1().min_w_0().items_center().gap_1p5().flex_wrap()
                            .child(div().text_sm().font_medium().text_color(cx.theme().foreground).child(email))
                            .child(tier_tag)
                            .when(is_active, |el| el.child(color_tag(ColorName::Green, if is_zh { "激活" } else { "Active" })))
                            .when(is_disabled, |el| el.child(color_tag(ColorName::Orange, if is_zh { "停用" } else { "Disabled" })))
                            .when(!is_disabled && is_cooldown, |el| el.child(color_tag(ColorName::Amber, if is_zh { "冷却中" } else { "Cooldown" })))
                            .when(is_reauth, |el| el.child(color_tag(ColorName::Red, if is_zh { "被封禁" } else { "Banned" })))
                            .when(is_duplicate_email, |el| el.child(color_tag(ColorName::Yellow, if is_zh { "重复登录" } else { "Duplicate Login" }))),
                    )
                    .when(is_acc_deleting, |el| el.child(deleting_badge(cx)))
                    .child(
                        h_flex().items_center().gap_1p5().flex_shrink_0()
                            .when(is_reauth || (is_system_home && is_duplicate_email), |el| {
                                let (app_re, app_rc, id_rc) = (app.clone(), app.clone(), acc.id.clone());
                                let relogin_cmd = if is_system_home { "/agy primary".to_string() } else { format!("/agy reauth {}", acc.id) };
                                el.child(
                                    Button::new(("settings-agy-reauth-primary", idx)).outline().small().disabled(is_acc_deleting)
                                        .label("Re-login").tooltip("Re-authenticate this account (Google OAuth)")
                                        .on_click(move |_, _, cx| { let cmd = relogin_cmd.clone(); app_re.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }),
                                )
                                .child(
                                    Button::new(("settings-agy-reauth-copy", idx)).outline().small()
                                        .disabled(is_acc_deleting || agy_copy_pending).loading(agy_copy_pending)
                                        .icon(IconName::Copy).tooltip("Copy Re-login Link (open in another browser)")
                                        .on_click(move |_, _, cx| { let id = id_rc.clone(); app_rc.update(cx, |s, cx| s.copy_agy_relogin_url(&id, is_system_home, cx)); }),
                                )
                            })
                            .when(!is_active && !is_disabled, |el| {
                                el.child(
                                    Button::new(("settings-agy-use", idx)).outline().small().disabled(is_acc_deleting).label("Use")
                                        .on_click(move |_, _, cx| { let cmd = format!("/agy switch {id_use}"); app_use.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }),
                                )
                            })
                            .child(
                                Button::new(("settings-agy-plan", idx)).outline().small().disabled(is_acc_deleting)
                                    .label(plan_label).tooltip("Click to cycle plan tier override (Auto → Pro → Ultra → Free → Enterprise)")
                                    .on_click(move |_, _, cx| { let cmd = format!("/agy plan {id_plan} {next_plan}"); app_plan.update(cx, |s, cx| s.send_agy_command(cmd, cx)); }),
                            )
                            .child(if is_details_open { details_btn.primary() } else { details_btn.outline() })
                            .child(async_toggle_switch(
                                ("settings-agy-sw", idx), !is_disabled, is_toggling, is_acc_deleting || agy_loading,
                                move |checked, _, cx| {
                                    let id = id_tog.clone();
                                    let cmd = format!("/agy {} {id}", if *checked { "enable" } else { "disable" });
                                    app_tog.update(cx, |s, cx| { s.settings_deleting_keys.insert(format!("agy:toggle:{id}")); s.send_agy_command(cmd, cx); });
                                },
                            ))
                            .when(!is_system_home, |el| {
                                el.child(
                                    Button::new(("settings-agy-remove", idx)).ghost().small().h(px(28.)).w(px(28.))
                                        .disabled(is_acc_deleting).icon(Icon::new(crate::icons::TrashIcon)).text_color(cx.theme().danger)
                                        .on_click(move |_, _, cx| {
                                            let id = id_rm.clone();
                                            app_rm.update(cx, |s, cx| { s.settings_deleting_keys.insert(format!("agy:{id}")); s.send_agy_command(format!("/agy remove {id}"), cx); });
                                        }),
                                )
                            }),
                    ),
            )
            .child(
                v_flex().w_full().gap_2().pt_1().children(
                    quota_bars.into_iter().enumerate().map(|(qidx, (s, w, p, r))| render_agy_quota_bar(idx, qidx, s, w, p, r, cx)),
                ),
            )
    })
}

pub fn antigravity_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let is_zh = locale == AppLocale::ZhCn;
    let (agy_state, agy_loading, agy_copy_pending, agy_auth_copied, details_id) = {
        let s = app_state.read(cx);
        (s.agy_link_state.clone(), s.agy_link_loading, s.agy_link_copy_auth_url_pending, s.agy_link_auth_copied, s.agy_link_details_account_id.clone())
    };

    let app_actions = app_state.clone();
    let mut pool_group = SettingGroup::new()
        .title("Account Pool & Quotas")
        .item(SettingItem::new(
            "Account Actions",
            SettingField::render(move |_, _, _| {
                let (a1, a2, a3, a4) = (app_actions.clone(), app_actions.clone(), app_actions.clone(), app_actions.clone());
                h_flex().w_full().justify_end().gap_2().flex_wrap().items_center()
                    .child(
                        Button::new("settings-agy-add-oauth").primary().small().icon(IconName::Plus).label("Add Account")
                            .on_click(move |_, _, cx| a1.update(cx, |s, cx| s.send_agy_command("/agy add".to_string(), cx))),
                    )
                    .child(
                        Button::new("settings-agy-copy-auth-url").outline().small()
                            .icon(if agy_auth_copied { IconName::Check } else { IconName::Copy })
                            .loading(agy_copy_pending).disabled(agy_copy_pending)
                            .label(if agy_auth_copied { "Copied Link" } else { "Copy Login Link" })
                            .tooltip("Copy Google OAuth login URL to open in another browser")
                            .on_click(move |_, _, cx| a2.update(cx, |s, cx| s.copy_agy_auth_url(cx))),
                    )
                    .child(
                        Button::new("settings-agy-refresh").outline().small().icon(IconName::RefreshCw)
                            .loading(agy_loading).disabled(agy_loading).label("Refresh")
                            .on_click(move |_, _, cx| a3.update(cx, |s, cx| s.send_agy_command("/agy refresh".to_string(), cx))),
                    )
                    .child(
                        Button::new("settings-agy-clear-cd").outline().small().label("Clear Cooldowns")
                            .on_click(move |_, _, cx| a4.update(cx, |s, cx| s.send_agy_command("/agy clear-cooldown".to_string(), cx))),
                    )
            }),
        ));

    if let Some(ref st) = agy_state {
        if let Some(ref reason) = st.dormant_reason {
            pool_group = pool_group.item(
                SettingItem::new(
                    if is_zh { "扩展已休眠" } else { "Extension Dormant" },
                    SettingField::render(move |_, _, _| color_tag(ColorName::Red, if is_zh { "被封禁/休眠" } else { "Dormant" })),
                ).description(reason.clone()),
            );
        }

        if st.accounts.is_empty() {
            pool_group = pool_group.item(
                SettingItem::new(
                    if is_zh { "暂无账号" } else { "No Accounts" },
                    SettingField::render(move |_, _, _| color_tag(ColorName::Gray, if is_zh { "空" } else { "Empty" })),
                ).description(if is_zh { "点击上方「添加账号」通过 Google 账号登录。" } else { "Click 'Add Account' above to sign in with a Google account." }),
            );
        } else {
            for (idx, acc) in st.accounts.iter().enumerate() {
                let is_dup = acc.email.as_deref().map(|e| {
                    let norm = e.trim().to_lowercase();
                    !norm.is_empty() && st.accounts.iter().filter(|o| o.email.as_deref().map(|oe| oe.trim().to_lowercase() == norm).unwrap_or(false)).count() > 1
                }).unwrap_or(false);
                let is_details_open = details_id.as_deref() == Some(acc.id.as_str());
                pool_group = pool_group.item(render_agy_account_card(
                    idx, acc.clone(), is_dup, is_details_open, agy_loading, agy_copy_pending, is_zh, app_state.clone(),
                ));
            }
        }
    } else {
        pool_group = pool_group.item(
            SettingItem::new(
                "Loading Antigravity Pool",
                SettingField::render(move |_, _, _| {
                    h_flex().gap_2().items_center().child(loading_spinner())
                        .child(div().text_xs().child(if agy_loading { "Refreshing…" } else { "Connecting…" }))
                }),
            ).description("Waiting for pi-agy-link extension to report account pool and quotas…"),
        );
    }

    // Declarative helpers for Antigravity settings groups
    let agy_opts = |pairs: &[(&str, &str)]| -> Vec<(SharedString, SharedString)> {
        pairs.iter().map(|(k, v)| (SharedString::from((*k).to_string()), SharedString::from((*v).to_string()))).collect()
    };
    let agy_switch = |title: &'static str,
                      desc: &'static str,
                      default: bool,
                      read: fn(&crate::client::types::AgyLinkSettings) -> bool,
                      cmd_prefix: &'static str| {
        let (ar, aw) = (app_state.clone(), app_state.clone());
        SettingItem::new(
            title,
            SettingField::switch(
                move |cx: &App| ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or(default),
                move |val: bool, cx: &mut App| {
                    let cmd = format!("{cmd_prefix} {}", if val { "on" } else { "off" });
                    aw.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                },
            ),
        )
        .description(desc)
    };
    let agy_dropdown = |title: &'static str,
                        desc: SharedString,
                        options: Vec<(SharedString, SharedString)>,
                        read: fn(&crate::client::types::AgyLinkSettings) -> SharedString,
                        default: &'static str,
                        cmd_prefix: &'static str| {
        let (ar, aw) = (app_state.clone(), app_state.clone());
        SettingItem::new(
            title,
            SettingField::dropdown(
                options,
                move |cx: &App| {
                    ar.read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| read(&s.settings))
                        .unwrap_or_else(|| SharedString::from(default))
                },
                move |val: SharedString, cx: &mut App| {
                    aw.update(cx, |s, cx| s.send_agy_command(format!("{cmd_prefix} {val}"), cx));
                },
            )
            .w(SETTINGS_DROPDOWN_W),
        )
        .description(desc)
    };
    let agy_switch_with_btn = |title: &'static str,
                               desc: &'static str,
                               btn_id: &'static str,
                               btn_label: &'static str,
                               btn_tip: Option<&'static str>,
                               btn_cmd: &'static str,
                               sw_id: &'static str,
                               read: fn(&crate::client::types::AgyLinkSettings) -> bool,
                               sw_cmd_prefix: &'static str| {
        let (ar, aw) = (app_state.clone(), app_state.clone());
        SettingItem::new(
            title,
            SettingField::render(move |_, _, cx| {
                let on = ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or(false);
                let (app_sw, app_btn) = (aw.clone(), aw.clone());
                let mut btn = Button::new(btn_id).outline().small().label(btn_label).on_click(move |_, _, cx| {
                    app_btn.update(cx, |s, cx| s.send_agy_command(btn_cmd.to_string(), cx));
                });
                if let Some(tip) = btn_tip {
                    btn = btn.tooltip(tip);
                }
                h_flex().items_center().gap_2().child(btn).child(
                    Switch::new(sw_id).checked(on).on_click(move |val, _, cx| {
                        let cmd = format!("{sw_cmd_prefix} {}", if *val { "on" } else { "off" });
                        app_sw.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                    }),
                )
            }),
        )
        .description(desc)
    };
    let agy_text_input = |title: &'static str,
                          desc: &'static str,
                          key: &'static str,
                          placeholder: &'static str,
                          read: fn(&crate::client::types::AgyLinkSettings) -> String,
                          cmd_prefix: &'static str,
                          empty_arg: &'static str| {
        let (ar, aw) = (app_state.clone(), app_state.clone());
        SettingItem::new(
            title,
            SettingField::render(move |_, window, cx| {
                struct AgyTextFieldState {
                    input: Entity<InputState>,
                    last_synced: String,
                    _sub: gpui_kit::Subscription,
                }
                let current_val = ar.read(cx).agy_link_state.as_ref().map(|s| read(&s.settings)).unwrap_or_default();
                let state_entity = window.use_keyed_state(SharedString::from(key), cx, {
                    let initial = current_val.clone();
                    let app_w = aw.clone();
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
                let inp_entity = state_entity.read(cx).input.clone();
                Input::new(&inp_entity).small().w(SETTINGS_DROPDOWN_W)
            }),
        )
        .description(desc)
    };

    // 2. Auto-Switch & Pool Rotation
    let rotation_group = SettingGroup::new()
        .title("Auto-Switch & Pool Rotation")
        .item(agy_dropdown(
            "Pool Rotation Mode",
            "Sequential sticks to primary until 429/quota depletion; Round-Robin rotates across ready accounts.".into(),
            agy_opts(&[("sequential", "Sequential (Primary + Fallback)"), ("round-robin", "Round-Robin (Load Balance)")]),
            |s| SharedString::from(s.mode.clone()),
            "sequential",
            "/agy mode",
        ))
        .item(agy_switch(
            "Auto Fallback Model",
            "Automatically fall back to an available lower-tier model when the active model is exhausted.",
            false,
            |s| s.auto_fallback_model,
            "/agy auto-fallback",
        ))
        .item(agy_switch_with_btn(
            "Auto 7-Day Quota Warmup",
            "Send a minimal probe on cold start or reset window to activate the upstream quota timer.",
            "agy-warmup-run-now",
            "Run Now",
            Some("Trigger a manual warmup probe across accounts (/agy warmup run)"),
            "/agy warmup run",
            "agy-warmup-switch",
            |s| s.auto_warmup,
            "/agy warmup",
        ))
        .item(agy_dropdown(
            "Warmup Windows",
            "Which quota windows automatic warmup probes should target.".into(),
            agy_opts(&[("weekly", "Weekly (7d)"), ("5h", "5-Hour Window"), ("both", "Both (Weekly + 5h)")]),
            |s| SharedString::from(if s.warmup_windows.is_empty() { "weekly" } else { s.warmup_windows.as_str() }.to_string()),
            "weekly",
            "/agy warmup windows",
        ))
        .item(agy_dropdown(
            "Warmup Fixed Interval",
            "Optional periodic warmup interval in hours (4–168h, or Off).".into(),
            agy_opts(&[("off", "Off"), ("4", "Every 4h"), ("6", "Every 6h"), ("8", "Every 8h"), ("12", "Every 12h"), ("24", "Every 24h")]),
            |s| SharedString::from(if s.warmup_interval_hours == 0 { "off".into() } else { s.warmup_interval_hours.to_string() }),
            "off",
            "/agy warmup interval",
        ))
        .item(agy_dropdown(
            "Warmup Max Probes / Run",
            "Maximum number of warmup probes sent in a single sweep (0 = unlimited).".into(),
            agy_opts(&[("0", "Unlimited"), ("4", "4 probes"), ("8", "8 probes"), ("12", "12 probes"), ("24", "24 probes"), ("50", "50 probes")]),
            |s| SharedString::from(s.warmup_max_probes_per_run.to_string()),
            "12",
            "/agy warmup max-probes",
        ))
        .item(agy_text_input(
            "Warmup Daily Time (HH:MM)",
            "Optional 24-hour daily warmup schedule (e.g. 08:30). Clear to disable.",
            "agy-warmup-daily-input",
            "08:30 (leave empty for off)",
            |s| s.warmup_daily_time.clone(),
            "/agy warmup daily",
            "off",
        ))
        .item(agy_text_input(
            "Warmup Timezone (IANA)",
            "Optional IANA timezone for daily warmup (e.g. Asia/Shanghai, UTC). Empty uses local timezone.",
            "agy-warmup-tz-input",
            "Asia/Shanghai (empty = local)",
            |s| s.warmup_timezone.clone(),
            "/agy warmup timezone",
            "local",
        ));

    // 3. Model Display & Thinking
    let model_group = SettingGroup::new()
        .title("Model Display & Thinking")
        .item(agy_switch(
            "Pool-Wide Model Catalog",
            "Show the union of models supported by all enabled pool accounts in the model picker.",
            false,
            |s| s.pool_wide_catalog,
            "/agy pool-wide",
        ))
        .item(agy_dropdown(
            "Default Thinking Effort",
            "Default reasoning effort level passed to effort-capable Antigravity models.".into(),
            agy_opts(&[("default", "Model Default"), ("low", "Low"), ("medium", "Medium"), ("high", "High")]),
            |s| SharedString::from(if s.default_effort.is_empty() { "default" } else { s.default_effort.as_str() }.to_string()),
            "default",
            "/agy effort",
        ));

    let visibility_models = agy_state.as_ref().map(|s| s.available_models.clone()).unwrap_or_default();
    let hidden_models_snapshot = agy_state.as_ref().map(|s| s.settings.hidden_models.clone()).unwrap_or_default();
    let app_hm_w = app_state.clone();
    let visibility_group = SettingGroup::new().title("Model Visibility").item(SettingItem::render(move |_, _, cx| {
        let (models, hidden, app_hm_w) = (visibility_models.clone(), hidden_models_snapshot.clone(), app_hm_w.clone());
        v_flex()
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .bg(cx.theme().muted)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().flex_1().child("Model ID"))
                    .child(div().w(px(84.)).child("Status"))
                    .child(div().w(px(64.)).text_right().child("Visible")),
            )
            .child(
                v_flex()
                    .id("agy-model-visibility-table")
                    .w_full()
                    .when(models.is_empty(), |el| {
                        el.child(div().px_3().py_4().text_xs().text_color(cx.theme().muted_foreground).child("No models discovered yet. Refresh the account pool above."))
                    })
                    .children(models.into_iter().enumerate().map(|(idx, model_id)| {
                        let is_hidden = hidden.iter().any(|h| h == &model_id);
                        let (mid_write, app_hm_w) = (model_id.clone(), app_hm_w.clone());
                        h_flex()
                            .w_full()
                            .items_center()
                            .px_3()
                            .py_2()
                            .when(idx > 0, |el| el.border_t_1().border_color(cx.theme().border))
                            .child(div().flex_1().min_w_0().text_xs().font_medium().text_color(cx.theme().foreground).child(model_id))
                            .child(h_flex().w(px(84.)).items_center().child(if is_hidden {
                                Tag::secondary().small().child("Hidden").into_any_element()
                            } else {
                                Tag::primary().small().child("Shown").into_any_element()
                            }))
                            .child(h_flex().w(px(64.)).justify_end().child(
                                Switch::new(("settings-agy-vis-sw", idx)).checked(!is_hidden).on_click(move |visible, _, cx| {
                                    let mid = mid_write.clone();
                                    app_hm_w.update(cx, |s, cx| {
                                        let mut list = s.agy_link_state.as_ref().map(|st| st.settings.hidden_models.clone()).unwrap_or_default();
                                        if *visible { list.retain(|h| h != &mid); } else if !list.iter().any(|h| h == &mid) { list.push(mid); }
                                        if let Some(st) = s.agy_link_state.as_mut() { st.settings.hidden_models = list.clone(); }
                                        s.sync_agy_selected_model_visibility(cx);
                                        let arg = if list.is_empty() { "clear".to_string() } else { list.join(",") };
                                        s.send_agy_command(format!("/agy hidden-models {arg}"), cx);
                                    });
                                }),
                            ))
                    })),
            )
    }));

    // 4. Image Generation
    let mut img_model_options = agy_opts(&[("default", "Default (Gemini Flash)")]);
    if let Some(ref st) = agy_state {
        img_model_options.extend(st.available_models.iter().map(|m| (SharedString::from(m.clone()), SharedString::from(m.clone()))));
    }
    let image_group = SettingGroup::new()
        .title("Image Generation")
        .item(agy_dropdown(
            "Image Generation Model",
            "Model that drives generate_image calls.".into(),
            img_model_options,
            |s| SharedString::from(if s.image_model.is_empty() { "default" } else { s.image_model.as_str() }.to_string()),
            "default",
            "/agy image-model",
        ))
        .item(agy_dropdown(
            "Image Thinking Effort",
            "Reasoning effort used for the image generation prompt hop.".into(),
            agy_opts(&[("low", "Low (Fast)"), ("medium", "Medium"), ("high", "High")]),
            |s| SharedString::from(s.image_effort.clone()),
            "low",
            "/agy image-effort",
        ))
        .item(agy_dropdown(
            "Image Generation Timeout",
            "Wall-clock timeout cap for a single image generation run.".into(),
            agy_opts(&[("120", "120 seconds"), ("240", "240 seconds"), ("360", "360 seconds"), ("600", "600 seconds")]),
            |s| SharedString::from((s.image_timeout_ms / 1000).max(10).to_string()),
            "240",
            "/agy image-timeout",
        ))
        .item(agy_dropdown(
            "Image Generation Retries",
            "Extra retry attempts after a retryable image generation failure.".into(),
            agy_opts(&[("0", "0 retries"), ("1", "1 retry"), ("2", "2 retries"), ("3", "3 retries")]),
            |s| SharedString::from(s.image_retries.to_string()),
            "1",
            "/agy image-retries",
        ))
        .item(agy_switch(
            "In-Session agy_image Tool",
            "Expose the agy_image tool to Pi models so they can generate or edit images mid-conversation.",
            false,
            |s| s.image_tool,
            "/agy image-tool",
        ));

    // 5. Proxy & Execution
    let acp_desc = agy_state.as_ref().filter(|st| st.settings.transport == "acp").map(|st| {
        let mut extra = Vec::new();
        if st.settings.acp_draining_processes > 0 { extra.push(format!("draining: {}", st.settings.acp_draining_processes)); }
        if st.settings.acp_stray_processes > 0 { extra.push(format!("stray: {}", st.settings.acp_stray_processes)); }
        if st.settings.acp_slot_overwrite_detected_count > 0 { extra.push(format!("slot overwrites: {}", st.settings.acp_slot_overwrite_detected_count)); }
        let suffix = if extra.is_empty() { String::new() } else { format!(", {}", extra.join(", ")) };
        format!("Choose between per-turn CLI spawns and persistent ACP sessions (active processes: {}, sessions: {}{suffix}).", st.settings.acp_active_processes, st.settings.acp_sessions)
    }).unwrap_or_else(|| "Choose between per-turn CLI spawns and persistent ACP sessions (reduces turn startup latency).".to_string());

    let cache_desc = agy_state.as_ref().and_then(|s| s.settings.cache_stats.as_ref()).map(|cs| {
        if cs.today.turns > 0 {
            let rate = cs.today.hit_percent.map(|r| format!("{r:.1}%")).unwrap_or_else(|| "—".into());
            let last_str = cs.last.as_ref().and_then(|l| l.hit_percent).map(|r| format!(", last turn: {r:.1}%")).unwrap_or_default();
            format!("Prompt cache telemetry today across {} ACP turn(s) — hit rate: {rate}{last_str}.", cs.today.turns)
        } else {
            "Prompt cache telemetry for persistent ACP turns (no turns recorded today).".into()
        }
    }).unwrap_or_else(|| "Prompt cache telemetry for persistent ACP turns.".into());

    let (app_cache_show, app_cache_reset) = (app_state.clone(), app_state.clone());
    let exec_group = SettingGroup::new()
        .title("Proxy & Execution")
        .item(agy_dropdown(
            "Transport Mode",
            SharedString::from(acp_desc),
            agy_opts(&[("cli", "CLI (Per-Turn Spawn)"), ("acp", "ACP (Persistent Pool)")]),
            |s| SharedString::from(s.transport.clone()),
            "cli",
            "/agy transport",
        ))
        .item(
            SettingItem::new(
                "ACP Cache Metrics",
                SettingField::render(move |_, _, _| {
                    let (app_show, app_rst) = (app_cache_show.clone(), app_cache_reset.clone());
                    h_flex().items_center().gap_2()
                        .child(Button::new("agy-cache-status-btn").outline().small().label("Report").tooltip("Print detailed ACP cache metrics (/agy cache-status)").on_click(move |_, _, cx| {
                            app_show.update(cx, |s, cx| s.send_agy_command("/agy cache-status".into(), cx));
                        }))
                        .child(Button::new("agy-cache-reset-btn").outline().small().label("Reset").tooltip("Reset ACP cache metrics (/agy cache reset)").on_click(move |_, _, cx| {
                            app_rst.update(cx, |s, cx| s.send_agy_command("/agy cache reset".into(), cx));
                        }))
                }),
            )
            .description(SharedString::from(cache_desc)),
        )
        .item(agy_switch("Terminal Sandbox", "Pass --sandbox to agy CLI turns to isolate shell tool execution.", false, |s| s.sandbox, "/agy sandbox"))
        .item(agy_switch_with_btn(
            "Sync Account Customizations",
            "Mirror primary home plugins, skills, and agents into isolated pool accounts.",
            "agy-sync-eco-now-btn",
            "Sync Now",
            None,
            "/agy sync-ecosystem run",
            "agy-sync-eco-sw",
            |s| s.sync_account_customizations,
            "/agy sync-ecosystem",
        ))
        .item(agy_text_input(
            "Global Upstream Proxy",
            "Global HTTP/SOCKS5 proxy URL or IP:port for agy spawns and Google quota API calls (leave empty for direct).",
            "agy-global-proxy-input",
            "http://127.0.0.1:7890",
            |s| s.proxy_url.clone(),
            "/agy proxy-global",
            "clear",
        ))
        .item(agy_dropdown(
            "Permission Mode",
            "Tool permission mode passed to agy CLI turns.".into(),
            agy_opts(&[("skip", "skip (Full Auto)"), ("accept-edits", "accept-edits"), ("plan", "plan (Read-Only)")]),
            |s| SharedString::from(s.permission_mode.clone()),
            "skip",
            "/agy permission",
        ))
        .item(agy_switch("Same-Account Parallel Sessions", "Allow multiple sessions sharing the same account to run agy in parallel.", false, |s| s.parallel_same_account, "/agy parallel"))
        .item(agy_dropdown(
            "Max Concurrent Streams",
            "Cap concurrent agy request streams across sessions.".into(),
            agy_opts(&[("0", "Unlimited"), ("2", "2 streams"), ("4", "4 streams"), ("8", "8 streams")]),
            |s| SharedString::from(s.max_concurrent.to_string()),
            "0",
            "/agy max-concurrent",
        ))
        .item(agy_switch("Suppress agy CLI Auto-Update", "Prevent agy CLI background auto-updater from spawning extra child processes.", false, |s| s.suppress_agy_auto_update, "/agy suppress-update"));

    // 6. AGY Plugins
    let mut agy_plugins_group = SettingGroup::new().title("AGY Plugins").item({
        let (app_inst, app_ref) = (app_state.clone(), app_state.clone());
        SettingItem::new(
            tr(locale, "settings.pluginManagement"),
            SettingField::render(move |_, window, cx| {
                let is_busy = app_inst.read(cx).agy_link_loading;
                let show_input = window.use_keyed_state(SharedString::from("agy-plugin-show-install-row"), cx, |_, _| false);
                let input_state = window.use_keyed_state(SharedString::from("agy-plugin-install-input"), cx, |window, cx| {
                    cx.new(|cx| InputState::new(window, cx).placeholder("Git URL or local plugin directory…"))
                });
                let is_open = *show_input.read(cx);
                let inp_entity = input_state.read(cx).clone();
                let (inp_for_btn, app_for_btn, app_for_ref) = (inp_entity.clone(), app_inst.clone(), app_ref.clone());
                let (show_for_toggle, show_for_submit) = (show_input.clone(), show_input.clone());
                h_flex()
                    .w_full()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .when(is_open, |el| {
                        el.child(Input::new(&inp_entity).small().w(px(220.))).child(
                            Button::new("agy-plugin-install-submit").primary().small().h(px(28.)).label("Install").loading(is_busy).disabled(is_busy).on_click(move |_, window, cx| {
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
            }),
        )
    });

    let all_agy_plugins = agy_state.as_ref().map(|s| s.settings.plugins.clone()).unwrap_or_default();
    if all_agy_plugins.is_empty() {
        agy_plugins_group = agy_plugins_group.item(SettingItem::new(
            tr(locale, "settings.emptySidecar"),
            SettingField::render(|_, _, _| Tag::secondary().small().child(SharedString::from("0"))),
        ));
    } else {
        for (idx, plugin) in all_agy_plugins.into_iter().enumerate() {
            let pname = plugin.name.clone();
            let display = plugin.display_name.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| plugin.name.clone());
            let source_tag = match plugin.source.as_deref() {
                Some("bundled") => "Bundled",
                Some("github") => "GitHub",
                Some("external") => "Local",
                _ => "Plugin",
            };
            let is_external = plugin.source.as_deref() == Some("external");
            let is_installed = plugin.installed || plugin.enabled;
            let (desc, app_btn) = (plugin.description.clone(), app_state.clone());
            agy_plugins_group = agy_plugins_group.item(SettingItem::render(move |_, _, cx| {
                let is_busy = app_btn.read(cx).agy_link_loading;
                let (app_click, target_name, display, desc) = (app_btn.clone(), pname.clone(), display.clone(), desc.clone());
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(
                        v_flex().flex_1().min_w_0().gap_1()
                            .child(
                                h_flex().items_center().gap_1p5()
                                    .child(div().text_sm().font_medium().text_color(cx.theme().foreground).truncate().child(SharedString::from(display)))
                                    .child(Tag::secondary().xsmall().child(source_tag))
                                    .child(if is_installed {
                                        Tag::success().xsmall().child(if plugin.enabled { "Installed" } else { "Disabled" })
                                    } else {
                                        Tag::secondary().xsmall().child("Not Installed")
                                    }),
                            )
                            .when(!desc.trim().is_empty(), |el| el.child(div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(desc)))),
                    )
                    .child(if is_installed {
                        Button::new(("agy-plugin-uninstall", idx)).ghost().small().h(px(28.)).icon(Icon::new(crate::icons::TrashIcon)).text_color(cx.theme().danger).tooltip("Uninstall").disabled(is_busy).on_click(move |_, _, cx| {
                            let n = target_name.clone();
                            app_click.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command(format!("/agy plugin disable {n}"), cx); });
                        }).into_any_element()
                    } else if !is_external {
                        Button::new(("agy-plugin-install", idx)).primary().small().h(px(28.)).icon(IconName::Plus).label("Install").loading(is_busy).disabled(is_busy).on_click(move |_, _, cx| {
                            let n = target_name.clone();
                            app_click.update(cx, |s, cx| if !s.agy_link_loading { s.send_agy_command(format!("/agy plugin enable {n}"), cx); });
                        }).into_any_element()
                    } else {
                        div().into_any_element()
                    })
            }));
        }
    }

    // 7. agy-cli settings
    let agy_cli_group = SettingGroup::new()
        .title("agy-cli settings")
        .item(agy_dropdown(
            "Auto-Compact Threshold",
            "Override agy's internal 256K auto-compaction budget via AGY_CLI_AUTO_COMPACT_OVERRIDE (also updates Pi's reported context window).".into(),
            agy_opts(&[("default", "Default (256K)"), ("512k", "512K"), ("850k", "850K"), ("900k", "900K (Recommended)"), ("1m", "1M")]),
            |s| SharedString::from(match s.auto_compact_override { 512_000 => "512k", 850_000 => "850k", 900_000 => "900k", 1_000_000 => "1m", _ => "default" }),
            "default",
            "/agy compact-limit",
        ))
        .item(agy_dropdown(
            "Prompt Max Bytes",
            "Maximum UTF-8 byte budget for agy prompts before trimming/spilling context (/agy prompt-max-bytes; 0 = unlimited).".into(),
            agy_opts(&[("default", "Default (150 KB)"), ("300k", "300 KB"), ("512k", "512 KB"), ("1m", "1 MB"), ("2m", "2 MB"), ("0", "Unlimited (0)")]),
            |s| SharedString::from(match s.prompt_max_bytes { 0 => "0", 300_000 | 307_200 => "300k", 512_000 | 524_288 => "512k", 1_000_000 | 1_048_576 => "1m", 2_000_000 | 2_097_152 => "2m", _ => "default" }),
            "default",
            "/agy prompt-max-bytes",
        ))
        .item(agy_dropdown(
            "Model API Max Retries",
            "Inject AGY_CLI_MODEL_API_MAX_RETRIES to improve resilience against transient network failures.".into(),
            agy_opts(&[("0", "0 (agy default)"), ("1", "1"), ("3", "3 (Recommended)"), ("5", "5"), ("8", "8"), ("10", "10")]),
            |s| SharedString::from(s.model_api_max_retries.to_string()),
            "3",
            "/agy net retries",
        ))
        .item(agy_switch("Slim Execution Guardrails", "Pass --disable-slash-commands in print mode and prepend concise execution guardrails.", true, |s| s.slim_prompt_rules, "/agy slim"))
        .item(agy_text_input("Custom Agent (--agent)", "Optional custom agy agent profile name passed via --agent (leave blank for default).", "agy-custom-agent-input", "default", |s| s.agent.clone(), "/agy agent", "clear"))
        .item(agy_text_input("CLI Settings Override (--settings)", "Optional path or inline JSON object forwarded via --settings.", "agy-cli-settings-input", "path or JSON", |s| s.agy_settings.clone(), "/agy settings", "clear"));

    // 8. Orchestrator Overrides
    let mut orch_model_options = agy_opts(&[("auto", "Auto (agy default)")]);
    if let Some(ref st) = agy_state {
        orch_model_options.extend(st.available_models.iter().map(|m| (SharedString::from(m.clone()), SharedString::from(m.clone()))));
    }
    let orch_effort_options = agy_opts(&[("default", "Default"), ("minimal", "Minimal"), ("low", "Low"), ("medium", "Medium"), ("high", "High"), ("max", "Max")]);
    let app_orch_clear = app_state.clone();
    let orchestrator_group = SettingGroup::new()
        .title("Orchestrator Overrides")
        .item(agy_dropdown("Planner Model", "Override the planner model used by Antigravity orchestrator models.".into(), orch_model_options.clone(), |s| SharedString::from(if s.orchestrator_planner_model.is_empty() { "auto" } else { s.orchestrator_planner_model.as_str() }.to_string()), "auto", "/agy orchestrator planner"))
        .item(agy_dropdown("Planner Thinking Effort", "Thinking effort for the orchestrator planner stage.".into(), orch_effort_options.clone(), |s| SharedString::from(if s.orchestrator_planner_effort.is_empty() { "default" } else { s.orchestrator_planner_effort.as_str() }.to_string()), "default", "/agy orchestrator planner-effort"))
        .item(agy_dropdown("Executor Model", "Override the executor model used by Antigravity orchestrator models.".into(), orch_model_options, |s| SharedString::from(if s.orchestrator_executor_model.is_empty() { "auto" } else { s.orchestrator_executor_model.as_str() }.to_string()), "auto", "/agy orchestrator executor"))
        .item(agy_dropdown("Executor Thinking Effort", "Thinking effort for the orchestrator executor stage.".into(), orch_effort_options, |s| SharedString::from(if s.orchestrator_executor_effort.is_empty() { "default" } else { s.orchestrator_executor_effort.as_str() }.to_string()), "default", "/agy orchestrator executor-effort"))
        .item(
            SettingItem::new(
                "Reset Orchestrator Overrides",
                SettingField::render(move |_, _, _| {
                    let app_clr = app_orch_clear.clone();
                    Button::new("agy-orch-clear-btn").outline().small().label("Reset to Default").tooltip("Clear planner/executor model and effort overrides (/agy orchestrator clear)").on_click(move |_, _, cx| {
                        app_clr.update(cx, |s, cx| s.send_agy_command("/agy orchestrator clear".into(), cx));
                    })
                }),
            )
            .description("Restore Antigravity's built-in orchestrator planner and executor defaults."),
        );

    SettingPage::new("Antigravity")
        .icon(IconName::Bot)
        .default_open(true)
        .group(pool_group)
        .group(rotation_group)
        .group(model_group)
        .group(orchestrator_group)
        .group(visibility_group)
        .group(image_group)
        .group(exec_group)
        .group(agy_cli_group)
        .group(agy_plugins_group)
}
