use image::DynamicImage;
use rust_xlsxwriter::{Format, FormatAlign, Workbook};
use std::collections::BTreeMap;
use std::fmt;
use tianruo_core::{Point, TextBlock};

pub const MAX_SIDE: u32 = 16_384;
pub const MAX_PIXELS: u64 = 36_000_000;
pub const MAX_TABLES: usize = 32;
pub const MAX_ROWS: usize = 512;
pub const MAX_COLUMNS: usize = 256;
pub const MAX_CELLS: usize = 100_000;
pub const MAX_OCR_BLOCKS: usize = 100_000;
pub const MAX_BLOCK_CELL_COMPARISONS: usize = 2_000_000;
pub const MAX_XLSX_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_CELL_TEXT_CHARS: usize = 32_767;
pub const MAX_TOTAL_TEXT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellRole {
    Header,
    Body,
    Unknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    Certain,
    Review,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
    pub geometry: Rect,
    pub text: String,
    pub role: CellRole,
    pub confidence: Option<f32>,
    pub state: CellState,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableDocument {
    pub source_width: u32,
    pub source_height: u32,
    pub tables: Vec<Table>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct UnassignedText {
    pub geometry: [Point; 4],
    pub text: String,
    pub confidence: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub geometry: Rect,
    pub rows: usize,
    pub columns: usize,
    pub cells: Vec<TableCell>,
    pub unassigned_text: Vec<UnassignedText>,
    pub state: CellState,
}
#[derive(Debug, PartialEq, Eq)]
pub enum TableError {
    Cancelled,
    InvalidDimensions,
    ResourceLimit(&'static str),
    InvalidGeometry,
    InvalidConfidence,
    NoTable,
    InvalidGrid,
    InvalidWorksheetName,
    Workbook(String),
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => write!(f, "table recognition was cancelled"),
            Self::InvalidDimensions => write!(f, "image dimensions must be non-zero"),
            Self::ResourceLimit(message) => write!(f, "resource limit exceeded: {message}"),
            Self::InvalidGeometry => write!(f, "OCR block geometry is outside the source image"),
            Self::InvalidConfidence => {
                write!(f, "OCR confidence must be finite and between 0 and 1")
            }
            Self::NoTable => write!(f, "no ruled table was detected"),
            Self::InvalidGrid => write!(
                f,
                "table grid or merged-cell spans are invalid or overlapping"
            ),
            Self::InvalidWorksheetName => write!(f, "worksheet name is not valid for Excel"),
            Self::Workbook(message) => write!(f, "cannot create XLSX workbook: {message}"),
        }
    }
}

impl std::error::Error for TableError {}

fn check_cancel(cancelled: &mut impl FnMut() -> bool) -> Result<(), TableError> {
    if cancelled() {
        Err(TableError::Cancelled)
    } else {
        Ok(())
    }
}

/// Finds one rectangular ruled grid per image and assigns supplied OCR blocks to cells.
/// Unruled tables and multiple independent tables in one image are not supported.
pub fn recognize_tables(
    image: &DynamicImage,
    blocks: &[TextBlock],
) -> Result<TableDocument, TableError> {
    recognize_tables_with_cancel(image, blocks, || false)
}

/// Finds one rectangular ruled grid while allowing callers to cancel long scans.
pub fn recognize_tables_with_cancel(
    image: &DynamicImage,
    blocks: &[TextBlock],
    mut cancelled: impl FnMut() -> bool,
) -> Result<TableDocument, TableError> {
    check_cancel(&mut cancelled)?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err(TableError::InvalidDimensions);
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(TableError::ResourceLimit(
            "image dimensions exceed 16,384 per side or 36 million pixels",
        ));
    }
    let block_text_bytes = blocks
        .iter()
        .try_fold(0usize, |total, block| total.checked_add(block.text.len()));
    if blocks.len() > MAX_OCR_BLOCKS
        || block_text_bytes.is_none_or(|bytes| bytes > MAX_TOTAL_TEXT_BYTES)
    {
        return Err(TableError::ResourceLimit(
            "OCR blocks exceed 100,000 blocks or 16 MiB of text",
        ));
    }
    for (index, block) in blocks.iter().enumerate() {
        if index % 16 == 0 {
            check_cancel(&mut cancelled)?;
        }
        if !block.confidence.is_finite() || !(0.0..=1.0).contains(&block.confidence) {
            return Err(TableError::InvalidConfidence);
        }
        validate_quad(block, width, height)?;
    }
    let gray = image.to_luma8();
    let horizontal = line_positions(
        width,
        height,
        |x, y| gray.get_pixel(x, y)[0] < 100,
        true,
        &mut cancelled,
    )?;
    let vertical = line_positions(
        width,
        height,
        |x, y| gray.get_pixel(x, y)[0] < 100,
        false,
        &mut cancelled,
    )?;
    if horizontal.len() < 3 || vertical.len() < 3 {
        return Err(TableError::NoTable);
    }
    if horizontal.windows(2).any(|line| line[1] - line[0] < 2)
        || vertical.windows(2).any(|line| line[1] - line[0] < 2)
        || horizontal.iter().any(|&y| {
            vertical
                .iter()
                .filter(|&&x| {
                    (x.saturating_sub(1)..=(x + 1).min(width - 1))
                        .any(|xx| gray.get_pixel(xx, y)[0] < 100)
                })
                .count()
                < 2
        })
    {
        return Err(TableError::InvalidGrid);
    }
    let rows = horizontal.len() - 1;
    let columns = vertical.len() - 1;
    let grid_cells = rows.checked_mul(columns).ok_or(TableError::ResourceLimit(
        "table grid cell count overflowed",
    ))?;
    if rows > MAX_ROWS || columns > MAX_COLUMNS || grid_cells > MAX_CELLS {
        return Err(TableError::ResourceLimit(
            "table grid exceeds 512 rows, 256 columns, or 100,000 cells",
        ));
    }
    let estimated_comparisons = blocks
        .len()
        .checked_mul(grid_cells)
        .and_then(|pairs| pairs.checked_mul(3))
        .ok_or(TableError::ResourceLimit(
            "OCR-to-grid comparison estimate overflowed",
        ))?;
    if estimated_comparisons > MAX_BLOCK_CELL_COMPARISONS {
        return Err(TableError::ResourceLimit(
            "OCR-to-grid work exceeds 2,000,000 estimated comparisons",
        ));
    }
    let mut cells = Vec::with_capacity(rows * columns);
    for row in 0..rows {
        if row % 16 == 0 {
            check_cancel(&mut cancelled)?;
        }
        for column in 0..columns {
            cells.push(TableCell {
                row,
                column,
                row_span: 1,
                column_span: 1,
                geometry: Rect {
                    x: vertical[column],
                    y: horizontal[row],
                    width: vertical[column + 1] - vertical[column],
                    height: horizontal[row + 1] - horizontal[row],
                },
                role: if row == 0 {
                    CellRole::Header
                } else {
                    CellRole::Body
                },
                text: String::new(),
                confidence: None,
                state: if row == 0 {
                    CellState::Review
                } else {
                    CellState::Certain
                },
            });
        }
    }
    let mut table = Table {
        geometry: Rect {
            x: vertical[0],
            y: horizontal[0],
            width: vertical[columns] - vertical[0],
            height: horizontal[rows] - horizontal[0],
        },
        rows,
        columns,
        cells,
        unassigned_text: Vec::new(),
        state: if rows > 0 {
            CellState::Review
        } else {
            CellState::Certain
        },
    };
    infer_merges(
        &gray,
        &horizontal,
        &vertical,
        blocks,
        &mut table,
        &mut cancelled,
    )?;
    assign_blocks(blocks, &mut table, &mut cancelled)?;
    validate_table(&table)?;
    Ok(TableDocument {
        source_width: width,
        source_height: height,
        tables: vec![table],
    })
}

