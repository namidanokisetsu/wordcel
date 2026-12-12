use super::*;
use regex::Regex;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;
use wordcel_web::audio::Clip;

pub(super) const JPOD: &str = "JapanesePod101 (online)";
pub(super) const SOURCES: [&str; 3] = ["Wiktionary (online)", "Lingua Libre (online)", JPOD];

fn jpod_query<'a>(term: &'a str, reading: &'a str) -> Vec<(&'static str, &'a str)> {
    let kana = term == reading
        && term
            .chars()
            .all(|c| matches!(c,'ぁ'..='ゖ'|'\u{3099}'..='ゞ'|'ァ'..='ヺ'|'ー'..='ヾ'));
    [("kanji", if kana { "" } else { term }), ("kana", reading)]
        .into_iter()
        .filter(|(_, s)| !s.is_empty())
        .collect()
}

fn jpod(
    agent: &ureq::Agent,
    term: &str,
    reading: &str,
    cancel: &impl Fn() -> bool,
) -> Result<Option<Clip>> {
    use sha2::{Digest, Sha256};
    let mut request =
        agent.get("https://assets.languagepod101.com/dictionary/japanese/audiomp3.php");
    for (key, value) in jpod_query(term, reading) {
        request = request.query(key, value);
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut response = request
        .config()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .call()?;
    if response.status().is_redirection() {
        let url = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .filter(|s| s.starts_with("https://cdn.innovativelanguage.com/"))
            .ok_or("Unexpected recording location.")?;
        if cancel() || Instant::now() >= deadline {
            return Ok(None);
        }
        response = agent
            .get(url)
            .config()
            .timeout_global(Some(deadline.saturating_duration_since(Instant::now())))
            .build()
            .call()?;
    }
    if !response.status().is_success() {
        return Err("Recording download failed.".into());
    }
    let data = response
        .body_mut()
        .with_config()
        .limit(6 * 1024 * 1024)
        .read_to_vec()?;
    if !audio(&data) {
        return Err("Invalid recording.".into());
    }
    // JapanesePod101 returns the same spoken error clip for every missing entry.
    if format!("{:x}", Sha256::digest(&data))
        == "ae6398b5a27bc8c0a771df6c907ade794be15518174773c58c7c7ddd17098906"
    {
        return Ok(None);
    }
    Ok(Some(Clip {
        source: "JapanesePod101".into(),
        filename: "audio.mp3".into(),
        data,
    }))
}

fn language(code: &str) -> (&str, &str) {
    let base = code.split('-').next().unwrap_or("");
    let lang = match base {
        "cmn" => "zh",
        "fil" => "tl",
        "nb" | "nn" => "no",
        v => v,
    };
    // ISO 639-1 to Part 3, using the same QLocale mapping as the reference.
    let iso = match base {
        "zh" | "cmn" => "cmn",
        "fil" => "tgl",
        "aa" => "aar",
        "ab" => "abk",
        "ae" => "ave",
        "af" => "afr",
        "ak" => "aka",
        "am" => "amh",
        "an" => "arg",
        "ar" => "ara",
        "as" => "asm",
        "av" => "ava",
        "ay" => "aym",
        "az" => "aze",
        "ba" => "bak",
        "be" => "bel",
        "bg" => "bul",
        "bi" => "bis",
        "bm" => "bam",
        "bn" => "ben",
        "bo" => "bod",
        "br" => "bre",
        "bs" => "bos",
        "ca" => "cat",
        "ce" => "che",
        "ch" => "cha",
        "co" => "cos",
        "cr" => "cre",
        "cs" => "ces",
        "cu" => "chu",
        "cv" => "chv",
        "cy" => "cym",
        "da" => "dan",
        "de" => "deu",
        "dv" => "div",
        "dz" => "dzo",
        "ee" => "ewe",
        "el" => "ell",
        "en" => "eng",
        "eo" => "epo",
        "es" => "spa",
        "et" => "est",
        "eu" => "eus",
        "fa" => "fas",
        "ff" => "ful",
        "fi" => "fin",
        "fj" => "fij",
        "fo" => "fao",
        "fr" => "fra",
        "fy" => "fry",
        "ga" => "gle",
        "gd" => "gla",
        "gl" => "glg",
        "gn" => "grn",
        "gu" => "guj",
        "gv" => "glv",
        "ha" => "hau",
        "he" => "heb",
        "hi" => "hin",
        "ho" => "hmo",
        "hr" => "hrv",
        "ht" => "hat",
        "hu" => "hun",
        "hy" => "hye",
        "hz" => "her",
        "ia" => "ina",
        "id" => "ind",
        "ie" => "ile",
        "ig" => "ibo",
        "ii" => "iii",
        "ik" => "ipk",
        "in" => "ind",
        "io" => "ido",
        "is" => "isl",
        "it" => "ita",
        "iu" => "iku",
        "iw" => "heb",
        "ja" => "jpn",
        "ji" => "yid",
        "jv" => "jav",
        "ka" => "kat",
        "kg" => "kon",
        "ki" => "kik",
        "kj" => "kua",
        "kk" => "kaz",
        "kl" => "kal",
        "km" => "khm",
        "kn" => "kan",
        "ko" => "kor",
        "kr" => "kau",
        "ks" => "kas",
        "ku" => "kur",
        "kv" => "kom",
        "kw" => "cor",
        "ky" => "kir",
        "la" => "lat",
        "lb" => "ltz",
        "lg" => "lug",
        "li" => "lim",
        "ln" => "lin",
        "lo" => "lao",
        "lt" => "lit",
        "lu" => "lub",
        "lv" => "lav",
        "mg" => "mlg",
        "mh" => "mah",
        "mi" => "mri",
        "mk" => "mkd",
        "ml" => "mal",
        "mn" => "mon",
        "mo" => "ron",
        "mr" => "mar",
        "ms" => "msa",
        "mt" => "mlt",
        "my" => "mya",
        "na" => "nau",
        "nb" => "nob",
        "nd" => "nde",
        "ne" => "nep",
        "ng" => "ndo",
        "nl" => "nld",
        "nn" => "nno",
        "no" => "nob",
        "nr" => "nbl",
        "nv" => "nav",
        "ny" => "nya",
        "oc" => "oci",
        "oj" => "oji",
        "om" => "orm",
        "or" => "ori",
        "os" => "oss",
        "pa" => "pan",
        "pi" => "pli",
        "pl" => "pol",
        "ps" => "pus",
        "pt" => "por",
        "qu" => "que",
        "rm" => "roh",
        "rn" => "run",
        "ro" => "ron",
        "ru" => "rus",
        "rw" => "kin",
        "sa" => "san",
        "sc" => "srd",
        "sd" => "snd",
        "se" => "sme",
        "sg" => "sag",
        "sh" => "srp",
        "si" => "sin",
        "sk" => "slk",
        "sl" => "slv",
        "sm" => "smo",
        "sn" => "sna",
        "so" => "som",
        "sq" => "sqi",
        "sr" => "srp",
        "ss" => "ssw",
        "st" => "sot",
        "su" => "sun",
        "sv" => "swe",
        "sw" => "swa",
        "ta" => "tam",
        "te" => "tel",
        "tg" => "tgk",
        "th" => "tha",
        "ti" => "tir",
        "tk" => "tuk",
        "tl" => "fil",
        "tn" => "tsn",
        "to" => "ton",
        "tr" => "tur",
        "ts" => "tso",
        "tt" => "tat",
        "ty" => "tah",
        "ug" => "uig",
        "uk" => "ukr",
        "ur" => "urd",
        "uz" => "uzb",
        "ve" => "ven",
        "vi" => "vie",
        "vo" => "vol",
        "wa" => "wln",
        "wo" => "wol",
        "xh" => "xho",
        "yi" => "yid",
        "yo" => "yor",
        "za" => "zha",
        "zu" => "zul",
        v if v.len() == 3 => v,
        _ => "",
    };
    (lang, iso)
}

struct Search {
    terms: Vec<String>,
    pattern: String,
    exact: Regex,
    qualified: Option<Regex>,
}
impl Search {
    fn new(term: &str, reading: &str, lang: &str, provider: &str) -> Result<Self> {
        let (lang, iso) = language(lang);
        if !(2..=3).contains(&lang.len())
            || !lang.bytes().all(|v| v.is_ascii_lowercase())
            || term.is_empty()
            || term.chars().count() > 200
            || reading.chars().count() > 200
        {
            return Err("Invalid recording search.".into());
        }
        let mut terms = vec![if matches!(lang, "ru" | "uk" | "be") {
            term.replace('\u{301}', "")
        } else {
            term.into()
        }
        .nfc()
        .collect::<String>()];
        let reading = reading.nfc().collect::<String>();
        let ja = lang == "ja" && !reading.is_empty();
        if ja && terms[0] != reading {
            terms.push(reading.clone());
        }
        let words = terms
            .iter()
            .map(|s| regex::escape(s).replace(' ', "[ _]"))
            .collect::<Vec<_>>()
            .join("|");
        let suffix = if ja {
            format!(r"[（(]{}[）)]", regex::escape(&reading))
        } else {
            String::new()
        };
        let qualifier = if ja {
            format!("([ _]*{suffix})?")
        } else {
            String::new()
        };
        let ext = r"\.(ogg|oga|wav|mp3|flac)";
        let pattern = if provider == SOURCES[0] {
            format!("(L[0-9]+-)?{lang}(-[a-zA-Z]{{2}})?-({words}){qualifier}[0-9]*{ext}")
        } else if provider == SOURCES[1] && !iso.is_empty() {
            format!(r"LL-Q[0-9]+ \({iso}\)-.+-({words}){qualifier}{ext}")
        } else {
            return Err("Unavailable recording language.".into());
        };
        Ok(Self {
            exact: Regex::new(&format!("(?i)^File:{pattern}$"))?,
            qualified: if ja {
                Some(Regex::new(&format!("{suffix}[0-9]*{ext}$"))?)
            } else {
                None
            },
            terms,
            pattern,
        })
    }
    fn query(&self, term: &str) -> String {
        let title = term.replace('\\', r"\\").replace('"', r#"\""#);
        format!(
            r#"intitle:"{title}" intitle:/{}/i"#,
            self.pattern.replace('/', r"\/")
        )
    }
    fn matches<'a>(&self, data: &'a Value) -> Vec<&'a Value> {
        let mut pages: Vec<_> = data["query"]["pages"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(|page| {
                let title = page["title"].as_str()?;
                self.exact.is_match(title).then_some((title, page))
            })
            .collect();
        if let Some(re) = &self.qualified {
            pages.sort_by_key(|(title, _)| !re.is_match(title));
        }
        pages
            .into_iter()
            .flat_map(|(_, page)| page["imageinfo"].as_array().into_iter().flatten())
            .collect()
    }
}

fn audio(data: &[u8]) -> bool {
    [b"OggS".as_slice(), b"RIFF", b"fLaC", b"ID3"]
        .iter()
        .any(|prefix| data.starts_with(prefix))
        || (data.len() > 1 && data[0] == 255 && data[1] & 224 == 224)
        || data.get(4..8) == Some(b"ftyp")
}

fn credit(info: &Value) -> String {
    let meta = &info["extmetadata"];
    let artist = meta["Artist"]["value"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| info["user"].as_str());
    let strip = Regex::new("<[^>]+>").unwrap();
    [artist, meta["LicenseShortName"]["value"].as_str()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .map(|s| {
            strip
                .replace_all(s, "")
                .replace("&amp;", "&")
                .replace("&quot;", "\"")
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Default)]
pub(super) struct Online {
    cache: indexmap::IndexMap<(String, String, String, String), (Instant, Option<Arc<Clip>>)>,
    agent: Option<ureq::Agent>,
}
impl Online {
    pub(super) fn lookup(
        &mut self,
        term: &str,
        reading: &str,
        lang: &str,
        provider: &str,
        cancel: impl Fn() -> bool,
    ) -> Option<Clip> {
        if cancel()
            || term.is_empty()
            || term.chars().count() > 200
            || reading.chars().count() > 200
            || (provider == JPOD && language(lang).0 != "ja")
        {
            return None;
        }
        let key = (
            term.to_owned(),
            reading.into(),
            lang.into(),
            provider.into(),
        );
        if let Some((expires, clip)) = self.cache.shift_remove(&key) {
            if expires > Instant::now() {
                self.cache.insert(key, (expires, clip.clone()));
                return clip.map(|c| (*c).clone());
            }
        }
        let agent = self.agent.get_or_insert_with(|| {
            ureq::Agent::config_builder()
                .https_only(true)
                .tls_config(super::super::native_tls())
                .max_redirects(0)
                .timeout_connect(Some(Duration::from_secs(3)))
                .timeout_per_read(Some(Duration::from_secs(4)))
                .user_agent("Wordcel/1.0 (https://github.com/namidanokisetsu/wordcel)")
                .build()
                .new_agent()
        });
        let result = if provider == JPOD {
            jpod(agent, term, reading, &cancel)
        } else {
            let search = Search::new(term, reading, lang, provider).ok()?;
            fetch(agent, &search, provider, &cancel)
        };
        if cancel() {
            return None;
        }
        let ttl = match &result {
            Ok(Some(_)) => 3600,
            Ok(None) => 180,
            Err(_) => 10,
        };
        let clip = result.ok().flatten();
        self.cache.insert(
            key,
            (
                Instant::now() + Duration::from_secs(ttl),
                clip.clone().map(Arc::new),
            ),
        );
        while self.cache.len() > 128
            || self
                .cache
                .values()
                .filter_map(|(_, v)| v.as_ref())
                .map(|v| v.data.len())
                .sum::<usize>()
                > 24 * 1024 * 1024
        {
            self.cache.shift_remove_index(0);
        }
        clip
    }
}

fn fetch(
    agent: &ureq::Agent,
    search: &Search,
    provider: &str,
    cancel: &impl Fn() -> bool,
) -> Result<Option<Clip>> {
    let deadline = Instant::now() + Duration::from_secs(12);
    let remaining = || -> Result<Duration> {
        if cancel() || Instant::now() >= deadline {
            return Err("Recording cancelled.".into());
        }
        Ok(deadline.saturating_duration_since(Instant::now()))
    };
    let mut failed = false;
    for term in &search.terms {
        let mut response = agent
            .get("https://commons.wikimedia.org/w/api.php")
            .query("action", "query")
            .query("format", "json")
            .query("generator", "search")
            .query("gsrnamespace", "6")
            .query("gsrlimit", "25")
            .query("gsrsearch", search.query(term))
            .query("prop", "imageinfo")
            .query("iiprop", "url|user|extmetadata")
            .config()
            .timeout_global(Some(remaining()?))
            .build()
            .call()?;
        if !response.status().is_success() {
            return Err("Recording search failed.".into());
        }
        let data: Value = response
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_json()?;
        if data.get("error").is_some() {
            return Err("Recording search failed.".into());
        }
        if data["query"]["pages"]
            .as_object()
            .is_none_or(|m| m.is_empty())
        {
            continue;
        }
        for info in search.matches(&data) {
            let Some(url) = info["url"].as_str().filter(|u| {
                u.starts_with("https://upload.wikimedia.org/")
                    || u.starts_with("https://commons.wikimedia.org/")
            }) else {
                continue;
            };
            let timeout = remaining()?;
            let bytes = (|| -> Result<Vec<u8>> {
                let mut response = agent
                    .get(url)
                    .config()
                    .timeout_global(Some(timeout))
                    .build()
                    .call()?;
                if !response.status().is_success() {
                    return Err("Recording download failed.".into());
                }
                Ok(response
                    .body_mut()
                    .with_config()
                    .limit(6 * 1024 * 1024)
                    .read_to_vec()?)
            })();
            if let Ok(data) = bytes {
                if audio(&data) {
                    let filename = url
                        .split(['?', '#'])
                        .next()
                        .unwrap_or("")
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .into();
                    let source = [
                        provider.trim_end_matches(" (online)"),
                        &credit(info),
                        info["descriptionurl"].as_str().unwrap_or(""),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                    return Ok(Some(Clip {
                        source,
                        filename,
                        data,
                    }));
                }
            }
            failed = true;
        }
        break;
    }
    if failed {
        return Err("Recording unavailable.".into());
    }
    Ok(None)
}

#[test]
fn commons_title_and_reading() {
    let ja = Search::new("猫", "ねこ", "ja", SOURCES[0]).unwrap();
    let query = ja.query("猫");
    assert!(query.contains("ねこ") && !query.contains("(?:"));
    let data = json!({"query":{"pages":{
        "1":{"title":"File:L7-ja-猫.wav","imageinfo":[1]},
        "2":{"title":"File:Ja-猫 (ねこ).ogg","imageinfo":[2]},
        "3":{"title":"File:Ja-猫 (びょう).ogg","imageinfo":[3]}}}});
    assert_eq!(ja.matches(&data), vec![&json!(2), &json!(1)]);
    let ru = Search::new("приве́т", "", "ru", SOURCES[0]).unwrap();
    let data = json!({"query":{"pages":{
        "1":{"title":"File:En-привет.ogg","imageinfo":[1]},
        "2":{"title":"File:Ru-приветствие.ogg","imageinfo":[2]},
        "3":{"title":"File:Ru-привет.ogg","imageinfo":[3]}}}});
    assert_eq!(ru.matches(&data), vec![&json!(3)]);
    assert!(ru.exact.is_match("File:Ru-привет.ogg"));
    assert!(!ru.exact.is_match("File:Ru-приветствие.ogg"));
    assert!(!ru.exact.is_match("File:En-привет.ogg"));
    assert!(Search::new("chat", "", "fr", SOURCES[1])
        .unwrap()
        .exact
        .is_match("File:LL-Q150 (fra)-Speaker-chat.wav"));
    assert_eq!(
        credit(
            &json!({"user":"Speaker","extmetadata":{"LicenseShortName":{"value":"CC BY-SA 4.0"}}})
        ),
        "Speaker · CC BY-SA 4.0"
    );
    assert!(audio(b"OggSfixture") && !audio(b"<html>"));
}

#[test]
#[ignore = "uses the public Commons API"]
fn public_recording() {
    let mut online = Online::default();
    let clip = online
        .lookup("привет", "", "ru", SOURCES[0], || false)
        .expect("Russian recording");
    assert!(audio(&clip.data));
    assert!(online
        .lookup("привет", "", "ru", SOURCES[0], || true)
        .is_none());
    assert_eq!(
        online
            .lookup("привет", "", "ru", SOURCES[0], || false)
            .unwrap()
            .data,
        clip.data
    );
}

#[test]
fn jpod_selects_japanese_readings() {
    assert_eq!(jpod_query("かな", "かな"), [("kana", "かな")]);
    assert_eq!(
        jpod_query("猫", "ねこ"),
        [("kanji", "猫"), ("kana", "ねこ")]
    );
    assert_eq!(jpod_query("生", ""), [("kanji", "生")]);
    let mut online = Online::default();
    assert!(online.lookup("house", "", "en", JPOD, || false).is_none());
    assert!(online.agent.is_none());
}

#[test]
#[ignore = "uses the public JapanesePod101 recording service"]
fn jpod_recording() {
    let mut online = Online::default();
    let clip = online.lookup("猫", "ねこ", "ja", JPOD, || false).unwrap();
    assert!(audio(&clip.data));
    assert_eq!(clip.source, "JapanesePod101");
}
