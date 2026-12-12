use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
use wordcel_web::{import::import, inventory::Library, Result};
use zip::{write::SimpleFileOptions, ZipWriter};

fn archive(path: &Path, definition: &str) -> Result<()> {
    let mut zip = ZipWriter::new(File::create(path)?);
    let options = SimpleFileOptions::default();
    zip.start_file("index.json", options)?;
    zip.write_all(br#"{"title":"Test","format":3,"sourceLanguage":"en"}"#)?;
    zip.start_file("term_bank_1.json", options)?;
    serde_json::to_writer(
        &mut zip,
        &serde_json::json!([["one", "", "", "", 0, [definition], 0, ""]]),
    )?;
    zip.finish()?;
    Ok(())
}

#[test]
fn cancel_during_publication_then_retry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let directory = root.path().join("dictionaries");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let original = import(&source, &directory, None, || false)?;
    let bytes = fs::read(&original)?;
    let opened = Library::open(&directory, None)?;
    fs::remove_file(directory.join(".import.lock"))?;
    archive(&source, "second")?;
    let err = import(&source, &directory, None, || {
        directory.join(".import.lock").exists()
    })
    .unwrap_err();
    assert!(err.to_string().contains("cancelled"));
    assert_eq!(fs::read(&original)?, bytes);
    assert_eq!(fs::read_dir(&directory)?.count(), 2);
    assert_eq!(Library::open(&directory, None)?.packs[0].path, original);
    let updated = import(&source, &directory, None, || false)?;
    assert_ne!(original, updated);
    assert_eq!(opened.packs[0].path, original);
    assert_eq!(Library::open(&directory, None)?.packs[0].path, updated);
    let id = opened.packs[0].value("resource_id").to_owned();
    drop(opened);
    let assets = original.with_extension("assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("test.png"), b"fixture")?;
    let hidden = || -> Result<()> {
        assert!(Library::open(&directory, None)?.packs.is_empty());
        Ok(())
    };
    let failed = wordcel_web::inventory::remove(&directory, &id, hidden, || !original.exists());
    assert!(failed.is_err());
    assert!(original.exists() && updated.exists() && assets.exists());
    wordcel_web::inventory::remove(&directory, &id, hidden, || false)?;
    assert!(!original.exists() && !updated.exists() && !assets.exists());
    assert_eq!(fs::read_dir(&directory)?.count(), 1);
    Ok(())
}
