use saphyr_parser::{Event, Parser};

use crate::error::Unreadable;
use crate::value::{Map, Oddity, Tree, Value};

const MAX_DEPTH: usize = 100;

enum Frame {
    Map {
        map: Map,
        key: Option<(String, u32)>,
    },
    List(Vec<Value>),
}

/// Reads YAML from the events of the parser. Nothing is expanded: an anchor,
/// an alias, a tag or a second document is noted, because a package manager
/// reads them and this program would not.
pub(crate) fn parse(text: &str) -> Result<Tree, Unreadable> {
    let mut oddities = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Value> = None;
    let mut documents = 0_u32;
    let mut events = 0_usize;
    for item in Parser::new_from_str(text) {
        let (event, span) = item.map_err(|error| {
            Unreadable::broken(
                "not valid YAML",
                u32::try_from(error.marker().line()).unwrap_or(0),
            )
        })?;
        let line = u32::try_from(span.start.line()).unwrap_or(0);
        events += 1;
        if events > crate::json::MAX_VALUES {
            return Err(Unreadable::limit("more than 4 million values"));
        }
        let finished = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                if documents > 1 {
                    oddities.push(Oddity {
                        what: "a second YAML document".into(),
                        line,
                    });
                }
                None
            }
            Event::Alias(_) => {
                oddities.push(Oddity {
                    what: "a YAML alias".into(),
                    line,
                });
                Some(Value::Null)
            }
            Event::Scalar(value, style, anchor, tag) => {
                note(&mut oddities, anchor != 0, tag.is_some(), line);
                let empty_plain =
                    value.is_empty() && matches!(style, saphyr_parser::ScalarStyle::Plain);
                Some(if empty_plain {
                    Value::Null
                } else {
                    Value::Text(value.into_owned())
                })
            }
            Event::SequenceStart(anchor, tag) => {
                note(&mut oddities, anchor != 0, tag.is_some(), line);
                push(&mut stack, Frame::List(Vec::new()))?;
                None
            }
            Event::MappingStart(anchor, tag) => {
                note(&mut oddities, anchor != 0, tag.is_some(), line);
                let map = Map::new(line);
                push(&mut stack, Frame::Map { map, key: None })?;
                None
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Frame::List(items)) => Some(Value::List(items)),
                _ => return Err(Unreadable::broken("not valid YAML", line)),
            },
            Event::MappingEnd => match stack.pop() {
                Some(Frame::Map { map, .. }) => Some(Value::Map(map)),
                _ => return Err(Unreadable::broken("not valid YAML", line)),
            },
            Event::Nothing | Event::StreamStart | Event::StreamEnd | Event::DocumentEnd => None,
        };
        if let Some(value) = finished {
            place(&mut stack, &mut root, &mut oddities, value, line)?;
        }
    }
    let root =
        root.ok_or_else(|| Unreadable::broken_somewhere("the file holds no YAML document"))?;
    Ok(Tree { root, oddities })
}

fn note(oddities: &mut Vec<Oddity>, anchor: bool, tag: bool, line: u32) {
    if anchor {
        oddities.push(Oddity {
            what: "a YAML anchor".into(),
            line,
        });
    }
    if tag {
        oddities.push(Oddity {
            what: "a YAML tag".into(),
            line,
        });
    }
}

fn push(stack: &mut Vec<Frame>, frame: Frame) -> Result<(), Unreadable> {
    if stack.len() >= MAX_DEPTH {
        return Err(Unreadable::limit("nested deeper than 100 levels"));
    }
    stack.push(frame);
    Ok(())
}

fn place(
    stack: &mut [Frame],
    root: &mut Option<Value>,
    oddities: &mut Vec<Oddity>,
    value: Value,
    line: u32,
) -> Result<(), Unreadable> {
    match stack.last_mut() {
        None => {
            if root.is_none() {
                *root = Some(value);
            }
            Ok(())
        }
        Some(Frame::List(items)) => {
            items.push(value);
            Ok(())
        }
        Some(Frame::Map { map, key }) => {
            if let Some((name, key_line)) = key.take() {
                map.push(name, value, key_line, oddities);
                Ok(())
            } else if let Value::Text(name) = value {
                *key = Some((name, line));
                Ok(())
            } else if matches!(value, Value::Null) {
                *key = Some((String::new(), line));
                Ok(())
            } else {
                Err(Unreadable::broken("a key that is not text", line))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::field_text;
    use std::fmt::Write as _;

    #[test]
    fn reads_maps_lists_and_flow_style() {
        let tree = parse("a: 1\nb:\n  - x\n  - {c: d}\nempty:\n").unwrap();
        assert_eq!(field_text(&tree.root, "a"), Some("1"));
        let map = tree.root.map().unwrap();
        assert_eq!(map.get("empty"), Some(&Value::Null));
        assert_eq!(map.get("b").unwrap().list().unwrap().len(), 2);
        assert_eq!(tree.oddities, []);
    }

    #[test]
    fn notes_what_a_manager_reads_differently() {
        let tree = parse("a: &x 1\nb: *x\nc: !!str 3\nd: 1\nd: 2\n").unwrap();
        let what: Vec<&str> = tree
            .oddities
            .iter()
            .map(|item| item.what.as_str())
            .collect();
        assert_eq!(
            what,
            [
                "a YAML anchor",
                "a YAML alias",
                "a YAML tag",
                "key \"d\" twice"
            ]
        );
        let tree = parse("a: 1\n---\na: 2\n").unwrap();
        assert_eq!(tree.oddities[0].what, "a second YAML document");
        assert_eq!(field_text(&tree.root, "a"), Some("1"));
    }

    #[test]
    fn refuses_broken_yaml_and_deep_nesting() {
        assert!(parse("a: [1, 2").is_err());
        assert!(parse("").is_err());
        assert!(parse(&"[".repeat(5000)).is_err());
        assert!(parse("? [a]\n: b\n").is_err());
    }

    #[test]
    fn a_billion_laughs_stays_small() {
        let mut text = String::from("a: &a [x, x, x, x]\n");
        for (name, before) in [("b", "a"), ("c", "b"), ("d", "c"), ("e", "d")] {
            _ = writeln!(
                text,
                "{name}: &{name} [*{before}, *{before}, *{before}, *{before}]"
            );
        }
        let tree = parse(&text).unwrap();
        assert!(tree.oddities.len() > 8);
    }
}
