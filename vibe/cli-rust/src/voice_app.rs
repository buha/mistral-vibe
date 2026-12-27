//! Voice settings drafts and app-server persistence.

use std::collections::BTreeMap;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Value};

use crate::app::App;
use crate::commands::{submission::new_message_id, CommandEvent};
use crate::config_write;
use crate::server::proto_runtime::{TranscribeModelView, TranscribeProviderView};
use crate::server::{method, Client, TelemetryRecordParams};
use crate::transcript::local;

pub const LABELS: [&str; 3] = [
    "Voice mode",
    "Narrator (experimental)",
    "Transcription provider",
];
const PATHS: [&str; 2] = ["/voice_mode_enabled", "/narrator_enabled"];
const PROVIDER_PATH: &str = "/active_transcribe_model";
pub const ADD_CUSTOM_LABEL: &str = "Add custom provider…";

#[derive(Default)]
pub struct VoiceApp {
    pub open: bool,
    pub list: crate::option_list::OptionList<crate::option_list::SingleAction>,
    pub values: [bool; 2],
    changes: [bool; 2],
    /// Whether the transcription provider submenu is open.
    pub provider_open: bool,
    /// Transcription models known from the app server config.
    pub providers: Vec<TranscribeModelView>,
    /// Full provider configs, for editing addresses.
    pub provider_configs: Vec<TranscribeProviderView>,
    /// Highlighted row of the provider submenu.
    pub provider_index: usize,
    /// Active transcription model alias.
    pub provider: Option<String>,
    /// Default transcription model alias, labelled as the cloud default.
    pub default_provider: Option<String>,
    /// Whether the custom provider form is open.
    pub custom_open: bool,
    pub custom_name: String,
    pub custom_address: String,
    /// 0 = name field, 1 = address field.
    pub custom_field: usize,
    /// Alias being edited, None when adding a new provider.
    editing: Option<String>,
}

pub fn open(app: &mut App) {
    let providers = std::mem::take(&mut app.voice_app.providers);
    let provider_configs = std::mem::take(&mut app.voice_app.provider_configs);
    let provider = app.voice_app.provider.take();
    let default_provider = app.voice_app.default_provider.take();
    let provider_index = provider
        .as_ref()
        .and_then(|current| providers.iter().position(|m| m.alias == *current))
        .unwrap_or(0);
    app.voice_app = VoiceApp {
        open: true,
        values: [
            app.voice.mode_enabled,
            app.session.startup_config.narrator_enabled,
        ],
        providers,
        provider_configs,
        provider,
        default_provider,
        provider_index,
        ..VoiceApp::default()
    };
}

pub fn handle_key(app: &mut App, client: &Arc<Client>, key: KeyEvent) {
    if app.voice_app.custom_open
        && key.code == KeyCode::Char('v')
        && key.modifiers.contains(KeyModifiers::CONTROL)
    {
        handle_custom_key(app, client, key);
        return;
    }
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return;
    }
    if app.voice_app.provider_open {
        handle_provider_key(app, client, key);
        return;
    }
    match key.code {
        KeyCode::Esc => close(app, client),
        KeyCode::Up | KeyCode::Down | KeyCode::Char('j' | 'k') => {
            let down = matches!(key.code, KeyCode::Down | KeyCode::Char('j'));
            app.voice_app.list.step(down, LABELS.len(), true, |_| true);
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            let picker = &mut app.voice_app;
            let selected = picker.list.selected();
            if selected == LABELS.len() - 1 {
                picker.provider_open = true;
                if let Some(current) = picker.provider.as_ref() {
                    if let Some(index) = picker.providers.iter().position(|m| m.alias == *current) {
                        picker.provider_index = index;
                    }
                }
            } else {
                picker.values[selected] = !picker.values[selected];
                picker.changes[selected] = true;
            }
        }
        _ => {}
    }
}

fn handle_provider_key(app: &mut App, client: &Arc<Client>, key: KeyEvent) {
    if app.voice_app.custom_open {
        handle_custom_key(app, client, key);
        return;
    }
    let row_count = app.voice_app.providers.len() + 1; // models plus "add custom"
    match key.code {
        KeyCode::Esc => app.voice_app.provider_open = false,
        KeyCode::Up | KeyCode::Char('k') => {
            let picker = &mut app.voice_app;
            picker.provider_index = step_index(picker.provider_index, row_count, false);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            let picker = &mut app.voice_app;
            picker.provider_index = step_index(picker.provider_index, row_count, true);
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            let picker = &mut app.voice_app;
            if picker.provider_index == picker.providers.len() {
                picker.editing = None;
                picker.custom_open = true;
                picker.custom_name.clear();
                picker.custom_address.clear();
                picker.custom_field = 0;
            } else if let Some(model) = picker.providers.get(picker.provider_index).cloned() {
                picker.provider_open = false;
                if picker.provider.as_deref() != Some(model.alias.as_str()) {
                    let ops = config_write::pick_ops(
                        PROVIDER_PATH,
                        &model.alias,
                        config_write::Scope::Session,
                    );
                    picker.provider = Some(model.alias);
                    write_ops(app, client, ops);
                }
            }
        }
        KeyCode::Char('x') | KeyCode::Char('X') => delete_selected(app, client),
        KeyCode::Char('e') | KeyCode::Char('E') => edit_selected(app),
        _ => {}
    }
}

