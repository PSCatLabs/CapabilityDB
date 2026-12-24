//! Reads the comments and load lines of a PostScript file. Nothing is run.

use std::collections::HashSet;

use nosewise_import::text::Size;

/// A run of comment lines with no blank line between them.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub text: String,
    /// 1-based, inclusive.
    pub lines: (u32, u32),
}

#[derive(Debug, Default)]
pub struct Header {
    /// The `%%Title:` value.
    pub title: Option<String>,
    /// The `%%BoundingBox:` value.
    pub page: Option<String>,
    /// Files in the `@requires` tag and its line.
    pub requires: Option<(Vec<String>, u32)>,
    /// Prose before the first code.
    pub paragraphs: Vec<Paragraph>,
}

/// The text of a `% @tag` comment.
fn tag(line: &str) -> Option<&str> {
    let comment = line.strip_prefix('%')?.trim_start();
    comment.starts_with('@').then_some(comment)
}

pub fn header(source: &str) -> Header {
    let mut out = Header::default();
    let mut open: Option<Paragraph> = None;
    let mut reading = true;
    // How many paragraphs came before the last blank line.
    let mut before = 0;
    for (n, line) in (1..).zip(source.lines()) {
        let comment = line.strip_prefix('%');
        let tag = tag(line);
        // `@requires` counts wherever it is, the rest only at the top.
        if let Some(value) = tag.and_then(|t| t.strip_prefix("@requires:"))
            && out.requires.is_none()
        {
            out.requires = Some((run_calls(value), n));
        }
        if !reading {
            continue;
        }
        let dsc = line.strip_prefix("%%");
        if let Some(dsc) = dsc {
            if let Some(v) = dsc.strip_prefix("Title:").filter(|_| out.title.is_none()) {
                out.title = Some(v.trim().to_owned());
            }
            if let Some(v) = dsc.strip_prefix("BoundingBox:") {
                out.page = Some(v.trim().to_owned());
            }
        }
        let guard = line.starts_with('/') && line.contains(" where { pop }");
        reading = match comment {
            Some(c) => {
                !line.starts_with("%%SelfTest")
                    && tag.is_none_or(|t| t.starts_with("@requires"))
                    && !c.trim_start().starts_with("---")
            }
            None => line.trim().is_empty() || guard,
        };
        // A comment right above code or a tag is about that code.
        if !reading && (comment.is_none() || tag.is_some()) && before > 0 {
            out.paragraphs.truncate(before);
            open = None;
        }
        let prose = comment.filter(|c| {
            reading && dsc.is_none() && tag.is_none() && !c.starts_with('!') && !c.trim().is_empty()
        });
        match (prose, &mut open) {
            (Some(text), Some(p)) => {
                p.text.push('\n');
                p.text.push_str(undent(text));
                p.lines.1 = n;
            }
            (Some(text), None) => {
                open = Some(Paragraph {
                    text: undent(text).to_owned(),
                    lines: (n, n),
                });
            }
            (None, _) => out.paragraphs.extend(open.take()),
        }
        if line.trim().is_empty() {
            before = out.paragraphs.len();
        }
    }
    out.paragraphs.extend(open);
    out
}

/// One space after `%` is not indentation.
fn undent(comment: &str) -> &str {
    comment.strip_prefix(' ').unwrap_or(comment).trim_end()
}

/// Cuts paragraphs that are too long for one record into lines.
pub fn split_long(paragraphs: Vec<Paragraph>, title: Size) -> Vec<Paragraph> {
    let mut out = Vec::new();
    for p in paragraphs {
        if Size::of(&p.text).plus(title).fits() {
            out.push(p);
            continue;
        }
        for (n, line) in (p.lines.0..).zip(p.text.lines()) {
            out.push(Paragraph {
                text: line.to_owned(),
                lines: (n, n),
            });
        }
    }
    out
}

/// Where the comment of a line starts. A `%` in a string is not one.
fn comment_start(line: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if depth > 0 => escaped = true,
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '%' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// The part of a line before its comment.
pub fn code(line: &str) -> &str {
    &line[..comment_start(line).unwrap_or(line.len())]
}

/// Files in `(lib/x.ps) run`, in order.
pub fn run_calls(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in code.match_indices("(lib/") {
        let Some((file, rest)) = code[i + 1..].split_once(')') else {
            continue;
        };
        let after = rest.trim_start().strip_prefix("run");
        // In Markdown a backtick may follow.
        let is_run = after.is_some_and(|a| a.starts_with('`') || !a.starts_with(is_name_char));
        if is_run && file.ends_with(".ps") {
            out.push(file.to_owned());
        }
    }
    out
}

/// Strings in the code, as written.
pub fn strings(code: &str) -> impl Iterator<Item = &str> {
    code.split('(')
        .skip(1)
        .filter_map(|s| s.split_once(')').map(|(s, _)| s))
}

pub fn is_name_char(c: char) -> bool {
    !c.is_whitespace() && !"()<>[]{}/%".contains(c)
}

/// The names in a piece of code, and whether a `/` stands before each.
pub fn names(code: &str) -> impl Iterator<Item = (&str, bool)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + code[at..].find(is_name_char)?;
        let rest = &code[start..];
        let end = start + rest.find(|c| !is_name_char(c)).unwrap_or(rest.len());
        at = end;
        let before = &code[..start];
        let literal = before.ends_with('/') && !before.ends_with("//");
        Some((&code[start..end], literal))
    })
}

