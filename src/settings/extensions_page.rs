use crate::app_state::{AppState, SettingsAddKind};
use crate::i18n::{AppLocale, format_commas, tr};
use crate::settings::{SETTINGS_BTN_W, SETTINGS_DROPDOWN_W};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, ColorName, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{App, AppContext as _, Entity, Focusable as _, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, px};
use gpui_kit::prelude::FluentBuilder as _;
use serde_json::json;

pub fn subagents_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let state = app_state.read(cx);
    let profiles = state.subagents.clone();
    let max_conc = state.subagent_max_concurrent;
    let app_builtin_read = app_state.clone();
    let app_builtin_write = app_state.clone();
    let app_add_sub = app_state.clone();

    let settings_group = SettingGroup::new()
        .title(tr(locale, "settings.subagents"))
        .item(SettingItem::new(
            tr(locale, "settings.builtInSubagents"),
            SettingField::render(move |_, _, cx| {
                let checked = app_builtin_read.read(cx).subagent_built_in_enabled;
                let is_pending = app_builtin_read.read(cx).is_async_op_pending("subagent:builtin");
                let app_write = app_builtin_write.clone();
                h_flex()
                    .items_center()
                    .gap_2()
                    .when(is_pending, |el| {
                        el.child(
                            Spinner::new()
                                .xsmall()
                                .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                        )
                    })
                    .child(
                        Switch::new("subagent-builtin-switch")
                            .checked(checked)
                            .disabled(is_pending)
                            .on_click(move |val: &bool, _, cx| {
                                let val = *val;
                                app_write.update(cx, |s, cx| {
                                    if !s.begin_async_op("subagent:builtin", cx) {
                                        return;
                                    }
                                    s.subagent_built_in_enabled = val;
                                    let _ = crate::client::local_store::save_subagent_settings_local(
                                        val,
                                        s.subagent_max_concurrent,
                                        None,
                                    );
                                    if s.sidecar_connected {
                                        let client = s.client.clone();
                                        let entity = cx.entity().clone();
                                        cx.spawn(async move |_, cx| {
                                            let _ = client
                                                .set_subagent_settings(json!({ "enabled": val }))
                                                .await;
                                            let _ = entity.update(cx, |s, cx| {
                                                s.end_async_op("subagent:builtin", cx);
                                                let msg = tr(s.locale, "toast.extensionUpdated");
                                                s.show_success_toast(msg, cx);
                                            });
                                        })
                                        .detach();
                                    } else {
                                        s.end_async_op("subagent:builtin", cx);
                                        let msg = tr(s.locale, "toast.extensionUpdated");
                                        s.show_success_toast(msg, cx);
                                    }
                                    cx.notify();
                                });
                            }),
                    )
            }),
        ))
        .item(
            SettingItem::new(
                tr(locale, "settings.maxConcurrentSubagents"),
                SettingField::render(move |_, _, _| {
                    Tag::secondary()
                        .small()
                        .child(SharedString::from(format_commas(max_conc)))
                }),
            ),
        )
        .item(
            SettingItem::new(
                tr(locale, "settings.addSubagent"),
                SettingField::render(move |_, _, _| {
                    let app_btn = app_add_sub.clone();
                    Button::new("add-subagent-btn")
                        .primary()
                        .small()
                        .h(px(28.))
                        .w(SETTINGS_BTN_W)
                        .icon(IconName::Plus)
                        .label(tr(locale, "settings.add"))
                        .on_click(move |_, _, cx| {
                            app_btn.update(cx, |s, cx| {
                                s.settings_add_kind = Some(SettingsAddKind::SubagentProfile);
                                cx.notify();
                            });
                        })
                }),
            ),
        );

    let mut group = SettingGroup::new().title(tr(locale, "settings.subagentProfiles"));

    if profiles.is_empty() {
        group = group.item(SettingItem::new(
            tr(locale, "settings.emptySidecar"),
            SettingField::render(|_, _, _| Tag::secondary().small().child(SharedString::from("0"))),
        ));
    } else {
        for p in profiles {
            let name = p.name.clone();
            let scope = p.scope.clone();
            let title = p.display_name.clone().unwrap_or_else(|| p.name.clone());
            let model_str = p.model.clone().unwrap_or_default();
            let scope_for_desc = scope.clone();
            let desc_for_search = format!("{scope} · {model_str} · {}", p.description);
            let app_read = app_state.clone();
            let app_write = app_state.clone();
            let name_read = name.clone();
            let scope_read = scope.clone();

            group = group.item(
                SettingItem::new(
                    SharedString::from(title),
                    SettingField::render(move |_, _, cx| {
                        let op_key = format!("subagent:toggle:{scope_read}:{name_read}");
                        let checked = app_read
                            .read(cx)
                            .subagents
                            .iter()
                            .find(|x| x.name == name_read && x.scope == scope_read)
                            .map(|x| x.enabled)
                            .unwrap_or(true);
                        let is_pending = app_read.read(cx).is_async_op_pending(&op_key);
                        let n = name.clone();
                        let sc = scope.clone();
                        let app_w = app_write.clone();
                        h_flex()
                            .items_center()
                            .gap_2()
                            .when(is_pending, |el| {
                                el.child(
                                    Spinner::new()
                                        .xsmall()
                                        .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                )
                            })
                            .child(
                                Switch::new(SharedString::from(format!("subagent-sw-{scope_read}-{name_read}")))
                                    .checked(checked)
                                    .disabled(is_pending)
                                    .on_click(move |val: &bool, _, cx| {
                                        let val = *val;
                                        let n = n.clone();
                                        let sc = sc.clone();
                                        let op = op_key.clone();
                                        app_w.update(cx, |s, cx| {
                                            if !s.begin_async_op(op.clone(), cx) {
                                                return;
                                            }
                                            if let Some(target) = s
                                                .subagents
                                                .iter_mut()
                                                .find(|x| x.name == n && x.scope == sc)
                                            {
                                                target.enabled = val;
                                            }
                                            let cwd = s.active_cwd.to_string_lossy().into_owned();
                                            let _ = crate::client::local_store::save_subagent_profile_local(
                                                Some(&cwd),
                                                &json!({
                                                    "cwd": cwd,
                                                    "scope": sc,
                                                    "name": n,
                                                    "enabled": val,
                                                }),
                                            );
                                            if s.sidecar_connected {
                                                let client = s.client.clone();
                                                let entity = cx.entity().clone();
                                                cx.spawn(async move |_, cx| {
                                                    let _ = client
                                                        .toggle_subagent_profile(json!({
                                                            "cwd": cwd,
                                                            "scope": sc,
                                                            "name": n,
                                                            "enabled": val,
                                                        }))
                                                        .await;
                                                    let _ = entity.update(cx, |s, cx| {
                                                        s.end_async_op(&op, cx);
                                                        let msg = tr(s.locale, "toast.extensionUpdated");
                                                        s.show_success_toast(msg, cx);
                                                    });
                                                })
                                                .detach();
                                            } else {
                                                s.end_async_op(&op, cx);
                                                let msg = tr(s.locale, "toast.extensionUpdated");
                                                s.show_success_toast(msg, cx);
                                            }
                                            cx.notify();
                                        });
                                    }),
                            )
                    }),
                )
                .description(if model_str.is_empty() {
                    scope_for_desc
                } else {
                    model_str.clone()
                })
                .keywords([desc_for_search]),
            );
        }
    }

    SettingPage::new(tr(locale, "settings.subagents"))
        .icon(IconName::Bot)
        .group(settings_group)
        .group(group)
}

pub fn skills_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let skills = app_state.read(cx).skills.clone();
    let app_add_skill = app_state.clone();

    let mut group = SettingGroup::new()
        .title(tr(locale, "settings.skillsTitle"))
        .item(
            SettingItem::new(
                tr(locale, "settings.installSkill"),
                SettingField::render(move |_, _, _| {
                    let app_btn = app_add_skill.clone();
                    Button::new("add-skill-btn")
                        .primary()
                        .small()
                        .h(px(28.))
                        .w(SETTINGS_BTN_W)
                        .icon(IconName::Plus)
                        .label(tr(locale, "settings.add"))
                        .on_click(move |_, _, cx| {
                            app_btn.update(cx, |s, cx| {
                                s.settings_add_kind = Some(SettingsAddKind::Skill);
                                cx.notify();
                            });
                        })
                }),
            ),
        );

    if skills.is_empty() {
        group = group.item(SettingItem::new(
            tr(locale, "settings.emptySidecar"),
            SettingField::render(|_, _, _| Tag::secondary().small().child(SharedString::from("0"))),
        ));
    } else {
        for s in skills {
            let name = s.name.clone();
            let source = s.source.clone();
            let desc = s.description.clone();
            let app_read = app_state.clone();
            let app_write = app_state.clone();
            let name_read = name.clone();
            let file_path_view = s.file_path.clone();
            let source_for_search = s.source.clone();

            let skill_info_item = s.clone();
            let app_info = app_state.clone();
            group = group.item(
                SettingItem::render(move |_, _, cx| {
                    let enabled = app_read
                        .read(cx)
                        .skills
                        .iter()
                        .find(|x| x.name == name_read)
                        .map(|x| x.enabled)
                        .unwrap_or(true);
                    let app_w = app_write.clone();
                    let n = name.clone();
                    let fp_for_switch = file_path_view.clone();
                    let app_info_click = app_info.clone();
                    let skill_for_click = skill_info_item.clone();
                    let n_title = n.clone();

                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child(SharedString::from(n_title)),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("skill-info-{}", n)))
                                        .ghost()
                                        .xsmall()
                                        .h(px(22.))
                                        .w(px(22.))
                                        .icon(IconName::Info)
                                        .tooltip(tr(locale, "settings.details"))
                                        .on_click(move |_, _, cx| {
                                            app_info_click.update(cx, |st, cx| {
                                                st.settings_add_kind = Some(SettingsAddKind::SkillInfo(skill_for_click.clone()));
                                                cx.notify();
                                            });
                                        }),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Tag::secondary().small().child(SharedString::from(source.clone())))
                                .child({
                                    let skill_op = format!("skill:toggle:{n}");
                                    let is_pending = app_w.read(cx).is_async_op_pending(&skill_op);
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .when(is_pending, |el| {
                                            el.child(
                                                Spinner::new()
                                                    .xsmall()
                                                    .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                            )
                                        })
                                        .child(
                                            Switch::new(SharedString::from(format!("skill-switch-{}", n)))
                                                .checked(enabled)
                                                .disabled(is_pending)
                                                .on_click(move |checked: &bool, _, cx| {
                                                    let val = *checked;
                                                    let n = n.clone();
                                                    let fp = fp_for_switch.clone();
                                                    let op = skill_op.clone();
                                                    app_w.update(cx, |st, cx| {
                                                        if !st.begin_async_op(op.clone(), cx) {
                                                            return;
                                                        }
                                                        if let Some(target) = st.skills.iter_mut().find(|x| x.name == n) {
                                                            target.enabled = val;
                                                            target.disable_model_invocation = !val;
                                                        }
                                                        if !fp.is_empty() {
                                                            let _ = crate::client::local_store::toggle_skill_file_local(
                                                                std::path::Path::new(&fp),
                                                                !val,
                                                            );
                                                        }
                                                        if st.sidecar_connected && !fp.is_empty() {
                                                            let client = st.client.clone();
                                                            let entity = cx.entity().clone();
                                                            cx.spawn(async move |_, cx| {
                                                                let _ = client.toggle_skill(&fp, !val).await;
                                                                let _ = entity.update(cx, |s, cx| {
                                                                    s.end_async_op(&op, cx);
                                                                    let msg = tr(s.locale, "toast.extensionUpdated");
                                                                    s.show_success_toast(msg, cx);
                                                                });
                                                            })
                                                            .detach();
                                                        } else {
                                                            st.end_async_op(&op, cx);
                                                            let msg = tr(st.locale, "toast.extensionUpdated");
                                                            st.show_success_toast(msg, cx);
                                                        }
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                }),
                        )
                })
                .keywords([desc, source_for_search.clone()]),
            );
        }
    }

    SettingPage::new(tr(locale, "settings.skills"))
        .icon(IconName::BookOpen)
        .group(group)
}

