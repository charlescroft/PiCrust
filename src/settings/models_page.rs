use crate::app_state::{AppState, SettingsAddKind};
use crate::client::native_index::user_home;
use crate::i18n::{AppLocale, format_commas, format_tokens_km, tr};
use crate::icons::{LoaderCircleIcon, PencilIcon, TrashIcon};
use crate::settings::{SETTINGS_BTN_W, config_path_field};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Axis, ClickEvent, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use std::collections::HashSet;

#[derive(Clone, Default)]
struct MergedProvider {
    id: String,
    display_name: Option<String>,
    api: Option<String>,
    base_url: Option<String>,
    has_config: bool,
    has_api_key: bool,
    supports_developer_role: Option<bool>,
    enabled_count: usize,
    from_catalog: bool,
    models: Vec<MergedModel>,
}

#[derive(Clone, Default)]
struct MergedModel {
    id: String,
    name: Option<String>,
    context_window: Option<u64>,
    max_input_tokens: Option<u64>,
    max_tokens: Option<u64>,
    input: Vec<String>,
    reasoning: bool,
    enabled: bool,
    from_config: bool,
    from_catalog: bool,
    model_ref: String,
}

fn merged_providers(state: &AppState) -> Vec<MergedProvider> {
    compute_merged_providers(
        &state.configured_providers,
        &state.enabled_models_overview,
        &state.disabled_providers,
    )
}

fn is_provider_toggle_on(prov: &MergedProvider, disabled_providers: &HashSet<String>) -> bool {
    !disabled_providers.contains(&prov.id)
        && if !prov.models.is_empty() {
            prov.models.iter().any(|m| m.enabled)
        } else {
            prov.enabled_count > 0
        }
}

fn compute_merged_providers(
    configured_providers: &[crate::client::types::ConfiguredProviderInfo],
    overview: &crate::client::types::EnabledModelsOverview,
    disabled_providers: &HashSet<String>,
) -> Vec<MergedProvider> {
    let all_enabled = overview.all_enabled;
    let mut out: Vec<MergedProvider> = configured_providers
        .iter()
        .map(|prov| {
            let prov_disabled = disabled_providers.contains(&prov.id);
            MergedProvider {
                id: prov.id.clone(),
                display_name: prov.display_name.clone(),
                api: prov.api.clone(),
                base_url: prov.base_url.clone(),
                has_config: true,
                has_api_key: prov.has_api_key,
                supports_developer_role: prov.supports_developer_role,
                models: prov
                    .models
                    .iter()
                    .map(|m| MergedModel {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        context_window: m.context_window,
                        max_input_tokens: m.max_input_tokens,
                        max_tokens: m.max_tokens,
                        input: m.input.clone(),
                        reasoning: m.reasoning,
                        enabled: !prov_disabled && all_enabled,
                        from_config: true,
                        model_ref: format!("{}/{}", prov.id, m.id),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }
        })
        .collect();

    for grp in &overview.providers {
        let target = match out.iter_mut().find(|p| p.id == grp.id) {
            Some(p) => p,
            None => {
                out.push(MergedProvider {
                    id: grp.id.clone(),
                    display_name: Some(grp.name.clone()),
                    from_catalog: true,
                    ..Default::default()
                });
                out.last_mut().unwrap()
            }
        };
        let grp_disabled = disabled_providers.contains(&grp.id);
        target.from_catalog = true;
        target.enabled_count = if grp_disabled { 0 } else { grp.enabled_count };
        if target.display_name.is_none() { target.display_name = Some(grp.name.clone()); }
        for m in &grp.models {
            match target.models.iter_mut().find(|x| x.id == m.id) {
                Some(slot) => {
                    slot.enabled = !grp_disabled && m.enabled;
                    slot.from_catalog = true;
                    slot.model_ref = m.model_ref.clone();
                    if slot.context_window.is_none() { slot.context_window = m.context_window; }
                    if slot.name.is_none() { slot.name = Some(m.name.clone()); }
                }
                None if !target.has_config => target.models.push(MergedModel {
                    id: m.id.clone(),
                    name: Some(m.name.clone()),
                    context_window: m.context_window,
                    enabled: !grp_disabled && m.enabled,
                    from_catalog: true,
                    model_ref: m.model_ref.clone(),
                    ..Default::default()
                }),
                None => {}
            }
        }
        if target.has_config {
            if grp_disabled || grp.enabled_count == 0 || !all_enabled {
                for slot in &mut target.models {
                    if !slot.from_catalog {
                        slot.enabled = false;
                    }
                }
            }
            target.enabled_count = if grp_disabled {
                0
            } else {
                target.models.iter().filter(|m| m.enabled).count()
            };
        }
    }

    out.retain(|p| {
        p.has_config
            || p.enabled_count > 0
            || disabled_providers.contains(&p.id)
            || p.models.iter().any(|m| m.enabled)
    });
    out.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()));
    out
}

