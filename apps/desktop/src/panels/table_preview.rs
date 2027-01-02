//! Read-only preview of detected tables.

use eframe::egui::{self, Color32, RichText, Ui};
use std::collections::{BTreeMap, BTreeSet};
use tianruo_table_recognition::{CellRole, CellState, Table, TableCell, TableDocument};

const MAX_PREVIEW_CELLS: usize = 1000;
const MAX_UNASSIGNED_PREVIEW: usize = 50;

/// Shows table metadata and a scrollable grid without changing the document.
/// `source_path` comes from the caller because `TableDocument` stores dimensions only.
pub fn table_preview(
    ui: &mut Ui,
    document: &TableDocument,
    source_path: &str,
    source_texture: Option<&egui::TextureHandle>,
) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(format!(
                "Source: {source_path} · {} × {} px",
                document.source_width, document.source_height
            ))
            .small(),
        );
        if let Some(texture) = source_texture {
            let [width, height] = texture.resolution();
            let size = egui::vec2(width as f32, height as f32);
            let scale = (600.0 / size.x).min(360.0 / size.y).min(1.0);
            ui.image((texture.id(), size * scale));
        }
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (index, table) in document.tables.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.0);
                    }
                    table_grid(ui, table, index);
                    if !table.unassigned_text.is_empty() {
                        ui.label("需核对的未分配文字");
                        for (block_index, block) in table
                            .unassigned_text
                            .iter()
                            .take(MAX_UNASSIGNED_PREVIEW)
                            .enumerate()
                        {
                            let points = block
                                .geometry
                                .iter()
                                .map(|point| format!("{},{}", point.x, point.y))
                                .collect::<Vec<_>>()
                                .join("; ");
                            ui.label(format!(
                                "文字 {} · 置信度 {:.2} · [{}] · {}",
                                block_index + 1,
                                block.confidence,
                                points,
                                block.text
                            ));
                        }
                        if table.unassigned_text.len() > MAX_UNASSIGNED_PREVIEW {
                            ui.label(format!(
                                "另有 {} 条未分配文字已写入工作簿。",
                                table.unassigned_text.len() - MAX_UNASSIGNED_PREVIEW
                            ));
                        }
                    }
                }
            });
    });
}

fn table_grid(ui: &mut Ui, table: &Table, index: usize) {
    ui.label(format!(
        "Table {} · {} rows × {} columns · x={} y={} w={} h={} · {}",
        index + 1,
        table.rows,
        table.columns,
        table.geometry.x,
        table.geometry.y,
        table.geometry.width,
        table.geometry.height,
        state_name(table.state),
    ));
    let visible_rows = table
        .rows
        .min((MAX_PREVIEW_CELLS / table.columns.max(1)).max(1));
    if visible_rows < table.rows {
        ui.label(format!(
            "预览显示前 {visible_rows} 行，完整 {}×{} 表格会保留在 Excel 中。",
            table.rows, table.columns
        ));
    }

    let mut covered = BTreeSet::new();
    for cell in &table.cells {
        if cell.row >= visible_rows || cell.column >= table.columns {
            continue;
        }
        if cell.row_span == 1 && cell.column_span == 1 {
            continue;
        }
        for row in cell.row..cell.row.saturating_add(cell.row_span).min(visible_rows) {
            for column in cell.column
                ..cell
                    .column
                    .saturating_add(cell.column_span)
                    .min(table.columns)
            {
                if (row, column) != (cell.row, cell.column) {
                    covered.insert((row, column));
                }
            }
        }
    }
    let anchors: BTreeMap<_, _> = table
        .cells
        .iter()
        .filter(|cell| {
            cell.row < visible_rows
                && cell.column < table.columns
                && !covered.contains(&(cell.row, cell.column))
        })
        .map(|cell| ((cell.row, cell.column), cell))
        .collect();

    egui::Grid::new(ui.make_persistent_id(("table-preview-grid", index)))
        .striped(true)
        .min_col_width(112.0)
        .show(ui, |ui| {
            for row in 0..visible_rows {
                for column in 0..table.columns {
                    if let Some(cell) = anchors.get(&(row, column)) {
                        cell_view(ui, cell);
                    } else if covered.contains(&(row, column)) {
                        // Keep the column width while avoiding duplicate text for a merged cell.
                        ui.add_sized([112.0, 48.0], egui::Label::new(""));
                    } else {
                        empty_cell(ui, row, column);
                    }
                }
                ui.end_row();
            }
        });
}

