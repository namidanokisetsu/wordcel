use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;
use wordcel_web::{inventory::Library, Result};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Request {
    Pointed {
        text: String,
        language: String,
        offset: usize,
        vertical: bool,
        limit: usize,
        morphology: bool,
    },
    Frame {
        paragraphs: Vec<wordcel_web::ocr::Paragraph>,
        points: Vec<[f64; 2]>,
        language: String,
    },
    AnkiCheck {
        endpoint: String,
        key: Option<String>,
        expression: String,
        deck: String,
        model: String,
        fields: std::collections::BTreeMap<String, String>,
        allow: bool,
        duplicates: wordcel_web::anki::Duplicates,
    },
    AnkiCatalog {
        endpoint: String,
        key: Option<String>,
        model: Option<String>,
    },
    Anki {
        text: String,
        language: String,
        sentence: String,
        encountered: String,
        selection: String,
        translation: String,
    },
    Translation {
        text: String,
        limit: usize,
        stream: String,
    },
    Endpoint {
        text: String,
    },
    Translate {
        text: String,
        endpoint: String,
        stream: bool,
    },
    Audio {
        text: String,
        reading: String,
        sources: Vec<String>,
        strict: bool,
    },
    Passage {
        paragraphs: Vec<wordcel_web::ocr::Paragraph>,
    },
    Crop {
        drag: wordcel_web::region::Drag,
        pixels: [u32; 2],
    },
    Turkish {
        text: String,
        context: Option<(String, usize, usize)>,
    },
    Search {
        text: String,
        foreign: String,
        partner: String,
        source: Option<String>,
        exact_only: bool,
        romaji: bool,
        max_length: usize,
        #[serde(default)]
        morphology: bool,
        context: Option<(String, usize, usize)>,
    },
    Romaji {
        text: String,
    },
    Reverse {
        text: String,
        language: String,
        limit: usize,
        exact_gloss: bool,
    },
    Suggest {
        text: String,
        language: String,
        limit: usize,
    },
    Spans {
        text: String,
        language: String,
    },
    Japanese {
        text: String,
        max_length: usize,
        full_only: bool,
        prefer_spelling: bool,
    },
    Inventory,
    Preferences {
        preferences: Value,
    },
    Lookup {
        text: String,
        language: String,
        target: Option<String>,
        limit: Option<usize>,
        tolerant: bool,
    },
}

