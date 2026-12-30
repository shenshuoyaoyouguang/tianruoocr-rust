pub(crate) fn merge_lines(text: &str) -> String {
    let mut lines = text.split('\n').map(|line| line.trim_end_matches('\r'));
    let mut previous = lines.next().unwrap_or_default();
    let mut merged = String::with_capacity(text.len());
    merged.push_str(previous);

    for line in lines {
        if previous.trim().is_empty()
            || line.trim().is_empty()
            || previous.trim_end().ends_with(['.', '。'])
        {
            merged.push('\n');
        } else if line.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let is_letter = |c: char| c.is_ascii_alphabetic();
            if previous
                .strip_suffix('-')
                .is_some_and(|s| s.ends_with(is_letter))
            {
                merged.pop();
            } else if previous.ends_with(is_letter) || previous.ends_with(',') {
                merged.push(' ');
            }
        }
        merged.push_str(line);
        previous = line;
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::merge_lines;

    #[test]
    fn merges_soft_breaks_and_keeps_paragraphs() {
        for (input, expected) in [
            ("", ""),
            ("天\n若", "天若"),
            ("hello\nworld", "hello world"),
            ("inter-\nface", "interface"),
            ("-\nitem", "-item"),
            ("甲-\n乙", "甲-乙"),
            ("句末。\n下一句", "句末。\n下一句"),
            ("Done.\nNext", "Done.\nNext"),
            ("天\n若\n\n\nhello\nworld", "天若\n\n\nhello world"),
            ("\nfirst\n\nlast\n", "\nfirst\n\nlast\n"),
        ] {
            assert_eq!(merge_lines(input), expected);
            assert_eq!(merge_lines(&input.replace('\n', "\r\n")), expected);
        }
    }
}