fn delete_selected(app: &mut App, client: &Arc<Client>) {
    let picker = &mut app.voice_app;
    let Some(model) = picker.providers.get(picker.provider_index).cloned() else {
        return;
    };
    if picker.default_provider.as_deref() == Some(model.alias.as_str()) {
        return; // the cloud default stays
    }
    picker.providers.retain(|m| m.alias != model.alias);
    let provider_in_use = picker
        .providers
        .iter()
        .any(|m| m.provider == model.provider);
    if !provider_in_use {
        picker.provider_configs.retain(|p| p.name != model.provider);
    }
    let mut ops = list_ops(&picker.provider_configs, &picker.providers);
    if picker.provider.as_deref() == Some(model.alias.as_str()) {
        picker.provider = picker.default_provider.clone();
        if let Some(default) = picker.default_provider.clone() {
            ops.extend(config_write::pick_ops(
                PROVIDER_PATH,
                &default,
                config_write::Scope::Session,
            ));
        }
    }
    let row_count = picker.providers.len() + 1;
    if picker.provider_index >= row_count {
        picker.provider_index = row_count.saturating_sub(1);
    }
    write_ops(app, client, ops);
}

fn edit_selected(app: &mut App) {
    let picker = &mut app.voice_app;
    let Some(model) = picker.providers.get(picker.provider_index).cloned() else {
        return;
    };
    if picker.default_provider.as_deref() == Some(model.alias.as_str()) {
        return; // the cloud default is not editable
    }
    let address = picker
        .provider_configs
        .iter()
        .find(|p| p.name == model.provider)
        .and_then(|p| p.api_base.clone())
        .unwrap_or_default();
    picker.editing = Some(model.alias.clone());
    picker.custom_name = model.name;
    picker.custom_address = address;
    picker.custom_field = 0;
    picker.custom_open = true;
}

fn handle_custom_key(app: &mut App, client: &Arc<Client>, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.voice_app.custom_open = false;
            app.voice_app.editing = None;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.voice_app.custom_field = step_index(app.voice_app.custom_field, 2, false);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.voice_app.custom_field = step_index(app.voice_app.custom_field, 2, true);
        }
        KeyCode::Tab | KeyCode::BackTab => {
            app.voice_app.custom_field = (app.voice_app.custom_field + 1) % 2;
        }
        KeyCode::Enter => {
            if app.voice_app.custom_field == 0 {
                if !app.voice_app.custom_name.trim().is_empty() {
                    app.voice_app.custom_field = 1;
                }
            } else {
                stage_custom_provider(app, client);
            }
        }
        KeyCode::Backspace => {
            let field = app.voice_app.custom_field;
            let value = if field == 0 {
                &mut app.voice_app.custom_name
            } else {
                &mut app.voice_app.custom_address
            };
            value.pop();
        }
        KeyCode::Char('v') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(text) = read_clipboard() {
                handle_paste(app, &text);
            }
        }
        KeyCode::Char(c) => {
            let field = app.voice_app.custom_field;
            let value = if field == 0 {
                &mut app.voice_app.custom_name
            } else {
                &mut app.voice_app.custom_address
            };
            value.push(c);
        }
        _ => {}
    }
}

