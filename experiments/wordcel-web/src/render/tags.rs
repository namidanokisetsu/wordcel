use super::*;
pub(super) fn tag(node: &Value) -> bool {
    let data = &node["data"];
    data["content"] != "forms-label"
        && (data["class"] == "tag"
            || matches!(
                data["content"].as_str(),
                Some("tag" | "part-of-speech-info")
            ))
}

pub(super) fn label(text: &str) -> &str {
    match text {
        "noun (common) (futsuumeishi)" => "noun",
        "noun or participle which takes the aux. verb suru" => "suru",
        "transitive verb" => "transitive",
        "intransitive verb" => "intransitive",
        "female given name or forename" => "female name",
        "female given name" => "female name",
        "male given name or forename" => "male name",
        "male given name" => "male name",
        "given name or forename, gender not specified" => "given name",
        "family or surname" => "surname",
        "place name" => "place",
        "adjective (keiyoushi)" => "i-adjective",
        "adjectival nouns or quasi-adjectives (keiyodoshi)" => "na-adjective",
        "adverb (fukushi)" => "adverb",
        "expressions (phrases, clauses, etc.)" => "expression",
        "other surface forms and readings" => "forms",
        "unclassified" => "unclassified",
        "vt" => "transitive",
        "vi" => "intransitive",
        _ => text,
    }
}

pub(super) fn text(node: &Value) -> String {
    match node {
        Value::Array(values) => values.iter().map(text).collect(),
        Value::Object(_) => text(&node["content"]),
        _ => node.as_str().unwrap_or_default().into(),
    }
}

fn part(node: &Value) -> Option<String> {
    if !tag(node) {
        return None;
    }
    let data = &node["data"];
    let category = data["category"]
        .as_str()
        .unwrap_or("")
        .replace(['-', '_'], "")
        .to_ascii_lowercase();
    let explicit = matches!(category.as_str(), "pos" | "partofspeech");
    if !explicit && !matches!(category.as_str(), "" | "grammar") {
        return None;
    }
    let description = text(&node["content"]);
    let raw = description.trim();
    let lower = raw.to_lowercase();
    let name = match label(&lower) {
        "n"
        | "noun (temporal) (jisoumeishi)"
        | "noun (adverbial) (fukushitekimeishi)"
        | "nouns which may take the genitive case particle 'no'" => "noun",
        "adjectival nouns or quasi-adjectives (keiyōdōshi)" => "na-adjective",
        "adj" => "adjective",
        "v" => "verb",
        qualifier @ ("transitive" | "intransitive") => qualifier,
        "adv" => "adverb",
        "pron" => "pronoun",
        "prep" => "preposition",
        "conj" => "conjunction",
        "intj" => "interjection",
        "num" => "numeral",
        "propn" | "name" => "proper noun",
        v @ ("noun" | "proper noun" | "verb" | "adjective" | "adverb" | "pronoun"
        | "determiner" | "article" | "preposition" | "postposition" | "conjunction"
        | "interjection" | "numeral" | "particle" | "prefix" | "suffix" | "affix"
        | "phrase" | "expression" | "i-adjective" | "na-adjective" | "auxiliary verb"
        | "copula" | "counter" | "suru") => v,
        _ if explicit || data["content"] == "part-of-speech-info" => raw,
        _ if ["godan", "ichidan", "nidan", "yodan", "suru", "kuru"]
            .iter()
            .any(|prefix| {
                lower
                    .strip_prefix(prefix)
                    .is_some_and(|v| v.starts_with(" verb"))
            }) =>
        {
            "verb"
        }
        _ => return None,
    };
    (!name.is_empty()).then(|| name.into())
}

fn leading(def: &Value) -> impl Iterator<Item = (usize, String)> + '_ {
    let children = &def["content"];
    children
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(children))
        .iter()
        .enumerate()
        .take_while(move |(_, node)| {
            def["type"] == "structured-content"
                && (tag(node) || node.as_str().is_some_and(|s| s.trim().is_empty()))
        })
        .filter_map(|(i, node)| part(node).map(|p| (i, p)))
}

fn heading_parts(first: &Value) -> (Vec<usize>, indexmap::IndexSet<String>) {
    let (skip, mut parts): (Vec<_>, indexmap::IndexSet<_>) = leading(first).unzip();
    // Wiktionary can repeat verb qualifiers on unrelated noun records.
    let qualifiers = parts.shift_remove("transitive") | parts.shift_remove("intransitive");
    if parts.is_empty() && qualifiers {
        parts.insert("verb".into());
    }
    (skip, parts)
}

pub(super) fn heading(entry: &Entry, out: &mut String) -> Vec<usize> {
    let Some((first, rest)) = entry.definitions.split_first() else {
        return vec![];
    };
    if rest.iter().any(|d| leading(d).next().is_some()) {
        return vec![];
    }
    let (skip, mut parts) = heading_parts(first);
    if parts.is_empty()
        && entry
            .source
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("wty-"))
        && entry.source[4..]
            .chars()
            .all(|c| c.is_ascii_alphabetic() || c == '-')
        && entry
            .definitions
            .iter()
            .any(|d| d["type"] == "structured-content")
    {
        for rule in &entry.rules {
            let name = match rule.as_str() {
                "n" => "noun",
                "v" => "verb",
                "adv" => "adverb",
                "adj" => "adjective",
                "name" => "proper noun",
                _ => continue,
            };
            parts.insert(name.to_string());
        }
    }
    if !parts.is_empty() {
        let labels = parts.into_iter().collect::<Vec<_>>().join(" · ");
        write!(
            out,
            r#"<div class="part-of-speech">{}</div>"#,
            escape(&labels)
        )
        .unwrap();
    }
    skip
}

#[test]
fn keep_sense_labels_local() {
    use serde_json::json;
    let n = json!({"tag":"span","data":{"class":"tag"},"content":"n"});
    let usage = json!({"tag":"span","data":{"content":"tag","category":"usage"},"content":"name"});
    let def =
        json!({"type":"structured-content","content":[n," ",usage,{"tag":"ol","content":[n]}]});
    assert_eq!(leading(&def).collect::<Vec<_>>(), vec![(0, "noun".into())]);
    let vt = json!({"tag":"span","data":{"content":"tag","category":"partOfSpeech"},"content":"transitive verb"});
    let found = json!({"type":"structured-content","content":[n,usage,vt]});
    let (skip, parts) = heading_parts(&found);
    assert_eq!(skip, [0, 2]);
    assert_eq!(parts.into_iter().collect::<Vec<_>>(), ["noun"]);
    assert!(
        heading_parts(&json!({"type":"structured-content","content":[vt]}))
            .1
            .contains("verb")
    );
}