/// Serializes a validated document to in-memory XLSX bytes.
pub fn export_xlsx(document: &TableDocument) -> Result<Vec<u8>, TableError> {
    if document.tables.is_empty() {
        return Err(TableError::NoTable);
    }
    if document.source_width == 0 || document.source_height == 0 {
        return Err(TableError::InvalidDimensions);
    }
    if document.source_width > MAX_SIDE
        || document.source_height > MAX_SIDE
        || u64::from(document.source_width) * u64::from(document.source_height) > MAX_PIXELS
    {
        return Err(TableError::ResourceLimit(
            "source dimensions exceed 16,384 per side or 36 million pixels",
        ));
    }
    if document.tables.len() > MAX_TABLES {
        return Err(TableError::ResourceLimit("more than 32 tables"));
    }
    let text_bytes = document
        .tables
        .iter()
        .try_fold(0usize, |total, table| {
            table
                .cells
                .iter()
                .map(|cell| cell.text.len())
                .chain(table.unassigned_text.iter().map(|text| text.text.len()))
                .try_fold(total, |sum, size| sum.checked_add(size))
        })
        .ok_or(TableError::ResourceLimit("workbook text size overflowed"))?;
    if text_bytes > MAX_TOTAL_TEXT_BYTES {
        return Err(TableError::ResourceLimit("workbook text exceeds 16 MiB"));
    }
    let unassigned_count = document
        .tables
        .iter()
        .try_fold(0usize, |total, table| {
            total.checked_add(table.unassigned_text.len())
        })
        .ok_or(TableError::ResourceLimit("unassigned OCR count overflowed"))?;
    let cell_writes = document
        .tables
        .iter()
        .try_fold(0usize, |total, table| {
            table
                .cells
                .len()
                .checked_add(table.unassigned_text.len().checked_mul(3)?)
                .and_then(|cells| cells.checked_add(4))
                .and_then(|cells| total.checked_add(cells))
        })
        .ok_or(TableError::ResourceLimit("workbook cell count overflowed"))?;
    let estimated_bytes = estimate_xlsx_size(
        cell_writes,
        text_bytes,
        unassigned_count,
        document.tables.len(),
    )?;
    if estimated_bytes > MAX_XLSX_BYTES {
        return Err(TableError::ResourceLimit(
            "estimated workbook exceeds 128 MiB",
        ));
    }
    let mut workbook = Workbook::new();
    let header = Format::new()
        .set_bold()
        .set_align(FormatAlign::Center)
        .set_border(rust_xlsxwriter::FormatBorder::Thin);
    let plain = Format::new().set_border(rust_xlsxwriter::FormatBorder::Thin);
    for (index, table) in document.tables.iter().enumerate() {
        validate_table(table)?;
        if table.unassigned_text.len() > MAX_OCR_BLOCKS {
            return Err(TableError::ResourceLimit(
                "more than 100,000 unassigned OCR blocks",
            ));
        }
        if table.geometry.width == 0
            || table.geometry.height == 0
            || table
                .geometry
                .x
                .checked_add(table.geometry.width)
                .is_none_or(|end| end > document.source_width)
            || table
                .geometry
                .y
                .checked_add(table.geometry.height)
                .is_none_or(|end| end > document.source_height)
        {
            return Err(TableError::InvalidGeometry);
        }
        for cell in &table.cells {
            if cell.geometry.width == 0
                || cell.geometry.height == 0
                || cell
                    .geometry
                    .x
                    .checked_add(cell.geometry.width)
                    .is_none_or(|end| end > document.source_width)
                || cell
                    .geometry
                    .y
                    .checked_add(cell.geometry.height)
                    .is_none_or(|end| end > document.source_height)
            {
                return Err(TableError::InvalidGeometry);
            }
        }
        for text in &table.unassigned_text {
            if !text.confidence.is_finite() || !(0.0..=1.0).contains(&text.confidence) {
                return Err(TableError::InvalidConfidence);
            }
            if text.text.encode_utf16().count() > MAX_CELL_TEXT_CHARS {
                return Err(TableError::ResourceLimit(
                    "unassigned OCR text exceeds 32,767 UTF-16 code units",
                ));
            }
            if text.geometry.iter().any(|point| {
                point.x < 0
                    || point.y < 0
                    || point.x as u32 >= document.source_width
                    || point.y as u32 >= document.source_height
            }) {
                return Err(TableError::InvalidGeometry);
            }
            let block = TextBlock {
                text: String::new(),
                points: text.geometry,
                confidence: text.confidence,
            };
            validate_quad(&block, document.source_width, document.source_height)?;
        }
        let name = format!("Table {}", index + 1);
        if name.len() > 31
            || name
                .chars()
                .any(|c| matches!(c, '[' | ']' | '*' | '?' | '/' | '\\' | ':'))
        {
            return Err(TableError::InvalidWorksheetName);
        }
        let worksheet = workbook.add_worksheet();
        worksheet
            .set_name(&name)
            .map_err(|e| TableError::Workbook(e.to_string()))?;
        let mut merged_covered = std::collections::BTreeSet::new();
        for cell in &table.cells {
            if merged_covered.contains(&(cell.row, cell.column)) {
                continue;
            }
            let is_header = cell.role == CellRole::Header && cell.state == CellState::Certain;
            if cell.row_span > 1 || cell.column_span > 1 {
                worksheet
                    .merge_range(
                        cell.row as u32,
                        cell.column as u16,
                        (cell.row + cell.row_span - 1) as u32,
                        (cell.column + cell.column_span - 1) as u16,
                        &cell.text,
                        if is_header { &header } else { &plain },
                    )
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
                for row in cell.row..cell.row + cell.row_span {
                    for col in cell.column..cell.column + cell.column_span {
                        if (row, col) != (cell.row, cell.column) {
                            merged_covered.insert((row, col));
                        }
                    }
                }
            } else if is_header {
                worksheet
                    .write_string_with_format(
                        cell.row as u32,
                        cell.column as u16,
                        &cell.text,
                        &header,
                    )
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
            } else {
                worksheet
                    .write_string(cell.row as u32, cell.column as u16, &cell.text)
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
            }
        }
        if !table.unassigned_text.is_empty() {
            let review_start = table.rows as u32 + 1;
            worksheet
                .write_string_with_format(review_start, 0, "OCR requiring review", &header)
                .map_err(|e| TableError::Workbook(e.to_string()))?;
            worksheet
                .write_string_with_format(review_start + 1, 0, "Text", &header)
                .map_err(|e| TableError::Workbook(e.to_string()))?;
            worksheet
                .write_string_with_format(review_start + 1, 1, "Source points (px)", &header)
                .map_err(|e| TableError::Workbook(e.to_string()))?;
            worksheet
                .write_string_with_format(review_start + 1, 2, "Confidence", &header)
                .map_err(|e| TableError::Workbook(e.to_string()))?;
            for (index, text) in table.unassigned_text.iter().enumerate() {
                let row = review_start + 2 + index as u32;
                let points = text
                    .geometry
                    .iter()
                    .map(|point| format!("({}, {})", point.x, point.y))
                    .collect::<Vec<_>>()
                    .join("; ");
                worksheet
                    .write_string(row, 0, &text.text)
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
                worksheet
                    .write_string(row, 1, &points)
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
                worksheet
                    .write_string(row, 2, format!("{:.3}", text.confidence))
                    .map_err(|e| TableError::Workbook(e.to_string()))?;
            }
        }
    }
    let bytes = workbook
        .save_to_buffer()
        .map_err(|e| TableError::Workbook(e.to_string()))?;
    if bytes.len() > MAX_XLSX_BYTES {
        return Err(TableError::ResourceLimit("workbook exceeds 128 MiB"));
    }
    Ok(bytes)
}

