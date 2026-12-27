use crate::app_state::AppState;
use crate::client::native_index::user_home;
use crate::client::types::SendShortcut;
use crate::i18n::{AppLocale, tr};
use crate::icons::LoaderCircleIcon;
use crate::settings::{SETTINGS_BTN_W, SETTINGS_DROPDOWN_W, config_path_field};
use crate::themes::{dark_theme_names, light_theme_names};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::slider::Slider;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Axis, Context, Entity, Focusable as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};
use serde_json::json;
use std::path::PathBuf;

fn option_list<T, F: Fn(&T) -> SharedString>(items: &[T], label: F) -> Vec<(SharedString, SharedString)> {
    items.iter().map(|item| { let text = label(item); (text.clone(), text) }).collect()
}

fn dropdown_item(
    label: &'static str,
    options: Vec<(SharedString, SharedString)>,
    scrollable: bool,
    app: &Entity<AppState>,
    read: fn(&AppState) -> SharedString,
    write: fn(&mut AppState, SharedString, &mut Context<AppState>),
) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    let getter = move |cx: &App| read(ar.read(cx));
    let setter = move |val: SharedString, cx: &mut App| aw.update(cx, |s, cx| write(s, val, cx));
    let field = if scrollable {
        SettingField::scrollable_dropdown(options, getter, setter)
    } else {
        SettingField::dropdown(options, getter, setter)
    };
    SettingItem::new(label, field.w(SETTINGS_DROPDOWN_W))
}

fn switch_item(
    label: &'static str,
    app: &Entity<AppState>,
    read: fn(&AppState) -> bool,
    write: fn(&mut AppState, bool, &mut Context<AppState>),
) -> SettingItem {
    let (ar, aw) = (app.clone(), app.clone());
    SettingItem::new(
        label,
        SettingField::switch(
            move |cx: &App| read(ar.read(cx)),
            move |val: bool, cx: &mut App| aw.update(cx, |s, cx| write(s, val, cx)),
        ),
    )
}

fn slider_item(
    label: &'static str,
    reset_id: &'static str,
    val_w: f32,
    default_val: f32,
    locale: AppLocale,
    app: &Entity<AppState>,
    get_val: fn(&AppState) -> f32,
    make_slider: fn(&AppState) -> Slider,
    on_reset: fn(&mut AppState, &mut Window, &mut Context<AppState>),
) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        label,
        SettingField::render(move |_, _, cx| {
            let (val, slider) = { let s = app.read(cx); (get_val(s), make_slider(s)) };
            let app_reset = app.clone();
            h_flex()
                .w(SETTINGS_DROPDOWN_W).items_center().gap_2p5()
                .child(
                    div().w(px(val_w)).text_xs()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().foreground)
                        .child(format!("{val:.0}px")),
                )
                .child(div().flex_1().child(slider))
                .child(
                    Button::new(reset_id).ghost().xsmall().h(px(24.)).w(px(24.))
                        .icon(IconName::RotateCw)
                        .disabled(val == default_val)
                        .tooltip(tr(locale, "settings.reset"))
                        .on_click(move |_, window, cx| app_reset.update(cx, |s, cx| on_reset(s, window, cx))),
                )
        }),
    )
}

fn async_switch_item(
    label: &'static str,
    switch_id: &'static str,
    op_key: &'static str,
    app: &Entity<AppState>,
    read: fn(&AppState) -> bool,
    on_toggle: fn(&mut AppState, bool, &mut Context<AppState>),
) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        label,
        SettingField::render(move |_, _, cx| {
            let (checked, is_pending) = { let s = app.read(cx); (read(s), s.is_async_op_pending(op_key)) };
            let app_write = app.clone();
            h_flex()
                .items_center().gap_2()
                .when(is_pending, |el| el.child(Spinner::new().xsmall().icon(Icon::new(LoaderCircleIcon))))
                .child(
                    Switch::new(switch_id).checked(checked).disabled(is_pending).on_click(move |val: &bool, _, cx| {
                        let val = *val;
                        app_write.update(cx, |s, cx| {
                            if !s.begin_async_op(op_key, cx) { return; }
                            on_toggle(s, val, cx);
                            cx.notify();
                        });
                    }),
                )
        }),
    )
}

fn finish_async_saved(s: &mut AppState, op_key: Option<&'static str>, cx: &mut Context<AppState>) {
    if let Some(key) = op_key { s.end_async_op(key, cx); }
    let msg = tr(s.locale, "toast.settingsSaved");
    s.show_success_toast(msg, cx);
}

