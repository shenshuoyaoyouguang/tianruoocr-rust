//! OCR error rates are edit distances divided by the reference length.
//! An empty reference has no defined rate. Insertions can push rates above 1.

use std::collections::{BTreeMap, VecDeque};

/// Character error rate over Unicode scalar values, including whitespace.
pub fn cer(reference: &str, hypothesis: &str) -> Option<f64> {
    error_rate(reference.chars(), hypothesis.chars())
}

/// Word error rate over tokens separated by Unicode whitespace.
pub fn wer(reference: &str, hypothesis: &str) -> Option<f64> {
    error_rate(reference.split_whitespace(), hypothesis.split_whitespace())
}

/// Each ASCII alphanumeric run is one token. Each other non-whitespace
/// Unicode scalar, including a Han character or punctuation, is one token.
pub fn mixed_token_error_rate(reference: &str, hypothesis: &str) -> Option<f64> {
    error_rate(mixed_tokens(reference), mixed_tokens(hypothesis))
}

fn mixed_tokens(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        text = text.trim_start();
        let first = text.chars().next()?;
        let end = if first.is_ascii_alphanumeric() {
            text.find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(text.len())
        } else {
            first.len_utf8()
        };
        let (token, rest) = text.split_at(end);
        text = rest;
        Some(token)
    })
}

fn error_rate<T: Eq>(
    reference: impl Iterator<Item = T>,
    hypothesis: impl Iterator<Item = T>,
) -> Option<f64> {
    let reference: Vec<_> = reference.collect();
    if reference.is_empty() {
        return None;
    }

    // Keep one Levenshtein row, saving the diagonal before overwriting it.
    let mut row: Vec<_> = (0..=reference.len()).collect();
    for actual in hypothesis {
        let mut diagonal = row[0];
        row[0] += 1;
        for (i, expected) in reference.iter().enumerate() {
            let above = row[i + 1];
            let substitution = diagonal + usize::from(expected != &actual);
            row[i + 1] = substitution.min(above + 1).min(row[i] + 1);
            diagonal = above;
        }
    }
    Some(row[reference.len()] as f64 / reference.len() as f64)
}

#[derive(Debug, Default, PartialEq)]
pub struct EditCounts {
    pub errors: usize,
    pub reference_units: usize,
}

impl EditCounts {
    pub fn rate(&self) -> Option<f64> {
        (self.reference_units != 0).then_some(self.errors as f64 / self.reference_units as f64)
    }

    fn add(&mut self, counts: Self) {
        self.errors += counts.errors;
        self.reference_units += counts.reference_units;
    }
}

