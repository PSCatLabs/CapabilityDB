//! YAML frontmatter, read as plain data.

use saphyr_parser::{Event, Parser};
use serde_json::{Map, Value};

const MAX_BYTES: usize = 64 * 1024;
const MAX_DEPTH: usize = 16;

pub struct Frontmatter {
    /// The fields, or why they could not be read. Empty if there are none.
    pub fields: Result<Map<String, Value>, String>,
    /// Byte offset where the body starts.
    pub body: usize,
}

impl Frontmatter {
    pub fn text(&self, key: &str) -> Option<String> {
        let value = self.fields.as_ref().ok()?.get(key)?.as_str()?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    }
}

/// Splits `---` fenced frontmatter from the top of a file.
pub fn read(source: &str) -> Frontmatter {
    let none = |body| Frontmatter {
        fields: Ok(Map::new()),
        body,
    };
    let bom = if source.starts_with('\u{feff}') { 3 } else { 0 };
    let mut lines = source[bom..].split_inclusive('\n');
    let Some(first) = lines.next().filter(|l| l.trim_end() == "---") else {
        return none(bom);
    };
    let start = bom + first.len();
    let mut end = start;
    for line in lines {
        if matches!(line.trim_end(), "---" | "...") {
            let yaml = &source[start..end];
            return Frontmatter {
                fields: parse(yaml),
                body: end + line.len(),
            };
        }
        end += line.len();
    }
    // Never closed, so it was a thematic break.
    none(bom)
}

/// Scalars stay strings, so `1.10` is not turned into a number. Aliases are
/// refused because they can expand without bound.
fn parse(yaml: &str) -> Result<Map<String, Value>, String> {
    if yaml.len() > MAX_BYTES {
        return Err(format!("longer than {MAX_BYTES} bytes"));
    }
    enum Open {
        Map(Map<String, Value>, Option<String>),
        List(Vec<Value>),
    }
    let mut stack: Vec<Open> = Vec::new();
    for event in Parser::new_from_str(yaml) {
        let (event, _) = event.map_err(|e| e.to_string())?;
        let value = match event {
            Event::Scalar(text, ..) => Value::String(text.into_owned()),
            Event::Alias(_) => return Err("aliases are not supported".into()),
            Event::MappingStart(..) | Event::SequenceStart(..) if stack.len() == MAX_DEPTH => {
                return Err("nested too deeply".into());
            }
            Event::MappingStart(..) => {
                stack.push(Open::Map(Map::new(), None));
                continue;
            }
            Event::SequenceStart(..) => {
                stack.push(Open::List(Vec::new()));
                continue;
            }
            Event::MappingEnd | Event::SequenceEnd => match stack.pop() {
                Some(Open::Map(map, _)) => Value::Object(map),
                Some(Open::List(list)) => Value::Array(list),
                None => return Err("unbalanced".into()),
            },
            _ => continue,
        };
        match stack.last_mut() {
            None => {
                return match value {
                    Value::Object(map) => Ok(map),
                    Value::String(s) if s.is_empty() => Ok(Map::new()),
                    _ => Err("not a set of fields".into()),
                };
            }
            Some(Open::List(list)) => list.push(value),
            Some(Open::Map(map, key)) => match key.take() {
                Some(k) if map.contains_key(&k) => return Err(format!("{k:?} is given twice")),
                Some(k) => {
                    map.insert(k, value);
                }
                None => match value {
                    Value::String(k) => *key = Some(k),
                    _ => return Err("a field name is not text".into()),
                },
            },
        }
    }
    Ok(Map::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(source: &str) -> Result<Map<String, Value>, String> {
        read(source).fields
    }

    #[test]
    fn scalars_stay_text_and_the_body_follows() {
        let source = "---\nname: x\nmetadata:\n  version: 1.10\ntags: [a, b]\n---\n# Body\n";
        let f = read(source);
        assert_eq!(&source[f.body..], "# Body\n");
        let map = f.fields.unwrap();
        assert_eq!(map["metadata"]["version"], "1.10");
        assert_eq!(map["tags"][1], "b");
    }

    #[test]
    fn a_leading_rule_is_not_frontmatter() {
        let f = read("---\n\nhello\n");
        assert_eq!((f.body, f.fields.unwrap().len()), (0, 0));
        assert_eq!(read("hello\n---\n").body, 0);
    }

    #[test]
    fn hostile_yaml_is_an_error_not_a_crash() {
        assert!(fields("---\ndescription: Use when: this\n---\n").is_err());
        assert!(fields("---\na: &x [1, 2]\nb: *x\n---\n").is_err());
        assert!(fields("---\na: 1\na: 2\n---\n").is_err());
        assert!(fields("---\njust text\n---\n").is_err());
        assert!(fields(&format!("---\na: {}\n---\n", "[".repeat(5000))).is_err());
        assert!(fields(&format!("---\na: {}\n---\n", "x".repeat(MAX_BYTES))).is_err());
        assert!(fields("---\n---\n").unwrap().is_empty());
    }
}