pub fn serve(path: &Path) -> Result<()> {
    let mut engine = wordcel_web::search::Search::new(Library::open(path, None)?);
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let library = &engine.library;
        let response = match serde_json::from_str(&line?)? {
            Request::Pointed {
                text,
                language,
                offset,
                vertical,
                limit,
                morphology,
            } => {
                if morphology {
                    engine.prepare_turkish()?;
                }
                if let Some(mut hit) = wordcel_web::ocr::Hit::at(&text, &language, offset, vertical)
                {
                    let result = hit.resolve(&engine, limit, morphology)?;
                    json!([hit, result])
                } else {
                    Value::Null
                }
            }
            Request::Frame {
                paragraphs,
                points,
                language,
            } => {
                let frame = wordcel_web::ocr::Frame::new(paragraphs);
                serde_json::to_value(
                    points
                        .into_iter()
                        .map(|point| frame.hit(point, &language))
                        .collect::<Vec<_>>(),
                )?
            }
            Request::Turkish { text, context } => {
                let analyzer = engine.prepare_turkish()?;
                let (sentence, start, end) = context
                    .as_ref()
                    .map(|(s, a, b)| (s.as_str(), *a, *b))
                    .unwrap_or((&text, 0, text.chars().count()));
                serde_json::to_value(analyzer.candidates(sentence, start, end)?)?
            }
            Request::Search {
                text,
                foreign,
                partner,
                source,
                exact_only,
                romaji,
                max_length,
                morphology,
                context,
            } => {
                if morphology {
                    engine.prepare_turkish()?;
                }
                serde_json::to_value(engine.query(
                    &text,
                    &foreign,
                    &partner,
                    wordcel_web::search::Query {
                        source: source.as_deref(),
                        exact_only,
                        romaji,
                        max_length,
                        morphology,
                        context: context.as_ref().map(|(s, a, b)| (s.as_str(), *a, *b)),
                    },
                )?)?
            }
            Request::Romaji { text } => serde_json::to_value(
                wordcel_web::romaji::candidates(&text)
                    .into_iter()
                    .collect::<Vec<_>>(),
            )?,
            Request::Reverse {
                text,
                language,
                limit,
                exact_gloss,
            } => serde_json::to_value(library.reverse(&text, &language, limit, exact_gloss)?)?,
            Request::Suggest {
                text,
                language,
                limit,
            } => serde_json::to_value(library.suggest(&text, &language, limit)?)?,
            Request::Spans { text, language } => {
                serde_json::to_value(wordcel_web::language::word_spans(&text, &language))?
            }
            Request::Japanese {
                text,
                max_length,
                full_only,
                prefer_spelling,
            } => serde_json::to_value(engine.japanese(
                &text,
                max_length,
                full_only,
                prefer_spelling,
            )?)?,
            Request::Inventory => json!({"packs": library.packs, "errors": library.errors}),
            Request::Preferences { preferences } => {
                engine.library = Library::open(path, Some(&preferences))?;
                Value::Null
            }
            Request::AnkiCheck {
                endpoint,
                key,
                expression,
                deck,
                model,
                fields,
                allow,
                duplicates,
            } => {
                wordcel_web::anki::Client::new(&endpoint, key, std::time::Duration::from_secs(5))?
                    .check(&deck, &model, &fields, &expression, allow, &duplicates)?
                    .options
            }
            Request::AnkiCatalog {
                endpoint,
                key,
                model,
            } => wordcel_web::anki::Client::new(&endpoint, key, std::time::Duration::from_secs(5))?
                .discover(model.as_deref())?,
            Request::Anki {
                text,
                language,
                sentence,
                encountered,
                selection,
                translation,
            } => {
                let entries = library.lookup(&text, &language, None, None, false)?;
                let note =
                    wordcel_web::render::anki::Note::new(&entries, 0).ok_or("Missing entry")?;
                let mut values =
                    note.values(&sentence, &encountered, &selection, &translation, |_| true);
                let rows = library.kanji_rows(entries[0].term.chars().collect())?;
                values["kanji-details"] = note.kanji_details(&rows).into();
                values["sentence_furigana"] = note
                    .sentence_readings(&sentence, (language == "ja").then_some(library))?
                    .into();
                values
            }
            Request::Translation {
                text,
                limit,
                stream,
            } => {
                use wordcel_web::translation::{decode, passages};
                let mut progress = Vec::new();
                let result = decode(stream.as_bytes(), true, |s| progress.push(s.to_string()))
                    .unwrap_or_else(|e| e.to_string());
                json!([passages(&text, limit), progress, result])
            }
            Request::Endpoint { text } => json!(wordcel_web::translation::local_endpoint(&text)),
            Request::Translate {
                text,
                endpoint,
                stream,
            } => {
                use wordcel_web::translation::{agent, translate, Settings};
                let settings = Settings {
                    enabled: true,
                    endpoint,
                    stream,
                    model: "test".into(),
                    ..Default::default()
                };
                json!(translate(&agent(), settings, &text, "ja", "en", |_| {})?)
            }
            Request::Audio {
                text,
                reading,
                sources,
                strict,
            } => {
                let db = wordcel_web::audio::Repository::open(&path.join("android.db"))?;
                let clip = db.load(&text, &reading, &sources, strict)?;
                json!([db.sources()?, clip.map(|c| (c.source, c.filename, c.data))])
            }
            Request::Passage { paragraphs } => json!(wordcel_web::region::passage(&paragraphs)),
            Request::Crop { drag, pixels } => json!(drag.crop(pixels)),
            Request::Lookup {
                text,
                language,
                target,
                limit,
                tolerant,
            } => serde_json::to_value(library.lookup(
                &text,
                &language,
                target.as_deref(),
                limit,
                tolerant,
            )?)?,
        };
        serde_json::to_writer(&mut output, &response)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
