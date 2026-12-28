use crate::error::Unreadable;
use crate::value::{Map, Oddity, Tree, Value};

const MAX_DEPTH: usize = 100;
pub(crate) const MAX_VALUES: usize = 3_000_000;

pub(crate) fn parse(text: &str) -> Result<Tree, Unreadable> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
        line: 1,
        values: 0,
        oddities: Vec::new(),
    };
    parser.space();
    let root = parser.value(0)?;
    parser.space();
    if parser.at < parser.bytes.len() {
        return Err(parser.fail("text after the end of the document"));
    }
    Ok(Tree {
        root,
        documents: Vec::new(),
        oddities: parser.oddities,
    })
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    line: u32,
    values: usize,
    oddities: Vec<Oddity>,
}

impl Parser<'_> {
    fn fail(&self, why: &str) -> Unreadable {
        Unreadable::broken(why, self.line)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b'\n' => self.line += 1,
                b' ' | b'\t' | b'\r' => {}
                _ => break,
            }
            self.at += 1;
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, Unreadable> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.fail("unexpected character"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Unreadable> {
        if depth > MAX_DEPTH {
            return Err(Unreadable::limit("nested deeper than 100 levels"));
        }
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(Unreadable::limit("more than 3 million values"));
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::Text(self.string()?)),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.fail("unexpected character")),
            None => Err(self.fail("the document ends too soon")),
        }
    }

    fn number(&mut self) -> Result<Value, Unreadable> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.fail("not a number")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(self.fail("not a number"));
            }
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                return Err(self.fail("not a number"));
            }
            self.digits();
        }
        let text = String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned();
        Ok(Value::Number(text))
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.at += 1;
        }
    }

    fn string(&mut self) -> Result<String, Unreadable> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.fail("a string is not closed"));
            };
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => self.escape(&mut out)?,
                0..=0x1f => return Err(self.fail("a raw control character in a string")),
                _ => out.push(byte),
            }
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), Unreadable> {
        let Some(byte) = self.peek() else {
            return Err(self.fail("a string is not closed"));
        };
        self.at += 1;
        let plain = match byte {
            b'"' => b'"',
            b'\\' => b'\\',
            b'/' => b'/',
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let first = self.hex4()?;
                let code = if (0xd800..0xdc00).contains(&first)
                    && self.bytes[self.at..].starts_with(b"\\u")
                {
                    let save = self.at;
                    self.at += 2;
                    let second = self.hex4()?;
                    if (0xdc00..0xe000).contains(&second) {
                        0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                    } else {
                        self.at = save;
                        first
                    }
                } else {
                    first
                };
                let character = char::from_u32(code).unwrap_or('\u{fffd}');
                let mut buffer = [0; 4];
                out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                return Ok(());
            }
            _ => return Err(self.fail("an unknown escape in a string")),
        };
        out.push(plain);
        Ok(())
    }

    fn hex4(&mut self) -> Result<u32, Unreadable> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .ok_or_else(|| self.fail("a bad \\u escape"))?;
        let mut code = 0;
        for digit in digits {
            let value = char::from(*digit)
                .to_digit(16)
                .ok_or_else(|| self.fail("a bad \\u escape"))?;
            code = code * 16 + value;
        }
        self.at += 4;
        Ok(code)
    }

    fn array(&mut self, depth: usize) -> Result<Value, Unreadable> {
        self.at += 1;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Value::List(items));
        }
        loop {
            self.space();
            items.push(self.value(depth + 1)?);
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::List(items));
                }
                _ => return Err(self.fail("expected a comma or a closing bracket")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Unreadable> {
        let mut map = Map::new(self.line);
        self.at += 1;
        self.space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Value::Map(map));
        }
        loop {
            self.space();
            if self.peek() != Some(b'"') {
                return Err(self.fail("expected a key in quotes"));
            }
            let line = self.line;
            let key = self.string()?;
            self.space();
            if self.peek() != Some(b':') {
                return Err(self.fail("expected a colon"));
            }
            self.at += 1;
            self.space();
            let value = self.value(depth + 1)?;
            map.push(key, value, line, &mut self.oddities);
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Value::Map(map));
                }
                _ => return Err(self.fail("expected a comma or a closing brace")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::field_text;

    #[test]
    fn reads_a_document_and_notes_doubled_keys() {
        let tree =
            parse("{\n\"a\": \"1\",\n\"a\": \"2\", \"b\": [1, -2.5e3, null, true]}").unwrap();
        assert_eq!(field_text(&tree.root, "a"), Some("2"));
        assert_eq!(
            tree.oddities,
            vec![Oddity {
                what: "key \"a\" twice".into(),
                line: 3
            }]
        );
    }

    #[test]
    fn refuses_what_json_refuses() {
        for text in [
            "",
            "{",
            "[1,]",
            "{\"a\":1,}",
            "01",
            "1.",
            "\"a\nb\"",
            "{'a':1}",
            "[1] x",
            "nul",
            "{\"a\" 1}",
            "\"\\x\"",
            "\"\\u12\"",
            "[1 2]",
            "-",
            "{\"a\":}",
            "// c\n{}",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn stops_at_a_depth_instead_of_the_stack() {
        let deep = "[".repeat(100_000);
        assert!(parse(&deep).is_err());
        let fine = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(parse(&fine).is_ok());
    }

    #[test]
    fn reads_surrogate_pairs_and_lone_halves() {
        let tree = parse(r#"["\ud83d\ude00", "\ud800x"]"#).unwrap();
        let items = tree.root.list().unwrap();
        assert_eq!(items[0].text(), Some("\u{1f600}"));
        assert_eq!(items[1].text(), Some("\u{fffd}x"));
    }

    #[test]
    fn skips_a_byte_order_mark() {
        assert!(parse("\u{feff}{}").is_ok());
    }
}
