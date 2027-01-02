use indexmap::IndexSet;
use std::collections::HashMap;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

// romkan2 0.1.1 ROMKAN_H table, distributed under resources/licenses/romkan2.txt.
static TABLE: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    include_str!("romaji.tsv")
        .lines()
        .map(|line| line.split_once('\t').unwrap())
        .collect()
});
static MAX_KEY: LazyLock<usize> = LazyLock::new(|| TABLE.keys().map(|k| k.len()).max().unwrap());

fn convert(text: &str) -> String {
    let text = text.replace("nn", "n'");
    let mut chars = text.chars().peekable();
    let mut normalized = String::new();
    while let Some(c) = chars.next() {
        normalized.push(c);
        if c == 'n' && chars.peek() == Some(&'\'') {
            chars.next();
            if chars.peek().is_some_and(|c| "aiueoyn".contains(*c)) {
                normalized.push('\'')
            }
        }
    }
    let mut rest = normalized.as_str();
    let mut result = String::new();
    while !rest.is_empty() {
        let matched = (1..=rest.len().min(*MAX_KEY))
            .rev()
            .find_map(|n| Some((n, TABLE.get(rest.get(..n)?)?)));
        if let Some((n, kana)) = matched {
            result.push_str(kana);
            rest = &rest[n..];
        } else {
            let c = rest.chars().next().unwrap();
            if !c.is_whitespace() && !('\u{1c}'..='\u{1f}').contains(&c) {
                result.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    result
}

pub fn candidates(text: &str) -> IndexSet<String> {
    let text = text
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .replace('’', "'");
    let mut result = IndexSet::new();
    // In these greetings the final particle is pronounced wa and written は.
    match text.as_str() {
        "konnichiwa" => {
            result.insert("こんにちは".into());
        }
        "konbanwa" => {
            result.insert("こんばんは".into());
        }
        _ => {}
    }
    if !text
        .chars()
        .any(|c| c.is_ascii_lowercase() || "āīūēōâîûêô".contains(c))
    {
        return result;
    }
    for vowels in [
        ["aa", "ii", "uu", "ei", "ou"],
        ["aa", "ii", "uu", "ee", "oo"],
        ["a-", "i-", "u-", "e-", "o-"],
    ] {
        let mut expanded = String::new();
        for c in text.chars() {
            if let Some(i) = "āīūēōâîûêô".chars().position(|v| v == c) {
                expanded.push_str(vowels[i % 5]);
            } else {
                expanded.push(c);
            }
        }
        let mut chars = expanded.chars().peekable();
        let mut prolonged = String::new();
        while let Some(c) = chars.next() {
            prolonged.push(c);
            if "aiueo".contains(c) && chars.peek() == Some(&c)
                || c == 'o' && chars.peek() == Some(&'u')
            {
                prolonged.push('-');
                chars.next();
            }
        }
        for spelling in [&expanded, &prolonged] {
            let kana = convert(spelling);
            if !kana.is_empty() && kana.chars().all(|c| matches!(c, 'ぁ'..='ゖ'|'ァ'..='ヺ'|'ー'|'\u{3400}'..='\u{9fff}'|'々'|'〆'|'0'..='9')) {
                result.insert(kana);
            }
        }
    }
    result
}

pub fn typo_candidates(text: &str) -> IndexSet<String> {
    let word = text.as_bytes();
    if !(5..=20).contains(&word.len()) || !word.iter().all(u8::is_ascii_alphabetic) {
        return IndexSet::new();
    }
    let mut alternatives = IndexSet::new();
    for (i, pair) in word.windows(2).enumerate() {
        let mut alternative = word.to_vec();
        if pair[0].eq_ignore_ascii_case(&pair[1]) {
            alternative.remove(i);
        } else {
            alternative.swap(i, i + 1);
        }
        alternatives.extend(candidates(std::str::from_utf8(&alternative).unwrap()));
    }
    alternatives
}
