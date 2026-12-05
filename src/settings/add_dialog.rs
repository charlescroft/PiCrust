use crate::app_state::{AppState, SettingsAddKind};
use crate::client::types::ConfiguredModelInfo;
use crate::i18n::{AppLocale, tr};
use crate::provider_catalog::{self, ProviderCategory};
use gpui_kit::base::motion::{Presence, Transition};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, IndexPath, Selectable as _, Sizable as _,
    StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    Anchor, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

const CONTEXT_WINDOW_PRESETS: &[(&str, &str)] = &[("64K", "65536"), ("128K", "128000"), ("200K", "200000"), ("256K", "262144"), ("400K", "400000"), ("512K", "524288"), ("1M", "1000000")];
const MAX_INPUT_PRESETS: &[(&str, &str)] = &[("64K", "65536"), ("128K", "128000"), ("200K", "200000"), ("256K", "262144"), ("400K", "400000"), ("512K", "524288"), ("896K", "896000"), ("1M", "1000000")];
const MAX_OUTPUT_PRESETS: &[(&str, &str)] = &[("4K", "4096"), ("8K", "8192"), ("16K", "16384"), ("32K", "32768"), ("64K", "65536"), ("128K", "128000"), ("256K", "262144"), ("512K", "524288")];

#[derive(Clone, Debug)]
struct ApiOptionItem { id: SharedString, label: SharedString }

impl SelectItem for ApiOptionItem {
    type Value = SharedString;
    fn title(&self) -> SharedString { self.label.clone() }
    fn value(&self) -> &Self::Value { &self.id }
}

const API_ENDPOINT_OPTIONS: &[(&str, &str)] = &[
    ("openai-completions", "OpenAI Completions (/v1/chat/completions)"),
    ("openai-responses", "OpenAI Responses (/v1/responses)"),
    ("anthropic-messages", "Anthropic Messages (/v1/messages)"),
    ("google-generative-ai", "Google Generative AI (/v1beta/models/...:generateContent)"),
];

fn tag_badge(label: impl Into<SharedString>) -> Tag { Tag::secondary().small().child(label.into()) }
fn field_box(label: &'static str, control: impl IntoElement, cx: &App) -> impl IntoElement {
    v_flex().w_full().min_w_0().gap_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child(label)).child(control)
}
fn input_field(label: &'static str, input: &Entity<InputState>, cx: &App) -> impl IntoElement { field_box(label, Input::new(input).small(), cx) }
fn paired_row(left: impl IntoElement, right: impl IntoElement) -> impl IntoElement {
    h_flex().w_full().gap_2p5().child(div().flex_1().min_w_0().child(left)).child(div().flex_1().min_w_0().child(right))
}
fn toggle_row(label: &'static str, control: impl IntoElement, cx: &App) -> impl IntoElement {
    h_flex().w_full().justify_between().items_center().py_1().child(div().text_xs().text_color(cx.theme().muted_foreground).child(label)).child(control)
}
fn mono_info_field(label: &'static str, text: String, cx: &App) -> impl IntoElement {
    field_box(label, div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().muted_foreground).child(SharedString::from(text)), cx)
}
fn desc_info_field(text: String, cx: &App) -> impl IntoElement {
    field_box("Description", div().p_2p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary).text_xs().line_height(px(18.)).child(SharedString::from(text)), cx)
}

fn render_token_preset_field<T: 'static>(
    btn_id: &'static str, label: &'static str, input: &Entity<InputState>, presets: &'static [(&'static str, &'static str)], cx: &Context<T>,
) -> impl IntoElement {
    let input_for_menu = input.clone();
    field_box(label, h_flex().w_full().gap_1p5().items_center().child(div().flex_1().min_w_0().child(Input::new(input).small())).child(
        Button::new(btn_id).outline().small().icon(IconName::ChevronDown).dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
            for &(pl, pv) in presets {
                let target = input_for_menu.clone();
                menu = menu.item(PopupMenuItem::new(format!("{pl} ({pv})")).on_click(move |_, w, cx| target.update(cx, |s, cx| s.set_value(pv, w, cx))));
            }
            menu
        }),
    ), cx)
}

fn provider_api_key_from(cfg: &Value, provider_id: &str) -> Option<String> {
    cfg.get("providers")?.get(provider_id)?.get("apiKey")?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn ensure_provider_entry<'a>(cfg: &'a mut Value, pid: &str) -> &'a mut Value {
    if cfg.get("providers").and_then(Value::as_object).is_none() { cfg["providers"] = json!({}); }
    let entry = cfg["providers"].as_object_mut().unwrap().entry(pid.to_string()).or_insert_with(|| json!({ "models": [] }));
    if entry.get("models").and_then(Value::as_array).is_none() { entry["models"] = json!([]); }
    entry
}

async fn save_and_sync_models_config(client: &crate::client::PiDaemonClient, connected: bool, cfg: Value) -> anyhow::Result<()> {
    crate::client::local_store::save_models_config_local(&cfg).map_err(|e| anyhow::anyhow!(e))?;
    if connected { let _ = client.put_models_config(cfg).await; }
    Ok(())
}

#[derive(Clone)]
struct PickerRow {
    id: String, name: String, detail: String, configured: bool, api_key: bool, oauth: bool, category: ProviderCategory, from_catalog: bool,
}

fn provider_picker_rows(state: &AppState) -> Vec<PickerRow> {
    let configured = |id: &str| {
        state.auth_providers.iter().any(|(pid, _, c)| pid == id && *c)
            || state.oauth_providers.iter().any(|(pid, _, c)| pid == id && *c)
    };
    let mut rows: Vec<PickerRow> = provider_catalog::all().iter().map(|p| PickerRow {
        id: p.id.into(), name: p.name.into(), detail: p.base_url.into(), configured: configured(p.id),
        api_key: p.api_key || p.optional_api_key, oauth: p.oauth, category: p.category, from_catalog: true,
    }).collect();

    let push_extra = |rows: &mut Vec<PickerRow>, id: &str, name: &str, is_oauth: bool| {
        if provider_catalog::is_builtin(id) { return; }
        if let Some(ex) = rows.iter_mut().find(|r| r.id == id) {
            ex.configured |= configured(id);
            ex.oauth |= is_oauth;
            return;
        }
        rows.push(PickerRow {
            id: id.into(), name: if name.is_empty() { id.into() } else { name.into() }, detail: "Custom provider · models.json".into(),
            configured: configured(id), api_key: true, oauth: is_oauth, category: ProviderCategory::Global, from_catalog: false,
        });
    };
    for (id, name, _) in &state.auth_providers { push_extra(&mut rows, id, name, false); }
    for (id, name, _) in &state.oauth_providers { push_extra(&mut rows, id, name, true); }
    rows
}

