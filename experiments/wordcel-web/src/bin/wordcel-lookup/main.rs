mod library;
mod popup_audio;
use std::io::{self, BufRead};
use wordcel_web::Result;

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next().ok_or("Missing operation")?;
    if flag == "--popup-audio" {
        let resources = std::path::PathBuf::from(args.next().ok_or("Missing resources directory")?);
        let settings = std::path::PathBuf::from(args.next().ok_or("Missing settings path")?);
        let profile = args.next().ok_or("Missing profile")?;
        return popup_audio::serve(
            &resources,
            &settings,
            profile.to_str().ok_or("Invalid profile")?,
        );
    }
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
