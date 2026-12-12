use unicode_general_category::{get_general_category as category, GeneralCategory as G};

pub fn letter(c: char) -> bool {
    matches!(
        category(c),
        G::UppercaseLetter
            | G::LowercaseLetter
            | G::TitlecaseLetter
            | G::ModifierLetter
            | G::OtherLetter
    )
}

pub fn alphanumeric(c: char) -> bool {
    letter(c) || c.is_numeric()
}
pub fn mark(c: char) -> bool {
    matches!(
        category(c),
        G::SpacingMark | G::NonspacingMark | G::EnclosingMark
    )
}

pub fn unspaced(language: &str) -> bool {
    matches!(
        language.split('-').next(),
        Some("ja" | "zh" | "cmn" | "yue" | "th")
    )
}

pub fn word_spans(text: &str, language: &str) -> Vec<(usize, usize)> {
    let chars: Vec<_> = text.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        i += 1;
        if !alphanumeric(chars[start]) {
            continue;
        }
        while let Some(&c) = chars.get(i) {
            if mark(c) {
                i += 1;
                continue;
            }
            if unspaced(language) {
                break;
            }
            let next = chars.get(i + 1).copied();
            if alphanumeric(c)
                || matches!(c, '\'' | '’' | 'ʼ' | '\u{200c}' | '\u{200d}')
                    && next.is_some_and(alphanumeric)
                || matches!(c, '.' | ',') && digit(chars[i - 1]) && next.is_some_and(digit)
            {
                i += 1
            } else {
                break;
            }
        }
        spans.push((start, i));
    }
    spans
}

fn digit(c: char) -> bool {
    category(c) == G::DecimalNumber || include_str!("extra_digits.txt").contains(c)
}
