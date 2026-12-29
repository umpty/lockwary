use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::error::Unreadable;
use crate::value::{Map, Oddity, Tree, Value};

pub(crate) fn parse(text: &str) -> Result<Tree, Unreadable> {
    parse_with(text, crate::json::MAX_VALUES)
}

fn parse_with(text: &str, limit: usize) -> Result<Tree, Unreadable> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line_at = |offset: usize| -> u32 {
        let index = starts.partition_point(|start| *start <= offset);
        u32::try_from(index).unwrap_or(u32::MAX)
    };
    let table = DeTable::parse(text).map_err(|error| {
        let line = error.span().map_or(0, |span| line_at(span.start));
        Unreadable::broken("not valid TOML", line)
    })?;
    if count_values(table.get_ref(), limit) > limit {
        return Err(Unreadable::limit("more than 3 million values"));
    }
    let root = convert_table(table.get_ref(), table.span().start, &line_at);
    Ok(Tree {
        root,
        documents: Vec::new(),
        oddities: Vec::<Oddity>::new(),
    })
}

fn count_values(table: &DeTable<'_>, limit: usize) -> usize {
    let mut count = 0;
    let mut work: Vec<&DeValue<'_>> = Vec::new();
    for (_, value) in table {
        work.push(value.get_ref());
    }
    while let Some(value) = work.pop() {
        count += 1;
        if count > limit {
            break;
        }
        match value {
            DeValue::Array(items) => work.extend(items.iter().map(Spanned::get_ref)),
            DeValue::Table(table) => work.extend(table.iter().map(|(_, value)| value.get_ref())),
            _ => {}
        }
    }
    count
}

fn convert_table(table: &DeTable<'_>, start: usize, line_at: &dyn Fn(usize) -> u32) -> Value {
    let mut map = Map::new(line_at(start));
    let mut sink = Vec::new();
    for (key, value) in table {
        let line = line_at(key.span().start);
        map.push(
            key.get_ref().to_string(),
            convert(value, line_at),
            line,
            &mut sink,
        );
    }
    Value::Map(map)
}

fn convert(value: &Spanned<DeValue<'_>>, line_at: &dyn Fn(usize) -> u32) -> Value {
    match value.get_ref() {
        DeValue::String(text) => Value::Text(text.to_string()),
        DeValue::Integer(number) => Value::Number(number.as_str().to_owned()),
        DeValue::Float(number) => Value::Number(number.as_str().to_owned()),
        DeValue::Boolean(flag) => Value::Bool(*flag),
        DeValue::Datetime(date) => Value::Text(date.to_string()),
        DeValue::Array(items) => {
            Value::List(items.iter().map(|item| convert(item, line_at)).collect())
        }
        DeValue::Table(table) => convert_table(table, value.span().start, line_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::field_text;

    #[test]
    fn too_many_values_are_refused() {
        let text = "a = [1, 2, 3, 4, 5, 6]\n";
        assert!(parse_with(text, 100).is_ok());
        assert!(parse_with(text, 5).is_err());
    }

    #[test]
    fn reads_tables_and_lines() {
        let tree =
            parse("a = \"1\"\n\n[[package]]\nname = \"x\"\n\n[[package]]\nname = \"y\"\n").unwrap();
        assert_eq!(field_text(&tree.root, "a"), Some("1"));
        let packages = tree
            .root
            .map()
            .unwrap()
            .get("package")
            .unwrap()
            .list()
            .unwrap();
        assert_eq!(packages.len(), 2);
        assert_eq!(packages[1].map().unwrap().line, 6);
    }

    #[test]
    fn refuses_doubled_keys_and_garbage() {
        assert!(parse("a = 1\na = 2\n").is_err());
        assert!(parse("[a]\nb = 1\n[a]\nc = 2\n").is_err());
        assert!(parse("a = [1,").is_err());
        assert!(parse(&format!("a = {}1{}", "[".repeat(5000), "]".repeat(5000))).is_err());
    }
}