/// Lines that define a name, with the `% @` tags right above. `None` if it is
/// not clear which lines those are.
pub fn definition(lines: &[&str], name: &str) -> Option<(u32, u32)> {
    let defines = |line: &str| {
        let line = line.strip_prefix("Palettes ").unwrap_or(line);
        let rest = line.strip_prefix('/').and_then(|l| l.strip_prefix(name));
        rest.is_some_and(|r| !r.starts_with(is_name_char))
    };
    let tagged = |i: usize| i > 0 && tag(lines[i - 1]).is_some();
    let at_margin: Vec<usize> = (0..lines.len()).filter(|&i| defines(lines[i])).collect();
    let found = match (at_margin.iter().find(|&&i| tagged(i)), &at_margin[..]) {
        (Some(&i), _) | (None, &[i]) => i,
        (None, []) => {
            let mut inner = (0..lines.len()).filter(|&i| defines(lines[i].trim_start()));
            inner.next().filter(|_| inner.next().is_none())?
        }
        _ => return None,
    };
    let mut first = found;
    while tagged(first) {
        first -= 1;
    }
    Some((first as u32 + 1, found as u32 + 1))
}

/// A definition that the file's own comments describe.
#[derive(Debug, PartialEq)]
pub struct Described {
    pub name: String,
    /// What the comments say about it.
    pub notes: Vec<String>,
    /// 1-based line of the definition.
    pub line: u32,
}