fn stage_custom_provider(app: &mut App, client: &Arc<Client>) {
    let picker = &mut app.voice_app;
    let name = picker.custom_name.trim().to_owned();
    let address = normalize_ws_url(picker.custom_address.trim());
    let mut alias = picker.editing.clone().unwrap_or_else(|| slugify(&name));
    if alias.is_empty() || address.is_empty() || name.is_empty() {
        return;
    }
    if picker.editing.is_none() {
        alias = unique_alias(
            &alias,
            &picker.provider_configs,
            &picker.providers,
            picker.default_provider.as_deref(),
        );
    }
    let old_provider_name = picker
        .providers
        .iter()
        .find(|m| Some(m.alias.as_str()) == picker.editing.as_deref())
        .map(|m| m.provider.clone());
    let mut provider = picker
        .provider_configs
        .iter()
        .find(|p| Some(p.name.as_str()) == old_provider_name.as_deref() || p.name == alias)
        .cloned()
        .unwrap_or_default();
    provider.name = alias.clone();
    provider.api_base = Some(address);
    let provider_name = provider.name.clone();
    picker.provider_configs.retain(|p| {
        Some(p.name.as_str()) != picker.editing.as_deref()
            && p.name != alias
            && old_provider_name.as_deref() != Some(p.name.as_str())
            && p.name != name
    });
    picker.provider_configs.push(provider);

    let mut model = picker
        .providers
        .iter()
        .find(|m| m.alias == alias)
        .cloned()
        .unwrap_or_default();
    model.name = name;
    model.provider = provider_name;
    model.alias = alias.clone();
    picker.providers.retain(|m| m.alias != alias);
    picker.providers.push(model);

    let mut ops = list_ops(&picker.provider_configs, &picker.providers);
    ops.extend(config_write::pick_ops(
        PROVIDER_PATH,
        &alias,
        config_write::Scope::Session,
    ));
    picker.provider = Some(alias);
    picker.custom_open = false;
    picker.editing = None;
    // The provider submenu stays open; the write applies immediately.
    write_ops(app, client, ops);
}

fn list_ops(providers: &[TranscribeProviderView], models: &[TranscribeModelView]) -> Vec<Value> {
    vec![
        config_write::set_op("/transcribe_providers", provider_list_json(providers)),
        config_write::set_op("/transcribe_models", model_list_json(models)),
    ]
}

fn provider_list_json(providers: &[TranscribeProviderView]) -> Value {
    Value::Array(
        providers
            .iter()
            .map(|p| serde_json::to_value(p).unwrap_or(Value::Null))
            .collect(),
    )
}

fn model_list_json(models: &[TranscribeModelView]) -> Value {
    Value::Array(
        models
            .iter()
            .map(|m| serde_json::to_value(m).unwrap_or(Value::Null))
            .collect(),
    )
}

fn normalize_ws_url(address: &str) -> String {
    if address.is_empty() {
        return String::new();
    }
    if address.starts_with("ws://") || address.starts_with("wss://") {
        address.to_owned()
    } else {
        format!("ws://{address}")
    }
}

fn unique_alias(
    base: &str,
    providers: &[TranscribeProviderView],
    models: &[TranscribeModelView],
    default: Option<&str>,
) -> String {
    let used = |candidate: &str| {
        providers.iter().any(|p| p.name == candidate)
            || models.iter().any(|m| m.alias == candidate)
            || default == Some(candidate)
    };
    if !used(base) {
        return base.to_owned();
    }
    let mut candidate = format!("{}-2", base);
    let mut suffix = 3;
    while used(&candidate) {
        candidate = format!("{}-{}", base, suffix);
        suffix += 1;
    }
    candidate
}

pub fn handle_paste(app: &mut App, text: &str) {
    let field = app.voice_app.custom_field;
    let value = if field == 0 {
        &mut app.voice_app.custom_name
    } else {
        &mut app.voice_app.custom_address
    };
    value.push_str(text);
}

fn read_clipboard() -> Option<String> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbpaste", &[])]
    } else {
        &[
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
        ]
    };
    for (program, args) in candidates {
        if let Ok(output) = std::process::Command::new(program).args(*args).output() {
            if output.status.success() {
                return Some(String::from_utf8_lossy(&output.stdout).to_string());
            }
        }
    }
    None
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

pub(crate) fn provider_row_label(default: Option<&str>, model: &TranscribeModelView) -> String {
    if default == Some(model.alias.as_str()) {
        "Cloud (default)".to_owned()
    } else {
        model.name.clone()
    }
}

fn step_index(index: usize, len: usize, down: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if down {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }
}

fn close(app: &mut App, client: &Arc<Client>) {
    app.voice_app.open = false;
    let ops: Vec<Value> = PATHS
        .iter()
        .enumerate()
        .filter(|(i, _)| app.voice_app.changes[*i])
        .map(|(i, path)| config_write::set_op(path, app.voice_app.values[i]))
        .collect();
    write_ops(app, client, ops);
}

fn write_ops(app: &mut App, client: &Arc<Client>, ops: Vec<Value>) {
    if ops.is_empty() {
        return;
    }
    let (Some(session_id), Some(tx)) = (app.session.session_id.clone(), app.command_tx.clone())
    else {
        return;
    };
    let previous_enabled = app.voice.mode_enabled;
    let enabling_audio = app
        .voice_app
        .changes
        .iter()
        .zip(app.voice_app.values)
        .any(|(changed, value)| *changed && value);
    let client = client.clone();
    crate::work::spawn(async move {
        let result =
            config_write::write(&client, &session_id, ops, "app-server config update").await;
        let event = match result {
            Ok(runtime) => {
                if let Some(enabled) = crate::server::RuntimeSnapshot::config(&runtime)
                    .and_then(|c| c.voice_mode_enabled)
                {
                    if enabled != previous_enabled {
                        crate::work::spawn(record_toggle(client.clone(), session_id, enabled));
                    }
                }
                CommandEvent::VoiceSettings {
                    runtime,
                    previous_enabled,
                    enabling_audio,
                }
            }
            Err(error) => failed(error),
        };
        crate::input::deliver(Some(tx), event).await;
    });
}

