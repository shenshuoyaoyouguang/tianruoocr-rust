//! 原生文本编辑与查找栏；匹配背景和未找到描边使用主题令牌。
use crate::{
    Desktop, theme,
    widgets::button::{ButtonKind, ButtonSize, button},
};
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

    fn select_match(&mut self, text: &str, index: usize, matched: &str) -> Option<CCursorRange> {
        let first = CCursor::end_of_str(&text[..index]);
        self.selected = Some(CCursorRange::two(first, first + matched.chars().count()));
        self.selected
    }

    fn find(&mut self, text: &str, start: usize) -> Option<CCursorRange> {
        self.reset();
        if self.query.is_empty() {
            return None;
        }
        let Some((index, matched)) = text[start..]
            .match_indices(&self.query)
            .next()
            .map(|(offset, matched)| (offset + start, matched))
            .or_else(|| text.match_indices(&self.query).next())
        else {
            self.not_found = true;
            return None;
        };
        self.select_match(text, index, matched)
    }

    /// 反向查找：从当前选区向前找，到顶后回绕到最后一处。
    fn previous(&mut self, text: &str) -> Option<CCursorRange> {
        let before = self
            .selected
            .map(|range| range.as_sorted_char_range().start.0);
        self.reset();
        if self.query.is_empty() {
            return None;
        }
        let matches = text
            .match_indices(&self.query)
            .map(|(byte, matched)| (byte, matched.len()))
            .collect::<Vec<_>>();
        let chosen = matches
            .iter()
            .rev()
            .find(|(byte, _)| before.is_none_or(|start| text[..*byte].chars().count() < start))
            .copied()
            .or_else(|| matches.last().copied());
        match chosen {
            Some((byte, len)) => self.select_match(text, byte, &text[byte..byte + len]),
            None => {
                self.not_found = true;
                None
            }
        }
    }

    /// 当前选区是否恰好等于查找词；用于区分“共 N 处”和“2 / N”。
    fn selection_matches(&self, text: &str) -> bool {
        if self.query.is_empty() {
            return false;
        }
        let Some(range) = self.selected else {
            return false;
        };
        let range = range.as_sorted_char_range();
        text.chars()
            .skip(range.start.0)
            .take(range.end.0.saturating_sub(range.start.0))
            .eq(self.query.chars())
    }

    /// 非重叠匹配的序号和总数，与字符串替换的匹配规则相同。
    fn count(&self, text: &str) -> (usize, usize) {
        if self.query.is_empty() {
            return (0, 0);
        }
        let selected = self
            .selected
            .map(|range| range.as_sorted_char_range().start.0);
        let mut current = 1;
        let mut total = 0;
        for (byte, _) in text.match_indices(&self.query) {
            total += 1;
            if selected == Some(text[..byte].chars().count()) {
                current = total;
            }
        }
        if total == 0 { (0, 0) } else { (current, total) }
    }

    /// 顺序查找：从当前选区末尾继续；替换后推进和纯光标位置沿用该语义。
    fn next(&mut self, text: &str) -> Option<CCursorRange> {
        let start = self.selected.map_or(0, |range| {
            byte_index_from_char_index(text, range.as_sorted_char_range().end).0
        });
        self.find(text, start)
    }

    /// 从查找框触发的“下一处”：只有当前选区确实等于查找词时才把它当起点；
    /// 改查询词后残留的旧选区不能让第一次 Enter 跳到第二处，必须从头开始找。
    fn next_after_match(&mut self, text: &str) -> Option<CCursorRange> {
        let start = if self.selection_matches(text) {
            self.selected.map_or(0, |range| {
                byte_index_from_char_index(text, range.as_sorted_char_range().end).0
            })
        } else {
            0
        };
        self.find(text, start)
    }
}

impl Desktop {
    pub fn merge_text(&mut self) {
        self.text = tianruo_core::merge_lines(&self.text);
        self.pending = None;
        self.search.reset();
        self.invalidate_translation();
    }

