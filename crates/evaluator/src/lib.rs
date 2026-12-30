//! OCR error rates are edit distances divided by the reference length.
//! An empty reference has no defined rate. Insertions can push rates above 1.

/// Character error rate over Unicode scalar values, including whitespace.
pub fn cer(reference: &str, hypothesis: &str) -> Option<f64> {
    error_rate(reference.chars(), hypothesis.chars())
}

/// Word error rate over tokens separated by Unicode whitespace.
pub fn wer(reference: &str, hypothesis: &str) -> Option<f64> {
    error_rate(reference.split_whitespace(), hypothesis.split_whitespace())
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
    fn percentiles_use_nearest_rank() {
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
