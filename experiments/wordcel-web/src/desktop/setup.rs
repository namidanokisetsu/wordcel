use super::*;
use wordcel_web::inventory::{recommendations, Recommendation};

pub(super) fn resources() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let base = executable
        .parent()
        .ok_or("Missing application directory.")?;
    #[cfg(target_os = "macos")]
    if let Some(contents) = base.parent().filter(|path| path.ends_with("Contents")) {
        return Ok(contents.join("Resources"));
    }
    Ok(base.join("resources"))
}

pub(super) fn dictionary(language: &str) -> Option<Recommendation> {
    if !matches!(language, "tr" | "ja") {
        return None;
    }
    recommendations(language)
        .into_iter()
        .find(|item| item.matches(&format!("wty-{language}-en")))
}

pub(super) fn install(item: &Recommendation, library: &Path, cancel: &AtomicBool) -> Result<()> {
    let zip = resources()?
        .join("dictionaries")
        .join(format!("wty-{}-en.zip", item.language));
    if !zip.is_file() {
        return Err("Bundled Wiktionary is missing.".into());
    }
    wordcel_web::import::recommended(&zip, library, item, || cancel.load(Ordering::Acquire))?;
    Ok(())
}

pub(super) fn activate(
    app: &mut Desktop,
    library: &Path,
    language: &str,
    name: &str,
    dictionary: Option<&str>,
) -> Result<()> {
    app.reload(library, None)?;
    let existing = app.profiles.iter().find(|id| app.language(id) == language);
    let (id, operation) = if app.language(&app.active) == language {
        (app.active.clone(), "select")
    } else if let Some(id) = existing {
        (id.clone(), "select")
    } else {
        (app.active.clone(), "new")
    };
    let target = if language == "en" { "ja" } else { "en" };
    app.change_profile(
        &id,
        operation,
        name,
        target,
        language,
        Default::default(),
        Default::default(),
    )?;
    if let Some(id) = dictionary {
        let active = &app.active;
        let Some(disabled) = app.settings["dictionaries"][active]["disabled"].as_array() else {
            return Ok(());
        };
        if disabled.iter().any(|value| value == id) {
            let mut next = app.settings.clone();
            next["dictionaries"][active]["disabled"]
                .as_array_mut()
                .unwrap()
                .retain(|value| value != id);
            save(&app.settings_path, &next)?;
            app.search
                .library
                .configure_profile(language, next["dictionaries"].get(active));
            app.settings = next;
        }
    }
    Ok(())
}