fn save_proxy_state(
    s: &mut AppState,
    op_key: Option<&'static str>,
    revert_enabled: Option<bool>,
    cx: &mut Context<AppState>,
) {
    let _ = crate::client::local_store::save_network_proxy_local(
        s.network_proxy.enabled,
        &s.network_proxy.url,
        &s.network_proxy.no_proxy,
    );
    if s.sidecar_connected {
        let (client, entity) = (s.client.clone(), cx.entity().clone());
        let (enabled, url, no_proxy) = (
            s.network_proxy.enabled,
            s.network_proxy.url.clone(),
            s.network_proxy.no_proxy.clone(),
        );
        cx.spawn(async move |_, cx| {
            let res = client.set_network_proxy(json!({ "enabled": enabled, "url": url, "noProxy": no_proxy })).await;
            let _ = entity.update(cx, |s, cx| {
                if let Some(key) = op_key { s.end_async_op(key, cx); }
                match res {
                    Ok(res) => {
                        s.apply_network_proxy_response(&res);
                        let msg = tr(s.locale, "toast.settingsSaved");
                        s.show_success_toast(msg, cx);
                    }
                    Err(err) => {
                        if let Some(prev) = revert_enabled { s.network_proxy.enabled = prev; }
                        s.show_error_toast(format!("{err}"), cx);
                    }
                }
                if op_key.is_none() { cx.notify(); }
            });
        })
        .detach();
    } else {
        finish_async_saved(s, op_key, cx);
    }
}

fn config_path_item(
    label: &'static str,
    id: &'static str,
    path_fn: fn() -> PathBuf,
    create_if_missing: bool,
    locale: AppLocale,
    app: &Entity<AppState>,
) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        label,
        SettingField::render(move |_, _, cx| {
            let p = path_fn();
            let disp = p.to_string_lossy().into_owned();
            config_path_field(id, p, disp, create_if_missing, locale, app.clone(), cx)
        }),
    )
    .layout(Axis::Vertical)
}

fn theme_mode_item(locale: AppLocale, app: &Entity<AppState>) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        tr(locale, "settings.darkMode"),
        SettingField::render(move |_, _, cx| {
            let current_mode = app.read(cx).theme_mode.clone();
            let mut bar = TabBar::new("theme-mode-tabs").segmented().w_full().h(px(32.));
            for (mode, key) in [
                ("dark", "settings.themeDark"),
                ("light", "settings.themeLight"),
                ("system", "settings.themeSystem"),
            ] {
                let app_w = app.clone();
                bar = bar.child(
                    Tab::new().flex_1().label(tr(locale, key)).selected(current_mode == mode)
                        .on_click(move |_, _, cx| app_w.update(cx, |s, cx| s.set_theme_mode(mode.to_string(), cx))),
                );
            }
            div().w(SETTINGS_DROPDOWN_W).child(bar)
        }),
    )
}

fn core_services_item(locale: AppLocale, app: &Entity<AppState>) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        tr(locale, "settings.services"),
        SettingField::render(move |_, _, cx| {
            let (mode, results, active_url) = {
                let s = app.read(cx);
                (s.core_mode.clone(), s.core_probe_results.clone(), s.core_url.clone())
            };
            let mut col = v_flex().w_full().items_end().gap_1p5();
            if mode == "auto" {
                let mut table = v_flex()
                    .w_full().overflow_hidden().rounded_md().border_1().border_color(cx.theme().border)
                    .child(
                        h_flex().w_full().px_2p5().py_1().gap_2().bg(cx.theme().secondary).text_xs()
                            .child(div().flex_1().min_w_0().font_medium().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.serviceAddress")))
                            .child(div().flex_shrink_0().w(px(52.)).text_right().font_medium().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.serviceLink"))),
                    );
                for (idx, candidate) in results.into_iter().enumerate() {
                    let is_active = !active_url.is_empty() && active_url == candidate.url;
                    let (app_link, url) = (app.clone(), candidate.url.clone());
                    table = table.child(
                        h_flex()
                            .w_full().items_center().gap_2().px_2p5().py_1p5()
                            .bg(if idx % 2 == 1 { cx.theme().secondary.opacity(0.45) } else { cx.theme().background })
                            .child(div().w(px(6.)).h(px(6.)).flex_shrink_0().rounded_full().bg(if candidate.found { cx.theme().success } else { cx.theme().danger }))
                            .child(div().flex_shrink_0().text_xs().font_medium().child(SharedString::from(candidate.label)))
                            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(url.clone())))
                            .child(div().flex_shrink_0().w(px(52.)).flex().justify_end().child(
                                Switch::new(("core-link", idx)).checked(is_active).on_click(move |checked: &bool, _, cx| {
                                    let next = if *checked { url.clone() } else { String::new() };
                                    app_link.update(cx, |s, cx| s.set_core_url(next, cx));
                                }),
                            )),
                    );
                }
                col = col.child(table);
            }
            col
        }),
    )
    .layout(Axis::Vertical)
}

