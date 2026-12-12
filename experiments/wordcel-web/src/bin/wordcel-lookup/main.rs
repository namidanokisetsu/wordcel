mod library;
use std::io::{self, BufRead};
use wordcel_web::Result;

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next().ok_or("Missing operation")?;
    if flag == "--deconjugate" {
        let rules = wordcel_web::deconjugator::Deconjugator::bundled();
        for line in io::stdin().lock().lines() {
            let text: String = serde_json::from_str(&line?)?;
            println!("{}", serde_json::to_string(&rules.deconjugate(&text))?);
        }
        return Ok(());
    }
    #[cfg(any(windows, target_os = "macos"))]
    if flag == "--paddle" {
        use wordcel_web::ocr::paddle;
        paddle::prepare()?;
        for path in args {
            println!(
                "{}",
                serde_json::to_string(&paddle::scan(image::open(path)?)?)?
            );
        }
        return Ok(());
    }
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
    library::serve(&std::path::PathBuf::from(
        args.next().ok_or("Missing library directory")?,
    ))
}
