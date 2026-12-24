//! Splits Markdown into sections that fit an embedding model.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::text::{MAX_TOKENS, Size, clip, cut_long, slug};

/// Sections with fewer words than this are joined to a neighbour.
const TINY: usize = 40;
/// Joined small sections stop growing here.
const JOINED: usize = 120;
/// Longest record title, in characters.
const MAX_TITLE: usize = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Headings from the top of the file down to this section.
    pub path: Vec<String>,
    /// Identifiers in the section's own heading.
    pub names: Vec<String>,
    /// The source without comments, tags, rules and link targets.
    pub text: String,
    /// 1-based and inclusive, counting from the top of the file.
    pub lines: (u32, u32),
    /// 1-based. A long section has several parts.
    pub part: usize,
}

impl Section {
    /// Heading path under a prefix, which is left out if it says the same.
    pub fn title(&self, prefix: &str) -> String {
        title(&self.path, prefix)
    }

    /// Id fragment, not unique.
    pub fn anchor(&self) -> String {
        let base = match self.path.last() {
            Some(heading) => slug(heading, 60),
            None => "intro".into(),
        };
        match self.part {
            1 => base,
            n => format!("{base}/{n}"),
        }
    }
}

fn title(path: &[String], prefix: &str) -> String {
    let mut parts: Vec<&str> = path.iter().map(String::as_str).collect();
    if !parts.first().is_some_and(|p| mentions(p, prefix)) {
        parts.insert(0, prefix);
    }
    clip(&parts.join(" > "), MAX_TITLE)
}

fn mentions(heading: &str, prefix: &str) -> bool {
    heading.to_lowercase().contains(&prefix.to_lowercase())
}

#[derive(Debug, Default)]
pub struct Document {
    /// Text of the first level 1 heading.
    pub title: Option<String>,
    /// The first paragraph if it introduces the file, else the headings.
    pub summary: Option<String>,
    pub sections: Vec<Section>,
}

/// One top-level block. `items` are the entries of a list.
#[derive(Debug)]
struct Block {
    range: Range<usize>,
    items: Vec<Range<usize>>,
    heading: Option<Heading>,
}

#[derive(Debug, Default)]
struct Heading {
    level: usize,
    text: String,
    names: Vec<String>,
}

/// A section before it is cut to size.
#[derive(Debug, Default)]
struct Draft {
    path: Vec<String>,
    names: Vec<String>,
    /// Where the heading starts.
    start: usize,
    atoms: Vec<(Range<usize>, Size)>,
    size: Size,
    /// How many sibling sections were joined into this one.
    joined: usize,
}

/// `body` is where the frontmatter ends. `prefix` is what record titles start
/// with, so that its length is counted.
pub fn parse(source: &str, body: usize, prefix: &str) -> Document {
    let mut out = Document::default();
    let (blocks, cuts) = blocks(source, body, &mut out);
    let text = Text { source, cuts };

    let mut drafts: Vec<Draft> = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut current = Draft {
        start: body,
        ..Default::default()
    };
    for block in &blocks {
        if let Some(heading) = &block.heading {
            stack.retain(|(level, _)| *level < heading.level);
            if !heading.text.is_empty() {
                stack.push((heading.level, heading.text.clone()));
            }
            let next = Draft {
                path: stack.iter().map(|(_, t)| t.clone()).collect(),
                names: heading.names.clone(),
                start: block.range.start,
                ..Default::default()
            };
            let done = std::mem::replace(&mut current, next);
            join_or_push(&mut drafts, done, &text);
        } else {
            let title_size = Size::of(&title(&current.path, prefix));
            for range in text.atoms(block, title_size) {
                let size = text.size(&range);
                current.size = current.size.plus(size);
                current.atoms.push((range, size));
            }
        }
    }
    join_or_push(&mut drafts, current, &text);

    let lines = LineIndex::new(source);
    for mut draft in drafts {
        let mut seen = std::collections::HashSet::new();
        draft.names.retain(|n| seen.insert(n.clone()));
        let title_size = Size::of(&title(&draft.path, prefix));
        for (i, atoms) in fill(&draft.atoms, title_size).into_iter().enumerate() {
            let range = atoms[0].0.start..atoms[atoms.len() - 1].0.end;
            let start = if i == 0 { draft.start } else { range.start };
            let end = range.start + source[range.clone()].trim_end().len();
            out.sections.push(Section {
                path: draft.path.clone(),
                names: draft.names.clone(),
                text: text.clean(&range),
                lines: (lines.of(start), lines.of(end.saturating_sub(1).max(start))),
                part: i + 1,
            });
        }
    }
    out
}