fn sidecar_status_item(locale: AppLocale, app: &Entity<AppState>) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        tr(locale, "settings.serviceStatus"),
        SettingField::render(move |_, _, cx| {
            let (connected, url) = { let s = app.read(cx); (s.sidecar_connected, s.client.base_url.clone()) };
            let app_btn = app.clone();
            v_flex()
                .w_full().gap_1p5()
                .child(
                    h_flex().w_full().items_center().justify_between().gap_2()
                        .child(
                            h_flex().items_center().gap_2()
                                .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(if connected { cx.theme().success } else { cx.theme().danger }))
                                .child(div().text_xs().font_medium().child(tr(locale, "settings.serviceStatus"))),
                        )
                        .child(
                            Button::new("settings-sidecar-reconnect").outline().small().h(px(28.)).w(SETTINGS_BTN_W)
                                .icon(IconName::RefreshCw).label(tr(locale, "settings.reconnect"))
                                .on_click(move |_, _, cx| app_btn.update(cx, |s, cx| s.refresh_from_sidecar(cx))),
                        ),
                )
                .child(div().w_full().truncate().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(url)))
                .children(
                    (!connected).then(crate::client::sidecar::read_last_sidecar_error).flatten().map(|err| {
                        div().w_full().text_xs().text_color(cx.theme().danger).child(SharedString::from(err))
                    }),
                )
        }),
    )
    .layout(Axis::Vertical)
}

fn proxy_url_item(locale: AppLocale, app: &Entity<AppState>) -> SettingItem {
    let app = app.clone();
    SettingItem::new(
        tr(locale, "settings.proxyUrl"),
        SettingField::render(move |_, window, cx| {
            struct ProxyUrlFieldState {
                input: Entity<InputState>,
                last_synced: String,
                _sub: gpui_kit::Subscription,
            }
            let (current_url, placeholder) = {
                let proxy = &app.read(cx).network_proxy;
                (
                    proxy.url.clone(),
                    proxy.effective_url.clone().unwrap_or_else(|| "http://127.0.0.1:7890".to_string()),
                )
            };
            let commit_fn = {
                let app_write = app.clone();
                move |raw_val: String, cx: &mut App| {
                    let trimmed = raw_val.trim().to_string();
                    app_write.update(cx, |s, cx| {
                        s.network_proxy.url = trimmed;
                        save_proxy_state(s, None, None, cx);
                        cx.notify();
                    });
                }
            };
            let state_entity = window.use_keyed_state(SharedString::from("general-proxy-url-input"), cx, {
                let (initial, commit_on_ev) = (current_url.clone(), commit_fn.clone());
                |window, cx| {
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()).placeholder(placeholder));
                    let _sub = cx.subscribe(&input, move |_, inp, ev: &InputEvent, cx| {
                        if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                            commit_on_ev(inp.read(cx).value().to_string(), cx);
                        }
                    });
                    ProxyUrlFieldState { input, last_synced: initial, _sub }
                }
            });
            state_entity.update(cx, |st, cx| {
                if !st.input.read(cx).focus_handle(cx).is_focused(window) && st.last_synced != current_url {
                    st.last_synced = current_url.clone();
                    st.input.update(cx, |inp, cx| inp.set_value(current_url.clone(), window, cx));
                }
            });
            let inp = state_entity.read(cx).input.clone();
            let inp_save = inp.clone();
            h_flex()
                .items_center().gap_1p5()
                .child(Input::new(&inp).h(px(32.)).w(px(210.)))
                .child(
                    Button::new("general-proxy-url-save-btn").outline().h(px(32.)).label(tr(locale, "common.save"))
                        .on_click(move |_, _, cx| commit_fn(inp_save.read(cx).value().to_string(), cx)),
                )
        }),
    )
}