fn estimate_xlsx_size(
    cell_writes: usize,
    text_bytes: usize,
    unassigned_count: usize,
    table_count: usize,
) -> Result<usize, TableError> {
    cell_writes
        .checked_mul(128)
        .and_then(|size| size.checked_add(text_bytes.checked_mul(6)?))
        .and_then(|size| size.checked_add(unassigned_count.checked_mul(512)?))
        .and_then(|size| size.checked_add(table_count.checked_mul(4096)?))
        .ok_or(TableError::ResourceLimit(
            "estimated workbook size overflowed",
        ))
}

fn bounds(b: &TextBlock, width: u32, height: u32) -> Result<(u32, u32, u32, u32), TableError> {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for p in b.points {
        if p.x < 0 || p.y < 0 || p.x as u32 >= width || p.y as u32 >= height {
            return Err(TableError::InvalidGeometry);
        }
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    Ok((
        min_x as u32,
        max_x as u32 + 1,
        min_y as u32,
        max_y as u32 + 1,
    ))
}

fn validate_quad(block: &TextBlock, width: u32, height: u32) -> Result<(), TableError> {
    bounds(block, width, height)?;
    let mut orientation = 0i64;
    for index in 0..4 {
        let a = block.points[index];
        let b = block.points[(index + 1) % 4];
        let c = block.points[(index + 2) % 4];
        let cross = i64::from(b.x - a.x) * i64::from(c.y - b.y)
            - i64::from(b.y - a.y) * i64::from(c.x - b.x);
        if cross == 0 {
            continue;
        }
        if orientation != 0 && cross.signum() != orientation {
            return Err(TableError::InvalidGeometry);
        }
        orientation = cross.signum();
    }
    if orientation == 0 || polygon_area(&point_polygon(block.points)) == 0.0 {
        return Err(TableError::InvalidGeometry);
    }
    Ok(())
}

fn point_polygon(points: [Point; 4]) -> Vec<[f64; 2]> {
    points
        .into_iter()
        .map(|point| [f64::from(point.x), f64::from(point.y)])
        .collect()
}

fn polygon_area(polygon: &[[f64; 2]]) -> f64 {
    if polygon.len() < 3 {
        return 0.0;
    }
    let mut twice_area = 0.0;
    for index in 0..polygon.len() {
        let current = polygon[index];
        let next = polygon[(index + 1) % polygon.len()];
        twice_area += current[0] * next[1] - next[0] * current[1];
    }
    twice_area.abs() / 2.0
}

fn clip_polygon(
    polygon: Vec<[f64; 2]>,
    axis: usize,
    edge: f64,
    keep_greater: bool,
) -> Vec<[f64; 2]> {
    if polygon.is_empty() {
        return polygon;
    }
    let inside = |point: [f64; 2]| {
        if keep_greater {
            point[axis] >= edge
        } else {
            point[axis] <= edge
        }
    };
    let mut clipped = Vec::new();
    let mut previous = *polygon.last().unwrap();
    let mut previous_inside = inside(previous);
    for current in polygon {
        let current_inside = inside(current);
        if previous_inside != current_inside {
            let amount = (edge - previous[axis]) / (current[axis] - previous[axis]);
            clipped.push([
                if axis == 0 {
                    edge
                } else {
                    previous[0] + (current[0] - previous[0]) * amount
                },
                if axis == 1 {
                    edge
                } else {
                    previous[1] + (current[1] - previous[1]) * amount
                },
            ]);
        }
        if current_inside {
            clipped.push(current);
        }
        previous = current;
        previous_inside = current_inside;
    }
    clipped
}

fn line_positions(
    width: u32,
    height: u32,
    black: impl Fn(u32, u32) -> bool,
    horiz: bool,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<Vec<u32>, TableError> {
    let (n, span) = if horiz {
        (height, width)
    } else {
        (width, height)
    };
    let mut runs = Vec::new();
    let mut active = None;
    let mut counts = Vec::with_capacity(n as usize);
    for p in 0..n {
        if p % 16 == 0 {
            check_cancel(cancelled)?;
        }
        let mut count = 0;
        for q in 0..span {
            if q % 1024 == 0 {
                check_cancel(cancelled)?;
            }
            count += u32::from(if horiz { black(q, p) } else { black(p, q) });
        }
        counts.push(count);
    }
    let threshold = (counts.iter().copied().max().unwrap_or(0) * 3 / 5).max(8);
    if counts.iter().copied().max().unwrap_or(0) < 8 {
        return Ok(runs);
    }
    for p in 0..n {
        let count = counts[p as usize];
        if count >= threshold {
            active.get_or_insert(p);
        } else if let Some(start) = active.take() {
            runs.push((start + p - 1) / 2);
        }
    }
    if let Some(start) = active {
        runs.push((start + n - 1) / 2);
    }
    runs.dedup();
    Ok(runs)
}
fn infer_merges(
    gray: &image::GrayImage,
    h: &[u32],
    v: &[u32],
    blocks: &[TextBlock],
    table: &mut Table,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), TableError> {
    let mut anchor_at: Vec<usize> = (0..table.cells.len()).collect();
    for row in 0..table.rows {
        if row % 16 == 0 {
            check_cancel(cancelled)?;
        }
        for col in 0..table.columns.saturating_sub(1) {
            let y = (h[row] + h[row + 1]) / 2;
            let x = v[col + 1];
            if !blocks.iter().any(|block| {
                let left = intersection_ratio(
                    block,
                    Rect {
                        x: v[col],
                        y: h[row],
                        width: v[col + 1] - v[col],
                        height: h[row + 1] - h[row],
                    },
                );
                let right = intersection_ratio(
                    block,
                    Rect {
                        x: v[col + 1],
                        y: h[row],
                        width: v[col + 2] - v[col + 1],
                        height: h[row + 1] - h[row],
                    },
                );
                left >= 0.5 && left - right >= 0.15 || right >= 0.5 && right - left >= 0.15
            }) && (y.saturating_sub(1)..=(y + 1).min(gray.height() - 1))
                .all(|yy| gray.get_pixel(x.min(gray.width() - 1), yy)[0] >= 100)
            {
                let left_index = anchor_at[row * table.columns + col];
                let right_index = anchor_at[row * table.columns + col + 1];
                if left_index == right_index {
                    continue;
                }
                let left_column = table.cells[left_index].column;
                let left_span = table.cells[left_index].column_span;
                let right_span = table.cells[right_index].column_span;
                if table.cells[left_index].row != row
                    || table.cells[left_index].row_span != 1
                    || left_column + left_span != col + 1
                    || table.cells[right_index].row != row
                    || table.cells[right_index].column != col + 1
                    || right_span != 1
                {
                    continue;
                }
                let new_span = left_span + right_span;
                table.cells[left_index].column_span = new_span;
                table.cells[left_index].geometry.width = v[left_column + new_span] - v[left_column];
                for column in col + 1..left_column + new_span {
                    anchor_at[row * table.columns + column] = left_index;
                }
            }
        }
    }
    for row in 0..table.rows.saturating_sub(1) {
        if row % 16 == 0 {
            check_cancel(cancelled)?;
        }
        for col in 0..table.columns {
            let x = (v[col] + v[col + 1]) / 2;
            let y = h[row + 1];
            if !blocks.iter().any(|block| {
                let top = intersection_ratio(
                    block,
                    Rect {
                        x: v[col],
                        y: h[row],
                        width: v[col + 1] - v[col],
                        height: h[row + 1] - h[row],
                    },
                );
                let bottom = intersection_ratio(
                    block,
                    Rect {
                        x: v[col],
                        y: h[row + 1],
                        width: v[col + 1] - v[col],
                        height: h[row + 2] - h[row + 1],
                    },
                );
                top >= 0.5 && top - bottom >= 0.15 || bottom >= 0.5 && bottom - top >= 0.15
            }) && (x.saturating_sub(1)..=(x + 1).min(gray.width() - 1))
                .all(|xx| gray.get_pixel(xx, y.min(gray.height() - 1))[0] >= 100)
            {
                let anchor_index = anchor_at[row * table.columns + col];
                let child_index = anchor_at[(row + 1) * table.columns + col];
                if anchor_index == child_index {
                    continue;
                }
                let anchor_row = table.cells[anchor_index].row;
                let anchor_column = table.cells[anchor_index].column;
                let anchor_column_span = table.cells[anchor_index].column_span;
                let child_row = table.cells[child_index].row;
                let child_column = table.cells[child_index].column;
                let child_column_span = table.cells[child_index].column_span;
                let child_row_span = table.cells[child_index].row_span;
                if table.cells[anchor_index].row + table.cells[anchor_index].row_span != row + 1
                    || child_row != row + 1
                    || child_column != anchor_column
                    || child_column_span != anchor_column_span
                {
                    continue;
                }
                let new_row_span = row + 1 + child_row_span - anchor_row;
                let added_row = anchor_row + new_row_span - 1;
                let new_height = h[anchor_row + new_row_span] - h[anchor_row];
                let new_width = v[anchor_column + anchor_column_span] - v[anchor_column];
                table.cells[anchor_index].row_span = new_row_span;
                table.cells[anchor_index].geometry.height = new_height;
                table.cells[anchor_index].geometry.width = new_width;
                for covered_row in row + 1..=added_row {
                    for covered_column in anchor_column..anchor_column + anchor_column_span {
                        anchor_at[covered_row * table.columns + covered_column] = anchor_index;
                        let covered =
                            &mut table.cells[covered_row * table.columns + covered_column];
                        if (covered_row, covered_column) != (anchor_row, anchor_column) {
                            covered.row_span = 1;
                            covered.column_span = 1;
                            covered.geometry = Rect {
                                x: v[covered_column],
                                y: h[covered_row],
                                width: v[covered_column + 1] - v[covered_column],
                                height: h[covered_row + 1] - h[covered_row],
                            };
                            covered.text.clear();
                            covered.confidence = None;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn intersection_ratio(block: &TextBlock, rect: Rect) -> f32 {
    let polygon = point_polygon(block.points);
    let area = polygon_area(&polygon);
    if area == 0.0 {
        return 0.0;
    }
    let polygon = clip_polygon(polygon, 0, f64::from(rect.x), true);
    let polygon = clip_polygon(polygon, 0, f64::from(rect.x + rect.width), false);
    let polygon = clip_polygon(polygon, 1, f64::from(rect.y), true);
    let polygon = clip_polygon(polygon, 1, f64::from(rect.y + rect.height), false);
    (polygon_area(&polygon) / area) as f32
}

fn assign_blocks(
    blocks: &[TextBlock],
    table: &mut Table,
    cancelled: &mut impl FnMut() -> bool,
) -> Result<(), TableError> {
    let mut anchors = Vec::new();
    let mut covered = BTreeMap::new();
    for (index, cell) in table.cells.iter().enumerate() {
        if covered.contains_key(&(cell.row, cell.column)) {
            continue;
        }
        anchors.push(index);
        for row in cell.row..cell.row + cell.row_span {
            for column in cell.column..cell.column + cell.column_span {
                covered.insert((row, column), index);
            }
        }
    }
    let mut confidence_counts = vec![0usize; table.cells.len()];
    for (index, block) in blocks.iter().enumerate() {
        if index % 16 == 0 {
            check_cancel(cancelled)?;
        }
        let mut candidates: Vec<(usize, f32)> = anchors
            .iter()
            .map(|&index| {
                (
                    index,
                    intersection_ratio(block, table.cells[index].geometry),
                )
            })
            .filter(|(_, ratio)| *ratio > 0.0)
            .collect();
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
        let best = candidates.first().copied();
        let second = candidates.get(1).map_or(0.0, |(_, ratio)| *ratio);
        if let Some((index, ratio)) = best {
            if ratio >= 0.5 && ratio - second >= 0.15 {
                let cell = &mut table.cells[index];
                if !cell.text.is_empty() {
                    cell.text.push('\n');
                }
                cell.text.push_str(&block.text);
                confidence_counts[index] += 1;
                let count = confidence_counts[index] as f32;
                cell.confidence = Some(
                    (cell.confidence.unwrap_or(0.0) * (count - 1.0) + block.confidence) / count,
                );
                continue;
            }
            table.cells[index].state = CellState::Review;
        }
        table.state = CellState::Review;
        table.unassigned_text.push(UnassignedText {
            geometry: block.points,
            text: block.text.clone(),
            confidence: block.confidence,
        });
    }
    Ok(())
}
fn validate_table(t: &Table) -> Result<(), TableError> {
    if t.rows == 0
        || t.columns == 0
        || t.rows > MAX_ROWS
        || t.columns > MAX_COLUMNS
        || t.rows.checked_mul(t.columns).is_none_or(|n| n > MAX_CELLS)
        || t.cells.len() != t.rows * t.columns
    {
        return Err(TableError::InvalidGrid);
    }
    let mut occupied = BTreeMap::new();
    for c in &t.cells {
        if c.text.encode_utf16().count() > MAX_CELL_TEXT_CHARS
            || c.row.checked_add(c.row_span).is_none_or(|end| end > t.rows)
            || c.column
                .checked_add(c.column_span)
                .is_none_or(|end| end > t.columns)
            || c.row_span == 0
            || c.column_span == 0
            || c.geometry.width == 0
            || c.geometry.height == 0
            || c.geometry.x.checked_add(c.geometry.width).is_none()
            || c.geometry.y.checked_add(c.geometry.height).is_none()
            || !c
                .confidence
                .is_none_or(|v| v.is_finite() && (0.0..=1.0).contains(&v))
        {
            return Err(TableError::InvalidGrid);
        }
        if occupied.contains_key(&(c.row, c.column)) {
            if c.row_span != 1 || c.column_span != 1 || !c.text.is_empty() || c.confidence.is_some()
            {
                return Err(TableError::InvalidGrid);
            }
            continue;
        }
        for r in c.row..c.row + c.row_span {
            for col in c.column..c.column + c.column_span {
                if occupied.insert((r, col), ()).is_some() {
                    return Err(TableError::InvalidGrid);
                }
            }
        }
    }
    if occupied.len() != t.rows * t.columns {
        return Err(TableError::InvalidGrid);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, GrayImage, Luma};
    use tianruo_core::Point;

    fn ruled() -> GrayImage {
        let mut image = GrayImage::from_pixel(31, 31, Luma([255]));
        for x in [2, 14, 28] {
            for y in 2..=28 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        for y in [2, 14, 28] {
            for x in 2..=28 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        image
    }
    fn ruled_three_by_three() -> GrayImage {
        let mut image = GrayImage::from_pixel(61, 61, Luma([255]));
        for x in [2, 14, 26, 58] {
            for y in 2..=58 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        for y in [2, 14, 26, 58] {
            for x in 2..=58 {
                image.put_pixel(x, y, Luma([0]));
            }
        }
        image
    }
    fn block(text: &str, x0: i32, y0: i32, x1: i32, y1: i32) -> TextBlock {
        TextBlock {
            text: text.into(),
            points: [
                Point { x: x0, y: y0 },
                Point { x: x1, y: y0 },
                Point { x: x1, y: y1 },
                Point { x: x0, y: y1 },
            ],
            confidence: 0.9,
        }
    }
    fn block_with_points(text: &str, points: [Point; 4]) -> TextBlock {
        TextBlock {
            text: text.into(),
            points,
            confidence: 0.9,
        }
    }
    #[test]
    fn detects_row_column_counts_and_assigns_text() {
        let result = recognize_tables(
            &DynamicImage::ImageLuma8(ruled()),
            &[block("Title", 4, 4, 10, 10)],
        )
        .unwrap();
        assert_eq!((result.tables[0].rows, result.tables[0].columns), (2, 2));
        assert_eq!(result.tables[0].cells[0].text, "Title");
        assert_eq!(result.tables[0].cells[0].role, CellRole::Header);
        assert_eq!(result.tables[0].cells[0].state, CellState::Review);
        assert_eq!(result.tables[0].state, CellState::Review);
    }
    #[test]
    fn skewed_quad_assignment_uses_polygon_intersection_area() {
        let skewed = block_with_points(
            "left-cell",
            [
                Point { x: 4, y: 4 },
                Point { x: 28, y: 4 },
                Point { x: 10, y: 10 },
                Point { x: 4, y: 10 },
            ],
        );
        let result = recognize_tables(&DynamicImage::ImageLuma8(ruled()), &[skewed]).unwrap();
        assert_eq!(result.tables[0].cells[0].text, "left-cell");
        assert!(result.tables[0].cells[1].text.is_empty());
    }
    #[test]
    fn infers_a_missing_internal_vertical_rule_as_merge() {
        let mut image = ruled();
        for y in 3..14 {
            image.put_pixel(14, y, Luma([255]));
        }
        let result = recognize_tables(&DynamicImage::ImageLuma8(image), &[]).unwrap();
        assert_eq!(result.tables[0].cells[0].column_span, 2);
        assert_eq!(result.tables[0].cells[0].geometry.width, 26);
    }
    #[test]
    fn infers_a_two_by_one_vertical_merge() {
        let mut image = ruled_three_by_three();
        for x in 3..14 {
            image.put_pixel(x, 14, Luma([255]));
        }
        let result = recognize_tables(&DynamicImage::ImageLuma8(image), &[]).unwrap();
        assert_eq!((result.tables[0].rows, result.tables[0].columns), (3, 3));
        assert_eq!(result.tables[0].cells[0].row_span, 2);
        assert_eq!(result.tables[0].cells[0].column_span, 1);
        assert_eq!(result.tables[0].cells[0].geometry.height, 24);
        assert_eq!(result.tables[0].cells[3].row_span, 1);
    }
    #[test]
    fn infers_a_rectangular_two_by_two_merge_without_overlapping_spans() {
        let mut image = ruled_three_by_three();
        for y in 3..26 {
            image.put_pixel(14, y, Luma([255]));
        }
        for x in 3..26 {
            image.put_pixel(x, 14, Luma([255]));
        }
        let result = recognize_tables(&DynamicImage::ImageLuma8(image), &[]).unwrap();
        let table = &result.tables[0];
        assert_eq!((table.rows, table.columns), (3, 3));
        assert_eq!(
            (table.cells[0].row_span, table.cells[0].column_span),
            (2, 2)
        );
        assert_eq!(
            table.cells[0].geometry,
            Rect {
                x: 2,
                y: 2,
                width: 24,
                height: 24
            }
        );
        assert!(
            table.cells[1..]
                .iter()
                .all(|cell| cell.row_span == 1 && cell.column_span == 1)
        );
        let bytes = export_xlsx(&result).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut worksheet = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut worksheet,
        )
        .unwrap();
        assert!(worksheet.contains("<mergeCell ref=\"A1:B2\""));
    }
    #[test]
    fn text_in_either_cell_prevents_false_merge() {
        let mut image = ruled();
        for y in 3..14 {
            image.put_pixel(14, y, Luma([255]));
        }
        let result = recognize_tables(
            &DynamicImage::ImageLuma8(image),
            &[block("left", 4, 4, 10, 10), block("right", 18, 4, 24, 10)],
        )
        .unwrap();
        assert_eq!(result.tables[0].cells[0].column_span, 1);
        assert_eq!(result.tables[0].cells[1].column_span, 1);
    }
    #[test]
    fn overlapping_block_is_reviewed_and_not_duplicated() {
        let result = recognize_tables(
            &DynamicImage::ImageLuma8(ruled()),
            &[block("cross", 11, 5, 17, 10)],
        )
        .unwrap();
        assert_eq!(
            result.tables[0]
                .cells
                .iter()
                .filter(|c| !c.text.is_empty())
                .count(),
            0
        );
        assert_eq!(result.tables[0].state, CellState::Review);
        assert_eq!(result.tables[0].unassigned_text.len(), 1);
        assert_eq!(result.tables[0].unassigned_text[0].text, "cross");
        let bytes = export_xlsx(&result).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut worksheet = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut worksheet,
        )
        .unwrap();
        let mut strings = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/sharedStrings.xml").unwrap(),
            &mut strings,
        )
        .unwrap();
        assert!(strings.contains("OCR requiring review"));
        assert!(strings.contains("Source points (px)"));
        assert!(strings.contains("cross"));
        assert!(strings.contains("(11, 5)"));
        assert!(worksheet.contains("r=\"A5\""));
    }
    #[test]
    fn no_table_is_distinct() {
        let image = DynamicImage::ImageLuma8(GrayImage::from_pixel(30, 30, Luma([255])));
        assert_eq!(recognize_tables(&image, &[]), Err(TableError::NoTable));
    }
    #[test]
    fn cancellation_is_reported_as_a_distinct_error() {
        let image = DynamicImage::ImageLuma8(ruled());
        assert_eq!(
            recognize_tables_with_cancel(&image, &[], || true),
            Err(TableError::Cancelled)
        );
    }
    #[test]
    fn cancellation_is_checked_during_line_scans() {
        let image = DynamicImage::ImageLuma8(ruled());
        let checks = std::cell::Cell::new(0);
        let result = recognize_tables_with_cancel(&image, &[], || {
            checks.set(checks.get() + 1);
            checks.get() > 4
        });
        assert_eq!(result, Err(TableError::Cancelled));
        assert!(checks.get() > 4);
    }
    #[test]
    fn rejects_excessive_block_to_grid_work_before_cell_assignment() {
        let mut image = GrayImage::from_pixel(514, 514, Luma([255]));
        for coordinate in (0..=512).step_by(2) {
            for other in 0..514 {
                image.put_pixel(coordinate, other, Luma([0]));
                image.put_pixel(other, coordinate, Luma([0]));
            }
        }
        let blocks: Vec<_> = (0..11).map(|_| block("x", 4, 4, 6, 6)).collect();
        let gray = image.clone();
        assert_eq!(
            line_positions(
                514,
                514,
                |x, y| gray.get_pixel(x, y)[0] < 100,
                true,
                &mut || false
            )
            .unwrap()
            .len(),
            257
        );
        let result = recognize_tables(&DynamicImage::ImageLuma8(image), &blocks);
        assert!(
            matches!(
                &result,
                Err(TableError::ResourceLimit(
                    "OCR-to-grid work exceeds 2,000,000 estimated comparisons"
                ))
            ),
            "{result:?}"
        );
    }
    #[test]
    fn xlsx_size_estimate_uses_checked_arithmetic() {
        assert!(estimate_xlsx_size(usize::MAX, 0, 0, 1).is_err());
        assert!(estimate_xlsx_size(1_100_000, 0, 0, 1).unwrap() > MAX_XLSX_BYTES);
    }
    #[test]
    fn xlsx_is_a_zip_package_and_writes_formula_looking_text_literally() {
        let image = DynamicImage::ImageLuma8(ruled());
        let document = recognize_tables(
            &image,
            &[
                block("=1+1", 4, 4, 10, 10),
                block("+text", 18, 4, 24, 10),
                block("-text", 4, 18, 10, 24),
                block("@text", 18, 18, 24, 24),
            ],
        )
        .unwrap();
        let bytes = export_xlsx(&document).unwrap();
        assert_eq!(&bytes[..2], b"PK");
        assert!(
            bytes
                .windows(b"xl/workbook.xml".len())
                .any(|part| part == b"xl/workbook.xml")
        );
        assert!(
            bytes
                .windows(b"xl/worksheets/sheet1.xml".len())
                .any(|part| part == b"xl/worksheets/sheet1.xml")
        );
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut worksheet = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut worksheet,
        )
        .unwrap();
        let mut strings = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/sharedStrings.xml").unwrap(),
            &mut strings,
        )
        .unwrap();
        assert!(
            worksheet.contains("<c r=\"A1\" s=\"1\" t=\"s\">")
                || worksheet.contains("<c r=\"A1\" t=\"s\">")
        );
        for value in ["=1+1", "+text", "-text", "@text"] {
            assert!(strings.contains(value));
        }
        assert!(!worksheet.contains("<f>"));
    }
    #[test]
    fn rejects_dimension_limits_and_overlapping_merge_spans() {
        let oversized = DynamicImage::new_luma8(MAX_SIDE + 1, 1);
        assert!(matches!(
            recognize_tables(&oversized, &[]),
            Err(TableError::ResourceLimit(_))
        ));
        let mut document = recognize_tables(&DynamicImage::ImageLuma8(ruled()), &[]).unwrap();
        document.tables[0].cells[0].column_span = 2;
        document.tables[0].cells[1].column_span = 2;
        assert_eq!(export_xlsx(&document), Err(TableError::InvalidGrid));
    }
    #[test]
    fn merge_keeps_anchor_text_in_exported_package() {
        let mut image = ruled();
        for y in 3..14 {
            image.put_pixel(14, y, Luma([255]));
        }
        let document = recognize_tables(
            &DynamicImage::ImageLuma8(image),
            &[block("=literal", 4, 4, 24, 10)],
        )
        .unwrap();
        assert_eq!(document.tables[0].cells[0].column_span, 2);
        assert_eq!(document.tables[0].cells[0].text, "=literal");
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(export_xlsx(&document).unwrap())).unwrap();
        let mut worksheet = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
            &mut worksheet,
        )
        .unwrap();
        let mut strings = String::new();
        std::io::Read::read_to_string(
            &mut archive.by_name("xl/sharedStrings.xml").unwrap(),
            &mut strings,
        )
        .unwrap();
        assert!(worksheet.contains("<mergeCell ref=\"A1:B1\""));
        assert!(strings.contains("=literal"));
    }
}
