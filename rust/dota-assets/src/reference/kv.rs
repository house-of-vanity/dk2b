//! Bounded Valve KeyValues reader. No preprocessor or external includes are executed.
use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value};

pub fn parse(input: &str) -> Result<Value> {
    ensure!(input.len() <= 16 * 1024 * 1024, "Valve data too large");
    let mut tokens = Vec::new();
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '{' | '}' => tokens.push(c.to_string()),
            '"' => {
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = chars.next() {
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        let next = chars
                            .next()
                            .ok_or_else(|| anyhow::anyhow!("Truncated escape"))?;
                        match next {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            '"' | '\\' => s.push(next),
                            _ => {
                                s.push('\\');
                                s.push(next);
                            }
                        }
                    } else {
                        s.push(c);
                    }
                }
                ensure!(closed, "Unterminated Valve string");
                tokens.push(s);
            }
            _ => {
                let mut s = c.to_string();
                while chars
                    .peek()
                    .is_some_and(|c| !c.is_whitespace() && !matches!(c, '{' | '}'))
                {
                    s.push(chars.next().unwrap());
                }
                tokens.push(s);
            }
        }
    }
    fn object(t: &[String], i: &mut usize, depth: usize) -> Result<Value> {
        ensure!(depth < 64, "Valve nesting too deep");
        let mut map = Map::new();
        while *i < t.len() {
            let key = &t[*i];
            *i += 1;
            if key == "}" {
                ensure!(depth > 0, "Unexpected closing brace");
                return Ok(map.into());
            }
            // Platform conditional after a complete pair.
            if key.starts_with('[') {
                continue;
            }
            let value = t
                .get(*i)
                .ok_or_else(|| anyhow::anyhow!("Missing Valve value"))?;
            *i += 1;
            let v = if value == "{" {
                object(t, i, depth + 1)?
            } else {
                ensure!(value != "}", "Missing Valve value");
                Value::String(value.clone())
            };
            map.insert(key.clone(), v);
        }
        if depth > 0 {
            bail!("Unclosed Valve object");
        }
        Ok(map.into())
    }
    object(&tokens, &mut 0, 0)
}
