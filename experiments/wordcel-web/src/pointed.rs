use crate::language::{unspaced, word_spans};
use crate::ocr::Hit;
use crate::search::{Query, Search, SearchResult};
use crate::Result;
use indexmap::IndexMap;
use std::cmp::Reverse;

fn separated(s: &str) -> bool {
    !s.is_empty() && s.chars().all(char::is_whitespace) && s.matches('\n').count() <= 1
}

fn number(s: &str) -> bool {
    matches!(
        crate::lookup::key(s, "tr").as_str(),
        "sıfır"
            | "bir"
            | "iki"
            | "üç"
            | "dört"
            | "beş"
            | "altı"
            | "yedi"
            | "sekiz"
            | "dokuz"
            | "on"
            | "yirmi"
            | "otuz"
            | "kırk"
            | "elli"
            | "altmış"
            | "yetmiş"
            | "seksen"
            | "doksan"
            | "yüz"
            | "bin"
            | "milyon"
            | "milyar"
            | "trilyon"
            | "katrilyon"
    )
}

fn continues(word: &str, tail: &str) -> bool {
    let rest = tail.trim_start();
    if rest.len() == tail.len() || !number(word) {
        return false;
    }
    let next = rest
        .split(|c| !crate::language::letter(c))
        .next()
        .unwrap_or("");
    number(next)
}

impl<'a> Hit<'a> {
    pub fn at(text: &'a str, language: &'a str, offset: usize, vertical: bool) -> Option<Self> {
        let (start, end) = word_spans(text, language)
            .into_iter()
            .find(|&(a, b)| a <= offset && offset < b)?;
        let bytes = boundaries(text);
        let last = if unspaced(language) {
            text.len()
        } else {
            bytes[end]
        };
        Some(Self {
            query: &text[bytes[start]..last],
            text,
            start,
            end,
            language,
            is_vertical: vertical,
            source_box: None,
            pointed_start: None,
        })
    }

    fn phrases(&self, bytes: &[usize], limit: usize) -> Vec<(usize, usize)> {
        let remaining = limit.saturating_sub(self.end - self.start);
        if remaining <= 1 {
            return vec![];
        }
        let slice = |a: usize, b: usize| &self.text[bytes[a]..bytes[b]];
        let length = bytes.len() - 1;
        let tr = self.language == "tr";
        let mut ends = vec![];
        if !tr || !continues(self.query, slice(self.end, length)) {
            ends.push(self.end)
        }
        let mut previous = self.end;
        let following = slice(
            self.end,
            length.min(self.start.saturating_add(limit).saturating_add(2)),
        );
        for (a, b) in word_spans(following, self.language) {
            let (left, right) = (self.end + a, self.end + b);
            if b > remaining || !separated(slice(previous, left)) {
                break;
            }
            if !tr || !continues(slice(left, right), slice(right, length)) {
                ends.push(right)
            }
            previous = right;
        }
        let mut starts = vec![self.start];
        let left_limit = self.end.saturating_sub(limit);
        if tr || slice(left_limit, length.min(self.start.saturating_add(limit))).contains('\n') {
            let base = left_limit.saturating_sub(2);
            previous = self.start;
            for (a, b) in word_spans(slice(base, self.start), self.language)
                .into_iter()
                .rev()
            {
                if base + a < left_limit || !separated(slice(base + b, previous)) {
                    break;
                }
                previous = base + a;
                starts.push(previous);
            }
        }
        let mut spans = vec![];
        for a in starts {
            for &b in &ends {
                if (a, b) != (self.start, self.end)
                    && b - a <= limit
                    && (tr || a == self.start || slice(a, b).contains('\n'))
                {
                    spans.push((a, b));
                }
            }
        }
        spans.sort_by_key(|&(a, b)| Reverse(b - a));
        spans
    }

    pub fn resolve(
        &mut self,
        engine: &Search,
        limit: usize,
        morphology: bool,
    ) -> Result<SearchResult> {
        let lang = self.language;
        // OCR supplies a fixed source without a bilingual Search pair.
        let lookup = |s: &str, a, b, exact| {
            engine.query(
                s,
                lang,
                "en",
                Query {
                    source: Some(lang),
                    exact_only: exact,
                    romaji: false,
                    max_length: limit,
                    morphology: !exact && morphology,
                    suggestion_limit: None,
                    completions: false,
                    context: Some((self.text, a, b)),
                },
            )
        };
        if !unspaced(lang) {
            let bytes = boundaries(self.text);
            for (a, b) in self.phrases(&bytes, limit) {
                let surface = &self.text[bytes[a]..bytes[b]];
                let normalized = surface.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut result = lookup(&normalized, a, b, true)?;
                if lang == "tr" && morphology {
                    if let Some(analyzer) = &engine.turkish {
                        if result.entries.is_empty() {
                            result.entries = analyzer
                                .resolve(&engine.library, surface, Some((self.text, a, b)))?
                                .0;
                        } else {
                            analyzer.refine_forms(
                                &engine.library,
                                &mut result.entries,
                                surface,
                                Some((self.text, a, b)),
                                None,
                            )?;
                        }
                    }
                    result.text = surface.into();
                    result.matched_length = b - a;
                    result.message.clear();
                }
                if result.entries.is_empty() {
                    continue;
                }
                if lang == "tr" {
                    let mut primary: IndexMap<_, _> = result
                        .entries
                        .into_iter()
                        .map(|e| (e.id.clone(), e))
                        .collect();
                    let mut alternatives = IndexMap::new();
                    for (left, right) in word_spans(surface, lang) {
                        let (x, y) = (a + left, a + right);
                        let word = lookup(&self.text[bytes[x]..bytes[y]], x, y, false)?;
                        let Some(first) = word.entries.first() else {
                            continue;
                        };
                        let head = (first.term.clone(), first.reading.clone());
                        for e in word.entries {
                            let group = if e.term == head.0 && e.reading == head.1 {
                                &mut primary
                            } else {
                                &mut alternatives
                            };
                            group.entry(e.id.clone()).or_insert(e);
                        }
                    }
                    for (id, e) in alternatives {
                        primary.entry(id).or_insert(e);
                    }
                    result.entries = primary.into_values().collect();
                }
                self.pointed_start = Some(self.start);
                self.start = a;
                self.end = b;
                return Ok(result);
            }
        }
        let result = lookup(self.query, self.start, self.end, false)?;
        if let Some(entry) = result.entries.first() {
            if lang == "ja" {
                if self.query.starts_with(&entry.term) {
                    self.end = self.start + entry.term.chars().count()
                }
            } else if unspaced(lang) && result.matched_length > 0 {
                self.end = (self.start + result.matched_length).min(self.text.chars().count());
            }
        }
        Ok(result)
    }
}

fn boundaries(text: &str) -> Vec<usize> {
    text.char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect()
}
