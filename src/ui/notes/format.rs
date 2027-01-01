//! Formatting stays in the original plain-text field. Markers remain visible
//! while editing so every caret position maps to the same Unicode character.
use super::*;
use egui::epaint::text::ByteRangeExt;
use egui::text::{ByteIndex, CCursor, CCursorRange};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum Style {
    Bold,
    Italic,
    Heading,
    Bullet,
    Code,
}

fn toggle(body: &mut String, selected: Range<usize>, style: Style) -> Range<usize> {
    let start = selected.start.min(body.chars().count());
    let end = selected.end.min(body.chars().count()).max(start);
    let byte = |n| body.char_indices().nth(n).map_or(body.len(), |(b, _)| b);
    let (a, b) = (byte(start), byte(end));
    let marker = match style {
        Style::Bold => "*",
        Style::Italic => "_",
        Style::Code => "`",
        Style::Heading | Style::Bullet => {
            let prefix = if matches!(style, Style::Heading) {
                "# "
            } else {
                "• "
            };
            let first = body[..a].rfind('\n').map_or(0, |i| i + 1);
            let last = if b > a && body[..b].ends_with('\n') {
                b - 1
            } else {
                body[b..].find('\n').map_or(body.len(), |i| b + i)
            };
            let lines = &body[first..last];
            let remove = lines.split('\n').all(|l| l.starts_with(prefix));
            let replacement = lines
                .split('\n')
                .map(|l| {
                    if remove {
                        l.strip_prefix(prefix).unwrap_or(l).to_owned()
                    } else {
                        format!("{prefix}{l}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let from = body[..first].chars().count();
            let to = from + replacement.chars().count();
            body.replace_range(first..last, &replacement);
            if start == end {
                let at = if remove {
                    start.saturating_sub(2).max(from)
                } else {
                    start + 2
                };
                return at..at;
            }
            return from..to;
        }
    };
    if body[..a].ends_with(marker) && body[b..].starts_with(marker) {
        let boundary = format!("{marker}\n{marker}");
        let plain = body[a..b].replace(&boundary, "\n");
        let len = plain.chars().count();
        body.replace_range(a - 1..b + 1, &plain);
        start - 1..start - 1 + len
    } else {
        let replacement = body[a..b]
            .split('\n')
            .map(|line| format!("{marker}{line}{marker}"))
            .collect::<Vec<_>>()
            .join("\n");
        let len = replacement.chars().count();
        body.replace_range(a..b, &replacement);
        start + 1..start + len - 1
    }
}

pub(super) fn apply(ui: &Ui, id: Id, body: &mut String, style: Style) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let end = body.chars().count();
    let range = state.cursor.char_range().map_or(end..end, |r| {
        let range = r.as_sorted_char_range();
        range.start.0..range.end.0
    });
    let range = toggle(body, range, style);
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(range.start),
        CCursor::new(range.end),
    )));
    egui::TextEdit::store_state(ui.ctx(), id, state);
    ui.memory_mut(|m| m.request_focus(id));
}

fn job(
    text: &str,
    base: &egui::TextFormat,
    dim: Color32,
) -> (egui::text::LayoutJob, Vec<(usize, usize, String)>) {
    let (mut job, clusters) = crate::emoji::editor_job(text, base);
    crate::markup::style_draft(
        &mut job,
        dim,
        &egui::FontId::monospace(base.font_id.size * 0.94),
    );
    if text.starts_with("# ") || text.contains("\n# ") {
        let mut line_start = 0;
        for section in std::mem::take(&mut job.sections) {
            let mut offset = section.byte_range.start.0;
            for line in text[section.byte_range.as_usize()].split_inclusive('\n') {
                let mut part = section.clone();
                part.byte_range = ByteIndex(offset)..ByteIndex(offset + line.len());
                if text[line_start..].starts_with("# ") && part.format.color != Color32::TRANSPARENT
                {
                    part.format.font_id = theme::bold(21.0);
                    part.format.line_height = Some(31.0);
                }
                job.sections.push(part);
                offset += line.len();
                if line.ends_with('\n') {
                    line_start = offset;
                }
            }
        }
    }
    (job, clusters)
}

pub(super) fn body(ui: &mut Ui, id: Id, note: &mut Note, p: &Palette, locale: Locale) {
    if ui.memory(|m| m.has_focus(id)) {
        for (key, style) in [(egui::Key::B, Style::Bold), (egui::Key::I, Style::Italic)] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                apply(ui, id, &mut note.body, style);
            }
        }
    }
    let base = egui::TextFormat {
        line_height: Some(25.0),
        ..egui::TextFormat::simple(theme::regular(16.0), p.text)
    };
    let mut clusters = Vec::new();
    let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| {
        let (job, found) = job(text.as_str(), &base, p.dim);
        clusters = found;
        crate::bidi::layout_editor_job(ui, job, &base, wrap, true)
    };
    let rows = if note.todos.is_empty() {
        (ui.available_height() / 25.0).floor().clamp(3.0, 16.0) as usize
    } else {
        1
    };
    let out = egui::TextEdit::multiline(&mut note.body)
        .id(id)
        .hint_text(gettext(locale, "Start writing…").as_ref())
        .font(theme::regular(16.0))
        .layouter(&mut layout)
        .frame(Frame::NONE)
        .desired_rows(rows)
        .desired_width(f32::INFINITY)
        .show(ui);
    for (start, len, emoji) in clusters {
        if let Some(bounds) = crate::bidi::char_bounds(&out.galley, start, start + len) {
            crate::emoji::paint_cluster(ui, &emoji, bounds.translate(out.galley_pos.to_vec2()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggles_unicode_without_moving_selection() {
        let mut s = "🌄 pagi".to_string();
        let range = toggle(&mut s, 2..6, Style::Bold);
        assert_eq!(s, "🌄 *pagi*");
        assert_eq!(toggle(&mut s, range, Style::Bold), 2..6);
        assert_eq!(s, "🌄 pagi");
        assert_eq!(toggle(&mut s, 0..0, Style::Code), 1..1);
        assert_eq!(s, "``🌄 pagi");
    }
    #[test]
    fn formatting_across_line_breaks_roundtrips() {
        let mut body = "one\ntwo".to_string();
        let selection = toggle(&mut body, 0..7, Style::Italic);
        assert_eq!(body, "_one_\n_two_");
        assert_eq!(toggle(&mut body, selection, Style::Italic), 0..7);
        assert_eq!(body, "one\ntwo");
    }

    #[test]
    fn toggles_only_selected_lines() {
        let mut s = "a\nb\nc".to_string();
        let selected = toggle(&mut s, 0..4, Style::Bullet);
        assert_eq!(s, "• a\n• b\nc");
        toggle(&mut s, selected, Style::Bullet);
        assert_eq!(s, "a\nb\nc");
        assert_eq!(toggle(&mut s, 2..2, Style::Heading), 4..4);
        assert_eq!(s, "a\n# b\nc");
    }
}