fn failed(error: String) -> CommandEvent {
    CommandEvent::Error(format!("Failed to apply: voice settings — {error}"))
}

async fn record_toggle(client: Arc<Client>, session_id: String, enabled: bool) {
    let params = TelemetryRecordParams {
        session_id,
        name: "vibe.voice_mode_toggled".to_owned(),
        properties: BTreeMap::from([("enabled".to_owned(), json!(enabled))]),
        correlate_last_request: false,
    };
    if let Ok(params) = serde_json::to_value(params) {
        let _ = client.request(method::TELEMETRY_RECORD, params).await;
    }
}

pub fn apply_saved(app: &mut App, runtime: &Value, previous_enabled: bool, enabling_audio: bool) {
    crate::event_handler::apply_runtime_value(app, runtime);
    if app.voice.mode_enabled != previous_enabled {
        let message = if app.voice.mode_enabled {
            "Voice mode enabled. Press **Ctrl+T** to start recording."
        } else {
            "Voice mode disabled."
        };
        local::add_command_status(&mut app.view.transcript, &new_message_id(), message);
    }
    if enabling_audio && !cfg!(feature = "voice") {
        crate::notices::refused(
            app,
            "Audio setting saved, but audio is unavailable: Voice capture is not available in this build.",
        );
    }
}

pub fn apply_runtime(app: &mut App, runtime: &Value) {
    if let Some(config) = crate::server::RuntimeSnapshot::config(runtime) {
        if let Some(enabled) = config.voice_mode_enabled {
            app.voice.mode_enabled = enabled;
            if !enabled {
                app.cancel_recording();
            }
        }
        app.voice.transcription = config
            .transcription
            .map(crate::startup::reads::transcription);
        app.voice_app.provider_configs = config.transcribe_providers;
        app.voice_app.providers = config.transcribe_model_options;
        app.voice_app.provider = config.active_transcribe_model;
        app.voice_app.default_provider = config.default_transcribe_model;
    }
}

#[cfg(test)]
mod tests {
    use super::{normalize_ws_url, provider_row_label, slugify, step_index, unique_alias};
    use crate::server::proto_runtime::{TranscribeModelView, TranscribeProviderView};

    #[test]
    fn step_index_wraps_in_both_directions() {
        assert_eq!(step_index(0, 3, true), 1);
        assert_eq!(step_index(2, 3, true), 0);
        assert_eq!(step_index(0, 3, false), 2);
        assert_eq!(step_index(2, 3, false), 1);
        assert_eq!(step_index(0, 0, true), 0);
        assert_eq!(step_index(0, 0, false), 0);
    }

    #[test]
    fn provider_row_label_names_the_cloud_default() {
        let cloud = TranscribeModelView {
            name: "voxtral-mini-transcribe-realtime-2602".to_owned(),
            alias: "voxtral-realtime".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            provider_row_label(Some("voxtral-realtime"), &cloud),
            "Cloud (default)"
        );
        let other = TranscribeModelView {
            name: "Example".to_owned(),
            alias: "example-provider".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            provider_row_label(Some("voxtral-realtime"), &other),
            "Example"
        );
    }

    #[test]
    fn unique_alias_avoids_collisions() {
        let providers = vec![TranscribeProviderView {
            name: "mistral".to_owned(),
            ..Default::default()
        }];
        let models = vec![TranscribeModelView {
            alias: "voxtral-realtime".to_owned(),
            ..Default::default()
        }];
        assert_eq!(unique_alias("parser", &providers, &models, None), "parser");
        assert_eq!(
            unique_alias("mistral", &providers, &models, None),
            "mistral-2"
        );
        assert_eq!(
            unique_alias(
                "voxtral-realtime",
                &providers,
                &models,
                Some("voxtral-realtime")
            ),
            "voxtral-realtime-2"
        );
    }

    #[test]
    fn custom_provider_helpers() {
        assert_eq!(normalize_ws_url("127.0.0.1:8765"), "ws://127.0.0.1:8765");
        assert_eq!(
            normalize_ws_url("wss://stt.example.com"),
            "wss://stt.example.com"
        );
        assert_eq!(normalize_ws_url(""), "");
        assert_eq!(slugify("Example Provider"), "example-provider");
        assert_eq!(slugify("  "), "");
    }
}