/// Adds a section, or folds it into the one before if it is tiny and either
/// belongs under it or is a tiny sibling.
fn join_or_push(drafts: &mut Vec<Draft>, new: Draft, text: &Text) {
    if new.size.words == 0 {
        return;
    }
    if let Some(last) = drafts.last_mut()
        && !last.path.is_empty()
        && new.size.words < TINY
    {
        // The heading line stays with its text.
        let range = new.start..new.atoms[new.atoms.len() - 1].0.end;
        let size = text.size(&range);
        let sum = last.size.plus(size);
        let below = last.joined == 0
            && new.path.len() > last.path.len()
            && new.path.starts_with(&last.path);
        let sibling = new.path.len() == last.path.len()
            && new.path[..new.path.len() - 1] == last.path[..last.path.len() - 1]
            && (last.size.words < TINY || last.joined > 0)
            // Room for a title that grows with each join.
            && sum.words <= JOINED
            && sum.tokens <= MAX_TOKENS / 2;
        if below || sibling {
            if sibling {
                let name = last.path.last_mut().expect("path is not empty");
                name.push_str("; ");
                name.push_str(&new.path[new.path.len() - 1]);
                last.joined += 1;
            }
            last.names.extend(new.names);
            last.atoms.push((range, size));
            last.size = sum;
            return;
        }
    }
    drafts.push(new);
}

type Atom = (Range<usize>, Size);

/// Groups pieces into parts that fit, avoiding a very small last part.
fn fill(atoms: &[Atom], title: Size) -> Vec<Vec<Atom>> {
    let mut parts: Vec<(Vec<Atom>, Size)> = Vec::new();
    for atom in atoms {
        match parts.last_mut() {
            Some((part, size)) if size.plus(atom.1).plus(title).fits() => {
                part.push(atom.clone());
                *size = size.plus(atom.1);
            }
            _ => parts.push((vec![atom.clone()], atom.1)),
        }
    }
    parts.retain(|(_, size)| size.words > 0);
    if let [.., (before, before_size), (last, last_size)] = &mut parts[..] {
        while last_size.words < TINY && before.len() > 1 {
            let (range, size) = before[before.len() - 1].clone();
            if before_size.words < last_size.words + 2 * size.words
                || !last_size.plus(size).plus(title).fits()
            {
                break;
            }
            before.pop();
            before_size.words -= size.words;
            before_size.tokens -= size.tokens;
            last.insert(0, (range, size));
            *last_size = last_size.plus(size);
        }
    }
    parts.into_iter().map(|(part, _)| part).collect()
}

