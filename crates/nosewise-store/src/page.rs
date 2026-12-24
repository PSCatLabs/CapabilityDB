//! Cutting a file into pages of whole lines.

pub struct Page {
    pub lines: (u32, u32),
    pub total_lines: u32,
    pub text: String,
    pub next_line: Option<u32>,
    pub line_cut: bool,
}

/// Lines `first..=last` of `text`, up to `max_chars` characters. Line ends are
/// kept, so pages read one after another join to the original text. The first
/// line is always returned, cut if it is too long, so a reader never loops.
/// `None` if the file has no line `first`.
pub fn page(text: &str, range: Option<(u32, u32)>, max_chars: usize) -> Option<Page> {
    // An empty file is one empty line.
    let total_lines = (text.split_inclusive('\n').count() as u32).max(1);
    let (first, last) = range.unwrap_or((1, total_lines));
    let last = last.min(total_lines);
    if first == 0 || first > last {
        return None;
    }
    let mut out = Page {
        lines: (first, first),
        total_lines,
        text: String::new(),
        next_line: None,
        line_cut: false,
    };
    let mut room = max_chars;
    let lines = text.split_inclusive('\n').skip(first as usize - 1);
    for (number, line) in (first..=last).zip(lines) {
        let length = line.chars().count();
        if length <= room {
            out.text.push_str(line);
            room -= length;
        } else if number == first {
            out.text.extend(line.chars().take(max_chars));
            out.line_cut = true;
            room = 0;
        } else {
            out.next_line = Some(number);
            break;
        }
        out.lines.1 = number;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(text: &str, max_chars: usize) -> (String, bool) {
        let (mut all, mut cut, mut next) = (String::new(), false, Some(1));
        let mut last = 0;
        while let Some(first) = next {
            assert!(first > last, "no progress at line {first}");
            last = first;
            let p = page(text, Some((first, u32::MAX)), max_chars).unwrap();
            assert!(p.text.chars().count() <= max_chars);
            all.push_str(&p.text);
            cut |= p.line_cut;
            next = p.next_line;
        }
        (all, cut)
    }

    #[test]
    fn pages_join_to_the_file() {
        for text in [
            "",
            "\n",
            "a",
            "a\nb",
            "a\r\nb\r\n",
            "\n\nx\n",
            "é\n日本\n🙂🙂\n",
        ] {
            for max in 3..8 {
                assert_eq!(
                    read_all(text, max),
                    (text.to_owned(), false),
                    "{text:?} {max}"
                );
            }
        }
    }

    #[test]
    fn a_line_longer_than_the_page_is_cut_and_passed() {
        let p = page("日本語日本語\nend\n", None, 2).unwrap();
        assert_eq!((p.text.as_str(), p.line_cut), ("日本", true));
        assert_eq!((p.lines, p.next_line), ((1, 1), Some(2)));
        assert_eq!(
            read_all("日本語日本語\nend\n", 4),
            ("日本語日end\n".into(), true)
        );
    }

    #[test]
    fn ranges_are_clamped_or_refused() {
        let p = page("a\nb\nc\n", Some((2, 2)), 100).unwrap();
        assert_eq!((p.text.as_str(), p.next_line), ("b\n", None));
        assert_eq!(page("a\nb\n", Some((2, 9)), 100).unwrap().lines, (2, 2));
        assert!(page("a\nb\n", Some((3, 4)), 100).is_none());
        assert_eq!(page("", None, 100).unwrap().lines, (1, 1));
    }
}