/// Public names of a file that has no catalog entries: defined at the margin,
/// not `@internal`, and mentioned in the header comment.
pub fn described(source: &str, top: &Header) -> Vec<Described> {
    let lines: Vec<&str> = source.lines().collect();
    let at_margin = |line: &str| {
        let first = names(line).next().filter(|n| line.starts_with('/') && n.1);
        first.map(|(name, _)| name.to_owned())
    };
    let known: HashSet<String> = lines.iter().filter_map(|l| at_margin(l)).collect();
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut out: Vec<Described> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(name) = at_margin(line) else {
            continue;
        };
        let internal = i > 0 && tag(lines[i - 1]).is_some_and(|t| t.starts_with("@internal"));
        let is_guard = |l: &str| l.contains(" where { pop } { (");
        let guard = is_guard(line);
        if internal || guard || out.iter().any(|d| d.name == name) {
            continue;
        }
        let mentions = |text: &str| text.split(|c| !word(c)).any(|w| w == name);
        let mut notes = Vec::new();
        for p in &top.paragraphs {
            // A synopsis line, and the lines indented further below it.
            let mut below = None;
            // Whether the line before was part of a sentence.
            let mut in_prose = false;
            for text in p.text.lines() {
                let indent = text.len() - text.trim_start().len();
                // `a | b` puts several on one line, and more on the next.
                let is_list = text.trim_start().starts_with('|') || text.contains(" | ");
                let goes_on = below.is_some_and(|b| indent > b) && !is_list;
                let has_name = text.split(|c| !word(c)).any(|w| known.contains(w));
                let after_prose = in_prose;
                in_prose = !text.ends_with(':') && (in_prose || !has_name);
                if is_guard(text) {
                    continue;
                }
                if indent > 1 && mentions(text) && !goes_on && !after_prose {
                    below = Some(indent);
                    let mut parts = text.split('|').map(str::trim);
                    let own = parts.find(|p| is_list && mentions(p));
                    notes.push(own.unwrap_or(text.trim()).to_owned());
                } else if goes_on {
                    notes.push(text.trim().to_owned());
                } else {
                    below = None;
                }
            }
        }
        if notes.is_empty() {
            let prose = top.paragraphs.iter().find(|p| mentions(&p.text));
            let Some(p) = prose else { continue };
            notes.push(p.text.clone());
        }
        // The comment above, if it is about this name and not the header.
        let header_end = top.paragraphs.last().map_or(0, |p| p.lines.1 as usize);
        let mut above = Vec::new();
        for line in lines[header_end.min(i)..i]
            .iter()
            .rev()
            .skip_while(|l| l.trim().is_empty())
        {
            match line.strip_prefix('%').filter(|c| !c.starts_with('%')) {
                Some(c) if !c.trim_start().starts_with("---") => above.push(undent(c)),
                _ => break,
            }
        }
        above.reverse();
        let above = above.join("\n");
        if mentions(&above) {
            notes.push(above);
        }
        if let Some(at) = comment_start(line) {
            let comment = undent(&line[at + 1..]).trim();
            if !notes
                .iter()
                .any(|n| n.contains(comment.trim_end_matches(" -")))
            {
                notes.push(comment.to_owned());
            }
        }
        // Of two notes that say the same, the longer one stays.
        let mut kept: Vec<String> = Vec::new();
        for (n, note) in notes.iter().enumerate() {
            let is_part = |other: &String| other.contains(note.as_str());
            if !kept.iter().any(is_part) && !notes[n + 1..].iter().any(is_part) {
                kept.push(note.clone());
            }
        }
        out.push(Described {
            name,
            notes: kept,
            line: i as u32 + 1,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_stop_at_code_and_skip_tags() {
        let h = header(
            "%!PS\n%%Title: x.ps — a thing\n% @requires: (lib/a.ps) run (lib/b.ps) run\n\
             /q where { pop } { stop } ifelse\n%\n% First\n%   indented\n%\n% Second\n\n\
             % --- part ---\n% Not this\n/x 1 def\n",
        );
        assert_eq!(h.title.as_deref(), Some("x.ps — a thing"));
        assert_eq!(
            h.requires.unwrap(),
            (vec!["lib/a.ps".into(), "lib/b.ps".into()], 3)
        );
        let texts: Vec<_> = h
            .paragraphs
            .iter()
            .map(|p| (p.text.as_str(), p.lines))
            .collect();
        assert_eq!(texts, [("First\n  indented", (6, 7)), ("Second", (9, 9))]);
    }

    #[test]
    fn only_code_loads_a_library() {
        assert_eq!(code("(50% off) show % (lib/x.ps) run"), "(50% off) show ");
        assert_eq!(code(r"(\(%) x % y"), r"(\(%) x ");
        assert_eq!(
            run_calls("(lib/a.ps) run (lib/b.ps)run"),
            ["lib/a.ps", "lib/b.ps"]
        );
        assert!(run_calls("(lib/a.ps) runner (lib/b.ps) show (lib/c").is_empty());
        let found: Vec<_> = names("/a-b { 1 //c exec} def").collect();
        assert_eq!(
            found,
            [
                ("a-b", true),
                ("1", false),
                ("c", false),
                ("exec", false),
                ("def", false)
            ]
        );
    }

    #[test]
    fn definitions_include_their_tags() {
        let lines = [
            "/a 1 def",
            "% prose",
            "% @kind: Dial",
            "% @summary: x",
            "/b { } def",
            "Palettes /c [] put",
            "  /d [",
            "/e 1 def",
            "/e 2 def",
            "/a-b 3 def",
        ];
        assert_eq!(definition(&lines, "a"), Some((1, 1)));
        assert_eq!(definition(&lines, "b"), Some((3, 5)));
        assert_eq!(definition(&lines, "c"), Some((6, 6)));
        assert_eq!(definition(&lines, "d"), Some((7, 7)));
        assert_eq!(definition(&lines, "e"), None);
        assert_eq!(definition(&lines, "zz"), None);
    }

    #[test]
    fn names_without_a_catalog_come_from_the_comments() {
        let source = "% Draws bars.\n%\n%   bar   [v] gap bars\n%           with a gap\n%   other\n\n\
                      /scratch 1 def\n% [v] gap bars -   Negative values go down.\n\n\
                      /bars {  % [v] gap bars -\n} def\n% @internal\n/other 1 def\n";
        let found = described(source, &header(source));
        assert_eq!(
            found,
            [Described {
                name: "bars".into(),
                notes: vec![
                    "bar   [v] gap bars".into(),
                    "with a gap".into(),
                    "[v] gap bars -   Negative values go down.".into(),
                ],
                line: 10,
            }]
        );
    }

    #[test]
    fn a_line_that_lists_several_names_gives_each_its_part() {
        let source = "% What's inside:\n%   marks  x y dot | n {proc}\n%          | len dash\n\n\
                      /dot 1 def\n/dash 1 def\n";
        let found = described(source, &header(source));
        let notes: Vec<_> = found
            .iter()
            .map(|d| (&*d.name, d.notes.join("/")))
            .collect();
        assert_eq!(
            notes,
            [
                ("dot", "marks  x y dot".into()),
                ("dash", "len dash".into())
            ]
        );
    }
}