/// Reads top-level blocks, and the ranges that carry no meaning for a reader.
fn blocks(source: &str, body: usize, out: &mut Document) -> (Vec<Block>, Vec<Range<usize>>) {
    let mut cuts: Vec<Range<usize>> = Vec::new();
    let options = Options::ENABLE_TABLES | Options::ENABLE_HEADING_ATTRIBUTES;
    let parser = Parser::new_ext(&source[body..], options);
    for (_, definition) in parser.reference_definitions().iter() {
        cuts.push(definition.span.clone());
    }
    let mut blocks: Vec<Block> = Vec::new();
    let mut depth = 0;
    let mut outline: Vec<(usize, String)> = Vec::new();
    let mut heading: Option<Heading> = None;
    let mut paragraph: Option<String> = None;
    // Links and images still open: their range and that of their children.
    let mut links: Vec<(Range<usize>, Option<Range<usize>>)> = Vec::new();
    for (event, range) in parser.into_offset_iter() {
        if let Some((_, inner)) = links.last_mut()
            && !matches!(event, Event::End(TagEnd::Link | TagEnd::Image))
        {
            let inner = inner.get_or_insert(range.clone());
            inner.start = inner.start.min(range.start);
            inner.end = inner.end.max(range.end);
        }
        match &event {
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => {
                links.push((range.clone(), Some(range.clone())));
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => {
                links.push((range.clone(), None));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((outer, inner)) = links.pop() {
                    let inner = inner.unwrap_or(outer.end..outer.end);
                    cuts.push(outer.start..inner.start);
                    cuts.push(inner.end..outer.end);
                }
            }
            Event::InlineHtml(_) | Event::Rule => cuts.push(range.clone()),
            Event::Start(Tag::HtmlBlock) => {
                cuts.extend(
                    tags(&source[body..][range.clone()])
                        .into_iter()
                        .map(|t| t.start + range.start..t.end + range.start),
                );
            }
            _ => {}
        }
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    blocks.push(Block {
                        range: range.start + body..range.end + body,
                        items: Vec::new(),
                        heading: None,
                    });
                    match tag {
                        Tag::Heading { level, .. } => {
                            heading = Some(Heading {
                                level: level as usize,
                                ..Default::default()
                            });
                        }
                        Tag::Paragraph if out.summary.is_none() && outline.len() < 2 => {
                            paragraph = Some(String::new());
                        }
                        _ => {}
                    }
                } else if depth == 1
                    && matches!(tag, Tag::Item)
                    && let Some(block) = blocks.last_mut()
                {
                    block.items.push(range.start + body..range.end + body);
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    if let Some(mut h) = heading.take() {
                        h.text = h.text.split_whitespace().collect::<Vec<_>>().join(" ");
                        h.names.extend(rule_code(&h.text));
                        outline.push((h.level, h.text.clone()));
                        if h.level == 1 && out.title.is_none() && !h.text.is_empty() {
                            out.title = Some(h.text.clone());
                        }
                        if let Some(block) = blocks.last_mut() {
                            block.heading = Some(h);
                        }
                    }
                    out.summary = out
                        .summary
                        .take()
                        .or(paragraph.take().filter(|p| !p.trim().is_empty()));
                }
            }
            Event::Text(t) => {
                for buffer in [heading.as_mut().map(|h| &mut h.text), paragraph.as_mut()] {
                    buffer.into_iter().for_each(|b| b.push_str(&t));
                }
            }
            Event::Code(t) => {
                if let Some(h) = &mut heading {
                    h.names.extend(identifier(&t));
                    h.text.push_str(&t);
                }
                if let Some(p) = &mut paragraph {
                    p.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                for buffer in [heading.as_mut().map(|h| &mut h.text), paragraph.as_mut()] {
                    buffer.into_iter().for_each(|b| b.push(' '));
                }
            }
            _ => {}
        }
    }
    if out.summary.is_none() {
        // The highest level that has more than one heading.
        let level = (1..=6).find(|l| outline.iter().filter(|(level, _)| level == l).count() > 1);
        let headings = outline.iter().filter(|(l, _)| Some(*l) == level);
        let list: Vec<&str> = headings.map(|(_, t)| t.as_str()).collect();
        out.summary = (!list.is_empty()).then(|| list.join("; "));
    }
    let mut cuts: Vec<_> = cuts
        .into_iter()
        .filter(|c| !c.is_empty())
        .map(|c| c.start + body..c.end + body)
        .collect();
    cuts.sort_by_key(|c| (c.start, c.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for cut in cuts {
        match merged.last_mut() {
            Some(last) if cut.start <= last.end => last.end = last.end.max(cut.end),
            _ => merged.push(cut),
        }
    }
    (blocks, merged)
}

/// Comments and tags in an HTML block.
fn tags(html: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = html[at..].find('<').map(|i| i + at) {
        let close = if html[open..].starts_with("<!--") {
            "-->"
        } else {
            ">"
        };
        let end = match html[open..].find(close) {
            Some(i) => open + i + close.len(),
            None => html.len(),
        };
        out.push(open..end);
        at = end;
    }
    out
}

/// A code span that names one thing: `as_`, `lib/x.ps` or `main()`.
fn identifier(code: &str) -> Option<String> {
    let name = code.trim().trim_end_matches("()").trim_end_matches('!');
    let ok = name.len() > 1
        && name.len() <= 100
        && name.chars().any(char::is_alphabetic)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_-./:$@#".contains(c));
    ok.then(|| name.to_owned())
}

/// A rule number that ends a heading, such as `(C-CASE)`.
fn rule_code(heading: &str) -> Option<String> {
    let (_, code) = heading.strip_suffix(')')?.rsplit_once('(')?;
    let ok = code.contains('-')
        && code.starts_with(|c: char| c.is_ascii_uppercase())
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
    ok.then(|| code.to_owned())
}

struct Text<'a> {
    source: &'a str,
    /// Sorted and separate.
    cuts: Vec<Range<usize>>,
}