fn cell_view(ui: &mut Ui, cell: &TableCell) {
    let content = if cell.text.is_empty() {
        "∅ empty".to_owned()
    } else {
        cell.text.clone()
    };
    let role = role_name(cell.role);
    let merge = if cell.row_span > 1 || cell.column_span > 1 {
        format!(" · merge {}×{}", cell.row_span, cell.column_span)
    } else {
        String::new()
    };
    let review = if cell.state == CellState::Review {
        " · ⚑ review"
    } else {
        ""
    };
    let label = format!(
        "row {}, column {} · {} · {}{merge}{review} · x={} y={} w={} h={}",
        cell.row + 1,
        cell.column + 1,
        role,
        content,
        cell.geometry.x,
        cell.geometry.y,
        cell.geometry.width,
        cell.geometry.height,
    );
    let fill = match cell.role {
        CellRole::Header => Color32::from_rgb(229, 239, 250),
        CellRole::Body => Color32::WHITE,
        CellRole::Unknown => Color32::from_rgb(246, 242, 231),
    };
    let response = egui::Frame::group(ui.style())
        .fill(fill)
        .show(ui, |ui| {
            ui.set_min_width(104.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(content).strong());
                ui.label(RichText::new(format!("{}{}{}", role, merge, review)).small());
                ui.label(
                    RichText::new(format!(
                        "{}×{} at {},{}",
                        cell.geometry.width, cell.geometry.height, cell.geometry.x, cell.geometry.y
                    ))
                    .small()
                    .weak(),
                );
            });
        })
        .response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, label.clone()));
}

fn empty_cell(ui: &mut Ui, row: usize, column: usize) {
    let label = format!(
        "row {}, column {} · empty cell · unknown role",
        row + 1,
        column + 1
    );
    let response = egui::Frame::group(ui.style())
        .fill(Color32::from_gray(248))
        .show(ui, |ui| {
            ui.set_min_width(104.0);
            ui.label(RichText::new("∅ empty").weak());
            ui.label(RichText::new("unknown role").small().weak());
        })
        .response;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Group, true, label.clone()));
}

fn role_name(role: CellRole) -> &'static str {
    match role {
        CellRole::Header => "header",
        CellRole::Body => "body",
        CellRole::Unknown => "unknown",
    }
}

fn state_name(state: CellState) -> &'static str {
    match state {
        CellState::Certain => "certain",
        CellState::Review => "review required",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use tianruo_table_recognition::{Rect, TableDocument};

    #[test]
    fn preview_keeps_source_and_shows_merge_without_duplicate_content() {
        let document = TableDocument {
            source_width: 40,
            source_height: 20,
            tables: vec![Table {
                geometry: Rect {
                    x: 0,
                    y: 0,
                    width: 40,
                    height: 20,
                },
                rows: 1,
                columns: 2,
                cells: vec![
                    TableCell {
                        row: 0,
                        column: 0,
                        row_span: 1,
                        column_span: 2,
                        geometry: Rect {
                            x: 0,
                            y: 0,
                            width: 40,
                            height: 20,
                        },
                        text: "Header".into(),
                        role: CellRole::Header,
                        confidence: Some(0.9),
                        state: CellState::Certain,
                    },
                    TableCell {
                        row: 0,
                        column: 1,
                        row_span: 1,
                        column_span: 1,
                        geometry: Rect {
                            x: 20,
                            y: 0,
                            width: 20,
                            height: 20,
                        },
                        text: String::new(),
                        role: CellRole::Unknown,
                        confidence: None,
                        state: CellState::Certain,
                    },
                ],
                unassigned_text: Vec::new(),
                state: CellState::Certain,
            }],
        };
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_theme(egui::Theme::Light)
            .build_ui(|ui| table_preview(ui, &document, "table.png", None));
        harness.run();
        harness.get_by_label("row 1, column 1 · header · Header · merge 1×2 · x=0 y=0 w=40 h=20");
        assert!(
            harness
                .query_by_label("row 1, column 2 · unknown · ∅ empty")
                .is_none()
        );
    }
}
