//! Voice settings in the bottom-app slot.

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Padding, Paragraph, Wrap};
use ratatui::Frame;

use super::{list_cursor, theme};
use crate::app::App;
use crate::hints::{self, action, key};
use crate::voice_app::{provider_row_label, ADD_CUSTOM_LABEL, LABELS};

pub fn draw(app: &mut App, f: &mut Frame, area: Rect) {
    let width = area.width.saturating_sub(4);
    let items = if app.voice_app.custom_open {
        custom_lines(app, width)
    } else if app.voice_app.provider_open {
        provider_lines(app, width)
    } else {
        lines(app, width)
    };
    let paragraph = Paragraph::new(items)
        .style(theme::screen_style())
        .wrap(Wrap { trim: false });
    let height = paragraph.line_count(area.width.saturating_sub(4).max(1)) as u16 + 2;
    app.view.input_area = Rect::default();
    let kind = super::bottom_app::Kind::Voice;
    super::bottom_app::draw(app, f, area, height, kind, |_, f, area| {
        f.render_widget(
            paragraph.block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(theme::muted_style())
                    .padding(Padding::horizontal(1)),
            ),
            area,
        );
    });
}

fn lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let title = theme::screen_style()
        .fg(theme::primary())
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![Line::styled("Voice Settings", title), Line::default()];
    for (i, label) in LABELS.iter().enumerate() {
        let text = if i < app.voice_app.values.len() {
            let value = if app.voice_app.values[i] { "On" } else { "Off" };
            format!("  {label}: {value}")
        } else {
            let provider_text = app
                .voice_app
                .providers
                .iter()
                .find(|m| Some(m.alias.as_str()) == app.voice_app.provider.as_deref())
                .map(|m| provider_row_label(app.voice_app.default_provider.as_deref(), m))
                .unwrap_or_else(|| "cloud (default)".to_owned());
            format!("  {label}: {provider_text}")
        };
        lines.push(match i == app.voice_app.list.selected() {
            true => Line::styled(
                list_cursor::padded(&text, usize::from(width)),
                list_cursor::style(),
            ),
            false => Line::from(text),
        });
    }
    lines.push(Line::default());
    let help = [
        hints::NAVIGATE,
        (key::SPACE_ENTER, action::TOGGLE),
        (key::ESC, action::EXIT),
    ];
    lines.extend(super::hint_line::lines(&help, width));
    lines
}

fn provider_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let title = theme::screen_style()
        .fg(theme::primary())
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::styled("Transcription Provider", title),
        Line::default(),
    ];
    let default = app.voice_app.default_provider.as_deref();
    let mut rows: Vec<String> = app
        .voice_app
        .providers
        .iter()
        .map(|model| provider_row_label(default, model))
        .collect();
    rows.push(ADD_CUSTOM_LABEL.to_owned());
    for (i, label) in rows.iter().enumerate() {
        let text = format!("  {label}");
        lines.push(match i == app.voice_app.provider_index {
            true => Line::styled(
                list_cursor::padded(&text, usize::from(width)),
                list_cursor::style(),
            ),
            false => Line::from(text),
        });
    }
    lines.push(Line::default());
    lines.push(Line::from("  Picks apply to this session only."));
    lines.push(Line::default());
    let help = [
        hints::NAVIGATE,
        (key::ENTER, action::SELECT),
        ("X", "delete"),
        ("E", "edit"),
        (key::ESC, action::BACK),
    ];
    lines.extend(super::hint_line::lines(&help, width));
    lines
}

fn custom_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    let title = theme::screen_style()
        .fg(theme::primary())
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![Line::styled("Add Custom Provider", title), Line::default()];
    let fields = [
        ("Name", app.voice_app.custom_name.as_str()),
        ("Address", app.voice_app.custom_address.as_str()),
    ];
    for (i, (label, value)) in fields.into_iter().enumerate() {
        let text = format!("  {label}: {value}");
        lines.push(match i == app.voice_app.custom_field {
            true => Line::styled(
                list_cursor::padded(&text, usize::from(width)),
                list_cursor::style(),
            ),
            false => Line::from(text),
        });
    }
    lines.push(Line::default());
    lines.push(Line::from(
        "  Address: host:port or ws:// URL. Session only.",
    ));
    lines.push(Line::default());
    let help = [
        hints::NAVIGATE,
        (key::ENTER, action::SELECT),
        (key::ESC, action::BACK),
    ];
    lines.extend(super::hint_line::lines(&help, width));
    lines
}