pub struct SettingsAddDialogView {
    app_state: Entity<AppState>,
    last_kind: Option<SettingsAddKind>,
    last_locale: AppLocale,
    busy: bool,
    error: Option<String>,
    scope: String,
    api_type: String,
    api_select: Entity<SelectState<SearchableVec<ApiOptionItem>>>,
    model_input_text: bool,
    model_input_image: bool,
    model_reasoning: bool,
    supports_developer_role: bool,
    inputs: [Entity<InputState>; 5],
    textarea_a: Entity<TextareaState>,
    provider_search_input: Entity<InputState>,
    skill_results: Vec<(String, String)>,
    discovered_models: Vec<ConfiguredModelInfo>,
    selected_model_ids: HashSet<String>,
}

impl Render for SettingsAddDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement { self.render_dialog(window, cx) }
}

impl SettingsAddDialogView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial_locale = app_state.read(cx).locale;
        let api_items: Vec<_> = API_ENDPOINT_OPTIONS.iter().map(|&(id, label)| ApiOptionItem { id: id.into(), label: label.into() }).collect();
        let api_select = cx.new(|cx| SelectState::new(SearchableVec::new(api_items), Some(IndexPath::default().row(0)), window, cx));
        cx.subscribe(&api_select, |this, _, ev: &SelectEvent<SearchableVec<ApiOptionItem>>, cx| {
            if let SelectEvent::Confirm(Some(val)) = ev { this.api_type = val.to_string(); cx.notify(); }
        }).detach();

        let provider_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(tr(initial_locale, "settings.searchProviders")));
        let inputs: [Entity<InputState>; 5] = std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        for inp in [&provider_search_input, &inputs[0]] {
            cx.subscribe(inp, |_, _, ev: &InputEvent, cx| if matches!(ev, InputEvent::Change) { cx.notify(); }).detach();
        }

        Self {
            app_state, last_kind: None, last_locale: initial_locale, busy: false, error: None,
            scope: "global".into(), api_type: "openai-completions".into(), api_select,
            model_input_text: true, model_input_image: false, model_reasoning: false, supports_developer_role: false,
            inputs, textarea_a: cx.new(|cx| TextareaState::new(window, cx).rows(5)), provider_search_input,
            skill_results: Vec::new(), discovered_models: Vec::new(), selected_model_ids: HashSet::new(),
        }
    }

    fn set_api_selection(&mut self, api: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.api_type = api.to_string();
        let row_ix = API_ENDPOINT_OPTIONS.iter().position(|&(id, _)| id == api).unwrap_or(0);
        self.api_select.update(cx, |sel, cx| sel.set_selected_index(Some(IndexPath::default().row(row_ix)), window, cx));
    }

    fn sync_for_kind(&mut self, kind: &SettingsAddKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.last_kind.as_ref() == Some(kind) { return; }
        self.last_kind = Some(kind.clone());
        self.busy = false;
        self.error = None;
        self.scope = "global".into();
        self.skill_results.clear();
        self.model_input_text = true;
        self.model_input_image = false;
        self.model_reasoning = false;
        self.supports_developer_role = false;

        for inp in &self.inputs {
            inp.update(cx, |s, cx| { s.set_masked(false, window, cx); s.set_placeholder("", window, cx); s.set_value("", window, cx); });
        }
        self.textarea_a.update(cx, |s, cx| s.set_value("", window, cx));
        self.provider_search_input.update(cx, |s, cx| s.set_value("", window, cx));

        match kind {
            SettingsAddKind::ProviderModel => {
                self.set_api_selection("openai-completions", window, cx);
            }
            SettingsAddKind::AddModelToProvider { .. } => {
                let locale = self.app_state.read(cx).locale;
                self.inputs[2].update(cx, |s, cx| s.set_value("128000", window, cx));
                self.inputs[3].update(cx, |s, cx| s.set_value("8192", window, cx));
                self.inputs[4].update(cx, |s, cx| s.set_placeholder(tr(locale, "settings.maxInputPlaceholder"), window, cx));
            }
            SettingsAddKind::DiscoveredModelsPicker { discovered, .. } => {
                self.discovered_models = discovered.clone();
                self.selected_model_ids.clear();
            }
            SettingsAddKind::EditProvider { provider_id } => {
                let local_cfg = crate::client::local_store::read_models_config_local();
                let prefill = {
                    let state = self.app_state.read(cx);
                    state.configured_providers.iter().find(|p| &p.id == provider_id).map(|prov| {
                        let raw_key = provider_api_key_from(&state.configured_providers_raw, provider_id)
                            .or_else(|| provider_api_key_from(&local_cfg, provider_id)).unwrap_or_default();
                        let has_stored_auth = raw_key.is_empty() && (prov.has_api_key
                            || crate::client::resolve_provider_key(&json!({}), provider_id).is_some()
                            || state.auth_providers.iter().any(|(id, _, c)| id == provider_id && *c));
                        let name = prov.display_name.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
                            .or_else(|| provider_catalog::find(provider_id).map(|p| p.name.into()))
                            .unwrap_or_else(|| provider_id.clone());
                        let supports_dev = prov.supports_developer_role.unwrap_or_else(|| default_supports_developer_role(provider_id, prov.base_url.as_deref().unwrap_or("")));
                        (name, prov.base_url.clone().unwrap_or_default(), prov.api.clone().unwrap_or_else(|| "openai-completions".into()), raw_key, has_stored_auth, supports_dev)
                    })
                };
                if let Some((name, base, api, raw_key, has_stored_auth, supports_dev)) = prefill {
                    self.supports_developer_role = supports_dev;
                    self.set_api_selection(&api, window, cx);
                    self.inputs[0].update(cx, |s, cx| s.set_value(name, window, cx));
                    self.inputs[1].update(cx, |s, cx| s.set_value(base, window, cx));
                    self.inputs[2].update(cx, |s, cx| {
                        s.set_masked(true, window, cx);
                        if !raw_key.is_empty() { s.set_value(raw_key, window, cx); }
                        else if has_stored_auth { s.set_placeholder("••••••••", window, cx); }
                    });
                }
            }
            SettingsAddKind::EditModel { provider_id, model_id } => {
                let (locale, prefill) = {
                    let s = self.app_state.read(cx);
                    (s.locale, s.configured_providers.iter().find(|p| &p.id == provider_id).and_then(|p| p.models.iter().find(|m| &m.id == model_id)).cloned())
                };
                if let Some(m) = prefill {
                    self.model_input_text = m.input.iter().any(|i| i == "text");
                    self.model_input_image = m.input.iter().any(|i| i == "image");
                    self.model_reasoning = m.reasoning;
                    let fmt_opt = |v: Option<u64>| v.map(|n| n.to_string()).unwrap_or_default();
                    for (idx, val) in [(0, m.id), (1, m.name.unwrap_or_default()), (2, fmt_opt(m.context_window)), (3, fmt_opt(m.max_tokens)), (4, fmt_opt(m.max_input_tokens))] {
                        self.inputs[idx].update(cx, |s, cx| s.set_value(val, window, cx));
                    }
                    self.inputs[4].update(cx, |s, cx| s.set_placeholder(tr(locale, "settings.maxInputPlaceholder"), window, cx));
                }
            }
            SettingsAddKind::McpServer => {
                self.textarea_a.update(cx, |s, cx| s.set_value("{\n  \"mcpServers\": {\n    \n  }\n}", window, cx));
            }
            _ => {}
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.busy { self.app_state.update(cx, |s, cx| { s.settings_add_kind = None; cx.notify(); }); }
    }

    fn build_model_from_inputs(&self, vals: &[String], cx: &mut Context<Self>) -> Option<ConfiguredModelInfo> {
        if vals[0].is_empty() {
            self.app_state.update(cx, |s, cx| s.show_error_toast("Model ID is required", cx));
            cx.notify();
            return None;
        }
        let parse_pos = |s: &str| s.parse::<u64>().ok().filter(|v| *v > 0);
        let mut input = Vec::new();
        if self.model_input_text { input.push("text".into()); }
        if self.model_input_image { input.push("image".into()); }
        if input.is_empty() { input.push("text".into()); }
        Some(ConfiguredModelInfo {
            id: vals[0].clone(),
            name: (!vals[1].is_empty()).then(|| vals[1].clone()),
            context_window: parse_pos(&vals[2]),
            max_input_tokens: parse_pos(&vals[4]),
            max_tokens: parse_pos(&vals[3]),
            input,
            reasoning: self.model_reasoning,
            reasoning_declared: true,
            thinking_level_map: Default::default(),
        })
    }

    fn finish_with_toast(
        &mut self, cx: &mut Context<Self>,
        fut: impl std::future::Future<Output = anyhow::Result<(Option<String>, bool)>> + 'static,
        refresh_full: bool, toast_key: &'static str,
    ) {
        let app_state = self.app_state.clone();
        self.busy = true;
        self.error = None;
        self.app_state.update(cx, |s, cx| { s.settings_busy = true; cx.notify(); });
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                app_state.update(cx, |s, cx| {
                    s.settings_busy = false;
                    match res {
                        Ok((expand_pid, reload_local)) => {
                            if let Some(pid) = expand_pid { s.expanded_configured_providers.insert(pid); }
                            if reload_local { s.load_local_store_snapshot(); }
                            s.settings_add_kind = None;
                            if refresh_full { s.refresh_from_sidecar(cx); }
                            s.refresh_settings_data(cx);
                            let msg = tr(s.locale, toast_key);
                            s.show_success_toast(msg, cx);
                        }
                        Err(err) => s.show_error_toast(err.to_string(), cx),
                    }
                });
                cx.notify();
            });
        }).detach();
    }

    fn submit(&mut self, kind: SettingsAddKind, cx: &mut Context<Self>) {
        if self.busy { return; }
        let vals: Vec<String> = self.inputs.iter().map(|i| i.read(cx).value().trim().to_string()).collect();
        let ta = self.textarea_a.read(cx).value().to_string();

        match kind {
            SettingsAddKind::EditProvider { provider_id } => {
                let api = self.api_type.clone();
                let supports_dev = (api == "openai-completions").then_some(self.supports_developer_role);
                self.app_state.update(cx, |s, cx| {
                    s.update_configured_provider(provider_id, vals[0].clone(), vals[1].clone(), api, vals[2].clone(), supports_dev, cx);
                    s.settings_add_kind = None;
                    cx.notify();
                });
                return;
            }
            SettingsAddKind::EditModel { provider_id, model_id } => {
                if let Some(model) = self.build_model_from_inputs(&vals, cx) {
                    self.app_state.update(cx, |s, cx| { s.update_configured_model(provider_id, model_id, model, cx); s.settings_add_kind = None; cx.notify(); });
                }
                return;
            }
            SettingsAddKind::AddModelToProvider { provider_id } => {
                if let Some(model) = self.build_model_from_inputs(&vals, cx) {
                    self.app_state.update(cx, |s, cx| { s.add_model_to_configured_provider(provider_id, model, cx); s.settings_add_kind = None; cx.notify(); });
                }
                return;
            }
            SettingsAddKind::DiscoveredModelsPicker { provider_id, .. } => {
                let to_add: Vec<_> = self.discovered_models.iter().filter(|m| self.selected_model_ids.contains(&m.id)).cloned().collect();
                if to_add.is_empty() { self.close(cx); return; }
                self.app_state.update(cx, |s, cx| { s.add_models_to_configured_provider(provider_id, to_add, cx); s.settings_add_kind = None; cx.notify(); });
                return;
            }
            _ => {}
        }

        let state = self.app_state.read(cx);
        let connected = state.sidecar_connected;
        if !connected && matches!(kind, SettingsAddKind::ProviderApiKey { .. } | SettingsAddKind::Skill | SettingsAddKind::Plugin) {
            self.app_state.update(cx, |s, cx| s.show_error_toast("Sidecar disconnected", cx));
            cx.notify();
            return;
        }
        let (client, cwd, scope, api_type, supports_developer_role) = (
            state.client.clone(), state.active_cwd.to_string_lossy().into_owned(),
            self.scope.clone(), self.api_type.clone(), self.supports_developer_role,
        );

        self.finish_with_toast(cx, async move {
            let (a, b, c) = (vals[0].clone(), vals[1].clone(), vals[2].clone());
            match kind {
                SettingsAddKind::ProviderModel => {
                    if a.is_empty() || b.is_empty() { anyhow::bail!("Provider ID and Base URL are required"); }
                    let mut cfg = crate::client::local_store::read_models_config_local();
                    let entry = ensure_provider_entry(&mut cfg, &a);
                    entry["baseUrl"] = json!(b);
                    entry["api"] = json!(api_type);
                    if !c.is_empty() { entry["apiKey"] = json!(c); }
                    if api_type == "openai-completions" {
                        if let Some(obj) = entry.as_object_mut() {
                            let compat = obj.entry("compat".to_string()).or_insert_with(|| json!({}));
                            if !compat.is_object() { *compat = json!({}); }
                            if let Some(co) = compat.as_object_mut() { co.insert("supportsDeveloperRole".into(), json!(supports_developer_role)); }
                        }
                    }
                    save_and_sync_models_config(&client, connected, cfg).await?;
                    Ok((Some(a), true))
                }
                SettingsAddKind::ProviderApiKey { provider_id, .. } => {
                    let optional = provider_catalog::find(&provider_id).map(|p| p.optional_api_key).unwrap_or(false);
                    let pi_builtin = provider_catalog::is_pi_builtin(&provider_id);
                    if a.is_empty() && !optional { anyhow::bail!("API key required"); }
                    if pi_builtin && !optional {
                        crate::client::local_store::save_api_key_local(&provider_id, &a).map_err(|e| anyhow::anyhow!(e))?;
                    }
                    let mut cfg = crate::client::local_store::read_models_config_local();
                    if let Some(preset) = provider_catalog::find(&provider_id) {
                        let entry = ensure_provider_entry(&mut cfg, &provider_id);
                        if !pi_builtin || optional || entry.get("baseUrl").and_then(Value::as_str).map(|s| s.trim().is_empty()).unwrap_or(true) {
                            entry["baseUrl"] = json!(preset.base_url);
                        }
                        if !pi_builtin || optional || entry.get("api").and_then(Value::as_str).map(|s| s.trim().is_empty()).unwrap_or(true) {
                            entry["api"] = json!(preset.api);
                        }
                        if (!pi_builtin || optional) && !a.is_empty() { entry["apiKey"] = json!(a); }
                        save_and_sync_models_config(&client, connected, cfg).await?;
                    }
                    if pi_builtin && !optional && connected { let _ = client.set_api_key(&provider_id, &a).await; }
                    Ok((Some(provider_id), true))
                }
                SettingsAddKind::McpServer => {
                    if ta.trim().is_empty() { anyhow::bail!("Server config, command, or URL required"); }
                    let mut body = json!({ "action": "add", "scope": scope, "text": ta, "cwd": cwd });
                    if !a.is_empty() { body["name"] = json!(a); }
                    if connected { client.mcp_action(body).await?; }
                    else { crate::client::local_store::mutate_mcp_config_local(Some(&cwd), &body).map_err(|e| anyhow::anyhow!(e))?; }
                    Ok((None, false))
                }
                SettingsAddKind::SubagentProfile => {
                    if a.is_empty() { anyhow::bail!("Profile name required"); }
                    let mut profile = json!({ "name": a, "description": b, "systemPrompt": ta, "enabled": true });
                    if !c.is_empty() { profile["model"] = json!(c); }
                    let payload = json!({ "cwd": cwd, "scope": scope, "profile": profile });
                    crate::client::local_store::save_subagent_profile_local(Some(&cwd), &payload).map_err(|e| anyhow::anyhow!(e))?;
                    if connected { let _ = client.save_subagent_profile(payload).await; }
                    Ok((None, false))
                }
                SettingsAddKind::Skill => {
                    let pkg = normalize_skill_source(&a);
                    if pkg.is_empty() { anyhow::bail!("Skill package name required"); }
                    client.install_skill(&pkg, &scope, Some(&cwd)).await?;
                    Ok((None, false))
                }
                SettingsAddKind::Plugin => {
                    let src = normalize_plugin_source(&a);
                    if src.is_empty() { anyhow::bail!("Plugin source required"); }
                    client.plugin_action(json!({ "cwd": cwd, "action": "install", "source": src, "scope": scope })).await?;
                    Ok((None, false))
                }
                _ => Ok((None, false)),
            }
        }, true, "toast.settingsSaved");
    }

    fn search_skills(&mut self, cx: &mut Context<Self>) {
        let q = self.inputs[0].read(cx).value().trim().to_string();
        if q.is_empty() || self.busy { return; }
        let client = self.app_state.read(cx).client.clone();
        self.busy = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = client.search_skills(&q).await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match res {
                    Ok(val) => {
                        view.skill_results = val.get("results").and_then(Value::as_array).map(|arr| {
                            arr.iter().filter_map(|item| Some((
                                item.get("package")?.as_str()?.to_string(),
                                item.get("installs").and_then(Value::as_str).unwrap_or("").to_string(),
                            ))).collect()
                        }).unwrap_or_default();
                    }
                    Err(e) => view.app_state.update(cx, |s, cx| s.show_error_toast(e.to_string(), cx)),
                }
                cx.notify();
            });
        }).detach();
    }

    fn install_skill_pkg(&mut self, pkg: String, cx: &mut Context<Self>) {
        if self.busy { return; }
        let (client, cwd, scope) = {
            let s = self.app_state.read(cx);
            (s.client.clone(), s.active_cwd.to_string_lossy().into_owned(), self.scope.clone())
        };
        self.finish_with_toast(cx, async move {
            client.install_skill(&pkg, &scope, Some(&cwd)).await?;
            Ok((None, false))
        }, false, "toast.extensionUpdated");
    }

    fn render_developer_role_toggle(&self, switch_id: &'static str, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().w_full().justify_between().items_center().gap_3().py_1()
            .child(v_flex().flex_1().min_w_0().gap_0p5()
                .child(div().text_xs().font_medium().text_color(cx.theme().foreground).child(tr(locale, "settings.supportsDeveloperRole")))
                .child(div().text_xs().line_height(px(16.)).text_color(cx.theme().muted_foreground).child(tr(locale, "settings.supportsDeveloperRoleDesc"))))
            .child(Switch::new(switch_id).checked(self.supports_developer_role).on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.supports_developer_role = *checked; cx.notify();
            })))
    }

    fn render_model_form(&self, is_edit: bool, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let [cw_id, mi_id, mt_id, txt_id, img_id, rsn_id] = if is_edit {
            ["edit-model-cw-preset", "edit-model-mi-preset", "edit-model-mt-preset", "edit-model-input-text", "edit-model-input-image", "edit-model-reasoning-switch"]
        } else {
            ["add-model-cw-preset", "add-model-mi-preset", "add-model-mt-preset", "add-model-input-text", "add-model-input-image", "add-model-reasoning-switch"]
        };
        v_flex().gap_2p5()
            .child(paired_row(input_field(tr(locale, "settings.modelId"), &self.inputs[0], cx), input_field(tr(locale, "settings.modelName"), &self.inputs[1], cx)))
            .child(paired_row(render_token_preset_field(cw_id, tr(locale, "settings.contextWindow"), &self.inputs[2], CONTEXT_WINDOW_PRESETS, cx), render_token_preset_field(mi_id, tr(locale, "settings.maxInputTokens"), &self.inputs[4], MAX_INPUT_PRESETS, cx)))
            .child(render_token_preset_field(mt_id, tr(locale, "settings.maxOutputTokens"), &self.inputs[3], MAX_OUTPUT_PRESETS, cx))
            .child(toggle_row(tr(locale, "settings.inputTypes"), h_flex().gap_3()
                .child(Checkbox::new(txt_id).checked(self.model_input_text).label(tr(locale, "settings.inputText")).on_click(cx.listener(|this, c: &bool, _, cx| { this.model_input_text = *c; cx.notify(); })))
                .child(Checkbox::new(img_id).checked(self.model_input_image).label(tr(locale, "settings.inputImage")).on_click(cx.listener(|this, c: &bool, _, cx| { this.model_input_image = *c; cx.notify(); }))), cx))
            .child(toggle_row(tr(locale, "settings.reasoningToggle"), Switch::new(rsn_id).checked(self.model_reasoning).on_click(cx.listener(|this, c: &bool, _, cx| { this.model_reasoning = *c; cx.notify(); })), cx))
    }

    fn render_provider_picker(&self, locale: AppLocale, sidecar_url: &str, sidecar_connected: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.provider_search_input.read(cx).value().trim().to_lowercase();
        let show_custom = q.is_empty() || ["custom", "openai", "anthropic"].iter().any(|k| k.contains(&q));
        let rows: Vec<_> = provider_picker_rows(self.app_state.read(cx)).into_iter()
            .filter(|r| q.is_empty() || [r.id.as_str(), r.name.as_str(), r.detail.as_str()].iter().any(|s| s.to_lowercase().contains(&q)))
            .collect();

        let mut scroll = v_flex().id("add-provider-picker-scroll").max_h(px(460.)).overflow_y_scroll().gap_2();
        if show_custom {
            let app_custom = self.app_state.clone();
            scroll = scroll.child(
                h_flex().id("picker-custom-card").w_full().p_3().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary)
                    .justify_between().items_center().cursor_pointer().hover(|s| s.border_color(cx.theme().primary))
                    .on_click(move |_, _, cx| app_custom.update(cx, |s, cx| { s.settings_add_kind = Some(SettingsAddKind::ProviderModel); cx.notify(); }))
                    .child(v_flex().gap_0p5()
                        .child(div().text_sm().font_semibold().child(tr(locale, "settings.customProviderTitle")))
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.customEndpoint"))))
                    .child(IconName::Plus),
            );
        }

        let any_results = show_custom || !rows.is_empty();
        let mut current_category: Option<ProviderCategory> = None;
        for (idx, row) in rows.into_iter().enumerate() {
            if current_category != Some(row.category) {
                current_category = Some(row.category);
                scroll = scroll.child(div().pt_1().text_xs().font_semibold().text_color(cx.theme().muted_foreground)
                    .child(match locale { AppLocale::ZhCn => row.category.label_zh(), AppLocale::En => row.category.label() }));
            }
            let oauth_url = format!("{}/api/auth/login/{}", sidecar_url.trim_end_matches('/'), row.id);
            let key_label = if provider_catalog::find(&row.id).is_some_and(|p| p.optional_api_key) { tr(locale, "settings.setupProvider") }
                else if row.configured { tr(locale, "settings.updateProviderKey") }
                else { tr(locale, "settings.addProviderKey") };

            let mut actions = h_flex().items_center().gap_1p5().flex_shrink_0();
            if row.configured { actions = actions.child(tag_badge(tr(locale, "settings.configuredTag"))); }
            if row.oauth {
                let url = oauth_url.clone();
                actions = actions.child(
                    Button::new(("picker-oauth", idx)).outline().xsmall().h(px(26.)).label("OAuth").disabled(!sidecar_connected)
                        .tooltip(tr(locale, if sidecar_connected { "settings.oauthLoginHint" } else { "settings.oauthNeedsSidecar" }))
                        .on_click(move |_, _, cx| { cx.stop_propagation(); let _ = open::that(&url); }),
                );
            }
            if row.api_key {
                let (app_k, pid, pname) = (self.app_state.clone(), row.id.clone(), row.name.clone());
                actions = actions.child(Button::new(("picker-key", idx)).primary().xsmall().h(px(26.)).label(key_label).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    app_k.update(cx, |s, cx| { s.settings_add_kind = Some(SettingsAddKind::ProviderApiKey { provider_id: pid.clone(), provider_name: pname.clone() }); cx.notify(); });
                }));
            }

            let mut card = h_flex().id(("picker-provider", idx)).w_full().px_3().py_2().rounded_md().border_1().border_color(cx.theme().border)
                .bg(cx.theme().secondary).justify_between().items_center().gap_3().cursor_pointer().hover(|s| s.border_color(cx.theme().primary))
                .child(v_flex().min_w_0().gap_0p5()
                    .child(h_flex().gap_1p5().items_center()
                        .child(div().text_sm().font_semibold().child(SharedString::from(row.name.clone())))
                        .children((!row.from_catalog).then(|| tag_badge(tr(locale, "settings.customTag")))))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(SharedString::from(format!("{} · {}", row.id, row.detail)))))
                .child(actions);

            if row.api_key {
                let (app_c, pid, pname) = (self.app_state.clone(), row.id, row.name);
                card = card.on_click(move |_, _, cx| app_c.update(cx, |s, cx| {
                    s.settings_add_kind = Some(SettingsAddKind::ProviderApiKey { provider_id: pid.clone(), provider_name: pname.clone() }); cx.notify();
                }));
            } else if row.oauth {
                card = card.on_click(move |_, _, _| { if sidecar_connected { let _ = open::that(&oauth_url); } });
            }
            scroll = scroll.child(card);
        }

        if !any_results { scroll = scroll.child(div().p_4().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.noProviderMatches"))); }
        v_flex().gap_2p5().child(Input::new(&self.provider_search_input).small()).child(scroll)
    }

    fn render_skill_form(&self, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let mut col = v_flex().gap_2p5().child(
            h_flex().gap_2().items_end()
                .child(div().flex_1().child(input_field(tr(locale, "settings.skillSearchQuery"), &self.inputs[0], cx)))
                .child(Button::new("skill-search-btn").outline().small().h(px(28.)).icon(IconName::Search).disabled(self.busy).label(tr(locale, "settings.search"))
                    .on_click(cx.listener(|this, _, _, cx| this.search_skills(cx)))),
        );
        if !self.skill_results.is_empty() {
            col = col.child(v_flex().id("skill-search-results").max_h(px(180.)).overflow_y_scroll().gap_1()
                .children(self.skill_results.iter().enumerate().map(|(idx, (pkg, inst))| {
                    let pkg_install = pkg.clone();
                    h_flex().px_2p5().py_1p5().rounded_md().border_1().border_color(cx.theme().border).bg(cx.theme().secondary).justify_between().items_center().gap_2()
                        .child(v_flex().flex_1().min_w_0().child(div().text_xs().font_medium().truncate().child(SharedString::from(pkg.clone()))).children((!inst.is_empty()).then(|| tag_badge(inst.clone()))))
                        .child(Button::new(("skill-res-inst", idx)).primary().xsmall().h(px(24.)).icon(IconName::Plus).label(tr(locale, "settings.install"))
                            .on_click(cx.listener(move |this, _, _, cx| this.install_skill_pkg(pkg_install.clone(), cx))))
                })));
        }
        col
    }

    fn render_discovered_models_picker(&self, locale: AppLocale, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.provider_search_input.read(cx).value().trim().to_lowercase();
        let all_checked = !self.discovered_models.is_empty() && self.selected_model_ids.len() == self.discovered_models.len();
        let list = v_flex().id("disc-models-scroll").max_h(px(260.)).overflow_y_scroll().gap_1()
            .children(self.discovered_models.iter().enumerate()
                .filter(|(_, m)| q.is_empty() || m.id.to_lowercase().contains(&q) || m.name.as_deref().unwrap_or("").to_lowercase().contains(&q))
                .map(|(idx, m)| {
                    let (mid, mid_toggle) = (m.id.clone(), m.id.clone());
                    let is_checked = self.selected_model_ids.contains(&mid);
                    let title = m.name.clone().unwrap_or_else(|| m.id.clone());
                    h_flex().id(("disc-m-row", idx)).w_full().px_2p5().py_1p5().gap_2().items_center().rounded_md().border_1()
                        .border_color(if is_checked { cx.theme().primary.opacity(0.35) } else { cx.theme().border })
                        .bg(if is_checked { cx.theme().primary.opacity(0.06) } else { cx.theme().secondary })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.selected_model_ids.remove(&mid_toggle) { this.selected_model_ids.insert(mid_toggle.clone()); }
                            cx.notify();
                        }))
                        .child(Checkbox::new(("cb-disc-m", idx)).checked(is_checked).on_click(cx.listener(move |this, c: &bool, _, cx| {
                            if *c { this.selected_model_ids.insert(mid.clone()); } else { this.selected_model_ids.remove(&mid); }
                            cx.notify();
                        })))
                        .child(v_flex().flex_1().min_w_0().gap_0p5()
                            .child(div().text_xs().font_semibold().truncate().child(SharedString::from(title)))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(SharedString::from(m.id.clone()))))
                        .children(m.context_window.map(|cw| tag_badge(format!("{} ctx", crate::i18n::format_tokens_km(cw)))))
                        .children(m.reasoning.then(|| tag_badge("reasoning")))
                }));

        v_flex().gap_2p5()
            .child(h_flex().w_full().gap_2().items_center()
                .child(div().flex_1().child(Input::new(&self.provider_search_input).small()))
                .child(Button::new("toggle-all-disc-models").ghost().xsmall().h(px(26.))
                    .label(tr(locale, if all_checked { "settings.deselectAll" } else { "settings.selectAll" }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.selected_model_ids.len() == this.discovered_models.len() { this.selected_model_ids.clear(); }
                        else { this.selected_model_ids = this.discovered_models.iter().map(|m| m.id.clone()).collect(); }
                        cx.notify();
                    }))))
            .child(list)
    }

    pub fn render_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_open = self.app_state.read(cx).settings_add_kind.is_some();
        let presence = Presence::new("settings-add-dialog-presence", is_open)
            .transition(Transition::new(Duration::from_millis(160)).easing(cx.theme().motion_tokens().easing_move.clone()))
            .sample(window, cx);
        if !presence.should_render() { self.last_kind = None; return div().into_any_element(); }
        let progress = presence.progress;

        let Some(kind) = self.app_state.read(cx).settings_add_kind.clone().or_else(|| self.last_kind.clone()) else {
            self.last_kind = None;
            return div().into_any_element();
        };
        let (locale, sidecar_url, sidecar_connected) = {
            let s = self.app_state.read(cx);
            (s.locale, s.client.base_url.clone(), s.sidecar_connected)
        };
        if self.last_locale != locale {
            self.last_locale = locale;
            self.provider_search_input.update(cx, |s, cx| s.set_placeholder(tr(locale, "settings.searchProviders"), window, cx));
        }
        self.sync_for_kind(&kind, window, cx);

        let title = match &kind {
            SettingsAddKind::AddProviderPicker => tr(locale, "settings.addProviderPickerTitle").into(),
            SettingsAddKind::ProviderModel => tr(locale, "settings.addProviderModel").into(),
            SettingsAddKind::AddModelToProvider { provider_id } => format!("{} — {provider_id}", tr(locale, "settings.addModel")),
            SettingsAddKind::DiscoveredModelsPicker { provider_id, .. } => format!("{} — {provider_id}", tr(locale, "settings.selectDiscoveredModels")),
            SettingsAddKind::EditProvider { provider_id } => format!("{} — {provider_id}", tr(locale, "settings.editingProvider")),
            SettingsAddKind::EditModel { provider_id, model_id } => format!("{} — {provider_id}/{model_id}", tr(locale, "settings.editingModel")),
            SettingsAddKind::ProviderApiKey { provider_name, .. } => format!("{} — {provider_name}", tr(locale, "settings.setApiKeyTitle")),
            SettingsAddKind::McpServer => tr(locale, "settings.addMcpServer").into(),
            SettingsAddKind::SubagentProfile => tr(locale, "settings.addSubagent").into(),
            SettingsAddKind::Skill => tr(locale, "settings.installSkill").into(),
            SettingsAddKind::Plugin => tr(locale, "settings.installPlugin").into(),
            SettingsAddKind::PluginInfo(p) => format!("{} — {}", tr(locale, "settings.pluginInfo"), p.name),
            SettingsAddKind::SkillInfo(s) => format!("{} — {}", tr(locale, "settings.skillInfo"), s.name),
        };

        let mut body = v_flex().gap_2p5();
        if matches!(kind, SettingsAddKind::McpServer | SettingsAddKind::SubagentProfile | SettingsAddKind::Skill | SettingsAddKind::Plugin) {
            body = body.child(
                h_flex().justify_between().items_center()
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.scope")))
                    .child(TabBar::new("add-dlg-scope-tabs").segmented().h(px(32.))
                        .child(Tab::new().label(tr(locale, "settings.scopeGlobal")).selected(self.scope == "global").on_click(cx.listener(|this, _, _, cx| { this.scope = "global".into(); cx.notify(); })))
                        .child(Tab::new().label(tr(locale, "settings.scopeProject")).selected(self.scope == "project").on_click(cx.listener(|this, _, _, cx| { this.scope = "project".into(); cx.notify(); })))),
            );
        }

        let is_provider_picker = matches!(kind, SettingsAddKind::AddProviderPicker);
        let is_model_picker = matches!(kind, SettingsAddKind::DiscoveredModelsPicker { .. });
        let is_info_card = matches!(kind, SettingsAddKind::PluginInfo(_) | SettingsAddKind::SkillInfo(_));

        match &kind {
            SettingsAddKind::AddProviderPicker => { body = body.child(self.render_provider_picker(locale, &sidecar_url, sidecar_connected, cx)); }
            SettingsAddKind::ProviderModel => {
                body = body.child(input_field(tr(locale, "settings.providerId"), &self.inputs[0], cx))
                    .child(input_field(tr(locale, "settings.baseUrl"), &self.inputs[1], cx))
                    .child(field_box(tr(locale, "settings.apiFormat"), Select::new(&self.api_select).small().w_full(), cx))
                    .child(input_field(tr(locale, "settings.apiKeyOptional"), &self.inputs[2], cx))
                    .children((self.api_type == "openai-completions").then(|| self.render_developer_role_toggle("add-provider-developer-role-switch", locale, cx)))
                    .child(div().text_xs().line_height(px(18.)).text_color(cx.theme().muted_foreground).child(tr(locale, "settings.fetchModelsOnSave")));
            }
            SettingsAddKind::EditProvider { .. } => {
                body = body.child(input_field(tr(locale, "settings.displayName"), &self.inputs[0], cx))
                    .child(field_box(tr(locale, "settings.apiFormat"), Select::new(&self.api_select).small().w_full(), cx))
                    .child(input_field(tr(locale, "settings.baseUrl"), &self.inputs[1], cx))
                    .child(field_box(tr(locale, "settings.apiKeyOptional"), Input::new(&self.inputs[2]).small().mask_toggle(), cx))
                    .children((self.api_type == "openai-completions").then(|| self.render_developer_role_toggle("edit-provider-developer-role-switch", locale, cx)));
            }
            SettingsAddKind::AddModelToProvider { .. } => { body = body.child(self.render_model_form(false, locale, cx)); }
            SettingsAddKind::EditModel { .. } => { body = body.child(self.render_model_form(true, locale, cx)); }
            SettingsAddKind::ProviderApiKey { provider_id, .. } => {
                let base_hint = provider_catalog::base_url_for(provider_id).map(|url| format!("{provider_id} · {url}")).unwrap_or_else(|| provider_id.clone());
                let optional = provider_catalog::find(provider_id).is_some_and(|p| p.optional_api_key);
                body = body.child(input_field(tr(locale, "settings.apiKeyOptional"), &self.inputs[0], cx)).child(
                    v_flex().gap_1()
                        .children(optional.then(|| div().text_xs().line_height(px(18.)).text_color(cx.theme().muted_foreground).child(tr(locale, "settings.localProviderNoKeyHint"))))
                        .child(div().text_xs().font_family(cx.theme().mono_font_family.clone()).text_color(cx.theme().muted_foreground).child(SharedString::from(base_hint)))
                        .child(div().text_xs().line_height(px(18.)).text_color(cx.theme().muted_foreground).child(tr(locale, "settings.apiKeyStoredHint"))),
                );
            }
            SettingsAddKind::McpServer => {
                body = body.child(input_field(tr(locale, "settings.mcpNameOptional"), &self.inputs[0], cx))
                    .child(field_box(tr(locale, "settings.mcpInputLabel"), Textarea::new(&self.textarea_a), cx));
            }
            SettingsAddKind::SubagentProfile => {
                body = body.child(input_field(tr(locale, "settings.subagentName"), &self.inputs[0], cx))
                    .child(input_field(tr(locale, "settings.subagentModel"), &self.inputs[2], cx))
                    .child(input_field(tr(locale, "settings.subagentDesc"), &self.inputs[1], cx))
                    .child(field_box(tr(locale, "settings.subagentPrompt"), Textarea::new(&self.textarea_a), cx));
            }
            SettingsAddKind::Skill => { body = body.child(self.render_skill_form(locale, cx)); }
            SettingsAddKind::Plugin => {
                let raw = self.inputs[0].read(cx).value().to_string();
                let trimmed = raw.trim();
                let normalized = normalize_plugin_source(trimmed);
                let show_hint = !trimmed.is_empty() && normalized != trimmed && !normalized.is_empty();
                body = body.child(input_field(tr(locale, "settings.pluginSource"), &self.inputs[0], cx)).children(show_hint.then(|| {
                    h_flex().gap_1p5().items_center().px_2().py_1().rounded_md().bg(cx.theme().secondary)
                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(tr(locale, "settings.pluginSourceNormalized")))
                        .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child(SharedString::from(normalized)))
                }));
            }
            SettingsAddKind::PluginInfo(p) => {
                let desc = p.description.clone().unwrap_or_else(|| "No description provided.".into());
                body = body.child(h_flex().gap_2().items_center().child(tag_badge(format!("v{}", p.version))).child(tag_badge(p.scope.clone())).child(tag_badge(p.status.clone())))
                    .child(mono_info_field(tr(locale, "settings.pluginSource"), p.source.clone(), cx))
                    .child(desc_info_field(desc, cx))
                    .children((!p.resource_summary.is_empty()).then(|| field_box("Resources", div().text_xs().text_color(cx.theme().muted_foreground).child(SharedString::from(p.resource_summary.clone())), cx)));
            }
            SettingsAddKind::SkillInfo(s) => {
                body = body.child(h_flex().gap_2().items_center().child(tag_badge(s.source.clone())).child(tag_badge(if s.enabled { "Enabled" } else { "Disabled" })))
                    .child(mono_info_field("File Path", s.file_path.clone(), cx))
                    .child(desc_info_field(s.description.clone(), cx));
            }
            SettingsAddKind::DiscoveredModelsPicker { .. } => { body = body.child(self.render_discovered_models_picker(locale, cx)); }
        }

        let submit_label = match kind {
            SettingsAddKind::Skill | SettingsAddKind::Plugin => tr(locale, "settings.install"),
            SettingsAddKind::DiscoveredModelsPicker { .. } => tr(locale, "settings.addSelected"),
            _ => tr(locale, "scheduled.save"),
        };
        let kind_for_submit = kind.clone();
        let card_w = if is_provider_picker { px(680.) } else if is_model_picker { px(380.) } else if is_info_card { px(460.) } else { px(560.) };

        div().id("settings-add-backdrop").occlude().absolute().inset_0().p_6().flex().items_center().justify_center()
            .bg(cx.theme().background.opacity(0.65 * progress))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { cx.stop_propagation(); this.close(cx); }))
            .child(
                v_flex().id("settings-add-card").occlude().w(card_w).max_w_full().mt(px(14.0 * (1.0 - progress))).opacity(progress)
                    .p_4().gap_3().rounded_xl().border_1().border_color(cx.theme().border).bg(cx.theme().popover).shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(h_flex().justify_between().items_center()
                        .child(div().text_sm().font_semibold().child(SharedString::from(title)))
                        .child(Button::new("settings-add-close").ghost().small().icon(IconName::Close).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.close(cx)))))
                    .child(body)
                    .children((!is_provider_picker && !is_info_card).then(|| {
                        h_flex().justify_end().gap_2()
                            .child(Button::new("settings-add-cancel").ghost().small().h(px(28.)).icon(IconName::Close).disabled(self.busy).label(tr(locale, "scheduled.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                            .child(Button::new("settings-add-submit").primary().small().h(px(28.)).icon(IconName::Check).disabled(self.busy).label(submit_label)
                                .on_click(cx.listener(move |this, _, _, cx| this.submit(kind_for_submit.clone(), cx))))
                    })),
            )
            .into_any_element()
    }
}

