mod conditions;
mod context;
use crate::Result;
use conditions::Condition;
pub use context::{grammar, Analyzer};
use flate2::read::GzDecoder;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    io::Read,
};
use unicode_normalization::UnicodeNormalization;

const BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/turkish.json.gz"));

#[derive(Deserialize)]
struct Item {
    id: String,
    lemma: String,
    primary: String,
    secondary: String,
    attributes: Vec<String>,
    family: usize,
}
#[derive(Deserialize)]
struct State {
    morpheme: String,
    name: String,
    terminal: bool,
    derivative: bool,
    derivational: bool,
    pos_root: bool,
    edges: Vec<(usize, usize, Condition)>,
}
#[derive(Deserialize)]
struct Harmony {
    mask: u32,
    terminal: bool,
    forms: Vec<Option<(String, usize, usize)>>,
}

#[derive(Deserialize)]
pub struct Graph {
    version: u32,
    stems: HashMap<String, Vec<(usize, usize, usize)>>,
    items: Vec<Item>,
    states: Vec<State>,
    harmony: Vec<Harmony>,
    nonempty: Vec<bool>,
}
#[derive(Clone)]
struct Path<'a> {
    item: usize,
    phonetic: usize,
    tail: &'a str,
    steps: Vec<(usize, &'a str)>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Morpheme {
    pub id: String,
    pub surface: String,
    pub name: String,
    pub derivational: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Analysis {
    pub lemma: String,
    pub pos1: String,
    pub pos2: String,
    pub imperative: bool,
    pub aorist: bool,
    pub paths: Vec<Vec<Morpheme>>,
}

fn front(word: &str, surface: &str) -> String {
    if surface.contains(['â', 'î', 'û', 'Â', 'Î', 'Û']) {
        return word.to_owned();
    }
    word.chars()
        .map(|c| match c {
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            'Â' => 'A',
            'Î' => 'I',
            'Û' => 'U',
            _ => c,
        })
        .collect()
}
fn lower(word: &str) -> String {
    word.nfc()
        .collect::<String>()
        .replace('I', "ı")
        .replace('İ', "i")
        .to_lowercase()
}
fn pos(primary: &str, secondary: &str) -> &'static str {
    match (primary, secondary) {
        (_, "Prop") => "PROPN",
        (_, "Abbrv") => "X",
        ("Noun", _) => "NOUN",
        ("Verb", _) => "VERB",
        ("Adj", _) => "ADJ",
        ("Adv", _) => "ADV",
        ("Pron", _) => "PRON",
        ("Postp", _) => "ADP",
        ("Conj", _) => "CCONJ",
        ("Det", _) => "DET",
        ("Num", _) => "NUM",
        ("Interj", _) => "INTJ",
        ("Ques", _) => "PART",
        ("Punc", _) => "PUNCT",
        _ => "X",
    }
}

impl Graph {
    pub fn bundled() -> Result<Option<Self>> {
        if BUNDLED.is_empty() {
            return Ok(None);
        }
        let mut bytes = vec![];
        GzDecoder::new(BUNDLED).read_to_end(&mut bytes)?;
        let graph: Self = serde_json::from_slice(&bytes)?;
        if graph.version != 1 {
            return Err("Unsupported Turkish graph version".into());
        }
        Ok(Some(graph))
    }

    fn parse<'a>(&self, word: &'a str) -> Vec<Path<'a>> {
        let mut frontier = vec![];
        for (i, c) in word.char_indices() {
            let (stem, tail) = word.split_at(i + c.len_utf8());
            if let Some(roots) = self.stems.get(stem) {
                for &(item, state, phonetic) in roots {
                    frontier.push(Path {
                        item,
                        phonetic,
                        tail,
                        steps: vec![(state, stem)],
                    });
                }
            }
        }
        let mut paths = vec![];
        while !frontier.is_empty() {
            let mut next = vec![];
            for path in frontier {
                let state = &self.states[path.steps.last().unwrap().0];
                let harmony = &self.harmony[path.phonetic];
                if path.tail.is_empty() && state.terminal && harmony.terminal {
                    paths.push(path);
                    continue;
                }
                for (to, template, condition) in &state.edges {
                    if path.tail.is_empty() && self.nonempty[*template] {
                        continue;
                    }
                    let Some((surface, partial, final_state)) = &harmony.forms[*template] else {
                        continue;
                    };
                    let Some(tail) = path.tail.strip_prefix(surface) else {
                        continue;
                    };
                    if !condition.accepts(self, &path) {
                        continue;
                    }
                    let mut steps = path.steps.clone();
                    steps.push((*to, &path.tail[..surface.len()]));
                    next.push(Path {
                        item: path.item,
                        phonetic: if tail.is_empty() {
                            *final_state
                        } else {
                            *partial
                        },
                        tail,
                        steps,
                    });
                }
            }
            frontier = next;
        }
        paths
    }

    pub fn analyse(&self, word: &str) -> Vec<Analysis> {
        if !word.chars().next().is_some_and(crate::language::letter) || word.chars().count() > 64 {
            return vec![];
        }
        let normalized = front(&lower(word), "").replace(['\'', '’', 'ʼ'], "");
        let mut paths = self.parse(&normalized);
        let content: HashSet<_> = paths
            .iter()
            .map(|p| &self.items[p.item])
            .filter(|i| i.primary != "Interj")
            .map(|i| lower(&front(&i.lemma, "")))
            .collect();
        for path in &mut paths {
            path.steps
                .retain(|(s, _)| !matches!(self.states[*s].morpheme.as_str(), "Nom" | "Pnon"));
        }
        paths.sort_by_cached_key(|p| {
            let i = &self.items[p.item];
            let shadowed = i.primary == "Interj" && content.contains(&lower(&front(&i.lemma, "")));
            (
                i.primary != "Ques" || p.steps[1..].iter().any(|(_, s)| !s.is_empty()),
                matches!(i.secondary.as_str(), "Prop" | "Abbrv") || shadowed,
                p.steps.len(),
                !matches!(
                    i.primary.as_str(),
                    "Pron" | "Postp" | "Conj" | "Det" | "Ques"
                ),
                Reverse(i.family),
                Reverse(p.steps[0].1.chars().count()),
                &i.lemma,
                &i.id,
            )
        });
        let mut result = IndexMap::new();
        for path in paths {
            let i = &self.items[path.item];
            let tag = pos(&i.primary, &i.secondary);
            let mut lemma = front(&i.lemma, word);
            if tag != "PROPN" {
                lemma = lower(&lemma);
            }
            let row = result
                .entry((lemma.clone(), tag, &i.secondary))
                .or_insert_with(|| Analysis {
                    lemma,
                    pos1: tag.into(),
                    pos2: i.secondary.clone(),
                    imperative: false,
                    aorist: false,
                    paths: vec![],
                });
            let parsed = path
                .steps
                .into_iter()
                .map(|(s, surface)| {
                    let state = &self.states[s];
                    if tag == "VERB" {
                        row.imperative |= state.morpheme == "Imp";
                        row.aorist |= state.morpheme == "Aor";
                    }
                    Morpheme {
                        id: state.morpheme.clone(),
                        surface: surface.into(),
                        name: state.name.clone(),
                        derivational: state.derivational,
                    }
                })
                .collect::<Vec<_>>();
            if !row.paths.contains(&parsed) {
                row.paths.push(parsed);
            }
        }
        result.into_values().collect()
    }
}
