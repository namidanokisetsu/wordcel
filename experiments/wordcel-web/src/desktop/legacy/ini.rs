use super::*;
use std::collections::BTreeMap;

pub struct Ini(BTreeMap<String, String>);

impl Ini {
    pub fn parse(data: &str) -> Self {
        let mut section = String::new();
        let mut fields = BTreeMap::new();
        for line in data.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = if name == "General" {
                    String::new()
                } else {
                    format!("{name}/")
                };
            } else if let Some((key, value)) = line.split_once('=') {
                fields.insert(
                    format!("{section}{}", key.trim().replace('\\', "/")),
                    value.trim().to_owned(),
                );
            }
        }
        Self(fields)
    }

    pub fn profiles(&self) -> impl Iterator<Item = &str> {
        self.0.keys().filter_map(|s| {
            s.strip_prefix("profiles/")?
                .split_once('/')
                .map(|(id, _)| id)
        })
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).map(|s| unescape(s).join(", "))
    }

    pub fn list(&self, key: &str) -> Result<Vec<String>> {
        let Some(value) = self.0.get(key) else {
            return Ok(vec![]);
        };
        if value == "@Invalid()" || value.is_empty() {
            return Ok(vec![]);
        }
        let items = unescape(value);
        if let [s] = items.as_slice() {
            if let Some(raw) = s
                .strip_prefix("@Variant(")
                .and_then(|s| s.strip_suffix(')'))
            {
                return variant(raw).ok_or_else(|| "Unsupported Qt settings list.".into());
            }
        }
        Ok(items)
    }
}

// QSettings serializes a one-element QVariantList as a big-endian QDataStream.
fn variant(raw: &str) -> Option<Vec<String>> {
    let bytes = raw
        .chars()
        .map(|c| u8::try_from(c).ok())
        .collect::<Option<Vec<_>>>()?;
    let mut input = bytes.as_slice();
    fn word(bytes: &mut &[u8]) -> Option<u32> {
        let (word, rest) = bytes.split_first_chunk::<4>()?;
        *bytes = rest;
        Some(u32::from_be_bytes(*word))
    }
    let kind = word(&mut input)?;
    if !matches!(kind, 9 | 11) {
        return None;
    }
    let count = word(&mut input)?;
    let mut items = Vec::new();
    for _ in 0..count {
        if kind == 9 && word(&mut input)? != 10 {
            return None;
        }
        let size = word(&mut input)? as usize;
        if size % 2 != 0 {
            return None;
        }
        let (item, rest) = input.split_at_checked(size)?;
        let units = item
            .chunks_exact(2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .collect::<Vec<_>>();
        items.push(String::from_utf16(&units).ok()?);
        input = rest;
    }
    input.is_empty().then_some(items)
}

fn unescape(raw: &str) -> Vec<String> {
    let mut parts = vec![];
    let mut value = String::new();
    let mut quoted = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(std::mem::take(&mut value));
                while chars.next_if_eq(&' ').is_some() {}
            }
            '\\' => match chars.next() {
                Some('x') => {
                    let mut code = 0;
                    while let Some(digit) = chars.next_if(|c| c.is_ascii_hexdigit()) {
                        code = (code * 16 + digit.to_digit(16).unwrap()) & 0xffff;
                    }
                    value.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                Some(escape) => value.push(match escape {
                    '0' => '\0',
                    'a' => '\x07',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'v' => '\x0b',
                    other => other,
                }),
                None => break,
            },
            _ => value.push(c),
        }
    }
    parts.push(value);
    for part in &mut parts {
        if part.starts_with("@@") {
            part.remove(0);
        }
    }
    parts
}