fn strip_ci_prefix<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = s.to_ascii_lowercase();
    prefixes.iter().find_map(|p| {
        lower.strip_prefix(p).map(|_| s[p.len()..].trim_start())
            .or_else(|| p.strip_suffix(' ').and_then(|bare| {
                (lower.starts_with(bare) && s.as_bytes().get(bare.len()) == Some(&b'\t')).then(|| s[bare.len() + 1..].trim_start())
            }))
    })
}

pub(crate) fn normalize_plugin_source(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let trimmed = s.trim();
        let mut next = if trimmed.len() >= 2 && [b'"', b'\'', b'`'].iter().any(|&q| trimmed.starts_with(q as char) && trimmed.ends_with(q as char)) {
            trimmed[1..trimmed.len() - 1].trim()
        } else { trimmed };
        for prompt in ["$ ", "> "] { if let Some(r) = next.strip_prefix(prompt) { next = r.trim_start(); } }
        if let Some(r) = strip_ci_prefix(next, &["npx ", "pnpx ", "bunx ", "pi install ", "pi i "]) {
            next = r;
        } else if let Some(r) = ["--local", "--global", "--yes", "-l", "-g", "-y"].iter().find_map(|f| {
            next.strip_prefix(f).filter(|r| r.is_empty() || r.starts_with(char::is_whitespace)).map(str::trim_start)
        }) {
            next = r;
        }
        if next == s { break; }
        s = next.to_string();
    }
    s.trim().to_string()
}