    fn replace(&mut self, all: bool) -> Option<CCursorRange> {
        let selection = match self.search.selected {
            Some(range)
                if !range.is_empty() && range.slice_str(&self.text) == self.search.query =>
            {
                range
            }
            _ => self.search.next(&self.text)?,
        };
        self.pending = None;
        self.invalidate_translation();
        let search = &mut self.search;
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
        let mut keep_query_focus = false;
        let mut close_search = false;
        // 设置/导入模态打开时，底层编辑器仍在绘制但不能抢走模态的 Esc/Enter。
        let accepts_keys = self.layer == crate::state::Layer::None;
        if self.search.open {
            close_search = accepts_keys
                && ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            egui::Frame::new()
                .fill(theme::N25)
                .inner_margin(egui::Margin::same(theme::SPACE_2 as i8))
                .show(ui, |ui| {
                    ui.spacing_mut().interact_size.y = theme::BTN_SM;
                    ui.horizontal_wrapped(|ui| {
                        let query_id = ui.make_persistent_id("search_query_input");
                        // 在输入框绘制前记录焦点状态；Enter 需要等本帧文本事件应用到 query 之后再处理。
                        let query_focused =
                            accepts_keys && ui.memory(|memory| memory.has_focus(query_id));
                        let not_found =
                            !self.search.query.is_empty() && self.search.count(&self.text).1 == 0;
                        let field_width = ((ui.available_width() - theme::SPACE_8) / 2.0)
                            .min(theme::BTN_SM * 5.0);
                        let query = ui
                            .scope(|ui| {
                                if not_found {
                                    ui.visuals_mut().widgets.inactive.bg_stroke =
                                        egui::Stroke::new(1.0, theme::WARN_FG);
                                    ui.visuals_mut().widgets.hovered.bg_stroke =
                                        egui::Stroke::new(1.0, theme::WARN_FG);
                                    ui.visuals_mut().widgets.active.bg_stroke =
                                        egui::Stroke::new(1.0, theme::WARN_FG);
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search.query)
                                        .id(query_id)
                                        // Enter 由下方统一处理；避免单行框先失焦再还焦造成焦点环闪动和 IME 重置。
                                        .return_key(None)
                                        .hint_text("查找")
                                        .desired_width(field_width),
                                )
                            })
                            .inner;
                        query.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "查找")
                        });
                        if query.changed() {
                            self.search.reset();
                        }
                        // 输入框已应用本帧文本/粘贴事件后再处理 Enter，避免同帧“输入 + Enter”
                        // 用旧查询词跳转或留下旧词选区；查找框 return_key(None) 后，
                        // Enter 由这里统一消费，若焦点意外丢失再还焦查找框。
                        if query_focused {
                            if ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter)
                            }) {
                                selection = self.search.previous(&self.text);
                                keep_query_focus = true;
                            } else if ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            }) {
                                selection = self.search.next_after_match(&self.text);
                                keep_query_focus = true;
                            }
                            if keep_query_focus && !query.has_focus() {
                                query.request_focus();
                            }
                        }
                        let replacement = ui.add(
                            egui::TextEdit::singleline(&mut self.search.replacement)
                                .hint_text("替换为")
                                .desired_width(field_width),
                        );
                        replacement.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "替换为")
                        });
                        let (current, total) = self.search.count(&self.text);
                        let query_empty = self.search.query.is_empty();
                        if !query_empty {
                            if total == 0 {
                                // 原生输入框在聚焦时会覆盖控件描边；警告始终描绘在输入框内侧。
                                ui.painter().rect_stroke(
                                    query.rect,
                                    theme::R_SM,
                                    egui::Stroke::new(1.0, theme::WARN_FG),
                                    egui::StrokeKind::Inside,
                                );
                                ui.colored_label(theme::WARN_FG, "未找到");
                            } else {
                                // 还没有选中任何一处时显示总数，避免误以为已定位到第 1 处。
                                let counter = if self.search.selection_matches(&self.text) {
                                    format!("{current} / {total}")
                                } else {
                                    format!("共 {total} 处")
                                };
                                ui.label(
                                    egui::RichText::new(counter)
                                        .monospace()
                                        .color(theme::TEXT_SECONDARY),
                                );
                            }
                        }
                        let can_replace = !query_empty && total > 0;
                        ui.add_enabled_ui(can_replace, |ui| {
                            if button(ui, "查找下一处", ButtonKind::Ghost, ButtonSize::Sm).clicked()
                            {
                                selection = self.search.next_after_match(&self.text);
                            }
                            if button(ui, "替换", ButtonKind::Ghost, ButtonSize::Sm).clicked() {
                                selection = self.replace(false);
                            }
                            if button(ui, "全部替换", ButtonKind::Ghost, ButtonSize::Sm).clicked()
                            {
                                self.replace(true);
                            }
                        });
                    });
                });
        }
        let restore_editor_focus = close_search && self.search.open;
        if restore_editor_focus {
            self.search.open = false;
            self.search.reset();
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let id = ui.make_persistent_id("ocr_text");
            if std::mem::take(&mut self.reset_editor) {
                // 新识别文档不继承旧文档的选区和撤销记录。
                egui::TextEdit::store_state(ui.ctx(), id, Default::default());
            }
            let query = if self.search.open {
                self.search.query.clone()
            } else {
                String::new()
            };
            let selected = self.search.selected;
            let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap_width: f32| {
                ui.fonts_mut(|fonts| {
                    fonts.layout_job(highlighted_text(
                        ui,
                        text.as_str(),
                        &query,
                        selected,
                        wrap_width,
                    ))
                })
            };
            let mut output = egui::TextEdit::multiline(&mut self.text)
                .id(id)
                .font(theme::style_editor())
                .layouter(&mut layouter)
                .frame(egui::Frame::NONE)
                .hint_text("在此粘贴或编辑文字")
                .desired_width(f32::INFINITY)
                .min_size(ui.available_size())
                .show(ui);
            if output.response.changed() {
                self.pending = None;
                self.search.reset();
                self.invalidate_translation();
            } else if let Some(range) = selection {
                output.state.cursor.set_char_range(Some(range));
                output.state.store(ui.ctx(), output.response.id);
                // 键盘连续查找时焦点留在查找框；鼠标点按钮时仍把焦点交给编辑器。
                if !keep_query_focus {
                    output.response.request_focus();
                }
                let rect = output
                    .galley
                    .pos_from_cursor(range.primary)
                    .translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
            } else if restore_editor_focus {
                output.response.request_focus();
            } else if let Some(range) = output.cursor_range {
                self.search.selected = Some(range);
            }
            // 抽屉“载入编辑”后按钮消失，主动把焦点交给编辑器，键盘用户可继续输入。
            if std::mem::take(&mut self.focus_editor) {
                output.response.request_focus();
            }
        });
    }
}