pub fn general_setting_page(app_state: Entity<AppState>, locale: AppLocale, _cx: &App) -> SettingPage {
    let lang_options: Vec<_> = AppLocale::all().iter().map(|&l| (l.code().into(), l.label().into())).collect();
    let send_options: Vec<_> = SendShortcut::all()
        .iter()
        .map(|&sc| {
            let label = match sc {
                SendShortcut::Enter => tr(locale, "settings.sendOptionEnter"),
                #[cfg(target_os = "macos")]
                SendShortcut::CmdEnter => tr(locale, "settings.sendOptionCmdEnter"),
                #[cfg(not(target_os = "macos"))]
                SendShortcut::CmdEnter => tr(locale, "settings.sendOptionCtrlEnter"),
                SendShortcut::ShiftEnter => tr(locale, "settings.sendOptionShiftEnter"),
            };
            (SharedString::from(sc.as_str()), SharedString::from(label))
        })
        .collect();
    let collapse_options = vec![
        ("0".into(), tr(locale, "settings.userCollapseOff").into()),
        ("150".into(), "150".into()),
        ("300".into(), "300".into()),
        ("500".into(), "500".into()),
        ("1000".into(), "1000".into()),
    ];
    let core_options = vec![
        ("auto".into(), tr(locale, "settings.piCoreAuto").into()),
        ("manual".into(), tr(locale, "settings.piCoreManual").into()),
    ];
    let link_options = vec![
        ("preview".into(), tr(locale, "settings.fileLinkPreview").into()),
        ("open_default".into(), tr(locale, "settings.fileLinkDefaultApp").into()),
    ];

    let appearance_group = SettingGroup::new()
        .title(tr(locale, "settings.appearance"))
        .item(dropdown_item(
            tr(locale, "settings.language"), lang_options, false, &app_state,
            |s| SharedString::from(s.locale.code()),
            |s, val, cx| s.set_locale(AppLocale::from_code(val.as_ref()), cx),
        ))
        .item(theme_mode_item(locale, &app_state))
        .item(dropdown_item(
            tr(locale, "settings.lightTheme"), option_list(&light_theme_names(), |n| (*n).clone()), true, &app_state,
            |s| s.light_theme_name.clone(),
            |s, val, cx| s.set_light_theme(val, cx),
        ))
        .item(dropdown_item(
            tr(locale, "settings.darkTheme"), option_list(&dark_theme_names(), |n| (*n).clone()), true, &app_state,
            |s| s.dark_theme_name.clone(),
            |s, val, cx| s.set_dark_theme(val, cx),
        ))
        .item(slider_item(
            tr(locale, "settings.uiFontSize"), "reset-ui-font", 48., 13.0, locale, &app_state,
            |s| s.ui_font_size, |s| Slider::new(&s.ui_font_slider),
            |s, w, cx| { s.set_ui_font_size(13.0, cx); s.ui_font_slider.update(cx, |st, cx| st.set_value(13.0, w, cx)); },
        ))
        .item(slider_item(
            tr(locale, "settings.chatFontSize"), "reset-chat-font", 48., 13.0, locale, &app_state,
            |s| s.chat_font_size, |s| Slider::new(&s.chat_font_slider),
            |s, w, cx| { s.set_chat_font_size(13.0, cx); s.chat_font_slider.update(cx, |st, cx| st.set_value(13.0, w, cx)); },
        ))
        .item(slider_item(
            tr(locale, "settings.previewFontSize"), "reset-preview-font", 48., 13.0, locale, &app_state,
            |s| s.preview_font_size, |s| Slider::new(&s.preview_font_slider),
            |s, w, cx| { s.set_preview_font_size(13.0, cx); s.preview_font_slider.update(cx, |st, cx| st.set_value(13.0, w, cx)); },
        ));

    let chat_group = SettingGroup::new()
        .title(tr(locale, "settings.chatPrefs"))
        .item(slider_item(
            tr(locale, "settings.chatContentWidth"), "reset-chat-width", 56., 840.0, locale, &app_state,
            |s| s.chat_content_width, |s| Slider::new(&s.chat_width_slider),
            |s, w, cx| { s.set_chat_content_width(840.0, cx); s.chat_width_slider.update(cx, |st, cx| st.set_value(840.0, w, cx)); },
        ))
        .item(dropdown_item(
            tr(locale, "settings.sendShortcut"), send_options, false, &app_state,
            |s| SharedString::from(s.send_shortcut.as_str()),
            |s, val, cx| s.set_send_shortcut(SendShortcut::from_str(val.as_ref()), cx),
        ))
        .item(dropdown_item(
            tr(locale, "settings.userCollapseChars"), collapse_options, false, &app_state,
            |s| SharedString::from(s.user_collapse_chars.to_string()),
            |s, val, cx| s.set_user_collapse_chars(val.parse::<usize>().unwrap_or(300), cx),
        ))
        .item(switch_item(
            tr(locale, "settings.thinkingExpandedDefault"), &app_state,
            |s| s.thinking_expanded_default, |s, val, cx| s.set_thinking_expanded_default(val, cx),
        ))
        .item(dropdown_item(
            tr(locale, "settings.fileLinkClickAction"), link_options, false, &app_state,
            |s| SharedString::from(s.file_link_click_action.as_str()),
            |s, val, cx| s.set_file_link_click_action(val.to_string(), cx),
        ))
        .item(async_switch_item(
            tr(locale, "settings.artifactsInPanel"), "settings-artifacts-switch", "settings:artifacts", &app_state,
            |s| s.artifacts_prompt_enabled,
            |s, val, cx| {
                s.artifacts_prompt_enabled = val;
                let _ = crate::client::local_store::set_artifacts_prompt_local(val);
                if s.sidecar_connected {
                    let (client, entity) = (s.client.clone(), cx.entity().clone());
                    cx.spawn(async move |_, cx| {
                        let _ = client.set_artifacts_settings(val).await;
                        let _ = entity.update(cx, |s, cx| finish_async_saved(s, Some("settings:artifacts"), cx));
                    }).detach();
                } else {
                    finish_async_saved(s, Some("settings:artifacts"), cx);
                }
            },
        ))
        .item(async_switch_item(
            tr(locale, "settings.autoTitle"), "settings-auto-title-switch", "settings:auto_title", &app_state,
            |s| s.auto_title_enabled,
            |s, val, cx| {
                s.auto_title_enabled = val;
                let _ = crate::client::local_store::set_auto_session_title_local(val);
                if s.sidecar_connected {
                    let (client, entity) = (s.client.clone(), cx.entity().clone());
                    cx.spawn(async move |_, cx| {
                        let _ = client.set_session_title_settings(val).await;
                        let _ = entity.update(cx, |s, cx| finish_async_saved(s, Some("settings:auto_title"), cx));
                    }).detach();
                } else {
                    finish_async_saved(s, Some("settings:auto_title"), cx);
                }
            },
        ));

    let notify_group = SettingGroup::new()
        .title(tr(locale, "settings.notifications"))
        .item(switch_item(tr(locale, "settings.notifyEnabled"), &app_state, |s| s.notify_enabled, |s, val, cx| s.set_notify_enabled(val, cx)))
        .item(switch_item(tr(locale, "settings.notifySound"), &app_state, |s| s.notify_sound, |s, val, cx| s.set_notify_sound(val, cx)));

    let config_group = SettingGroup::new()
        .title(tr(locale, "settings.configFiles"))
        .item(config_path_item(tr(locale, "settings.appConfigPath"), "cfg-picrust-settings", crate::app_settings::settings_path, false, locale, &app_state))
        .item(config_path_item(tr(locale, "settings.settingsJsonPath"), "cfg-settings-json", || user_home().join(".pi").join("agent").join("settings.json"), true, locale, &app_state))
        .item(SettingItem::new(
            tr(locale, "settings.diagnostics"),
            SettingField::render(move |_, _, cx| div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.rendererInfoValue"))),
        ));

    let mut core_group = SettingGroup::new()
        .title(tr(locale, "settings.piCore"))
        .item(dropdown_item(
            tr(locale, "settings.piCore"), core_options, false, &app_state,
            |s| SharedString::from(s.core_mode.clone()),
            |s, val, cx| s.set_core_mode(val.to_string(), cx),
        ))
        .item(core_services_item(locale, &app_state));

    if app_state.read(_cx).core_mode == "manual" {
        let (ar, aw) = (app_state.clone(), app_state.clone());
        core_group = core_group.item(
            SettingItem::new(
                tr(locale, "settings.piCoreUrl"),
                SettingField::input(
                    move |cx: &App| SharedString::from(ar.read(cx).core_url.clone()),
                    move |val: SharedString, cx: &mut App| aw.update(cx, |s, cx| s.set_core_url(val.to_string(), cx)),
                ).w(SETTINGS_DROPDOWN_W),
            ).keywords(["core", "omp", "pi", "endpoint", "url"]),
        );
    }

    let network_group = SettingGroup::new()
        .title(tr(locale, "settings.sidecarNetwork"))
        .item(sidecar_status_item(locale, &app_state))
        .item(async_switch_item(
            tr(locale, "settings.proxyEnabled"), "settings-proxy-switch", "settings:proxy_enabled", &app_state,
            |s| s.network_proxy.enabled,
            |s, val, cx| {
                s.network_proxy.enabled = val;
                save_proxy_state(s, Some("settings:proxy_enabled"), Some(!val), cx);
            },
        ))
        .item(proxy_url_item(locale, &app_state));

    SettingPage::new(tr(locale, "settings.general"))
        .icon(IconName::Settings)
        .default_open(true)
        .group(appearance_group)
        .group(chat_group)
        .group(notify_group)
        .group(config_group)
        .group(core_group)
        .group(network_group)
}