pub(crate) fn normalize_skill_source(raw: &str) -> String {
    let mut s = normalize_plugin_source(raw);
    loop {
        let trimmed = s.trim();
        let next = normalize_plugin_source(strip_ci_prefix(trimmed, &["skills add ", "skills install "]).unwrap_or(trimmed));
        if next == s { break; }
        s = next;
    }
    s.trim().to_string()
}

fn default_supports_developer_role(provider_id: &str, base_url: &str) -> bool {
    const NON_STD_PROVIDERS: &[&str] = &[
        "zai", "zai-coding-cn", "together", "moonshotai", "moonshotai-cn", "openrouter",
        "cloudflare-workers-ai", "cloudflare-ai-gateway", "nvidia", "ant-ling", "cerebras", "deepseek", "xai", "opencode",
    ];
    const NON_STD_URLS: &[&str] = &[
        "api.z.ai", "open.bigmodel.cn", "api.together.ai", "api.together.xyz", "api.moonshot.",
        "openrouter.ai", "api.cloudflare.com", "gateway.ai.cloudflare.com", "integrate.api.nvidia.com",
        "api.ant-ling.com", "cerebras.ai", "deepseek.com", "api.x.ai", "chutes.ai", "opencode.ai",
    ];
    let (p, u) = (provider_id.trim().to_lowercase(), base_url.trim().to_lowercase());
    !(NON_STD_PROVIDERS.contains(&p.as_str()) || NON_STD_URLS.iter().any(|pat| u.contains(pat)))
}