pub fn plugins_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let plugins = app_state.read(cx).plugins.clone();
    let app_add_plugin = app_state.clone();
    let app_upd_all = app_state.clone();

    let mut group = SettingGroup::new()
        .title(tr(locale, "settings.pluginsTitle"))
        .item(
            SettingItem::new(
                tr(locale, "settings.pluginManagement"),
                SettingField::render({
                    let app_btn = app_add_plugin.clone();
                    let app_upd = app_upd_all.clone();
                    let app_read_btn = app_state.clone();
                    move |_, _, cx| {
                        let is_upd = app_read_btn.read(cx).plugins_updating;
                        let app_btn = app_btn.clone();
                        let app_upd = app_upd.clone();
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("add-plugin-btn")
                                    .primary()
                                    .small()
                                    .h(px(28.))
                                    .w(SETTINGS_BTN_W)
                                    .icon(IconName::Plus)
                                    .label(tr(locale, "settings.add"))
                                    .on_click(move |_, _, cx| {
                                        app_btn.update(cx, |s, cx| {
                                            s.settings_add_kind = Some(SettingsAddKind::Plugin);
                                            cx.notify();
                                        });
                                    }),
                            )
                            .child({
                            Button::new("update-all-plugins-btn")
                                .outline()
                                .small()
                                .h(px(28.))
                                .w(SETTINGS_BTN_W)
                                .disabled(is_upd)
                                .loading(is_upd)
                                .loading_icon(Icon::new(crate::icons::LoaderCircleIcon))
                                .icon(IconName::RefreshCw)
                                .label(if is_upd {
                                    tr(locale, "settings.updating")
                                } else {
                                    tr(locale, "settings.updateAll")
                                })
                                .on_click(move |_, _, cx| {
                                    app_upd.update(cx, |s, cx| {
                                        if s.sidecar_connected && !s.plugins_updating {
                                            s.plugins_updating = true;
                                            cx.notify();
                                            let client = s.client.clone();
                                            let cwd = s.active_cwd.to_string_lossy().into_owned();
                                            let entity = cx.entity().clone();
                                            cx.spawn(async move |_, cx| {
                                                let res = client
                                                    .plugin_action(json!({
                                                        "cwd": cwd,
                                                        "action": "update",
                                                    }))
                                                    .await;
                                                let _ = entity.update(cx, |s, cx| {
                                                    s.plugins_updating = false;
                                                    if let Ok(val) = res {
                                                        s.apply_plugins_response(&val);
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .detach();
                                        }
                                    });
                                })
                        })
                    }
                }),
            ),
        );

    if plugins.is_empty() {
        let is_loading = app_state.read(cx).settings_loading;
        if is_loading {
            group = group.item(SettingItem::new(
                "Loading plugins…",
                SettingField::render(|_, _, _| {
                    Spinner::new().icon(Icon::new(crate::icons::LoaderCircleIcon))
                }),
            ));
        } else {
            group = group.item(SettingItem::new(
                tr(locale, "settings.emptySidecar"),
                SettingField::render(|_, _, _| Tag::secondary().small().child(SharedString::from("0"))),
            ));
        }
    } else {
        for (idx, p) in plugins.into_iter().enumerate() {
            let name = p.name.clone();
            let source = p.source.clone();
            let scope = p.scope.clone();
            let ver = p.version.clone();
            let summary = p.resource_summary.clone();
            let desc_text = p.description.clone().unwrap_or_default();
            let mut desc_parts = vec![scope.clone()];
            if !summary.is_empty() {
                desc_parts.push(summary);
            }
            if !desc_text.is_empty() {
                desc_parts.push(desc_text);
            }
            let app_read = app_state.clone();
            let app_write = app_state.clone();
            let src_read = source.clone();
            let sc_read = scope.clone();

            let plugin_info_item = p.clone();
            let app_info = app_state.clone();
            group = group.item(
                SettingItem::render(move |_, _, cx| {
                    let enabled_now = app_read
                        .read(cx)
                        .plugins
                        .iter()
                        .find(|x| x.source == src_read && x.scope == sc_read)
                        .map(|x| x.enabled)
                        .unwrap_or(true);
                    let app_w = app_write.clone();
                    let src_w = source.clone();
                    let sc_w = scope.clone();
                    let app_info_click = app_info.clone();
                    let plugin_for_click = plugin_info_item.clone();
                    let name_title = name.clone();

                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child(SharedString::from(name_title)),
                                )
                                .child(
                                    Button::new(("plugin-info-btn", idx))
                                        .ghost()
                                        .xsmall()
                                        .h(px(22.))
                                        .w(px(22.))
                                        .icon(IconName::Info)
                                        .tooltip(tr(locale, "settings.details"))
                                        .on_click(move |_, _, cx| {
                                            app_info_click.update(cx, |st, cx| {
                                                st.settings_add_kind = Some(SettingsAddKind::PluginInfo(plugin_for_click.clone()));
                                                cx.notify();
                                            });
                                        }),
                                )
                                .children(app_read.read(cx).plugins_updating.then(|| {
                                    Spinner::new()
                                        .icon(Icon::new(crate::icons::LoaderCircleIcon))
                                        .xsmall()
                                        .color(cx.theme().primary)
                                }))
                        )
                        .child({
                            let src_for_del = src_w.clone();
                            let sc_for_del = sc_w.clone();
                            let app_del = app_w.clone();
                            let source_tag = if src_w.starts_with("npm:") {
                                "npm".to_string()
                            } else {
                                src_w.clone()
                            };

                            h_flex()
                                .flex_wrap()
                                .justify_end()
                                .gap_2()
                                .items_center()
                                .child(Tag::secondary().small().child(SharedString::from(
                                    if src_w.starts_with("npm:") {
                                        "npm".to_string()
                                    } else if src_w.starts_with("git:") || src_w.starts_with("http") || src_w.ends_with(".git") {
                                        "git".to_string()
                                    } else {
                                        "local".to_string()
                                    }
                                )))
                                .child(Tag::secondary().small().child(SharedString::from(format!("v{}", ver))))
                                .when(
                                    app_del
                                        .read(cx)
                                        .settings_deleting_keys
                                        .contains(&format!("plugin:{}", src_for_del)),
                                    |el| {
                                        el.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .px_2()
                                                .child(
                                                    Spinner::new()
                                                        .xsmall()
                                                        .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child("删除中…"),
                                                ),
                                        )
                                    },
                                )
                                .child({
                                    let plug_op = format!("plugin:toggle:{sc_w}:{src_w}");
                                    let is_plug_toggling = app_del.read(cx).is_async_op_pending(&plug_op);
                                    let is_plug_deleting = app_del
                                        .read(cx)
                                        .settings_deleting_keys
                                        .contains(&format!("plugin:{}", src_for_del));
                                    h_flex()
                                        .items_center()
                                        .gap_1p5()
                                        .when(is_plug_toggling, |el| {
                                            el.child(
                                                Spinner::new()
                                                    .xsmall()
                                                    .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                            )
                                        })
                                        .child(
                                            Switch::new(SharedString::from(format!("plugin-sw-{}", idx)))
                                                .checked(enabled_now)
                                                .disabled(is_plug_deleting || is_plug_toggling)
                                                .on_click(move |checked: &bool, _, cx| {
                                                    let next = *checked;
                                                    let src = src_w.clone();
                                                    let sc = sc_w.clone();
                                                    let op = plug_op.clone();
                                                    app_w.update(cx, |s, cx| {
                                                        if !s.begin_async_op(op.clone(), cx) {
                                                            return;
                                                        }
                                                        if let Some(target) = s
                                                            .plugins
                                                            .iter_mut()
                                                            .find(|x| x.source == src && x.scope == sc)
                                                        {
                                                            target.enabled = next;
                                                            target.status = if next {
                                                                "loaded".to_string()
                                                            } else {
                                                                "disabled".to_string()
                                                            };
                                                        }
                                                        if s.sidecar_connected {
                                                            let client = s.client.clone();
                                                            let cwd = s.active_cwd.to_string_lossy().into_owned();
                                                            let entity = cx.entity().clone();
                                                            cx.spawn(async move |_, cx| {
                                                                let res = client
                                                                    .plugin_action(json!({
                                                                        "cwd": cwd,
                                                                        "action": if next { "enable" } else { "disable" },
                                                                        "source": src,
                                                                        "scope": sc,
                                                                    }))
                                                                    .await;
                                                                let _ = entity.update(cx, |s, cx| {
                                                                    s.end_async_op(&op, cx);
                                                                    if let Ok(res) = res {
                                                                        s.apply_plugins_response(&res);
                                                                    }
                                                                    let msg = tr(s.locale, "toast.extensionUpdated");
                                                                    s.show_success_toast(msg, cx);
                                                                });
                                                            })
                                                            .detach();
                                                        } else {
                                                            s.end_async_op(&op, cx);
                                                            let msg = tr(s.locale, "toast.extensionUpdated");
                                                            s.show_success_toast(msg, cx);
                                                        }
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                })
                                .child({
                                    let app_del_read = app_del.clone();
                                    let is_row_deleting = app_del_read
                                        .read(cx)
                                        .settings_deleting_keys
                                        .contains(&format!("plugin:{}", src_for_del));
                                    let is_busy = app_del_read.read(cx).plugins_updating;
                                    let name_for_del = name.clone();
                                    Button::new(("del-plugin", idx))
                                        .ghost()
                                        .small()
                                        .h(px(26.))
                                        .w(px(26.))
                                        .icon(Icon::new(crate::icons::TrashIcon))
                                        .text_color(cx.theme().danger)
                                        .disabled(is_row_deleting || is_busy)
                                        .tooltip(tr(locale, "settings.deleteGroup"))
                                        .on_click(move |_, _, cx| {
                                            let src = src_for_del.clone();
                                            let sc = sc_for_del.clone();
                                            let pname = name_for_del.clone();
                                            let del_key = format!("plugin:{src}");
                                            app_del.update(cx, |s, cx| {
                                                if s.sidecar_connected && !s.plugins_updating {
                                                    s.plugins_updating = true;
                                                    s.settings_deleting_keys.insert(del_key.clone());
                                                    s.status_banner = Some(SharedString::from(format!("Removing {pname}…")));
                                                    cx.notify();
                                                    let client = s.client.clone();
                                                    let cwd = s.active_cwd.to_string_lossy().into_owned();
                                                    let entity = cx.entity().clone();
                                                    cx.spawn(async move |_, cx| {
                                                        let res = client
                                                            .plugin_action(json!({
                                                                "cwd": cwd,
                                                                "action": "remove",
                                                                "source": src,
                                                                "scope": sc,
                                                            }))
                                                            .await;
                                                        let _ = entity.update(cx, |s, cx| {
                                                            s.plugins_updating = false;
                                                            s.settings_deleting_keys.remove(&del_key);
                                                            match res {
                                                                Ok(val) => {
                                                                    s.apply_plugins_response(&val);
                                                                    s.show_success_toast(format!("Removed plugin: {pname}"), cx);
                                                                }
                                                                Err(err) => {
                                                                    s.show_error_toast(format!("Failed to remove {pname}: {err}"), cx);
                                                                }
                                                            }
                                                            cx.notify();
                                                        });
                                                    })
                                                    .detach();
                                                }
                                            });
                                        })
                                        .into_any_element()
                                })
                        })
                })
                .keywords([desc_parts.join(" · ")]),
            );
        }
    }

    SettingPage::new(tr(locale, "settings.plugins"))
        .icon(IconName::HardDrive)
        .group(group)
}

pub fn antigravity_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let is_zh = locale == AppLocale::ZhCn;
    let (agy_state, agy_loading, agy_copy_pending, agy_auth_copied, details_id) = {
        let s = app_state.read(cx);
        (
            s.agy_link_state.clone(),
            s.agy_link_loading,
            s.agy_link_copy_auth_url_pending,
            s.agy_link_auth_copied,
            s.agy_link_details_account_id.clone(),
        )
    };

    let app_add = app_state.clone();
    let app_copy_auth = app_state.clone();
    let app_refresh = app_state.clone();
    let app_clear_cd = app_state.clone();

    // 1. Account Pool & Quotas
    let mut pool_group = SettingGroup::new()
        .title("Account Pool & Quotas")
        .item(
            SettingItem::new(
                "Account Actions",
                SettingField::render(move |_, _, _| {
                    let app_add = app_add.clone();
                    let app_copy_auth = app_copy_auth.clone();
                    let app_refresh = app_refresh.clone();
                    let app_clear_cd = app_clear_cd.clone();
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .flex_wrap()
                        .items_center()
                        .child(
                            Button::new("settings-agy-add-oauth")
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .label("Add Account")
                                .on_click(move |_, _, cx| {
                                    app_add.update(cx, |s, cx| {
                                        s.send_agy_command("/agy add".to_string(), cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("settings-agy-copy-auth-url")
                                .outline()
                                .small()
                                .icon(if agy_auth_copied {
                                    IconName::Check
                                } else {
                                    IconName::Copy
                                })
                                .loading(agy_copy_pending)
                                .disabled(agy_copy_pending)
                                .label(if agy_auth_copied {
                                    "Copied Link"
                                } else {
                                    "Copy Login Link"
                                })
                                .tooltip("Copy Google OAuth login URL to open in another browser")
                                .on_click(move |_, _, cx| {
                                    app_copy_auth.update(cx, |s, cx| {
                                        s.copy_agy_auth_url(cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("settings-agy-refresh")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .loading(agy_loading)
                                .disabled(agy_loading)
                                .label("Refresh")
                                .on_click(move |_, _, cx| {
                                    app_refresh.update(cx, |s, cx| {
                                        s.send_agy_command("/agy refresh".to_string(), cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("settings-agy-clear-cd")
                                .outline()
                                .small()
                                .label("Clear Cooldowns")
                                .on_click(move |_, _, cx| {
                                    app_clear_cd.update(cx, |s, cx| {
                                        s.send_agy_command("/agy clear-cooldown".to_string(), cx);
                                    });
                                }),
                        )
                }),
            ),
        );

    if let Some(ref st) = agy_state {
        if let Some(ref reason) = st.dormant_reason {
            pool_group = pool_group.item(
                SettingItem::new(
                    if is_zh { "扩展已休眠" } else { "Extension Dormant" },
                    SettingField::render(move |_, _, _| Tag::color(ColorName::Red).small().child(if is_zh { "被封禁/休眠" } else { "Dormant" })),
                )
                .description(reason.clone()),
            );
        }

        if st.accounts.is_empty() {
            pool_group = pool_group.item(
                SettingItem::new(
                    if is_zh { "暂无账号" } else { "No Accounts" },
                    SettingField::render(move |_, _, _| Tag::color(ColorName::Gray).small().child(if is_zh { "空" } else { "Empty" })),
                )
                .description(if is_zh { "点击上方「添加账号」通过 Google 账号登录。" } else { "Click 'Add Account' above to sign in with a Google account." }),
            );
        } else {
            for (idx, acc) in st.accounts.iter().enumerate() {
                let email = acc.email.clone().unwrap_or_else(|| acc.alias.clone());
                let tier_label = acc.tier.clone();
                let mut quota_bars: Vec<(&'static str, &'static str, Option<i32>, Option<String>)> = vec![
                    ("Gemini", "5H", acc.five_hour_pct, acc.five_hour_reset.clone()),
                    ("Gemini", "7D", acc.weekly_pct, acc.weekly_reset.clone()),
                ];
                if acc.argon_pct.is_some() || acc.argon_reset.is_some() {
                    quota_bars.push(("Argon", "7D", acc.argon_pct, acc.argon_reset.clone()));
                }

                let is_active = acc.active;
                let is_disabled = acc.disabled;
                let is_cooldown = acc.cooldown_until.is_some();
                let is_reauth = acc.auth_required;
                let is_system_home = acc.system_home;
                let is_duplicate_email = acc
                    .email
                    .as_deref()
                    .map(|e| {
                        let norm = e.trim().to_lowercase();
                        !norm.is_empty()
                            && st
                                .accounts
                                .iter()
                                .filter(|other| {
                                    other
                                        .email
                                        .as_deref()
                                        .map(|oe| oe.trim().to_lowercase() == norm)
                                        .unwrap_or(false)
                                })
                                .count()
                                > 1
                    })
                    .unwrap_or(false);
                let is_details_open = details_id.as_deref() == Some(acc.id.as_str());

                let acc_id_use = acc.id.clone();
                let acc_id_reauth = acc.id.clone();
                let acc_id_reauth_copy = acc.id.clone();
                let acc_id_plan = acc.id.clone();
                let acc_plan_override = acc.plan_tier_override.clone();
                let acc_id_toggle = acc.id.clone();
                let acc_id_det = acc.id.clone();
                let acc_id_rm = acc.id.clone();
                let app_use = app_state.clone();
                let app_reauth = app_state.clone();
                let app_reauth_copy = app_state.clone();
                let app_plan = app_state.clone();
                let app_toggle = app_state.clone();
                let app_det = app_state.clone();
                let app_rm = app_state.clone();
                let is_acc_deleting = app_state
                    .read(cx)
                    .settings_deleting_keys
                    .contains(&format!("agy:{}", acc.id));

                pool_group = pool_group.item(
                    SettingItem::render(move |_, _, cx| {
                        let email = email.clone();
                        let tier_label = tier_label.clone();
                        let quota_bars = quota_bars.clone();
                        let acc_id_use = acc_id_use.clone();
                        let acc_id_reauth = acc_id_reauth.clone();
                        let acc_id_reauth_copy = acc_id_reauth_copy.clone();
                        let acc_id_plan = acc_id_plan.clone();
                        let acc_plan_override = acc_plan_override.clone();
                        let acc_id_toggle = acc_id_toggle.clone();
                        let acc_id_det = acc_id_det.clone();
                        let acc_id_rm = acc_id_rm.clone();
                        let app_use = app_use.clone();
                        let app_reauth = app_reauth.clone();
                        let app_reauth_copy = app_reauth_copy.clone();
                        let app_plan = app_plan.clone();
                        let app_toggle = app_toggle.clone();
                        let app_det = app_det.clone();
                        let app_rm = app_rm.clone();

                        v_flex()
                            .w_full()
                            .gap_2()
                            .px_3()
                            .py_2p5()
                            .rounded_md()
                            .border_1()
                            .border_color(if is_active {
                                cx.theme().primary
                            } else {
                                cx.theme().border
                            })
                            .bg(cx.theme().background)
                            .child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .items_center()
                                            .gap_1p5()
                                            .flex_wrap()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_medium()
                                                    .text_color(cx.theme().foreground)
                                                    .child(email),
                                            )
                                            .child({
                                                let is_pro = {
                                                    let lower = tier_label.to_lowercase();
                                                    lower.contains("pro") || lower.contains("ultra")
                                                };
                                                if is_pro {
                                                    let label = if tier_label.is_empty() { "Pro" } else { tier_label.as_str() };
                                                    Tag::color(ColorName::Purple).small().child(SharedString::from(label.to_string()))
                                                } else {
                                                    let label = if tier_label.is_empty()
                                                        || tier_label.eq_ignore_ascii_case("free")
                                                        || tier_label.eq_ignore_ascii_case("standard")
                                                    {
                                                        if is_zh { "免费" } else { "Free" }
                                                    } else {
                                                        tier_label.as_str()
                                                    };
                                                    Tag::color(ColorName::Gray).small().child(SharedString::from(label.to_string()))
                                                }
                                            })
                                            .when(is_active, |el| {
                                                el.child(Tag::color(ColorName::Green).small().child(if is_zh { "激活" } else { "Active" }))
                                            })
                                            .when(is_disabled, |el| {
                                                el.child(Tag::color(ColorName::Orange).small().child(if is_zh { "停用" } else { "Disabled" }))
                                            })
                                            .when(!is_disabled && is_cooldown, |el| {
                                                el.child(Tag::color(ColorName::Amber).small().child(if is_zh { "冷却中" } else { "Cooldown" }))
                                            })
                                            .when(is_reauth, |el| {
                                                el.child(Tag::color(ColorName::Red).small().child(if is_zh { "被封禁" } else { "Banned" }))
                                            })
                                            .when(is_duplicate_email, |el| {
                                                el.child(Tag::color(ColorName::Yellow).small().child(if is_zh { "重复登录" } else { "Duplicate Login" }))
                                            }),
                                    )
                                    .when(is_acc_deleting, |el| {
                                        el.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .px_2()
                                                .child(
                                                    Spinner::new()
                                                        .xsmall()
                                                        .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child("删除中…"),
                                                ),
                                        )
                                    })
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .flex_shrink_0()
                                            .when(is_reauth || (is_system_home && is_duplicate_email), |el| {
                                                let relogin_cmd = if is_system_home {
                                                    "/agy primary".to_string()
                                                } else {
                                                    format!("/agy reauth {}", acc_id_reauth)
                                                };
                                                el.child(
                                                    Button::new(("settings-agy-reauth-primary", idx))
                                                        .outline()
                                                        .small()
                                                        .disabled(is_acc_deleting)
                                                        .label("Re-login")
                                                        .tooltip("Re-authenticate this account (Google OAuth)")
                                                        .on_click(move |_, _, cx| {
                                                            let cmd = relogin_cmd.clone();
                                                            app_reauth.update(cx, |s, cx| {
                                                                s.send_agy_command(cmd, cx);
                                                            });
                                                        }),
                                                )
                                                .child(
                                                    Button::new(("settings-agy-reauth-copy", idx))
                                                        .outline()
                                                        .small()
                                                        .disabled(is_acc_deleting || agy_copy_pending)
                                                        .loading(agy_copy_pending)
                                                        .icon(IconName::Copy)
                                                        .tooltip("Copy Re-login Link (open in another browser)")
                                                        .on_click(move |_, _, cx| {
                                                            let id = acc_id_reauth_copy.clone();
                                                            app_reauth_copy.update(cx, |s, cx| {
                                                                s.copy_agy_relogin_url(&id, is_system_home, cx);
                                                            });
                                                        }),
                                                )
                                            })
                                            .when(!is_active && !is_disabled, |el| {
                                                el.child(
                                                    Button::new(("settings-agy-use", idx))
                                                        .outline()
                                                        .small()
                                                        .disabled(is_acc_deleting)
                                                        .label("Use")
                                                        .on_click(move |_, _, cx| {
                                                            let id = acc_id_use.clone();
                                                            app_use.update(cx, |s, cx| {
                                                                s.send_agy_command(format!("/agy switch {id}"), cx);
                                                            });
                                                        }),
                                                )
                                            })
                                            .child({
                                                let cur_plan = acc_plan_override
                                                    .as_deref()
                                                    .unwrap_or("auto")
                                                    .to_ascii_lowercase();
                                                let (plan_label, next_plan) = match cur_plan.as_str() {
                                                    "pro" => ("Plan: PRO", "ultra"),
                                                    "ultra" => ("Plan: ULTRA", "free"),
                                                    "free" => ("Plan: FREE", "enterprise"),
                                                    "enterprise" => ("Plan: ENT", "auto"),
                                                    _ => ("Plan: Auto", "pro"),
                                                };
                                                Button::new(("settings-agy-plan", idx))
                                                    .outline()
                                                    .small()
                                                    .disabled(is_acc_deleting)
                                                    .label(plan_label)
                                                    .tooltip("Click to cycle plan tier override (Auto → Pro → Ultra → Free → Enterprise)")
                                                    .on_click(move |_, _, cx| {
                                                        let id = acc_id_plan.clone();
                                                        let next = next_plan.to_string();
                                                        app_plan.update(cx, |s, cx| {
                                                            s.send_agy_command(format!("/agy plan {id} {next}"), cx);
                                                        });
                                                    })
                                            })
                                            .child({
                                                let btn = Button::new(("settings-agy-details", idx))
                                                    .small()
                                                    .disabled(is_acc_deleting)
                                                    .label("Models")
                                                    .on_click(move |_, _, cx| {
                                                        let id = acc_id_det.clone();
                                                        app_det.update(cx, |s, cx| {
                                                            if s.agy_link_details_account_id.as_deref() == Some(id.as_str()) {
                                                                s.agy_link_details_account_id = None;
                                                            } else {
                                                                s.agy_link_details_account_id = Some(id);
                                                            }
                                                            cx.notify();
                                                        });
                                                    });
                                                if is_details_open { btn.primary() } else { btn.outline() }
                                            })
                                            .child({
                                                let is_toggling = app_toggle
                                                    .read(cx)
                                                    .settings_deleting_keys
                                                    .contains(&format!("agy:toggle:{acc_id_toggle}"));
                                                let is_busy_sw = is_acc_deleting || is_toggling || agy_loading;
                                                h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .when(is_toggling, |el| {
                                                        el.child(
                                                            Spinner::new()
                                                                .xsmall()
                                                                .icon(Icon::new(crate::icons::LoaderCircleIcon)),
                                                        )
                                                    })
                                                    .child(
                                                        Switch::new(("settings-agy-sw", idx))
                                                            .checked(!is_disabled)
                                                            .disabled(is_busy_sw)
                                                            .on_click(move |checked, _, cx| {
                                                                let id = acc_id_toggle.clone();
                                                                let tog_key = format!("agy:toggle:{id}");
                                                                let cmd = if *checked {
                                                                    format!("/agy enable {id}")
                                                                } else {
                                                                    format!("/agy disable {id}")
                                                                };
                                                                app_toggle.update(cx, |s, cx| {
                                                                    s.settings_deleting_keys.insert(tog_key);
                                                                    s.send_agy_command(cmd, cx);
                                                                });
                                                            }),
                                                    )
                                            })
                                            .when(!is_system_home, |el| {
                                                el.child(
                                                    Button::new(("settings-agy-remove", idx))
                                                        .ghost()
                                                        .small()
                                                        .h(px(28.))
                                                        .w(px(28.))
                                                        .disabled(is_acc_deleting)
                                                        .icon(Icon::new(crate::icons::TrashIcon))
                                                        .text_color(cx.theme().danger)
                                                        .on_click(move |_, _, cx| {
                                                            let id = acc_id_rm.clone();
                                                            let del_key = format!("agy:{id}");
                                                            app_rm.update(cx, |s, cx| {
                                                                s.settings_deleting_keys.insert(del_key);
                                                                s.send_agy_command(format!("/agy remove {id}"), cx);
                                                            });
                                                        }),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap_2()
                                    .pt_1()
                                    .children(quota_bars.into_iter().enumerate().map(
                                        |(qidx, (series, window_label, pct_opt, reset_opt))| {
                                            let pct = pct_opt.unwrap_or(0).clamp(0, 100);
                                            let pct_text = pct_opt
                                                .map(|p| format!("{p}%"))
                                                .unwrap_or_else(|| "—".to_string());
                                            let reset_text = reset_opt
                                                .as_deref()
                                                .map(str::trim)
                                                .filter(|s| !s.is_empty())
                                                .unwrap_or("—")
                                                .to_string();
                                            v_flex()
                                                .w_full()
                                                .gap_1()
                                                .child(
                                                    h_flex()
                                                        .w_full()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_xs()
                                                        .child(
                                                            h_flex()
                                                                .items_center()
                                                                .gap_2()
                                                                .child(
                                                                    div()
                                                                        .font_medium()
                                                                        .text_color(cx.theme().foreground)
                                                                        .child(series),
                                                                )
                                                                .child(
                                                                    Tag::secondary()
                                                                        .small()
                                                                        .child(window_label),
                                                                )
                                                                .child(
                                                                    h_flex()
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .text_color(cx.theme().muted_foreground)
                                                                        .child(
                                                                            Icon::new(crate::icons::ClockIcon)
                                                                                .xsmall(),
                                                                        )
                                                                        .child(reset_text),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_medium()
                                                                .text_color(cx.theme().foreground)
                                                                .child(pct_text),
                                                        ),
                                                )
                                                .child({
                                                    let bar_color = if pct >= 66 {
                                                        cx.theme().success
                                                    } else if pct >= 33 {
                                                        cx.theme().warning
                                                    } else {
                                                        cx.theme().danger
                                                    };
                                                    Progress::new(("agy-quota-bar", idx * 10 + qidx))
                                                        .value(pct as f32)
                                                        .color(bar_color)
                                                })
                                        },
                                    )),
                            )
                    }),
                );
            }
        }
    } else {
        pool_group = pool_group.item(
            SettingItem::new(
                "Loading Antigravity Pool",
                SettingField::render(move |_, _, _| {
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(Spinner::new().xsmall().icon(Icon::new(crate::icons::LoaderCircleIcon)))
                        .child(
                            div()
                                .text_xs()
                                .child(if agy_loading { "Refreshing…" } else { "Connecting…" }),
                        )
                }),
            )
            .description("Waiting for pi-agy-link extension to report account pool and quotas…"),
        );
    }

    // 2. Auto-Switch & Pool Rotation
    let app_mode_r = app_state.clone();
    let app_mode_w = app_state.clone();
    let app_fb_r = app_state.clone();
    let app_fb_w = app_state.clone();
    let app_wu_r = app_state.clone();
    let app_wu_w = app_state.clone();

    let mode_options = vec![
        (SharedString::from("sequential"), SharedString::from("Sequential (Primary + Fallback)")),
        (SharedString::from("round-robin"), SharedString::from("Round-Robin (Load Balance)")),
    ];

    let rotation_group = SettingGroup::new()
        .title("Auto-Switch & Pool Rotation")
        .item(
            SettingItem::new(
                "Pool Rotation Mode",
                SettingField::dropdown(
                    mode_options,
                    move |cx: &App| {
                        let m = app_mode_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.mode.as_str())
                            .unwrap_or("sequential");
                        SharedString::from(m.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_mode_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy mode {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Sequential sticks to primary until 429/quota depletion; Round-Robin rotates across ready accounts."),
        )
        .item(
            SettingItem::new(
                "Auto Fallback Model",
                SettingField::switch(
                    move |cx: &App| {
                        app_fb_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.auto_fallback_model)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy auto-fallback on" } else { "/agy auto-fallback off" };
                        app_fb_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Automatically fall back to an available lower-tier model when the active model is exhausted."),
        )
        .item(
            SettingItem::new(
                "Auto 7-Day Quota Warmup",
                SettingField::render(move |_, _, cx| {
                    let on = app_wu_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.auto_warmup)
                        .unwrap_or(false);
                    let app_sw = app_wu_w.clone();
                    let app_run = app_wu_w.clone();
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("agy-warmup-run-now")
                                .outline()
                                .small()
                                .label("Run Now")
                                .tooltip("Trigger a manual warmup probe across accounts (/agy warmup run)")
                                .on_click(move |_, _, cx| {
                                    app_run.update(cx, |s, cx| {
                                        s.send_agy_command("/agy warmup run".to_string(), cx);
                                    });
                                }),
                        )
                        .child(
                            Switch::new("agy-warmup-switch")
                                .checked(on)
                                .on_click(move |val, _, cx| {
                                    let cmd = if *val { "/agy warmup on" } else { "/agy warmup off" };
                                    app_sw.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                                }),
                        )
                }),
            )
            .description("Send a minimal probe on cold start or reset window to activate the upstream quota timer."),
        )
        .item({
            let app_ww_r = app_state.clone();
            let app_ww_w = app_state.clone();
            let ww_options = vec![
                (SharedString::from("weekly"), SharedString::from("Weekly (7d)")),
                (SharedString::from("5h"), SharedString::from("5-Hour Window")),
                (SharedString::from("both"), SharedString::from("Both (Weekly + 5h)")),
            ];
            SettingItem::new(
                "Warmup Windows",
                SettingField::dropdown(
                    ww_options,
                    move |cx: &App| {
                        let w = app_ww_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.warmup_windows.as_str())
                            .unwrap_or("weekly");
                        SharedString::from(if w.is_empty() { "weekly" } else { w }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_ww_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy warmup windows {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Which quota windows automatic warmup probes should target.")
        })
        .item({
            let app_wi_r = app_state.clone();
            let app_wi_w = app_state.clone();
            let wi_options = vec![
                (SharedString::from("off"), SharedString::from("Off")),
                (SharedString::from("4"), SharedString::from("Every 4h")),
                (SharedString::from("6"), SharedString::from("Every 6h")),
                (SharedString::from("8"), SharedString::from("Every 8h")),
                (SharedString::from("12"), SharedString::from("Every 12h")),
                (SharedString::from("24"), SharedString::from("Every 24h")),
            ];
            SettingItem::new(
                "Warmup Fixed Interval",
                SettingField::dropdown(
                    wi_options,
                    move |cx: &App| {
                        let hrs = app_wi_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.warmup_interval_hours)
                            .unwrap_or(0);
                        SharedString::from(if hrs == 0 { "off".to_string() } else { hrs.to_string() })
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_wi_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy warmup interval {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Optional periodic warmup interval in hours (4–168h, or Off).")
        })
        .item({
            let app_wp_r = app_state.clone();
            let app_wp_w = app_state.clone();
            let wp_options = vec![
                (SharedString::from("0"), SharedString::from("Unlimited")),
                (SharedString::from("4"), SharedString::from("4 probes")),
                (SharedString::from("8"), SharedString::from("8 probes")),
                (SharedString::from("12"), SharedString::from("12 probes")),
                (SharedString::from("24"), SharedString::from("24 probes")),
                (SharedString::from("50"), SharedString::from("50 probes")),
            ];
            SettingItem::new(
                "Warmup Max Probes / Run",
                SettingField::dropdown(
                    wp_options,
                    move |cx: &App| {
                        let n = app_wp_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.warmup_max_probes_per_run)
                            .unwrap_or(12);
                        SharedString::from(n.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_wp_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy warmup max-probes {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Maximum number of warmup probes sent in a single sweep (0 = unlimited).")
        })
        .item({
            let app_wd_r = app_state.clone();
            let app_wd_w = app_state.clone();
            SettingItem::new(
                "Warmup Daily Time (HH:MM)",
                SettingField::render(move |_, window, cx| {
                    let current_val = app_wd_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.warmup_daily_time.clone())
                        .unwrap_or_default();

                    struct AgyWarmupDailyState {
                        input: Entity<InputState>,
                        last_synced: String,
                        _sub: gpui_kit::Subscription,
                    }

                    let state_entity = window.use_keyed_state(
                        SharedString::from("agy-warmup-daily-input"),
                        cx,
                        {
                            let initial = current_val.clone();
                            let app_w = app_wd_w.clone();
                            move |window, cx| {
                                let input = cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .default_value(initial.clone())
                                        .placeholder("08:30 (leave empty for off)")
                                });
                                let _sub = cx.subscribe(&input, move |_st, inp, ev: &InputEvent, cx| {
                                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                                        let val = inp.read(cx).value().trim().to_string();
                                        let cmd = if val.is_empty() {
                                            "/agy warmup daily off".to_string()
                                        } else {
                                            format!("/agy warmup daily {val}")
                                        };
                                        app_w.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                                    }
                                });
                                AgyWarmupDailyState {
                                    input,
                                    last_synced: initial,
                                    _sub,
                                }
                            }
                        },
                    );

                    state_entity.update(cx, |st, cx| {
                        let is_focused = st.input.read(cx).focus_handle(cx).is_focused(window);
                        if !is_focused && st.last_synced != current_val {
                            st.last_synced = current_val.clone();
                            st.input.update(cx, |inp, cx| {
                                inp.set_value(current_val.clone(), window, cx);
                            });
                        }
                    });

                    let inp_entity = state_entity.read(cx).input.clone();
                    Input::new(&inp_entity).small().w(SETTINGS_DROPDOWN_W)
                }),
            )
            .description("Optional 24-hour daily warmup schedule (e.g. 08:30). Clear to disable.")
        })
        .item({
            let app_wt_r = app_state.clone();
            let app_wt_w = app_state.clone();
            SettingItem::new(
                "Warmup Timezone (IANA)",
                SettingField::render(move |_, window, cx| {
                    let current_val = app_wt_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.warmup_timezone.clone())
                        .unwrap_or_default();

                    struct AgyWarmupTzState {
                        input: Entity<InputState>,
                        last_synced: String,
                        _sub: gpui_kit::Subscription,
                    }

                    let state_entity = window.use_keyed_state(
                        SharedString::from("agy-warmup-tz-input"),
                        cx,
                        {
                            let initial = current_val.clone();
                            let app_w = app_wt_w.clone();
                            move |window, cx| {
                                let input = cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .default_value(initial.clone())
                                        .placeholder("Asia/Shanghai (empty = local)")
                                });
                                let _sub = cx.subscribe(&input, move |_st, inp, ev: &InputEvent, cx| {
                                    if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                                        let val = inp.read(cx).value().trim().to_string();
                                        let cmd = if val.is_empty() {
                                            "/agy warmup timezone local".to_string()
                                        } else {
                                            format!("/agy warmup timezone {val}")
                                        };
                                        app_w.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                                    }
                                });
                                AgyWarmupTzState {
                                    input,
                                    last_synced: initial,
                                    _sub,
                                }
                            }
                        },
                    );

                    state_entity.update(cx, |st, cx| {
                        let is_focused = st.input.read(cx).focus_handle(cx).is_focused(window);
                        if !is_focused && st.last_synced != current_val {
                            st.last_synced = current_val.clone();
                            st.input.update(cx, |inp, cx| {
                                inp.set_value(current_val.clone(), window, cx);
                            });
                        }
                    });

                    let inp_entity = state_entity.read(cx).input.clone();
                    Input::new(&inp_entity).small().w(SETTINGS_DROPDOWN_W)
                }),
            )
            .description("Optional IANA timezone for daily warmup (e.g. Asia/Shanghai, UTC). Empty uses local timezone.")
        });

    // 3. Model Display & Thinking
    let app_pw_r = app_state.clone();
    let app_pw_w = app_state.clone();
    let app_eff_r = app_state.clone();
    let app_eff_w = app_state.clone();

    let effort_options = vec![
        (SharedString::from("default"), SharedString::from("Model Default")),
        (SharedString::from("low"), SharedString::from("Low")),
        (SharedString::from("medium"), SharedString::from("Medium")),
        (SharedString::from("high"), SharedString::from("High")),
    ];

    let model_group = SettingGroup::new()
        .title("Model Display & Thinking")
        .item(
            SettingItem::new(
                "Pool-Wide Model Catalog",
                SettingField::switch(
                    move |cx: &App| {
                        app_pw_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.pool_wide_catalog)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy pool-wide on" } else { "/agy pool-wide off" };
                        app_pw_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Show the union of models supported by all enabled pool accounts in the model picker."),
        )
        .item(
            SettingItem::new(
                "Default Thinking Effort",
                SettingField::dropdown(
                    effort_options,
                    move |cx: &App| {
                        let eff = app_eff_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.default_effort.as_str())
                            .unwrap_or("");
                        SharedString::from(if eff.is_empty() { "default" } else { eff }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_eff_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy effort {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Default reasoning effort level passed to effort-capable Antigravity models."),
        );

    let visibility_models = agy_state
        .as_ref()
        .map(|s| s.available_models.clone())
        .unwrap_or_default();
    let hidden_models_snapshot = agy_state
        .as_ref()
        .map(|s| s.settings.hidden_models.clone())
        .unwrap_or_default();
    let app_hm_w = app_state.clone();

    let visibility_group = SettingGroup::new()
        .title("Model Visibility")
        .item(SettingItem::render(move |_, _, cx| {
            let models = visibility_models.clone();
            let hidden = hidden_models_snapshot.clone();
            let app_hm_w = app_hm_w.clone();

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
                            el.child(
                                div()
                                    .px_3()
                                    .py_4()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("No models discovered yet. Refresh the account pool above."),
                            )
                        })
                        .children(models.into_iter().enumerate().map(|(idx, model_id)| {
                            let is_hidden = hidden.iter().any(|h| h == &model_id);
                            let mid_write = model_id.clone();
                            let app_hm_w = app_hm_w.clone();
                            h_flex()
                                .w_full()
                                .items_center()
                                .px_3()
                                .py_2()
                                .when(idx > 0, |el| el.border_t_1().border_color(cx.theme().border))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(cx.theme().foreground)
                                        .child(model_id),
                                )
                                .child(
                                    h_flex().w(px(84.)).items_center().child(if is_hidden {
                                        Tag::secondary().small().child("Hidden").into_any_element()
                                    } else {
                                        Tag::primary().small().child("Shown").into_any_element()
                                    }),
                                )
                                .child(
                                    h_flex().w(px(64.)).justify_end().child(
                                        Switch::new(("settings-agy-vis-sw", idx))
                                            .checked(!is_hidden)
                                            .on_click(move |visible, _, cx| {
                                                let mid = mid_write.clone();
                                                app_hm_w.update(cx, |s, cx| {
                                                    let mut list = s
                                                        .agy_link_state
                                                        .as_ref()
                                                        .map(|st| st.settings.hidden_models.clone())
                                                        .unwrap_or_default();
                                                    if *visible {
                                                        list.retain(|h| h != &mid);
                                                    } else if !list.iter().any(|h| h == &mid) {
                                                        list.push(mid);
                                                    }
                                                    if let Some(st) = s.agy_link_state.as_mut() {
                                                        st.settings.hidden_models = list.clone();
                                                    }
                                                    s.sync_agy_selected_model_visibility(cx);
                                                    let arg = if list.is_empty() {
                                                        "clear".to_string()
                                                    } else {
                                                        list.join(",")
                                                    };
                                                    s.send_agy_command(format!("/agy hidden-models {arg}"), cx);
                                                });
                                            }),
                                    ),
                                )
                        })),
                )
        }));

    // 4. Image Generation
    let mut img_model_options = vec![(
        SharedString::from("default"),
        SharedString::from("Default (Gemini Flash)"),
    )];
    if let Some(ref st) = agy_state {
        for m in &st.available_models {
            img_model_options.push((SharedString::from(m.clone()), SharedString::from(m.clone())));
        }
    }
    let img_effort_options = vec![
        (SharedString::from("low"), SharedString::from("Low (Fast)")),
        (SharedString::from("medium"), SharedString::from("Medium")),
        (SharedString::from("high"), SharedString::from("High")),
    ];
    let img_timeout_options = vec![
        (SharedString::from("120"), SharedString::from("120 seconds")),
        (SharedString::from("240"), SharedString::from("240 seconds")),
        (SharedString::from("360"), SharedString::from("360 seconds")),
        (SharedString::from("600"), SharedString::from("600 seconds")),
    ];
    let img_retry_options = vec![
        (SharedString::from("0"), SharedString::from("0 retries")),
        (SharedString::from("1"), SharedString::from("1 retry")),
        (SharedString::from("2"), SharedString::from("2 retries")),
        (SharedString::from("3"), SharedString::from("3 retries")),
    ];

    let app_im_r = app_state.clone();
    let app_im_w = app_state.clone();
    let app_ie_r = app_state.clone();
    let app_ie_w = app_state.clone();
    let app_it_r = app_state.clone();
    let app_it_w = app_state.clone();
    let app_ir_r = app_state.clone();
    let app_ir_w = app_state.clone();
    let app_img_tool_r = app_state.clone();
    let app_img_tool_w = app_state.clone();

    let image_group = SettingGroup::new()
        .title("Image Generation")
        .item(
            SettingItem::new(
                "Image Generation Model",
                SettingField::dropdown(
                    img_model_options,
                    move |cx: &App| {
                        let m = app_im_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.image_model.as_str())
                            .unwrap_or("");
                        SharedString::from(if m.is_empty() { "default" } else { m }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_im_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy image-model {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Model that drives generate_image calls."),
        )
        .item(
            SettingItem::new(
                "Image Thinking Effort",
                SettingField::dropdown(
                    img_effort_options,
                    move |cx: &App| {
                        let e = app_ie_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.image_effort.as_str())
                            .unwrap_or("low");
                        SharedString::from(e.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_ie_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy image-effort {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Reasoning effort used for the image generation prompt hop."),
        )
        .item(
            SettingItem::new(
                "Image Generation Timeout",
                SettingField::dropdown(
                    img_timeout_options,
                    move |cx: &App| {
                        let sec = app_it_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| (s.settings.image_timeout_ms / 1000).max(10))
                            .unwrap_or(240);
                        SharedString::from(sec.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_it_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy image-timeout {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Wall-clock timeout cap for a single image generation run."),
        )
        .item(
            SettingItem::new(
                "Image Generation Retries",
                SettingField::dropdown(
                    img_retry_options,
                    move |cx: &App| {
                        let r = app_ir_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.image_retries)
                            .unwrap_or(1);
                        SharedString::from(r.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_ir_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy image-retries {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Extra retry attempts after a retryable image generation failure."),
        )
        .item(
            SettingItem::new(
                "In-Session agy_image Tool",
                SettingField::switch(
                    move |cx: &App| {
                        app_img_tool_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.image_tool)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy image-tool on" } else { "/agy image-tool off" };
                        app_img_tool_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Expose the agy_image tool to Pi models so they can generate or edit images mid-conversation."),
        );

    // 5. Proxy & Execution
    let transport_options = vec![
        (SharedString::from("cli"), SharedString::from("CLI (Per-Turn Spawn)")),
        (SharedString::from("acp"), SharedString::from("ACP (Persistent Pool)")),
    ];
    let perm_options = vec![
        (SharedString::from("skip"), SharedString::from("skip (Full Auto)")),
        (SharedString::from("accept-edits"), SharedString::from("accept-edits")),
        (SharedString::from("plan"), SharedString::from("plan (Read-Only)")),
    ];
    let mc_options = vec![
        (SharedString::from("0"), SharedString::from("Unlimited")),
        (SharedString::from("2"), SharedString::from("2 streams")),
        (SharedString::from("4"), SharedString::from("4 streams")),
        (SharedString::from("8"), SharedString::from("8 streams")),
    ];

    let app_tr_r = app_state.clone();
    let app_tr_w = app_state.clone();
    let app_sb_r = app_state.clone();
    let app_sb_w = app_state.clone();
    let app_eco_r = app_state.clone();
    let app_eco_w = app_state.clone();
    let app_eco_now = app_state.clone();
    let app_px_r = app_state.clone();
    let app_px_w = app_state.clone();
    let app_pm_r = app_state.clone();
    let app_pm_w = app_state.clone();
    let app_par_r = app_state.clone();
    let app_par_w = app_state.clone();
    let app_mc_r = app_state.clone();
    let app_mc_w = app_state.clone();
    let app_sup_r = app_state.clone();
    let app_sup_w = app_state.clone();

    let acp_desc = if let Some(ref st) = agy_state {
        if st.settings.transport == "acp" {
            let mut extra = Vec::new();
            if st.settings.acp_draining_processes > 0 {
                extra.push(format!("draining: {}", st.settings.acp_draining_processes));
            }
            if st.settings.acp_stray_processes > 0 {
                extra.push(format!("stray: {}", st.settings.acp_stray_processes));
            }
            if st.settings.acp_slot_overwrite_detected_count > 0 {
                extra.push(format!("slot overwrites: {}", st.settings.acp_slot_overwrite_detected_count));
            }
            let suffix = if extra.is_empty() {
                String::new()
            } else {
                format!(", {}", extra.join(", "))
            };
            format!(
                "Choose between per-turn CLI spawns and persistent ACP sessions (active processes: {}, sessions: {}{suffix}).",
                st.settings.acp_active_processes, st.settings.acp_sessions
            )
        } else {
            "Choose between per-turn CLI spawns and persistent ACP sessions (reduces turn startup latency).".to_string()
        }
    } else {
        "Choose between per-turn CLI spawns and persistent ACP sessions (reduces turn startup latency).".to_string()
    };

    let cache_desc = if let Some(cs) = agy_state.as_ref().and_then(|s| s.settings.cache_stats.as_ref()) {
        let turns = cs.today.turns;
        if turns > 0 {
            let rate = cs
                .today
                .hit_percent
                .map(|r| format!("{:.1}%", r))
                .unwrap_or_else(|| "—".to_string());
            let last_str = cs
                .last
                .as_ref()
                .and_then(|l| l.hit_percent)
                .map(|r| format!(", last turn: {:.1}%", r))
                .unwrap_or_default();
            format!("Prompt cache telemetry today across {turns} ACP turn(s) — hit rate: {rate}{last_str}.")
        } else {
            "Prompt cache telemetry for persistent ACP turns (no turns recorded today).".to_string()
        }
    } else {
        "Prompt cache telemetry for persistent ACP turns.".to_string()
    };
    let app_cache_show = app_state.clone();
    let app_cache_reset = app_state.clone();

    let exec_group = SettingGroup::new()
        .title("Proxy & Execution")
        .item(
            SettingItem::new(
                "Transport Mode",
                SettingField::dropdown(
                    transport_options,
                    move |cx: &App| {
                        let t = app_tr_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.transport.as_str())
                            .unwrap_or("cli");
                        SharedString::from(t.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_tr_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy transport {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description(SharedString::from(acp_desc)),
        )
        .item(
            SettingItem::new(
                "ACP Cache Metrics",
                SettingField::render(move |_, _, _| {
                    let app_show = app_cache_show.clone();
                    let app_rst = app_cache_reset.clone();
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("agy-cache-status-btn")
                                .outline()
                                .small()
                                .label("Report")
                                .tooltip("Print detailed ACP cache metrics (/agy cache-status)")
                                .on_click(move |_, _, cx| {
                                    app_show.update(cx, |s, cx| {
                                        s.send_agy_command("/agy cache-status".to_string(), cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("agy-cache-reset-btn")
                                .outline()
                                .small()
                                .label("Reset")
                                .tooltip("Reset ACP cache metrics (/agy cache reset)")
                                .on_click(move |_, _, cx| {
                                    app_rst.update(cx, |s, cx| {
                                        s.send_agy_command("/agy cache reset".to_string(), cx);
                                    });
                                }),
                        )
                }),
            )
            .description(SharedString::from(cache_desc)),
        )
        .item(
            SettingItem::new(
                "Terminal Sandbox",
                SettingField::switch(
                    move |cx: &App| {
                        app_sb_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.sandbox)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy sandbox on" } else { "/agy sandbox off" };
                        app_sb_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Pass --sandbox to agy CLI turns to isolate shell tool execution."),
        )
        .item(
            SettingItem::new(
                "Sync Account Customizations",
                SettingField::render(move |_, _, cx| {
                    let on = app_eco_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.sync_account_customizations)
                        .unwrap_or(false);
                    let app_sw = app_eco_w.clone();
                    let app_btn = app_eco_now.clone();
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("agy-sync-eco-now-btn")
                                .outline()
                                .small()
                                .label("Sync Now")
                                .on_click(move |_, _, cx| {
                                    app_btn.update(cx, |s, cx| {
                                        s.send_agy_command("/agy sync-ecosystem run".to_string(), cx);
                                    });
                                }),
                        )
                        .child(
                            Switch::new("agy-sync-eco-sw")
                                .checked(on)
                                .on_click(move |checked, _, cx| {
                                    let cmd = if *checked {
                                        "/agy sync-ecosystem on"
                                    } else {
                                        "/agy sync-ecosystem off"
                                    };
                                    app_sw.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                                }),
                        )
                }),
            )
            .description("Mirror primary home plugins, skills, and agents into isolated pool accounts."),
        )
        .item(
            SettingItem::new(
                "Global Upstream Proxy",
                SettingField::render(move |_, window, cx| {
                    struct AgyProxyFieldState {
                        input: Entity<InputState>,
                        last_synced: String,
                        _sub: gpui_kit::Subscription,
                    }
                    let current_proxy = app_px_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.proxy_url.clone())
                        .unwrap_or_default();

                    let apply_proxy = {
                        let app_w = app_px_w.clone();
                        move |raw: String, cx: &mut App| {
                            let trimmed = raw.trim();
                            let cmd = if trimmed.is_empty() {
                                "/agy proxy-global clear".to_string()
                            } else {
                                format!("/agy proxy-global {trimmed}")
                            };
                            app_w.update(cx, |s, cx| {
                                s.send_agy_command(cmd, cx);
                            });
                        }
                    };

                    let state_entity = window.use_keyed_state(
                        SharedString::from("agy-global-proxy-input"),
                        cx,
                        {
                            let initial = current_proxy.clone();
                            let on_ev = apply_proxy.clone();
                            |window, cx| {
                                let input = cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .default_value(initial.clone())
                                        .placeholder("http://127.0.0.1:7890")
                                });
                                let _sub = cx.subscribe(&input, move |_, inp, ev: &InputEvent, cx| {
                                    if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                                        let val = inp.read(cx).value().to_string();
                                        on_ev(val, cx);
                                    }
                                });
                                AgyProxyFieldState {
                                    input,
                                    last_synced: initial,
                                    _sub,
                                }
                            }
                        },
                    );

                    state_entity.update(cx, |st, cx| {
                        let is_focused = st.input.read(cx).focus_handle(cx).is_focused(window);
                        if !is_focused && st.last_synced != current_proxy {
                            st.last_synced = current_proxy.clone();
                            st.input.update(cx, |inp, cx| {
                                inp.set_value(current_proxy.clone(), window, cx);
                            });
                        }
                    });

                    let inp_entity = state_entity.read(cx).input.clone();
                    let inp_save = inp_entity.clone();
                    let inp_clear = inp_entity.clone();
                    let on_save = apply_proxy.clone();
                    let on_clear = apply_proxy.clone();

                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(Input::new(&inp_entity).small().w(px(210.)))
                        .child(
                            Button::new("agy-proxy-save-btn")
                                .outline()
                                .small()
                                .label("Save")
                                .on_click(move |_, _, cx| {
                                    let val = inp_save.read(cx).value().to_string();
                                    on_save(val, cx);
                                }),
                        )
                        .when(!current_proxy.is_empty(), |el| {
                            el.child(
                                Button::new("agy-proxy-clear-btn")
                                    .ghost()
                                    .small()
                                    .label("Clear")
                                    .on_click(move |_, window, cx| {
                                        inp_clear.update(cx, |inp, cx| {
                                            inp.set_value(SharedString::default(), window, cx);
                                        });
                                        on_clear(String::new(), cx);
                                    }),
                            )
                        })
                }),
            )
            .description("Global HTTP/SOCKS5 proxy URL or IP:port for agy spawns and Google quota API calls (leave empty for direct)."),
        )
        .item(
            SettingItem::new(
                "Permission Mode",
                SettingField::dropdown(
                    perm_options,
                    move |cx: &App| {
                        let p = app_pm_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.permission_mode.as_str())
                            .unwrap_or("skip");
                        SharedString::from(p.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_pm_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy permission {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Tool permission mode passed to agy CLI turns."),
        )
        .item(
            SettingItem::new(
                "Same-Account Parallel Sessions",
                SettingField::switch(
                    move |cx: &App| {
                        app_par_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.parallel_same_account)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy parallel on" } else { "/agy parallel off" };
                        app_par_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Allow multiple sessions sharing the same account to run agy in parallel."),
        )
        .item(
            SettingItem::new(
                "Max Concurrent Streams",
                SettingField::dropdown(
                    mc_options,
                    move |cx: &App| {
                        let mc = app_mc_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.max_concurrent)
                            .unwrap_or(0);
                        SharedString::from(mc.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_mc_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy max-concurrent {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Cap concurrent agy request streams across sessions."),
        )
        .item(
            SettingItem::new(
                "Suppress agy CLI Auto-Update",
                SettingField::switch(
                    move |cx: &App| {
                        app_sup_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.suppress_agy_auto_update)
                            .unwrap_or(false)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy suppress-update on" } else { "/agy suppress-update off" };
                        app_sup_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Prevent agy CLI background auto-updater from spawning extra child processes."),
        );

    let app_compact_r = app_state.clone();
    let app_compact_w = app_state.clone();
    let app_retry_r = app_state.clone();
    let app_retry_w = app_state.clone();
    let app_slim_r = app_state.clone();
    let app_slim_w = app_state.clone();
    let app_agent_r = app_state.clone();
    let app_agent_w = app_state.clone();
    let app_agy_set_r = app_state.clone();
    let app_agy_set_w = app_state.clone();

    let compact_options = vec![
        (SharedString::from("default"), SharedString::from("Default (256K)")),
        (SharedString::from("512k"), SharedString::from("512K")),
        (SharedString::from("850k"), SharedString::from("850K")),
        (SharedString::from("900k"), SharedString::from("900K (Recommended)")),
        (SharedString::from("1m"), SharedString::from("1M")),
    ];

    let api_retry_options = vec![
        (SharedString::from("0"), SharedString::from("0 (agy default)")),
        (SharedString::from("1"), SharedString::from("1")),
        (SharedString::from("3"), SharedString::from("3 (Recommended)")),
        (SharedString::from("5"), SharedString::from("5")),
        (SharedString::from("8"), SharedString::from("8")),
        (SharedString::from("10"), SharedString::from("10")),
    ];

    let mut agy_plugins_group = SettingGroup::new()
        .title("AGY Plugins")
        .item({
            let app_inst = app_state.clone();
            let app_ref = app_state.clone();
            SettingItem::new(
                tr(locale, "settings.pluginManagement"),
                SettingField::render(move |_, window, cx| {
                    let is_busy = app_inst.read(cx).agy_link_loading;
                    let show_input = window.use_keyed_state(
                        SharedString::from("agy-plugin-show-install-row"),
                        cx,
                        |_, _| false,
                    );
                    let input_state = window.use_keyed_state(
                        SharedString::from("agy-plugin-install-input"),
                        cx,
                        |window, cx| {
                            cx.new(|cx| {
                                InputState::new(window, cx)
                                    .placeholder("Git URL or local plugin directory…")
                            })
                        },
                    );
                    let is_open = *show_input.read(cx);
                    let inp_entity = input_state.read(cx).clone();
                    let inp_for_btn = inp_entity.clone();
                    let app_for_btn = app_inst.clone();
                    let app_for_ref = app_ref.clone();
                    let show_for_toggle = show_input.clone();
                    let show_for_submit = show_input.clone();

                    h_flex()
                        .w_full()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .when(is_open, |el| {
                            el.child(Input::new(&inp_entity).small().w(px(220.)))
                                .child(
                                    Button::new("agy-plugin-install-submit")
                                        .primary()
                                        .small()
                                        .h(px(28.))
                                        .label("Install")
                                        .loading(is_busy)
                                        .disabled(is_busy)
                                        .on_click(move |_, window, cx| {
                                            let val = inp_for_btn.read(cx).value().trim().to_string();
                                            if val.is_empty() {
                                                return;
                                            }
                                            app_for_btn.update(cx, |s, cx| {
                                                if s.agy_link_loading {
                                                    return;
                                                }
                                                s.send_agy_command(format!("/agy plugin install {val}"), cx);
                                            });
                                            inp_for_btn.update(cx, |st, cx| st.set_value("", window, cx));
                                            show_for_submit.update(cx, |v, _| *v = false);
                                        }),
                                )
                        })
                        .when(!is_open, |el| {
                            el.child(
                                Button::new("agy-plugin-add-btn")
                                    .primary()
                                    .small()
                                    .h(px(28.))
                                    .w(SETTINGS_BTN_W)
                                    .icon(IconName::Plus)
                                    .label(tr(locale, "settings.add"))
                                    .disabled(is_busy)
                                    .on_click(move |_, _, cx| {
                                        show_for_toggle.update(cx, |v, cx| {
                                            *v = true;
                                            cx.notify();
                                        });
                                    }),
                            )
                        })
                        .child(
                            Button::new("agy-plugin-refresh-btn")
                                .outline()
                                .small()
                                .h(px(28.))
                                .w(SETTINGS_BTN_W)
                                .disabled(is_busy)
                                .loading(is_busy)
                                .loading_icon(Icon::new(crate::icons::LoaderCircleIcon))
                                .icon(IconName::RefreshCw)
                                .label(tr(locale, "common.refresh"))
                                .on_click(move |_, _, cx| {
                                    app_for_ref.update(cx, |s, cx| {
                                        if !s.agy_link_loading {
                                            s.send_agy_command("/agy refresh".to_string(), cx);
                                        }
                                    });
                                }),
                        )
                }),
            )
        });

    let all_agy_plugins = agy_state
        .as_ref()
        .map(|s| s.settings.plugins.clone())
        .unwrap_or_default();

    if all_agy_plugins.is_empty() {
        agy_plugins_group = agy_plugins_group.item(SettingItem::new(
            tr(locale, "settings.emptySidecar"),
            SettingField::render(|_, _, _| Tag::secondary().small().child(SharedString::from("0"))),
        ));
    } else {
        for (idx, plugin) in all_agy_plugins.into_iter().enumerate() {
            let pname = plugin.name.clone();
            let display = plugin
                .display_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| plugin.name.clone());
            let source_tag = match plugin.source.as_deref() {
                Some("bundled") => "Bundled",
                Some("github") => "GitHub",
                Some("external") => "Local",
                _ => "Plugin",
            };
            let is_external = plugin.source.as_deref() == Some("external");
            let is_installed = plugin.installed || plugin.enabled;
            let desc = plugin.description.clone();
            let app_btn = app_state.clone();
            agy_plugins_group = agy_plugins_group.item(SettingItem::render(move |_, _, cx| {
                let is_busy = app_btn.read(cx).agy_link_loading;
                let app_click = app_btn.clone();
                let target_name = pname.clone();
                let display = display.clone();
                let desc = desc.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(cx.theme().foreground)
                                            .truncate()
                                            .child(SharedString::from(display)),
                                    )
                                    .child(Tag::secondary().xsmall().child(source_tag))
                                    .child(if is_installed {
                                        Tag::success()
                                            .xsmall()
                                            .child(if plugin.enabled { "Installed" } else { "Disabled" })
                                    } else {
                                        Tag::secondary().xsmall().child("Not Installed")
                                    }),
                            )
                            .when(!desc.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(SharedString::from(desc)),
                                )
                            }),
                    )
                    .child(if is_installed {
                        Button::new(("agy-plugin-uninstall", idx))
                            .ghost()
                            .small()
                            .h(px(28.))
                            .icon(Icon::new(crate::icons::TrashIcon))
                            .text_color(cx.theme().danger)
                            .tooltip("Uninstall")
                            .disabled(is_busy)
                            .on_click(move |_, _, cx| {
                                let n = target_name.clone();
                                app_click.update(cx, |s, cx| {
                                    if s.agy_link_loading {
                                        return;
                                    }
                                    s.send_agy_command(format!("/agy plugin disable {n}"), cx);
                                });
                            })
                            .into_any_element()
                    } else if !is_external {
                        Button::new(("agy-plugin-install", idx))
                            .primary()
                            .small()
                            .h(px(28.))
                            .icon(IconName::Plus)
                            .label("Install")
                            .loading(is_busy)
                            .disabled(is_busy)
                            .on_click(move |_, _, cx| {
                                let n = target_name.clone();
                                app_click.update(cx, |s, cx| {
                                    if s.agy_link_loading {
                                        return;
                                    }
                                    s.send_agy_command(format!("/agy plugin enable {n}"), cx);
                                });
                            })
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
            }));
        }
    }
    let agy_cli_group = SettingGroup::new()
        .title("agy-cli settings")
        .item(
            SettingItem::new(
                "Auto-Compact Threshold",
                SettingField::dropdown(
                    compact_options,
                    move |cx: &App| {
                        let ov = app_compact_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.auto_compact_override)
                            .unwrap_or(0);
                        let key = match ov {
                            0 => "default",
                            512_000 => "512k",
                            850_000 => "850k",
                            900_000 => "900k",
                            1_000_000 => "1m",
                            _ => "default",
                        };
                        SharedString::from(key)
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_compact_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy compact-limit {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Override agy's internal 256K auto-compaction budget via AGY_CLI_AUTO_COMPACT_OVERRIDE (also updates Pi's reported context window)."),
        )
        .item({
            let app_pmb_r = app_state.clone();
            let app_pmb_w = app_state.clone();
            let pmb_options = vec![
                (SharedString::from("default"), SharedString::from("Default (150 KB)")),
                (SharedString::from("300k"), SharedString::from("300 KB")),
                (SharedString::from("512k"), SharedString::from("512 KB")),
                (SharedString::from("1m"), SharedString::from("1 MB")),
                (SharedString::from("2m"), SharedString::from("2 MB")),
                (SharedString::from("0"), SharedString::from("Unlimited (0)")),
            ];
            SettingItem::new(
                "Prompt Max Bytes",
                SettingField::dropdown(
                    pmb_options,
                    move |cx: &App| {
                        let bytes = app_pmb_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.prompt_max_bytes)
                            .unwrap_or(150_000);
                        let key = match bytes {
                            0 => "0",
                            150_000 => "default",
                            300_000 | 307_200 => "300k",
                            512_000 | 524_288 => "512k",
                            1_000_000 | 1_048_576 => "1m",
                            2_000_000 | 2_097_152 => "2m",
                            _ => "default",
                        };
                        SharedString::from(key)
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_pmb_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy prompt-max-bytes {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Maximum UTF-8 byte budget for agy prompts before trimming/spilling context (/agy prompt-max-bytes; 0 = unlimited).")
        })
        .item(
            SettingItem::new(
                "Model API Max Retries",
                SettingField::dropdown(
                    api_retry_options,
                    move |cx: &App| {
                        let r = app_retry_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.model_api_max_retries)
                            .unwrap_or(3);
                        SharedString::from(r.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_retry_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy net retries {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Inject AGY_CLI_MODEL_API_MAX_RETRIES to improve resilience against transient network failures."),
        )
        .item(
            SettingItem::new(
                "Slim Execution Guardrails",
                SettingField::switch(
                    move |cx: &App| {
                        app_slim_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.slim_prompt_rules)
                            .unwrap_or(true)
                    },
                    move |val: bool, cx: &mut App| {
                        let cmd = if val { "/agy slim on" } else { "/agy slim off" };
                        app_slim_w.update(cx, |s, cx| s.send_agy_command(cmd.to_string(), cx));
                    },
                ),
            )
            .description("Pass --disable-slash-commands in print mode and prepend concise execution guardrails."),
        )
        .item(
            SettingItem::new(
                "Custom Agent (--agent)",
                SettingField::render(move |_, window, cx| {
                    struct AgyAgentFieldState {
                        input: Entity<InputState>,
                        last_synced: String,
                        _sub: gpui_kit::Subscription,
                    }
                    let current_agent = app_agent_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.agent.clone())
                        .unwrap_or_default();

                    let apply_agent = {
                        let app_w = app_agent_w.clone();
                        move |raw: String, cx: &mut App| {
                            let trimmed = raw.trim();
                            let cmd = if trimmed.is_empty() {
                                "/agy agent clear".to_string()
                            } else {
                                format!("/agy agent {trimmed}")
                            };
                            app_w.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                        }
                    };

                    let state_entity = window.use_keyed_state(
                        SharedString::from("agy-custom-agent-input"),
                        cx,
                        {
                            let initial = current_agent.clone();
                            let on_ev = apply_agent.clone();
                            |window, cx| {
                                let input = cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .default_value(initial.clone())
                                        .placeholder("default")
                                });
                                let _sub = cx.subscribe(&input, move |_, inp, ev: &InputEvent, cx| {
                                    if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                                        let val = inp.read(cx).value().to_string();
                                        on_ev(val, cx);
                                    }
                                });
                                AgyAgentFieldState {
                                    input,
                                    last_synced: initial,
                                    _sub,
                                }
                            }
                        },
                    );

                    state_entity.update(cx, |st, cx| {
                        let is_focused = st.input.read(cx).focus_handle(cx).is_focused(window);
                        if !is_focused && st.last_synced != current_agent {
                            st.last_synced = current_agent.clone();
                            st.input.update(cx, |inp, cx| {
                                inp.set_value(current_agent.clone(), window, cx);
                            });
                        }
                    });

                    let inp_entity = state_entity.read(cx).input.clone();
                    Input::new(&inp_entity).small().w(SETTINGS_DROPDOWN_W)
                }),
            )
            .description("Optional custom agy agent profile name passed via --agent (leave blank for default)."),
        )
        .item(
            SettingItem::new(
                "CLI Settings Override (--settings)",
                SettingField::render(move |_, window, cx| {
                    struct AgyCliSettingsFieldState {
                        input: Entity<InputState>,
                        last_synced: String,
                        _sub: gpui_kit::Subscription,
                    }
                    let current_val = app_agy_set_r
                        .read(cx)
                        .agy_link_state
                        .as_ref()
                        .map(|s| s.settings.agy_settings.clone())
                        .unwrap_or_default();

                    let apply_val = {
                        let app_w = app_agy_set_w.clone();
                        move |raw: String, cx: &mut App| {
                            let trimmed = raw.trim();
                            let cmd = if trimmed.is_empty() {
                                "/agy settings clear".to_string()
                            } else {
                                format!("/agy settings {trimmed}")
                            };
                            app_w.update(cx, |s, cx| s.send_agy_command(cmd, cx));
                        }
                    };

                    let state_entity = window.use_keyed_state(
                        SharedString::from("agy-cli-settings-input"),
                        cx,
                        {
                            let initial = current_val.clone();
                            let on_ev = apply_val.clone();
                            |window, cx| {
                                let input = cx.new(|cx| {
                                    InputState::new(window, cx)
                                        .default_value(initial.clone())
                                        .placeholder("path or JSON")
                                });
                                let _sub = cx.subscribe(&input, move |_, inp, ev: &InputEvent, cx| {
                                    if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                                        let val = inp.read(cx).value().to_string();
                                        on_ev(val, cx);
                                    }
                                });
                                AgyCliSettingsFieldState {
                                    input,
                                    last_synced: initial,
                                    _sub,
                                }
                            }
                        },
                    );

                    state_entity.update(cx, |st, cx| {
                        let is_focused = st.input.read(cx).focus_handle(cx).is_focused(window);
                        if !is_focused && st.last_synced != current_val {
                            st.last_synced = current_val.clone();
                            st.input.update(cx, |inp, cx| {
                                inp.set_value(current_val.clone(), window, cx);
                            });
                        }
                    });

                    let inp_entity = state_entity.read(cx).input.clone();
                    Input::new(&inp_entity).small().w(SETTINGS_DROPDOWN_W)
                }),
            )
            .description("Optional path or inline JSON object forwarded via --settings."),
        );

    // Orchestrator Overrides
    let mut orch_model_options: Vec<(SharedString, SharedString)> = vec![
        (SharedString::from("auto"), SharedString::from("Auto (agy default)")),
    ];
    if let Some(ref st) = agy_state {
        for m in &st.available_models {
            orch_model_options.push((SharedString::from(m.clone()), SharedString::from(m.clone())));
        }
    }
    let orch_effort_options = vec![
        (SharedString::from("default"), SharedString::from("Default")),
        (SharedString::from("minimal"), SharedString::from("Minimal")),
        (SharedString::from("low"), SharedString::from("Low")),
        (SharedString::from("medium"), SharedString::from("Medium")),
        (SharedString::from("high"), SharedString::from("High")),
        (SharedString::from("max"), SharedString::from("Max")),
    ];
    let app_opm_r = app_state.clone();
    let app_opm_w = app_state.clone();
    let app_ope_r = app_state.clone();
    let app_ope_w = app_state.clone();
    let app_oem_r = app_state.clone();
    let app_oem_w = app_state.clone();
    let app_oee_r = app_state.clone();
    let app_oee_w = app_state.clone();
    let app_orch_clear = app_state.clone();

    let orchestrator_group = SettingGroup::new()
        .title("Orchestrator Overrides")
        .item(
            SettingItem::new(
                "Planner Model",
                SettingField::dropdown(
                    orch_model_options.clone(),
                    move |cx: &App| {
                        let m = app_opm_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.orchestrator_planner_model.as_str())
                            .unwrap_or("");
                        SharedString::from(if m.is_empty() { "auto" } else { m }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_opm_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy orchestrator planner {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Override the planner model used by Antigravity orchestrator models."),
        )
        .item(
            SettingItem::new(
                "Planner Thinking Effort",
                SettingField::dropdown(
                    orch_effort_options.clone(),
                    move |cx: &App| {
                        let e = app_ope_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.orchestrator_planner_effort.as_str())
                            .unwrap_or("");
                        SharedString::from(if e.is_empty() { "default" } else { e }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_ope_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy orchestrator planner-effort {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Thinking effort for the orchestrator planner stage."),
        )
        .item(
            SettingItem::new(
                "Executor Model",
                SettingField::dropdown(
                    orch_model_options,
                    move |cx: &App| {
                        let m = app_oem_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.orchestrator_executor_model.as_str())
                            .unwrap_or("");
                        SharedString::from(if m.is_empty() { "auto" } else { m }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_oem_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy orchestrator executor {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Override the executor model used by Antigravity orchestrator models."),
        )
        .item(
            SettingItem::new(
                "Executor Thinking Effort",
                SettingField::dropdown(
                    orch_effort_options,
                    move |cx: &App| {
                        let e = app_oee_r
                            .read(cx)
                            .agy_link_state
                            .as_ref()
                            .map(|s| s.settings.orchestrator_executor_effort.as_str())
                            .unwrap_or("");
                        SharedString::from(if e.is_empty() { "default" } else { e }.to_string())
                    },
                    move |val: SharedString, cx: &mut App| {
                        app_oee_w.update(cx, |s, cx| {
                            s.send_agy_command(format!("/agy orchestrator executor-effort {val}"), cx);
                        });
                    },
                )
                .w(SETTINGS_DROPDOWN_W),
            )
            .description("Thinking effort for the orchestrator executor stage."),
        )
        .item(
            SettingItem::new(
                "Reset Orchestrator Overrides",
                SettingField::render(move |_, _, _| {
                    let app_clr = app_orch_clear.clone();
                    Button::new("agy-orch-clear-btn")
                        .outline()
                        .small()
                        .label("Reset to Default")
                        .tooltip("Clear planner/executor model and effort overrides (/agy orchestrator clear)")
                        .on_click(move |_, _, cx| {
                            app_clr.update(cx, |s, cx| {
                                s.send_agy_command("/agy orchestrator clear".to_string(), cx);
                            });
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
