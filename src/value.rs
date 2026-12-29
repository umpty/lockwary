//! The one tree that every lock file format is read into.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    List(Vec<Value>),
    Map(Map),
}

const INDEX_FROM: usize = 32;
const MAX_ODDITIES: usize = 100;

/// Notes an oddity, and stops listing them after a hundred.
pub(crate) fn note(oddities: &mut Vec<Oddity>, what: String, line: u32) {
    match oddities.len().cmp(&MAX_ODDITIES) {
        std::cmp::Ordering::Less => oddities.push(Oddity { what, line }),
        std::cmp::Ordering::Equal => oddities.push(Oddity {
            what: "more of these follow and are not listed".into(),
            line,
        }),
        std::cmp::Ordering::Greater => {}
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Map {
    pub(crate) line: u32,
    pub(crate) entries: Vec<Entry>,
    /// The position of the last entry of each key, for maps that are large.
    index: Option<HashMap<String, usize>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) value: Value,
    pub(crate) line: u32,
}

/// Something a manager may read another way than this program does: a key
/// that stands twice, an anchor, a second document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Oddity {
    pub(crate) what: String,
    pub(crate) line: u32,
}

#[derive(Debug)]
pub(crate) struct Tree {
    pub(crate) root: Value,
    /// Further YAML documents, which the managers may read as well.
    pub(crate) documents: Vec<Value>,
    pub(crate) oddities: Vec<Oddity>,
}

impl Map {
    pub(crate) fn new(line: u32) -> Self {
        Map {
            line,
            entries: Vec::new(),
            index: None,
        }
    }

    fn position(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(key).copied(),
            None => self.entries.iter().rposition(|entry| entry.key == key),
        }
    }

    /// The last entry wins, as with `JSON.parse` and `json_decode`.
    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.position(key).map(|at| &self.entries[at].value)
    }

    pub(crate) fn line_of(&self, key: &str) -> u32 {
        self.position(key)
            .map_or(self.line, |at| self.entries[at].line)
    }

    pub(crate) fn push(
        &mut self,
        key: String,
        value: Value,
        line: u32,
        oddities: &mut Vec<Oddity>,
    ) {
        if let Some(at) = self.position(&key) {
            note(oddities, format!("key \"{key}\" twice"), line);
            self.entries[at].value = value;
            self.entries[at].line = line;
            return;
        }
        if self.index.is_none() && self.entries.len() >= INDEX_FROM {
            let mut index = HashMap::with_capacity(self.entries.len() * 2);
            for (at, entry) in self.entries.iter().enumerate() {
                index.insert(entry.key.clone(), at);
            }
            self.index = Some(index);
        }
        if let Some(index) = &mut self.index {
            index.insert(key.clone(), self.entries.len());
        }
        self.entries.push(Entry { key, value, line });
    }
}

impl Value {
    pub(crate) fn map(&self) -> Option<&Map> {
        match self {
            Value::Map(map) => Some(map),
            _ => None,
        }
    }

    pub(crate) fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn is_true(&self) -> bool {
        matches!(self, Value::Bool(true)) || self.text() == Some("true")
    }

    /// Text and numbers both, because YAML and TOML write versions either way.
    pub(crate) fn scalar(&self) -> Option<String> {
        match self {
            Value::Text(text) | Value::Number(text) => Some(text.clone()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    }
}

pub(crate) fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.map().and_then(|map| map.get(key))
}

pub(crate) fn field_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    field(value, key).and_then(Value::text)
}

pub(crate) fn field_scalar(value: &Value, key: &str) -> Option<String> {
    field(value, key).and_then(Value::scalar)
}

/// A compact, stable text of a value, to compare settings by.
pub(crate) fn dump(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(text) => text.clone(),
        Value::Text(text) => format!("{text:?}"),
        Value::List(items) => {
            let parts: Vec<String> = items.iter().map(dump).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Map(map) => {
            let mut parts: Vec<String> = map
                .entries
                .iter()
                .map(|entry| format!("{}: {}", entry.key, dump(&entry.value)))
                .collect();
            parts.sort();
            format!("{{{}}}", parts.join(", "))
        }
    }
}