fn tag_badge(label: impl Into<SharedString>) -> Tag {
    Tag::secondary().small().child(label.into())
}

fn loading_spinner() -> Spinner {
    Spinner::new().xsmall().icon(Icon::new(LoaderCircleIcon))
}

fn deleting_indicator(cx: &App) -> impl IntoElement {
    h_flex()
        .flex_shrink_0().items_center().gap_1p5().px_2()
        .child(loading_spinner())
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child("删除中…"))
}

fn icon_action_btn(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    tooltip: &'static str,
    disabled: bool,
    danger: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let mut btn = Button::new(id)
        .ghost().small().h(px(28.)).w(px(28.))
        .icon(icon).disabled(disabled).tooltip(tooltip).on_click(on_click);
    if danger { btn = btn.text_color(cx.theme().danger); }
    btn
}

fn action_btn(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    primary: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let btn = Button::new(id)
        .small().h(px(28.)).w(SETTINGS_BTN_W).icon(icon).disabled(disabled).label(label).on_click(on_click);
    if primary { btn.primary() } else { btn.outline() }
}

fn render_provider_header(
    pidx: usize,
    prov: &MergedProvider,
    is_open: bool,
    is_prov_deleting: bool,
    locale: AppLocale,
    app: &Entity<AppState>,
    cx: &App,
) -> impl IntoElement {
    let pid = prov.id.clone();
    let title = prov.display_name.clone().filter(|n| !n.is_empty() && n != &pid);
    let (is_toggling, toggle_on) = {
        let s = app.read(cx);
        (
            s.is_async_op_pending(&format!("provider:enable:{pid}")),
            is_provider_toggle_on(prov, &s.disabled_providers),
        )
    };
    let meta_summary = match (&prov.api, &prov.base_url) {
        (Some(api), Some(url)) => format!("{api} · {url}"),
        (Some(api), None) => api.clone(),
        (None, Some(url)) => url.clone(),
        (None, None) => String::new(),
    };
    let (app_toggle, app_enable, app_edit, app_del) = (app.clone(), app.clone(), app.clone(), app.clone());
    let (pid_toggle, pid_enable, pid_edit, pid_del) = (pid.clone(), pid.clone(), pid.clone(), pid.clone());

    h_flex()
        .w_full().items_center().justify_between().gap_2().px_3().py_2()
        .child(
            h_flex()
                .id(("cfg-prov-hdr", pidx)).flex_1().min_w_0().items_center().gap_2().cursor_pointer()
                .on_click(move |_, _, cx| {
                    app_toggle.update(cx, |s, cx| {
                        if !s.expanded_configured_providers.remove(&pid_toggle) {
                            s.expanded_configured_providers.insert(pid_toggle.clone());
                        }
                        cx.notify();
                    });
                })
                .child(Icon::new(if is_open { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall())
                .child(div().flex_shrink_0().text_sm().font_semibold().text_color(cx.theme().foreground).child(SharedString::from(pid)))
                .children(title.map(|name| div().flex_shrink_0().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(name))))
                .child(tag_badge(format_commas(prov.models.len())))
                .children(prov.has_api_key.then(|| tag_badge("API Key")))
                .children((prov.api.as_deref() == Some("openai-completions") && prov.supports_developer_role == Some(false)).then(|| tag_badge(tr(locale, "settings.systemRoleTag"))))
                .children((!meta_summary.is_empty()).then(|| div().flex_1().min_w_0().text_xs().truncate().text_color(cx.theme().muted_foreground).child(SharedString::from(meta_summary)))),
        )
        .when(is_prov_deleting, |el| el.child(deleting_indicator(cx)))
        .child(
            h_flex()
                .flex_shrink_0().items_center().gap_1p5()
                .when(is_toggling, |el| el.child(loading_spinner()))
                .child(
                    Switch::new(SharedString::from(format!("cfg-prov-enable:{pid_enable}"))).checked(toggle_on).disabled(is_prov_deleting || is_toggling)
                        .on_click(move |checked: &bool, _, cx| {
                            let (next, prov) = (*checked, pid_enable.clone());
                            app_enable.update(cx, |s, cx| s.set_provider_enabled(prov, next, cx));
                        }),
                )
                .child(icon_action_btn(
                    ("cfg-prov-edit", pidx), Icon::new(PencilIcon), tr(locale, "settings.editingProvider"),
                    is_prov_deleting || !prov.has_config, false, cx,
                    move |_, _, cx| app_edit.update(cx, |s, cx| {
                        s.discover_error = None;
                        s.settings_add_kind = Some(SettingsAddKind::EditProvider { provider_id: pid_edit.clone() });
                        cx.notify();
                    }),
                ))
                .child(icon_action_btn(
                    ("cfg-prov-del", pidx), Icon::new(TrashIcon), tr(locale, "settings.deleteGroup"),
                    is_prov_deleting, true, cx,
                    move |_, _, cx| app_del.update(cx, |s, cx| s.delete_configured_provider(pid_del.clone(), cx)),
                )),
        )
}

fn render_model_row(
    pidx: usize,
    midx: usize,
    pid: &str,
    m: &MergedModel,
    deleting_keys: &HashSet<String>,
    locale: AppLocale,
    app: &Entity<AppState>,
    cx: &App,
) -> impl IntoElement {
    let key_idx = pidx * 1000 + midx;
    let is_deleting = deleting_keys.contains(&format!("model:{pid}:{}", m.id));
    let r_key = if m.from_catalog { m.model_ref.clone() } else { format!("{pid}/{}", m.id) };
    let is_toggling = app.read(cx).is_async_op_pending(&format!("model:enable:{r_key}"));

    let title = m.name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&m.id).to_string();
    let mut meta_parts = vec![m.id.clone()];
    if let Some(cw) = m.context_window { meta_parts.push(format!("{} ctx", format_tokens_km(cw))); }
    if let Some(mi) = m.max_input_tokens { meta_parts.push(format!("{} in", format_tokens_km(mi))); }
    if let Some(mt) = m.max_tokens { meta_parts.push(format!("{} max", format_tokens_km(mt))); }
    if !m.input.is_empty() { meta_parts.push(m.input.join("+")); }
    if m.reasoning { meta_parts.push("reasoning".to_string()); }

    let (app_en, app_ed, app_del) = (app.clone(), app.clone(), app.clone());
    let (pid_ed, mid_ed, pid_del, mid_del) = (pid.to_string(), m.id.clone(), pid.to_string(), m.id.clone());

    h_flex()
        .w_full().items_center().justify_between().gap_2().px_2p5().py_1p5().rounded_sm().bg(cx.theme().secondary)
        .child(
            v_flex().flex_1().min_w_0().gap_0p5()
                .child(div().text_xs().font_semibold().truncate().child(SharedString::from(title)))
                .child(div().text_xs().truncate().text_color(cx.theme().muted_foreground).child(SharedString::from(meta_parts.join(" · ")))),
        )
        .when(is_deleting, |el| el.child(deleting_indicator(cx)))
        .child(
            h_flex()
                .flex_shrink_0().items_center().gap_1p5()
                .when(is_toggling, |el| el.child(loading_spinner()))
                .child(
                    Switch::new(SharedString::from(format!("cfg-model-enable:{pid}:{}", m.id))).checked(m.enabled).disabled(is_deleting || is_toggling)
                        .on_click(move |checked: &bool, _, cx| {
                            let (next, r) = (*checked, r_key.clone());
                            app_en.update(cx, |s, cx| s.set_model_enabled(r, next, cx));
                        }),
                )
                .child(icon_action_btn(
                    ("cfg-model-edit", key_idx), Icon::new(PencilIcon), tr(locale, "settings.editingModel"),
                    is_deleting || !m.from_config, false, cx,
                    move |_, _, cx| app_ed.update(cx, |s, cx| {
                        s.settings_add_kind = Some(SettingsAddKind::EditModel { provider_id: pid_ed.clone(), model_id: mid_ed.clone() });
                        cx.notify();
                    }),
                ))
                .child(icon_action_btn(
                    ("cfg-model-del", key_idx), Icon::new(TrashIcon), tr(locale, "settings.deleteGroup"),
                    is_deleting || !m.from_config, true, cx,
                    move |_, _, cx| app_del.update(cx, |s, cx| s.delete_model_from_configured_provider(pid_del.clone(), mid_del.clone(), cx)),
                )),
        )
}

