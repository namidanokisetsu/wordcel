mod library;
use serde::Deserialize;
use std::io::{self, BufRead, Write};
use wordcel_web::{forms, gloss_sql, open_packs, read_entries, Result, FOLDED};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Lookup {
    Deconjugate {
        text: String,
    },
    Forms {
        keys: Vec<String>,
        language: String,
        folded_key: Option<String>,
    },
    Folded {
        keys: Vec<String>,
    },
    ExactGloss {
        query: String,
        plain: String,
    },
}

#[derive(Deserialize)]
struct Request {
    #[serde(flatten)]
    lookup: Lookup,
    packs: Vec<usize>,
    limit: i64,
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(flag) = args.next() {
        #[cfg(any(windows, target_os = "macos"))]
        if flag == "--ocr" {
            let language = args
                .next()
                .ok_or("Missing language")?
                .into_string()
                .map_err(|_| "Invalid language")?;
            let engine = wordcel_web::ocr::Recognizer::new(&language)?;
            for path in args {
                println!(
                    "{}",
                    serde_json::to_string(&engine.scan(image::open(path)?)?)?
                );
            }
            return Ok(());
        }
        if flag == "--history" {
            let path = std::path::PathBuf::from(args.next().ok_or("Missing history path")?);
            let mut store = wordcel_web::history::Store::open(&path)?;
            for line in io::stdin().lock().lines() {
                let mut request: serde_json::Value = serde_json::from_str(&line?)?;
                if let Some(time) = request["timestamp"].as_f64() {
                    store.record(&serde_json::from_value(request["visit"].take())?, time)?;
                }
                if let Some(id) = request["delete"].as_i64() {
                    store.delete(Some(id), None)?;
                }
                if let Some(time) = request["before"].as_f64() {
                    store.delete(None, Some(time))?;
                }
                let rows = store.search(
                    request["query"].as_str().unwrap_or_default(),
                    request["language"].as_str().unwrap_or_default(),
                    0,
                    100,
                    || Ok(serde_json::from_value(request["forms"].clone()).unwrap_or_default()),
                )?;
                println!("{rows}");
            }
            return Ok(());
        }
        if flag == "--import" {
            let directory = std::path::PathBuf::from(args.next().ok_or("Missing directory")?);
            let archive = std::path::PathBuf::from(args.next().ok_or("Missing archive")?);
            let path = wordcel_web::import::import(&archive, &directory, None, || false)?;
            println!("{}", path.display());
            return Ok(());
        }
        if flag != "--library" {
            return Err("Expected --library DIRECTORY".into());
        }
        return library::serve(&std::path::PathBuf::from(
            args.next().ok_or("Missing library directory")?,
        ));
    }
    let mut input = io::stdin().lock().lines();
    let paths = input.next().ok_or("Missing pack list")??;
    let packs = open_packs(serde_json::from_str(&paths)?)?;
    let rules = wordcel_web::deconjugator::Deconjugator::bundled();
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "null")?;
    out.flush()?;
    for line in input {
        let Request {
            lookup,
            packs: selected,
            limit,
        } = serde_json::from_str(&line?)?;
        match lookup {
            Lookup::Deconjugate { text } => {
                serde_json::to_writer(&mut out, &rules.deconjugate(&text))?
            }
            Lookup::Forms {
                keys,
                language,
                folded_key,
            } => serde_json::to_writer(
                &mut out,
                &forms::lookup(
                    &packs,
                    &selected,
                    keys,
                    language == "tr",
                    limit,
                    folded_key.as_deref(),
                )?,
            )?,
            Lookup::Folded { keys } => {
                let mut groups = Vec::with_capacity(keys.len());
                for key in keys {
                    groups.push(read_entries(&packs, &selected, FOLDED, &[&key, &limit])?);
                }
                serde_json::to_writer(&mut out, &groups)?;
            }
            Lookup::ExactGloss { query, plain } => serde_json::to_writer(
                &mut out,
                &read_entries(
                    &packs,
                    &selected,
                    &gloss_sql(true),
                    &[&query, &plain, &limit],
                )?,
            )?,
        }
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