/// 按 UTF-8 字节范围构建匹配背景，选区和输入仍交给原生 TextEdit。
fn highlighted_text(
    ui: &egui::Ui,
    text: &str,
    query: &str,
    selected: Option<CCursorRange>,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let normal = egui::TextFormat {
        font_id: theme::style_editor().resolve(ui.style()),
        color: theme::TEXT_PRIMARY,
        line_height: Some(theme::EDITOR_LINE_H),
        ..Default::default()
    };
    let mut offset = 0;
    if !query.is_empty() {
        for (start, matched) in text.match_indices(query) {
            job.append(&text[offset..start], 0.0, normal.clone());
            let end = start + matched.len();
            let is_current = selected.is_some_and(|range| {
                let range = range.as_sorted_char_range();
                range.start.0 == text[..start].chars().count()
                    && range.end.0 == text[..end].chars().count()
            });
            job.append(
                matched,
                0.0,
                egui::TextFormat {
                    background: if is_current {
                        theme::MATCH_CURRENT_BG
                    } else {
                        theme::MATCH_BG
                    },
                    ..normal.clone()
                },
            );
            offset = end;
        }
    }
    job.append(&text[offset..], 0.0, normal);
    job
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

    #[test]
    fn next_ignores_stale_selection_after_query_change_and_previous_wraps() {
        let text = "甲 乙 甲 丙 甲 乙 甲";
        let mut search = Search {
            query: "甲 乙 甲".into(),
            ..Default::default()
        };
        let stale = search.next(text).unwrap();
        assert_eq!(stale.as_sorted_char_range().start.0, 0);
        // 查询词变化后 reset 清除了选中状态，但编辑器可能把旧光标选区写回 selected。
        search.query = "乙 甲".into();
        search.reset();
        search.selected = Some(stale);
        assert!(!search.selection_matches(text));
        let next = search.next_after_match(text).unwrap();
        assert_eq!(next.as_sorted_char_range().start.0, 2, "应从第一处重新查找");
        assert_eq!(search.count(text), (1, 2));

        // 反向查找：无选区时从最后一处开始，向前逐处移动，越过第一处后回绕到末尾。
        search.query = "甲".into();
        search.reset();
        let chars = |range: CCursorRange| range.as_sorted_char_range().start.0;
        assert_eq!(chars(search.previous(text).unwrap()), 12);
        assert_eq!(search.count(text), (4, 4));
        assert_eq!(chars(search.previous(text).unwrap()), 8);
        search.selected = Some(CCursorRange::two(CCursor::new(0), CCursor::new(1)));
        assert_eq!(chars(search.previous(text).unwrap()), 12);
    }

    #[test]
    fn match_count_and_highlight_follow_unicode_selection() {
        let mut search = Search {
            query: "天😀".into(),
            ..Default::default()
        };
        let text = "若天😀中天😀";
        assert_eq!(search.count(text), (1, 2));
        search.next(text);
        search.next(text);
        assert_eq!(search.count(text), (2, 2));
        let ctx = egui::Context::default();
        ctx.run_ui(Default::default(), |ui| {
            theme::apply(ui.ctx());
            ui.set_style(ui.ctx().global_style());
            let job = highlighted_text(ui, text, &search.query, search.selected, 400.0);
            let colors: Vec<_> = job
                .sections
                .iter()
                .filter_map(|section| {
                    (section.format.background != egui::Color32::TRANSPARENT)
                        .then_some(section.format.background)
                })
                .collect();
            assert_eq!(colors, [theme::MATCH_BG, theme::MATCH_CURRENT_BG]);
            assert_eq!(job.text, text);
            assert!(
                job.sections
                    .iter()
                    .all(|section| section.format.line_height == Some(theme::EDITOR_LINE_H))
            );
            let plain = highlighted_text(ui, text, "", search.selected, 400.0);
            assert!(
                plain
                    .sections
                    .iter()
                    .all(|section| section.format.background == egui::Color32::TRANSPARENT)
            );
        })
        .textures_delta
        .clear();
        search.query = "不存在".into();
        assert_eq!(search.count(text), (0, 0));
        search.query.clear();
        assert_eq!(search.count(text), (0, 0));
    }
}
