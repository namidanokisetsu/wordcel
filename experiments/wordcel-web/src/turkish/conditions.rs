use super::{Graph, Path};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) enum Condition {
    Always,
    Not(Box<Condition>),
    #[serde(rename = "AND")]
    And(Vec<Condition>),
    #[serde(rename = "OR")]
    Or(Vec<Condition>),
    HasRootAttribute(String),
    HasPhoneticAttribute(u32),
    DictionaryItemIs(Option<String>),
    DictionaryItemIsAny(Vec<String>),
    SecondaryPosIs(String),
    HasAnySuffixSurface,
    HasTail,
    HasTailSequence(Vec<String>),
    ContainsMorphemeSequence(Vec<String>),
    PreviousMorphemeIs(String),
    PreviousMorphemeIsAny(Vec<String>),
    PreviousStateIs(usize),
    PreviousStateIsNot(usize),
    PreviousStateIsAny(Vec<usize>),
    RootSurfaceIs(String),
    RootSurfaceIsAny(Vec<String>),
    LastDerivationIs(usize),
    HasDerivation,
    LastDerivationIsAny(Vec<usize>),
    CurrentGroupContainsAny(Vec<usize>),
    PreviousGroupContains(Vec<usize>),
    PreviousGroupContainsMorpheme(Vec<String>),
    NoSurfaceAfterDerivation,
    ContainsMorpheme(Vec<String>),
}

impl Condition {
    pub(super) fn accepts(&self, g: &Graph, p: &Path) -> bool {
        use Condition::*;
        let item = &g.items[p.item];
        let last = p.steps.len() - 1;
        let prev = last.checked_sub(1).map(|i| p.steps[i].0);
        let deriv = || p.steps.iter().rposition(|(id, _)| g.states[*id].derivative);
        let group = |end: usize| {
            let start = p.steps[..end]
                .iter()
                .rposition(|(s, _)| g.states[*s].derivative)
                .unwrap_or(0);
            &p.steps[start..end]
        };
        let morphs = || p.steps.iter().map(|(id, _)| &g.states[*id].morpheme);
        match self {
            Always => true,
            Not(c) => !c.accepts(g, p),
            And(cs) => cs.iter().all(|c| c.accepts(g, p)),
            Or(cs) => cs.is_empty() || cs.iter().any(|c| c.accepts(g, p)),
            HasRootAttribute(a) => item.attributes.contains(a),
            HasPhoneticAttribute(a) => g.harmony[p.phonetic].mask & a != 0,
            DictionaryItemIs(id) => id.as_ref() == Some(&item.id),
            DictionaryItemIsAny(ids) => ids.contains(&item.id),
            SecondaryPosIs(s) => &item.secondary == s,
            HasAnySuffixSurface => p.steps[1..].iter().any(|(_, s)| !s.is_empty()),
            HasTail => !p.tail.is_empty(),
            HasTailSequence(ms) => {
                p.steps.len() >= ms.len() && morphs().skip(p.steps.len() - ms.len()).eq(ms)
            }
            ContainsMorphemeSequence(ms) => {
                let mut i = 0;
                for m in morphs() {
                    if ms.get(i) == Some(m) {
                        i += 1;
                        if i == ms.len() {
                            return true;
                        }
                    } else {
                        i = 0
                    }
                }
                false
            }
            PreviousMorphemeIs(m) => prev.is_some_and(|s| g.states[s].morpheme == *m),
            PreviousMorphemeIsAny(ms) => prev.is_some_and(|s| ms.contains(&g.states[s].morpheme)),
            PreviousStateIs(s) => prev == Some(*s),
            PreviousStateIsNot(s) => prev != Some(*s),
            PreviousStateIsAny(ss) => prev.is_some_and(|s| ss.contains(&s)),
            RootSurfaceIs(s) => p.steps[0].1 == *s,
            RootSurfaceIsAny(ss) => ss.iter().any(|s| s == p.steps[0].1),
            LastDerivationIs(s) => deriv().is_some_and(|i| p.steps[i].0 == *s),
            LastDerivationIsAny(ss) => deriv().is_some_and(|i| ss.contains(&p.steps[i].0)),
            HasDerivation => deriv().is_some(),
            CurrentGroupContainsAny(ss) => group(p.steps.len()).iter().any(|(s, _)| ss.contains(s)),
            PreviousGroupContains(ss) => {
                deriv().is_some_and(|i| group(i).iter().any(|(s, _)| ss.contains(s)))
            }
            PreviousGroupContainsMorpheme(ms) => deriv().is_some_and(|i| {
                group(i)
                    .iter()
                    .any(|(s, _)| ms.contains(&g.states[*s].morpheme))
            }),
            NoSurfaceAfterDerivation => p
                .steps
                .iter()
                .rev()
                .take_while(|(s, _)| !g.states[*s].derivative && !g.states[*s].pos_root)
                .all(|(_, s)| s.is_empty()),
            ContainsMorpheme(ms) => morphs().any(|m| ms.contains(m)),
        }
    }
}