fn render_discovery_error(
    pidx: usize,
    prov: &MergedProvider,
    err: String,
    locale: AppLocale,
    app: &Entity<AppState>,
    cx: &App,
) -> impl IntoElement {
    let app_dismiss = app.clone();
    let prov_label = prov.display_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&prov.id);
    v_flex()
        .w_full().p_3().gap_2().rounded_lg().border_1()
        .border_color(cx.theme().danger.opacity(0.45)).bg(cx.theme().popover).shadow_sm()
        .child(
            h_flex().w_full().items_center().justify_between().gap_2()
                .child(
                    h_flex().items_center().gap_2()
                        .child(Icon::new(IconName::TriangleAlert).small().text_color(cx.theme().danger))
                        .child(div().text_xs().font_semibold().text_color(cx.theme().danger)
                            .child(SharedString::from(format!("{} · {prov_label}", tr(locale, "settings.discoverModelsFailed"))))),
                )
                .child(
                    Button::new(("dismiss-discover-err", pidx)).ghost().xsmall().icon(IconName::Close)
                        .on_click(move |_, _, cx| app_dismiss.update(cx, |s, cx| { s.discover_error = None; cx.notify(); })),
                ),
        )
        .child(
            div().w_full().p_2p5().rounded_md().bg(cx.theme().danger.opacity(0.08))
                .text_xs().text_color(cx.theme().danger).whitespace_normal().child(SharedString::from(err)),
        )
}

