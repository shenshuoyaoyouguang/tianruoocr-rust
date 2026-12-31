use evaluator::compare;
use std::{env, error::Error, fs, path::Path};

fn borrow(rows: &[(String, String)]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|(id, text)| (id.as_str(), text.as_str()))
        .collect()
}

fn decode_text(text: &str) -> Result<String, String> {
    let mut decoded = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        decoded.push(match chars.next() {
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('\\') => '\\',
            Some(other) => return Err(format!("unknown escape \\{other}")),
            None => return Err("trailing backslash".into()),
        });
    }
    Ok(decoded)
}

fn read_rows(path: &Path, escaped: bool) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    parse_rows(path, &fs::read_to_string(path)?, escaped)
}

fn parse_rows(
    path: &Path,
    input: &str,
    escaped: bool,
) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    input
        .lines()
        .enumerate()
        .map(|(line, row)| {
            let (id, text) = row.split_once('\t').ok_or_else(|| {
                format!(
                    "{}:{}: expected image_id<TAB>text",
                    path.display(),
                    line + 1
                )
            })?;
            let text = if escaped {
                decode_text(text)
                    .map_err(|error| format!("{}:{}: {error}", path.display(), line + 1))?
            } else {
                text.to_owned()
            };
            Ok((id.to_owned(), text))
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1).peekable();
    let escaped = args.next_if(|arg| arg == "--escaped-tsv").is_some();
    let usage = "usage: compare_ocr [--escaped-tsv] REFERENCE.tsv OLD.tsv NEW.tsv";
    let reference_path = args.next().ok_or(usage)?;
    let old_path = args.next().ok_or(usage)?;
    let new_path = args.next().ok_or(usage)?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let reference = read_rows(Path::new(&reference_path), escaped)?;
    let old = read_rows(Path::new(&old_path), escaped)?;
    let new = read_rows(Path::new(&new_path), escaped)?;
    let report = compare(&borrow(&reference), &borrow(&old), &borrow(&new))
        .map_err(|error| format!("comparison failed: {error}"))?;
    println!("images={}", report.images);
    for (name, quality) in [("old", report.old), ("new", report.new)] {
        println!(
            "{name}.cer={:?} {name}.wer={:?} {name}.missing_lines={} {name}.line_inversions={} {name}.matched_lines={}",
            quality.characters.rate(),
            quality.words.rate(),
            quality.missing_lines,
            quality.line_inversions,
            quality.matched_lines,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_predictions_preserve_line_order_and_missing_lines() {
        let rows = |input| parse_rows(Path::new("ocr.tsv"), input, true).unwrap();
        let reference = rows("a\t甲\\n乙\r\n");
        let old = rows("a\t乙\\n甲\n");
        let new = rows("a\t甲\n");
        let report = compare(&borrow(&reference), &borrow(&old), &borrow(&new)).unwrap();
        assert_eq!(report.old.line_inversions, 1);
        assert_eq!(report.old.matched_lines, 2);
        assert_eq!(report.new.missing_lines, 1);
    }

    #[test]
    fn escapes_are_decoded_once_and_only_when_requested() {
        let input = "id\\n\tC:\\\\new\\t字\\r\\n";
        let path = Path::new("ocr.tsv");
        assert_eq!(
            parse_rows(path, input, true).unwrap(),
            [(r"id\n".into(), "C:\\new\t字\r\n".into())]
        );
        assert_eq!(
            parse_rows(path, input, false).unwrap()[0].1,
            r"C:\\new\t字\r\n"
        );
    }

    #[test]
    fn malformed_rows_identify_file_and_line() {
        for row in ["no tab", "a\tbad\\q", "a\tbad\\"] {
            let input = format!("first\tok\n{row}");
            let error = parse_rows(Path::new("ocr.tsv"), &input, true).unwrap_err();
            assert!(error.to_string().starts_with("ocr.tsv:2:"));
        }
    }
}