impl Text<'_> {
    /// The source in a range with the cuts taken out.
    fn clean(&self, range: &Range<usize>) -> String {
        let mut raw = String::new();
        let mut at = range.start;
        let first = self.cuts.partition_point(|c| c.end <= range.start);
        for cut in self.cuts[first..]
            .iter()
            .take_while(|c| c.start < range.end)
        {
            if cut.start > at {
                raw.push_str(&self.source[at..cut.start]);
            }
            // `a<br>b` must not become `ab`.
            let word = |c: char| c.is_alphanumeric();
            if self.source[cut.clone()].starts_with('<')
                && raw.ends_with(word)
                && self.source[cut.end..].starts_with(word)
            {
                raw.push(' ');
            }
            at = at.max(cut.end);
        }
        if at < range.end {
            raw.push_str(&self.source[at..range.end]);
        }
        let mut out = String::new();
        let mut blank = 0;
        for line in raw.lines().map(str::trim_end) {
            if line.trim().is_empty() {
                blank += 1;
                continue;
            }
            if !out.is_empty() {
                out.push_str(if blank > 0 { "\n\n" } else { "\n" });
            }
            blank = 0;
            out.push_str(line);
        }
        out
    }

    fn size(&self, range: &Range<usize>) -> Size {
        Size::of(&self.clean(range))
    }

    /// Cuts a block into pieces that fit: whole if possible, else by list
    /// entry, else by line, else by sentence.
    fn atoms(&self, block: &Block, title: Size) -> Vec<Range<usize>> {
        let fits = |r: &Range<usize>| title.plus(self.size(r)).fits();
        if fits(&block.range) {
            return vec![block.range.clone()];
        }
        let mut out = Vec::new();
        let whole = std::slice::from_ref(&block.range);
        let items = if block.items.is_empty() {
            whole
        } else {
            &block.items
        };
        for item in items {
            if block.items.len() > 1 && fits(item) {
                out.push(item.clone());
                continue;
            }
            let mut at = item.start;
            for line in self.source[item.clone()].split_inclusive('\n') {
                let range = at..at + line.len();
                at = range.end;
                if fits(&range) {
                    out.push(range);
                } else {
                    out.extend(
                        cut_long(line, title)
                            .into_iter()
                            .map(|r| r.start + range.start..r.end + range.start),
                    );
                }
            }
        }
        out
    }
}

struct LineIndex(Vec<usize>);

impl LineIndex {
    fn new(source: &str) -> Self {
        LineIndex(source.match_indices('\n').map(|(i, _)| i).collect())
    }