pub fn models_setting_page(app_state: Entity<AppState>, locale: AppLocale, cx: &App) -> SettingPage {
    let state = app_state.read(cx);
    let providers = merged_providers(state);
    let expanded = state.expanded_configured_providers.clone();
    let discovering_pid = state.discovering_provider_id.clone();
    let discover_error = state.discover_error.clone();
    let deleting_keys = state.settings_deleting_keys.clone();
    let (app_add, app_refresh, app_cfg) = (app_state.clone(), app_state.clone(), app_state.clone());

    let catalog_group = SettingGroup::new()
        .title(tr(locale, "settings.providerCatalog"))
        .item(SettingItem::new(
            tr(locale, "settings.addProviderPickerTitle"),
            SettingField::render(move |_, _, _| {
                let app_btn = app_add.clone();
                action_btn("add-provider-model-btn", IconName::Plus, tr(locale, "settings.addProvider"), true, false, move |_, _, cx| {
                    app_btn.update(cx, |s, cx| {
                        s.discover_error = None;
                        s.settings_add_kind = Some(SettingsAddKind::AddProviderPicker);
                        cx.notify();
                    });
                })
            }),
        ))
        .item(SettingItem::new(
            tr(locale, "settings.refreshCatalog"),
            SettingField::render(move |_, _, cx| {
                let app_btn = app_refresh.clone();
                let is_refreshing = app_btn.read(cx).is_async_op_pending("models:refresh");
                Button::new("refresh-catalog-btn")
                    .outline().small().h(px(28.)).w(SETTINGS_BTN_W).icon(IconName::RefreshCw)
                    .loading(is_refreshing).loading_icon(Icon::new(LoaderCircleIcon)).disabled(is_refreshing)
                    .label(tr(locale, "page.refresh"))
                    .on_click(move |_, _, cx| {
                        app_btn.update(cx, |s, cx| {
                            if s.sidecar_connected && s.begin_async_op("models:refresh", cx) {
                                let (client, entity) = (s.client.clone(), cx.entity().clone());
                                cx.spawn(async move |_, cx| {
                                    let _ = client.refresh_model_catalog().await;
                                    let _ = entity.update(cx, |s, cx| {
                                        s.end_async_op("models:refresh", cx);
                                        s.refresh_from_sidecar(cx);
                                    });
                                }).detach();
                            }
                        });
                    })
            }),
        ))
        .item(
            SettingItem::new(
                tr(locale, "settings.modelsConfigPath"),
                SettingField::render(move |_, _, cx| {
                    let p = user_home().join(".pi").join("agent").join("models.json");
                    let disp = p.to_string_lossy().into_owned();
                    config_path_field("cfg-models-json", p, disp, true, locale, app_cfg.clone(), cx)
                }),
            ).layout(Axis::Vertical),
        );

    let mut configured_group = SettingGroup::new().title(tr(locale, "settings.configuredModels"));
    if providers.is_empty() {
        configured_group = configured_group.item(SettingItem::new(
            tr(locale, "settings.noModelsConfigured"),
            SettingField::render(|_, _, _| tag_badge("0")),
        ));
    } else {
        let app_cards = app_state.clone();
        configured_group = configured_group.item(SettingItem::render(move |_, _, cx| {
            let mut col = v_flex().w_full().gap_2();
            for (pidx, prov) in providers.iter().enumerate() {
                let is_open = expanded.contains(&prov.id);
                let is_discovering = discovering_pid.as_deref() == Some(prov.id.as_str());
                let is_prov_deleting = deleting_keys.contains(&format!("provider:{}", prov.id));
                let discovery_error = discover_error.as_ref().filter(|(id, _)| id == &prov.id).map(|(_, msg)| msg.clone());

                let mut card = v_flex()
                    .w_full().overflow_hidden().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().background)
                    .child(render_provider_header(pidx, prov, is_open, is_prov_deleting, locale, &app_cards, cx));

                if is_open {
                    let mut body = v_flex().w_full().gap_1p5().px_3().py_2().border_t_1().border_color(cx.theme().border);
                    if prov.models.is_empty() {
                        body = body.child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.noModelsConfigured")));
                    } else {
                        for (midx, m) in prov.models.iter().enumerate() {
                            body = body.child(render_model_row(pidx, midx, &prov.id, m, &deleting_keys, locale, &app_cards, cx));
                        }
                    }

                    let (app_disc, app_add_m) = (app_cards.clone(), app_cards.clone());
                    let (pid_disc, pid_add) = (prov.id.clone(), prov.id.clone());
                    body = body.child(
                        h_flex().w_full().flex_wrap().justify_end().gap_2().pt_1()
                            .children((prov.from_catalog || prov.has_config).then(|| {
                                action_btn(("cfg-prov-discover", pidx), IconName::Search, tr(locale, "settings.discoverModels"), false, is_discovering, move |_, _, cx| {
                                    let target = pid_disc.clone();
                                    app_disc.update(cx, |s, cx| s.discover_models_for_provider(target, cx));
                                })
                            }))
                            .child(action_btn(("cfg-prov-add-model", pidx), IconName::Plus, tr(locale, "settings.addModel"), true, false, move |_, _, cx| {
                                app_add_m.update(cx, |s, cx| {
                                    s.discover_error = None;
                                    s.settings_add_kind = Some(SettingsAddKind::AddModelToProvider { provider_id: pid_add.clone() });
                                    cx.notify();
                                });
                            })),
                    );
                    card = card.child(body);
                }

                col = col.child(card);
                if let Some(err) = discovery_error {
                    col = col.child(render_discovery_error(pidx, prov, err, locale, &app_cards, cx));
                }
            }
            col
        }));
    }

    SettingPage::new(tr(locale, "settings.models"))
        .icon(IconName::Cpu)
        .group(catalog_group)
        .group(configured_group)
}