#[cfg(test)]
mod tests {
    use super::{default_supports_developer_role, normalize_plugin_source, normalize_skill_source};

    #[test]
    fn normalizes_pi_install_prefixes_and_flags() {
        assert_eq!(normalize_plugin_source("pi install npm:billion-context"), "npm:billion-context");
        assert_eq!(normalize_plugin_source("  $ pi install -l \"npm:@scope/pkg\"  "), "npm:@scope/pkg");
        assert_eq!(normalize_plugin_source("PI I --global git:https://github.com/org/repo"), "git:https://github.com/org/repo");
        assert_eq!(normalize_plugin_source("npm:billion-context"), "npm:billion-context");
    }

    #[test]
    fn normalizes_npx_skills_add_prefixes() {
        assert_eq!(normalize_skill_source("npx skills add owner/repo@skill"), "owner/repo@skill");
        assert_eq!(normalize_skill_source("$ npx skills add -y owner/repo@skill"), "owner/repo@skill");
    }

    #[test]
    fn detects_default_developer_role_support() {
        assert!(default_supports_developer_role("openai", "https://api.openai.com/v1"));
        assert!(default_supports_developer_role("SiliconPlus", "https://api.tokenplus.cn/v1"));
        assert!(!default_supports_developer_role("deepseek", "https://api.deepseek.com"));
        assert!(!default_supports_developer_role("openrouter", "https://openrouter.ai/api/v1"));
    }
}