fn edits<T: Eq>(
    reference: impl Iterator<Item = T>,
    hypothesis: impl Iterator<Item = T>,
) -> EditCounts {
    let reference: Vec<_> = reference.collect();
    let mut row: Vec<_> = (0..=reference.len()).collect();
    for actual in hypothesis {
        let mut diagonal = row[0];
        row[0] += 1;
        for (i, expected) in reference.iter().enumerate() {
            let above = row[i + 1];
            row[i + 1] = (diagonal + usize::from(expected != &actual))
                .min(above + 1)
                .min(row[i] + 1);
            diagonal = above;
        }
    }
    EditCounts {
        errors: row[reference.len()],
        reference_units: reference.len(),
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Quality {
    pub characters: EditCounts,
    pub words: EditCounts,
    pub missing_lines: usize,
    pub line_inversions: usize,
    pub matched_lines: usize,
}

impl Quality {
    fn record(&mut self, reference: &str, prediction: &str) {
        self.characters
            .add(edits(reference.chars(), prediction.chars()));
        self.words.add(edits(
            reference.split_whitespace(),
            prediction.split_whitespace(),
        ));
        self.missing_lines += reference
            .lines()
            .count()
            .saturating_sub(prediction.lines().count());
        let mut positions = BTreeMap::<_, VecDeque<_>>::new();
        for (index, line) in reference.lines().enumerate() {
            positions.entry(line).or_default().push_back(index);
        }
        let mut matched = Vec::new();
        for line in prediction.lines() {
            if let Some(index) = positions.get_mut(line).and_then(VecDeque::pop_front) {
                self.line_inversions += matched.iter().filter(|&&prior| prior > index).count();
                matched.push(index);
            }
        }
        self.matched_lines += matched.len();
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Comparison {
    pub images: usize,
    pub old: Quality,
    pub new: Quality,
}

pub fn compare(
    reference: &[(&str, &str)],
    old: &[(&str, &str)],
    new: &[(&str, &str)],
) -> Result<Comparison, String> {
    fn index<'a>(
        name: &str,
        rows: &[(&'a str, &'a str)],
    ) -> Result<BTreeMap<&'a str, &'a str>, String> {
        let mut by_id = BTreeMap::new();
        for &(id, text) in rows {
            if id.trim().is_empty() || by_id.insert(id, text).is_some() {
                return Err(format!("{name}: empty or duplicate image ID {id:?}"));
            }
        }
        Ok(by_id)
    }
    if reference.is_empty() {
        return Err("empty reference corpus".into());
    }
    let reference = index("reference", reference)?;
    let mut report = Comparison {
        images: reference.len(),
        ..Comparison::default()
    };
    for (name, rows, quality) in [("old", old, &mut report.old), ("new", new, &mut report.new)] {
        let mut predictions = index(name, rows)?;
        for (&id, &text) in &reference {
            let prediction = predictions
                .remove(id)
                .ok_or_else(|| format!("{name}: missing image ID {id:?}"))?;
            quality.record(text, prediction);
        }
        if let Some(id) = predictions.keys().next() {
            return Err(format!("{name}: unexpected image ID {id:?}"));
        }
    }
    Ok(report)
}

#[derive(Debug, PartialEq)]
pub struct LatencyStats {
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

/// Nearest-rank percentiles in the input unit. Requires a nonempty sample
/// of finite, nonnegative latencies.
pub fn latency_stats(samples: &[f64]) -> Option<LatencyStats> {
    if samples.is_empty() || samples.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let n = sorted.len();
    Some(LatencyStats {
        p50: sorted[n.div_ceil(2) - 1],
        // ceil(0.95 * n) = n - floor(n / 20), without floating-point rounding.
        p95: sorted[n - n / 20 - 1],
        max: sorted[n - 1],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cer_counts_scalar_values_and_all_edit_types() {
        assert_eq!(cer("天🦀", "天若"), Some(0.5));
        assert_eq!(cer("e\u{301}", "e"), Some(0.5));
        assert_eq!(cer("a", "a b"), Some(2.0));
        assert_eq!(cer("kitten", "sitting"), Some(3.0 / 6.0));
        assert_eq!(cer("天若", ""), Some(1.0));
        assert_eq!(cer("", "字"), None);
    }

    #[test]
    fn wer_ignores_whitespace_and_compares_whole_tokens() {
        assert_eq!(wer("天若　OCR", "天若\t OCR\n"), Some(0.0));
        assert_eq!(wer("天若 OCR", "天若 文字识别"), Some(0.5));
        assert_eq!(wer("  \n", ""), None);
    }

    #[test]
    fn comparison_pairs_images_and_reports_missing_lines_and_order() {
        let reference = [("one", "a"), ("two", "b\nc")];
        let old = [("two", "c\nb"), ("one", "")];
        let report = compare(&reference, &old, &reference).unwrap();
        assert_eq!(report.images, 2);
        assert_eq!(report.old.missing_lines, 1);
        assert_eq!(report.old.line_inversions, 1);
        assert_eq!(report.new.characters.rate(), Some(0.0));
        assert!(compare(&reference, &[], &reference).is_err());
    }

    #[test]
    fn mixed_rate_counts_han_characters_individually() {
        assert_eq!(
            mixed_token_error_rate("天若 OCR", "天如 OCR"),
            Some(1.0 / 3.0)
        );
        assert_eq!(wer("天若 OCR", "天如 OCR"), Some(0.5));
        assert_eq!(mixed_token_error_rate("", "字"), None);
        assert_eq!(mixed_token_error_rate("　\r\n", ""), None);
    }

    #[test]
    fn mixed_rate_splits_ascii_runs_at_whitespace_and_punctuation() {
        assert_eq!(
            mixed_token_error_rate("Hello\r\nworld", "Hello\nworld"),
            Some(0.0)
        );
        assert_eq!(
            mixed_token_error_rate("Hello world", "Hello Word"),
            Some(0.5)
        );
        assert_eq!(
            mixed_token_error_rate("OCRv6，1234", "OCRv6。1234"),
            Some(1.0 / 3.0)
        );
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        assert_eq!(latency_stats(&[1.0, 2.0, 3.0, 4.0]).unwrap().p50, 2.0);
        assert_eq!(latency_stats(&[1.0, 2.0, 3.0, 4.0]).unwrap().p95, 4.0);
        assert_eq!(latency_stats(&[3.0, 1.0, 2.0]).unwrap().p50, 2.0);
        assert_eq!(latency_stats(&[3.0, 1.0, 2.0]).unwrap().p95, 3.0);
        let samples: Vec<_> = (1..=20).rev().map(f64::from).collect();
        assert_eq!(
            latency_stats(&samples),
            Some(LatencyStats {
                p50: 10.0,
                p95: 19.0,
                max: 20.0,
            })
        );
        assert_eq!(latency_stats(&[0.0]).unwrap().p95, 0.0);
    }

    #[test]
    fn invalid_latencies_reject_the_sample() {
        assert_eq!(latency_stats(&[]), None);
        for value in [-1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(latency_stats(&[1.0, value]), None);
        }
    }
}
