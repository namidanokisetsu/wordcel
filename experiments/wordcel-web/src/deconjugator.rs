use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

const RULES: &str = include_str!("../../../src/wordcel/scripts/deconjugator.json");

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Form {
    pub text: String,
    pub process: Vec<String>,
    pub tags: Vec<String>,
}

struct Rule {
    kind: String,
    ending: String,
    replacement: String,
    from: Option<String>,
    to: Option<String>,
    detail: String,
}

pub struct Deconjugator(HashMap<Option<char>, Vec<Rule>>);

fn alternatives(value: &Value) -> Vec<&str> {
    match value {
        Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
        Value::String(value) => vec![value],
        _ => vec![],
    }
}

impl Deconjugator {
    pub fn bundled() -> Self {
        let rules: Vec<Value> = serde_json::from_str(RULES).expect("bundled deconjugation rules");
        let mut index: HashMap<_, Vec<_>> = HashMap::new();
        for raw in rules {
            let Some(kind) = raw["type"].as_str() else {
                continue;
            };
            if kind == "substitution" {
                continue;
            }
            let endings = alternatives(&raw["con_end"]);
            let replacements = alternatives(&raw["dec_end"]);
            let from = alternatives(&raw["con_tag"]);
            let to = alternatives(&raw["dec_tag"]);
            for (i, replacement) in replacements.into_iter().enumerate() {
                let at =
                    |values: &[&str]| values.get(i % values.len().max(1)).map(|&s| s.to_owned());
                let ending = at(&endings).unwrap_or_default();
                index.entry(ending.chars().last()).or_default().push(Rule {
                    kind: kind.into(),
                    ending,
                    replacement: replacement.into(),
                    from: at(&from),
                    to: at(&to),
                    detail: raw["detail"].as_str().unwrap_or("").into(),
                });
            }
        }
        Self(index)
    }

    pub fn deconjugate(&self, text: &str) -> BTreeSet<Form> {
        let text =
            text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c));
        if text.is_empty() {
            return BTreeSet::new();
        }
        let mut frontier = vec![Form {
            text: text.into(),
            tags: vec![],
            process: vec![],
        }];
        let mut seen = BTreeSet::new();
        // The reference visits the source and up to nine successive rewrites.
        for depth in 0..10 {
            let mut next = Vec::new();
            for form in frontier {
                if !seen.insert(form.clone()) || depth == 9 {
                    continue;
                }
                let last = form.text.chars().last();
                let rules = last
                    .and_then(|c| self.0.get(&Some(c)))
                    .into_iter()
                    .chain(self.0.get(&None))
                    .flatten();
                for rule in rules {
                    let Some(stem) = form.text.strip_suffix(&rule.ending) else {
                        continue;
                    };
                    if rule.kind == "rewriterule" && !stem.is_empty() {
                        continue;
                    }
                    let applies = match form.tags.last() {
                        None => rule.kind != "neverfinalrule",
                        Some(tag) => {
                            rule.kind != "onlyfinalrule" && Some(tag) == rule.from.as_ref()
                        }
                    };
                    if applies {
                        let mut process = form.process.clone();
                        process.push(rule.detail.clone());
                        next.push(Form {
                            text: format!("{stem}{}", rule.replacement),
                            process,
                            tags: rule.to.iter().cloned().collect(),
                        });
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        seen
    }
}