#[cfg(test)]
mod provider_toggle_tests {
    use super::*;
    use crate::client::types::{
        ConfiguredModelInfo, ConfiguredProviderInfo, EnabledModelItem, EnabledModelsOverview,
        EnabledProviderGroup,
    };

    fn sample_cfg_provider(id: &str, model_id: &str) -> ConfiguredProviderInfo {
        ConfiguredProviderInfo {
            id: id.into(),
            display_name: Some(id.into()),
            api: Some("openai-completions".into()),
            base_url: Some("https://example.invalid/v1".into()),
            has_api_key: false,
            supports_developer_role: None,
            models: vec![ConfiguredModelInfo {
                id: model_id.into(),
                name: Some(model_id.into()),
                context_window: Some(128_000),
                max_input_tokens: None,
                max_tokens: None,
                input: vec!["text".into()],
                reasoning: false,
                reasoning_declared: false,
                thinking_level_map: Default::default(),
            }],
        }
    }

    #[test]
    fn disabled_config_provider_stays_off_without_catalog_entry() {
        let cfg = vec![sample_cfg_provider("custom-local", "local-llm")];
        let overview = EnabledModelsOverview { all_enabled: true, ..Default::default() };
        let disabled: HashSet<String> = ["custom-local".to_string()].into_iter().collect();
        let merged = compute_merged_providers(&cfg, &overview, &disabled);
        assert_eq!(merged.len(), 1);
        assert!(!is_provider_toggle_on(&merged[0], &disabled));
        assert!(!merged[0].models[0].enabled);
    }