    fn of(&self, offset: usize) -> u32 {
        self.0.partition_point(|&newline| newline < offset) as u32 + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections(source: &str) -> Vec<Section> {
        parse(source, 0, "Doc").sections
    }

    fn words(n: usize) -> String {
        (0..n).map(|i| format!("word{i} ")).collect::<String>() + "\n"
    }

    #[test]
    fn headings_in_fences_are_not_headings() {
        let long = words(60);
        let s = sections(&format!(
            "# Real\n\n{long}\n```sh\n# not a heading\n## nor this\n```\n\nTitle\n-----\n\n{long}"
        ));
        assert_eq!(s.len(), 2);
        assert!(s[0].text.contains("# not a heading"));
        assert_eq!(s[1].path, ["Real", "Title"]);
        assert_eq!(s[1].title("Doc"), "Doc > Real > Title");
        assert_eq!(s[1].title("real"), "Real > Title");
        assert_eq!((s[0].lines, s[1].lines), ((1, 8), (10, 13)));
    }

    #[test]
    fn long_sections_split_at_paragraphs() {
        let paragraph = words(100);
        let source = format!("# A\n\n{}", format!("{paragraph}\n").repeat(8));
        let s = sections(&source);
        assert!(s.len() > 1);
        let lines: Vec<&str> = source.lines().collect();
        for part in &s {
            assert!(Size::of(&format!("Doc A {}", part.text)).fits());
            assert!(part.text.starts_with("word0 ") && part.text.ends_with(" word99"));
            assert!(!lines[part.lines.1 as usize - 1].is_empty());
        }
        assert_eq!((s[0].anchor(), s[1].anchor()), ("a".into(), "a/2".into()));
    }

    #[test]
    fn huge_blocks_are_cut_but_nothing_is_lost() {
        let code = format!("```\n{}```\n", "/x { 1 2 add } def % code\n".repeat(200));
        let list = "- an entry with a few words in it\n".repeat(200);
        let line = "No end to this one, ".repeat(900);
        for source in [code, list, line] {
            let s = sections(&source);
            assert!(s.len() > 2);
            assert!(s.iter().all(|p| Size::of(&p.text).fits()));
            let squash = |t: &str| t.split_whitespace().collect::<String>();
            let all: String = s.iter().map(|p| squash(&p.text)).collect();
            assert_eq!(all, squash(&source));
        }
    }

    #[test]
    fn tiny_sections_join_a_parent_or_a_tiny_sibling() {
        let long = words(60);
        let s = sections(&format!(
            "# T\n## A\n{long}### Example\nshort one\n## B\ntiny b\n## C\ntiny c\n## D\n{long}"
        ));
        let titles: Vec<_> = s.iter().map(|x| x.title("T")).collect();
        assert_eq!(titles, ["T > A", "T > B; C", "T > D"]);
        assert!(s[0].text.contains("### Example\nshort one"));
        assert_eq!(s[1].lines, (6, 9));
    }

    #[test]
    fn noise_is_removed_and_words_stay_apart() {
        let s = sections(
            "<!-- note -->\n<a id=\"x\"></a>\n# T\nSee [the *guide*](http://e.org/a_b) and [ref].\n\
             ![logo](l.png) a<br>b <https://e.org>\n\n---\n\n[ref]: http://e.org/long\n",
        );
        assert_eq!(
            s[0].text,
            "See the *guide* and ref.\nlogo a b <https://e.org>"
        );
    }

    #[test]
    fn names_are_identifiers_only() {
        let s = sections("## Use `as_`, `run it` and `main()` (C-CONV)\ntext\n## Plain (UTF8)\nx");
        assert_eq!(s[0].names, ["as_", "main", "C-CONV"]);
    }

    #[test]
    fn title_and_summary_come_from_the_text() {
        let d = parse("Intro **bold** `code`\nnext.\n\n# Name `x`\n\nMore.", 0, "");
        assert_eq!(d.title.as_deref(), Some("Name x"));
        assert_eq!(d.summary.as_deref(), Some("Intro bold code next."));
        let d = parse("# T\n## A\nfirst\n## B\nsecond", 0, "");
        assert_eq!(d.summary.as_deref(), Some("A; B"));
        assert!(parse("", 0, "").sections.is_empty());
        assert!(parse("# Only a heading\n", 0, "").sections.is_empty());
    }
}
