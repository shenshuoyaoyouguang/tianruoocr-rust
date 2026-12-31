use crate::Desktop;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    text_selection::text_cursor_state::byte_index_from_char_index,
};

#[derive(Default)]
pub struct Search {
    pub open: bool,
    query: String,
    replacement: String,
    selected: Option<CCursorRange>,
    not_found: bool,
}

impl Search {
    pub fn reset(&mut self) {
        self.selected = None;
        self.not_found = false;
    }

    fn find(&mut self, text: &str, start: usize) -> Option<CCursorRange> {
        self.reset();
        if self.query.is_empty() {
            return None;
        }
        let Some(index) = text[start..]
            .find(&self.query)
            .map(|offset| offset + start)
            .or_else(|| text.find(&self.query))
        else {
            self.not_found = true;
            return None;
        };
        let first = CCursor::end_of_str(&text[..index]);
        self.selected = Some(CCursorRange::two(first, first + self.query.chars().count()));
        self.selected
    }

    fn next(&mut self, text: &str) -> Option<CCursorRange> {
        let start = self.selected.map_or(0, |range| {
            byte_index_from_char_index(text, range.as_sorted_char_range().end).0
        });
        self.find(text, start)
    }
}

impl Desktop {
    pub fn merge_text(&mut self) {
        self.text = tianruo_core::merge_lines(&self.text);
        self.pending = None;
        self.search.reset();
    }

    fn replace(&mut self, all: bool) -> Option<CCursorRange> {
        let search = &mut self.search;
        let selection = match search.selected {
            Some(range) if !range.is_empty() && range.slice_str(&self.text) == search.query => {
                range
            }
            _ => search.next(&self.text)?,
        };
        self.pending = None;
        if all {
            self.text = self.text.replace(&search.query, &search.replacement);
            search.reset();
            return None;
        }
        let start =
            byte_index_from_char_index(&self.text, selection.as_sorted_char_range().start).0;
        let next = start + search.replacement.len();
        self.text
            .replace_range(start..start + search.query.len(), &search.replacement);
        search.find(&self.text, next)
    }

    pub fn editor(&mut self, ui: &mut egui::Ui) {
        let mut selection = None;
        if self.search.open {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.search.query)
                            .hint_text("查找")
                            .desired_width(120.0),
                    )
                    .changed()
                {
                    self.search.reset();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.search.replacement)
                        .hint_text("替换为")
                        .desired_width(120.0),
                );
                ui.add_enabled_ui(!self.search.query.is_empty(), |ui| {
                    if ui.button("查找下一处").clicked() {
                        selection = self.search.next(&self.text);
                    }
                    if ui.button("替换").clicked() {
                        selection = self.replace(false);
                    }
                    if ui.button("全部替换").clicked() {
                        self.replace(true);
                    }
                });
                if self.search.not_found {
                    ui.label("未找到匹配项");
                }
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let id = ui.make_persistent_id("ocr_text");
            if std::mem::take(&mut self.reset_editor) {
                // A new OCR document must not inherit the previous selection or undo stack.
                egui::TextEdit::store_state(ui.ctx(), id, Default::default());
            }
            let mut output = egui::TextEdit::multiline(&mut self.text)
                .id(id)
                .hint_text("在此粘贴或编辑文字")
                .desired_width(f32::INFINITY)
                .min_size(ui.available_size())
                .show(ui);
            if output.response.changed() {
                self.pending = None;
                self.search.reset();
            } else if let Some(range) = selection {
                output.state.cursor.set_char_range(Some(range));
                output.state.store(ui.ctx(), output.response.id);
                output.response.request_focus();
                let rect = output
                    .galley
                    .pos_from_cursor(range.primary)
                    .translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
            } else if let Some(range) = output.cursor_range {
                self.search.selected = Some(range);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tianruo_core::Generation;

    #[test]
    fn selects_unicode_characters_and_wraps() {
        let mut search = Search {
            query: "天😀".into(),
            ..Default::default()
        };
        let text = "若天😀天😀";
        for index in [1, 3, 1] {
            let selection = search.next(text).unwrap();
            assert_eq!(
                selection,
                CCursorRange::two(CCursor::new(index), CCursor::new(index + 2))
            );
        }
        search.query.clear();
        assert!(search.next(text).is_none());
        search.query = "找不到".into();
        assert!(search.next(text).is_none());
        assert!(search.not_found);
    }

    #[test]
    fn replacement_follows_manual_selection_and_cursor() {
        let mut app = Desktop {
            text: "首天😀中天😀尾天😀".into(),
            ..Default::default()
        };
        app.search.query = "天😀".into();
        app.search.replacement = "新".into();
        app.search.next(&app.text);
        app.search.next(&app.text);
        app.search.selected = Some(CCursorRange::two(CCursor::new(3), CCursor::new(1)));
        let next = app.replace(false).unwrap();
        assert_eq!(app.text, "首新中天😀尾天😀");
        assert_eq!(next, CCursorRange::two(CCursor::new(3), CCursor::new(5)));

        app.search.selected = Some(CCursorRange::one(CCursor::new(5)));
        app.replace(false);
        assert_eq!(app.text, "首新中天😀尾新");
    }

    #[test]
    fn replacements_and_merge_cancel_pending_recognition() {
        let mut app = Desktop {
            text: "😀a😀a".into(),
            pending: Some(Generation(1)),
            ..Default::default()
        };
        app.search.query = "a".into();
        app.search.replacement = "aa".into();
        app.replace(false);
        assert_eq!(app.text, "😀aa😀a");
        assert_eq!(app.pending, None);
        app.pending = Some(Generation(2));
        app.replace(true);
        assert_eq!(app.text, "😀aaaa😀aa");
        assert_eq!(app.pending, None);
        app.pending = Some(Generation(3));
        app.text = "天\r\n若".into();
        app.merge_text();
        assert_eq!(app.text, "天若");
        assert_eq!(app.pending, None);
    }
}