    #[test]
    fn disabled_catalog_provider_with_unmatched_config_model_stays_off() {
        let cfg = vec![sample_cfg_provider("deepseek", "unlisted-custom")];
        let overview = EnabledModelsOverview {
            all_enabled: false,
            providers: vec![EnabledProviderGroup {
                id: "deepseek".into(),
                name: "DeepSeek".into(),
                kind: "custom".into(),
                enabled_count: 0,
                models: vec![EnabledModelItem {
                    id: "deepseek-chat".into(),
                    name: "DeepSeek Chat".into(),
                    model_ref: "deepseek/deepseek-chat".into(),
                    enabled: false,
                    context_window: Some(128_000),
                }],
            }],
            ..Default::default()
        };
        let disabled = HashSet::new();
        let merged = compute_merged_providers(&cfg, &overview, &disabled);
        assert_eq!(merged.len(), 1);
        assert!(!is_provider_toggle_on(&merged[0], &disabled));
        assert!(!merged[0].models[0].enabled);
    }

    #[test]
    fn config_provider_with_only_hidden_builtin_catalog_models_enabled_stays_off() {
        let cfg = vec![sample_cfg_provider("openrouter", "my/custom:free")];
        let overview = EnabledModelsOverview {
            all_enabled: false,
            providers: vec![EnabledProviderGroup {
                id: "openrouter".into(),
                name: "OpenRouter".into(),
                kind: "builtin".into(),
                enabled_count: 383,
                models: vec![
                    EnabledModelItem {
                        id: "my/custom:free".into(),
                        name: "My Custom".into(),
                        model_ref: "openrouter/my/custom:free".into(),
                        enabled: false,
                        context_window: Some(128_000),
                    },
                    EnabledModelItem {
                        id: "builtin/other".into(),
                        name: "Builtin Other".into(),
                        model_ref: "openrouter/builtin/other".into(),
                        enabled: true,
                        context_window: Some(128_000),
                    },
                ],
            }],
            ..Default::default()
        };
        let disabled = HashSet::new();
        let merged = compute_merged_providers(&cfg, &overview, &disabled);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].enabled_count, 0);
        assert!(!is_provider_toggle_on(&merged[0], &disabled));
    }

    #[test]
    fn disabled_plugin_provider_remains_visible_and_off_in_settings() {
        let overview = EnabledModelsOverview {
            all_enabled: false,
            providers: vec![EnabledProviderGroup {
                id: "agy-link".into(),
                name: "Antigravity".into(),
                kind: "builtin".into(),
                enabled_count: 2,
                models: vec![EnabledModelItem {
                    id: "gemini-4-neon".into(),
                    name: "Gemini 4 Neon".into(),
                    model_ref: "agy-link/gemini-4-neon".into(),
                    enabled: true,
                    context_window: Some(200_000),
                }],
            }],
            ..Default::default()
        };
        let disabled: HashSet<String> = ["agy-link".to_string()].into_iter().collect();
        let merged = compute_merged_providers(&[], &overview, &disabled);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "agy-link");
        assert!(!is_provider_toggle_on(&merged[0], &disabled));
        assert!(!merged[0].models[0].enabled);
    }
}
