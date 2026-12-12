use std::{
    fs::{self, File},
    path::Path,
};
use wordcel_web::{import::import, inventory::Library, Result};
use zip::{write::SimpleFileOptions, ZipWriter};

fn archive(path: &Path, definition: &str) -> Result<()> {
    named_archive(path, definition, "Test", "en")
}

fn named_archive(path: &Path, definition: &str, title: &str, lang: &str) -> Result<()> {
    let mut zip = ZipWriter::new(File::create(path)?);
    let options = SimpleFileOptions::default();
    zip.start_file("index.json", options)?;
    serde_json::to_writer(
        &mut zip,
        &serde_json::json!({"title":title,"format":3,"sourceLanguage":lang}),
    )?;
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

#[test]
fn replace_renamed_resource() -> Result<()> {
    use wordcel_web::import::install;
    let root = tempfile::tempdir()?;
    let dir = root.path().join("packs");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let old = import(&source, &dir, None, || false)?;
    let opened = Library::open(&dir, None)?;
    let id = opened.packs[0].value("resource_id");
    let replace = || install(&source, &dir, None, Some(&opened.packs[0]), || false);
    named_archive(&source, "second", "New", "ja")?;
    assert!(replace().unwrap_err().to_string().contains("same language"));
    named_archive(&source, "second", "New", "en")?;
    let mut required = opened.packs[0].clone();
    for (field, value, error) in [
        ("pitches", "1", "pitches"),
        ("target_language", "fr", "definition language"),
    ] {
        required.metadata.insert(field.into(), value.into());
        assert!(install(&source, &dir, None, Some(&required), || false)
            .unwrap_err()
            .to_string()
            .contains(error));
        required.metadata.remove(field);
        assert_eq!(Library::open(&dir, None)?.packs[0].path, old);
    }
    let path = replace()?;
    assert_eq!(path, replace()?);
    assert!(old.exists());
    let latest = Library::open(&dir, Some(&serde_json::json!({"disabled":[id]})))?;
    assert_eq!(latest.packs.len(), 1);
    assert!(!latest.packs[0].enabled);
    assert_eq!(latest.packs[0].value("title"), "New");
    named_archive(&source, "third", "Different", "en")?;
    import(&source, &dir, None, || false)?;
    assert!(replace()
        .unwrap_err()
        .to_string()
        .contains("another dictionary"));
    Ok(())
}

#[test]
fn interrupted_publication_preserves_previous_pack() -> Result<()> {
    const CHILD: &str = "WORDCEL_TEST_INTERRUPTED_IMPORT";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        let dir = root.join("packs");
        import(&root.join("test.zip"), &dir, None, || {
            // Exit under the publication lock without running any destructors.
            if dir.join(".import.lock").exists() {
                std::process::exit(42);
            }
            false
        })?;
        panic!("Publication checkpoint missed");
    }
    let root = tempfile::tempdir()?;
    let dir = root.path().join("packs");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let original = import(&source, &dir, None, || false)?;
    let bytes = fs::read(&original)?;
    fs::remove_file(dir.join(".import.lock"))?;
    archive(&source, "second")?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "interrupted_publication_preserves_previous_pack"])
        .env(CHILD, root.path())
        .status()?;
    assert_eq!(status.code(), Some(42));
    let library = Library::open(&dir, None)?;
    assert!(library.errors.is_empty());
    assert_eq!(library.packs.len(), 1);
    assert_eq!(library.packs[0].path, original);
    assert_eq!(fs::read(&original)?, bytes);
    let next = import(&source, &dir, None, || false)?;
    assert_ne!(original, next);
    assert_eq!(Library::open(&dir, None)?.packs[0].path, next);
    Ok(())
}

#[test]
fn interrupted_removal_restores_media_and_database() -> Result<()> {
    use wordcel_web::inventory::{recover_library, remove};
    const CHILD: &str = "WORDCEL_TEST_INTERRUPTED_REMOVAL";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = Path::new(&path);
        let dir = path.parent().unwrap();
        let id = Library::open(dir, None)?.packs[0]
            .value("resource_id")
            .to_owned();
        remove(
            dir,
            &id,
            || Ok(()),
            || {
                if !path.exists() {
                    std::process::exit(42);
                }
                false
            },
        )?;
        panic!("Removal checkpoint missed");
    }
    let root = tempfile::tempdir()?;
    let dir = root.path().join("packs");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let original = import(&source, &dir, None, || false)?;
    let bytes = fs::read(&original)?;
    let assets = original.with_extension("assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("one.png"), b"fixture")?;
    let unrelated = dir.join("other.removing");
    fs::write(&unrelated, b"")?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "interrupted_removal_restores_media_and_database"])
        .env(CHILD, &original)
        .status()?;
    assert_eq!(status.code(), Some(42));
    assert!(Library::open(&dir, None)?.packs.is_empty());
    assert!(!original.exists());
    fs::write(&original, b"other writer")?;
    assert!(recover_library(&dir).is_err());
    assert_eq!(fs::read(&original)?, b"other writer");
    fs::remove_file(&original)?;
    recover_library(&dir)?;
    recover_library(&dir)?;
    assert!(unrelated.exists());
    assert_eq!(Library::open(&dir, None)?.packs[0].path, original);
    assert_eq!(fs::read(original)?, bytes);
    assert_eq!(fs::read(assets.join("one.png"))?, b"fixture");
    Ok(())
}

#[test]
fn media_requires_a_declared_local_png_in_an_enabled_pack() -> Result<()> {
    use wordcel_web::media::Images;
    let root = tempfile::tempdir()?;
    let dir = root.path().join("packs");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let db = import(&source, &dir, None, || false)?;
    let assets = db.with_extension("assets");
    fs::create_dir(&assets)?;
    let name = format!("{}.png", "0".repeat(64));
    let image = assets.join(&name);
    image::RgbaImage::new(48, 32).save(&image)?;
    let uri = format!(
        "wordcel-image:/{}/{name}",
        db.file_stem().unwrap().to_string_lossy()
    );
    let mut library = Library::open(&dir, None)?;
    let mut resolver = Images::default();
    let mut resolve = |lib: &Library| {
        resolver.resolve(
            lib,
            [
                uri.clone(),
                "file:///private.png".into(),
                "https://invalid/img".into(),
                "wordcel-image:/../outside.png".into(),
            ]
            .into(),
        )
    };
    assert!(resolve(&library).is_empty());
    let pack = &mut library.packs[0];
    pack.metadata
        .insert("image_files".into(), serde_json::json!([name]).to_string());
    let images = resolve(&library);
    assert_eq!(images.len(), 1);
    assert!(images[&uri].starts_with("data:image/png;base64,"));
    library.packs[0].enabled = false;
    assert!(resolve(&library).is_empty());
    library.packs[0].enabled = true;
    fs::write(&image, b"broken")?;
    assert!(resolve(&library).is_empty());
    fs::remove_file(image)?;
    assert!(resolve(&library).is_empty());
    Ok(())
}

#[test]
fn committed_removal_cleans_only_marked_members() -> Result<()> {
    use wordcel_web::inventory::recover_library;
    let root = tempfile::tempdir()?;
    let dir = root.path().join("packs");
    let source = root.path().join("test.zip");
    archive(&source, "first")?;
    let original = import(&source, &dir, None, || false)?;
    let stage = ".wordcel-remove-abc123";
    let committed = dir.join(stage).join("committed");
    fs::create_dir_all(&committed)?;
    let old = committed.join(original.file_name().unwrap());
    fs::rename(&original, &old)?;
    let assets = old.with_extension("assets");
    fs::create_dir(&assets)?;
    fs::write(assets.join("one.png"), b"fixture")?;
    let marker = original.with_extension("removing");
    fs::write(&marker, stage)?;
    fs::write(committed.join("unrelated"), b"keep")?;
    fs::write(&original, b"new file")?;
    recover_library(&dir)?;
    recover_library(&dir)?;
    assert!(!old.exists() && !marker.exists() && !assets.exists());
    assert_eq!(fs::read(committed.join("unrelated"))?, b"keep");
    assert_eq!(fs::read(original)?, b"new file");
    Ok(())
}

#[test]
fn interrupted_image_repair_can_retry_with_a_live_reader() -> Result<()> {
    use std::io::Write;
    const CHILD: &str = "WORDCEL_TEST_IMAGE_REPAIR";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = Path::new(&path);
        let assets = path.with_extension("assets");
        let dir = path.parent().unwrap();
        import(&dir.join("media.zip"), dir, None, || {
            if fs::read_dir(&assets).unwrap().count() == 1 {
                std::process::exit(42);
            }
            false
        })?;
        panic!("Media checkpoint missed");
    }
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let source = dir.join("media.zip");
    let mut zip = ZipWriter::new(File::create(&source)?);
    let options = SimpleFileOptions::default();
    zip.start_file("index.json", options)?;
    zip.write_all(br#"{"title":"Images","format":3,"sourceLanguage":"en"}"#)?;
    for (n, name) in ["a.png", "b.png"].iter().enumerate() {
        zip.start_file(format!("term_bank_{}.json", n + 1), options)?;
        serde_json::to_writer(
            &mut zip,
            &serde_json::json!([[name,"","","",0,
            [{"type":"image","path":name}],0,""]]),
        )?;
        zip.start_file(*name, options)?;
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(1 + n as u32, 4).write_to(&mut bytes, image::ImageFormat::Png)?;
        zip.write_all(bytes.get_ref())?;
    }
    zip.finish()?;
    let original = import(&source, dir, None, || false)?;
    let bytes = fs::read(&original)?;
    let library = Library::open(dir, None)?;
    let assets = original.with_extension("assets");
    let expected: Vec<_> = fs::read_dir(&assets)?.map(|e| e.unwrap().path()).collect();
    assert_eq!(expected.len(), 2);
    for file in &expected {
        fs::remove_file(file)?;
    }
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "interrupted_image_repair_can_retry_with_a_live_reader",
        ])
        .env(CHILD, &original)
        .status()?;
    assert_eq!(status.code(), Some(42));
    assert_eq!(fs::read(&original)?, bytes);
    assert_eq!(fs::read_dir(&assets)?.count(), 1);
    assert_eq!(import(&source, dir, None, || false)?, original);
    assert_eq!(library.packs[0].value("images"), "2");
    let mut widths: Vec<_> = expected
        .iter()
        .map(|p| image::open(p).unwrap().width())
        .collect();
    widths.sort();
    assert_eq!(widths, [1, 2]);
    Ok(())
}

#[test]
fn interrupted_sqlite_backup_reopens_previous_revision() -> Result<()> {
    use rusqlite::Connection;
    const CHILD: &str = "WORDCEL_TEST_INTERRUPTED_BACKUP";
    if let Some(path) = std::env::var_os(CHILD) {
        let path = Path::new(&path);
        let dir = path.parent().unwrap();
        let journal = path.with_extension("sqlite3-journal");
        import(&dir.join("test.zip"), dir, None, || {
            if journal.metadata().is_ok_and(|s| s.len() > 2 * 1024 * 1024) {
                std::process::exit(42);
            }
            false
        })?;
        panic!("Backup checkpoint missed");
    }
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let source = dir.join("test.zip");
    archive(&source, &" ".repeat(4 * 1024 * 1024))?;
    let path = import(&source, dir, None, || false)?;
    Connection::open(&path)?.execute_batch(
        "DELETE FROM metadata WHERE key='definition_tags_version';
         UPDATE metadata SET value='previous' WHERE key='revision';",
    )?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "interrupted_sqlite_backup_reopens_previous_revision",
        ])
        .env(CHILD, &path)
        .status()?;
    assert_eq!(status.code(), Some(42));
    let journal = path.with_extension("sqlite3-journal");
    let before = fs::read(&journal)?;
    drop(Library::open(dir, None)?);
    assert_eq!(fs::read(&journal)?, before);
    wordcel_web::inventory::recover_library(dir)?;
    assert!(!journal.exists());
    let opened = Library::open(dir, None)?;
    assert!(opened.errors.is_empty(), "{:?}", opened.errors);
    assert_eq!(opened.packs[0].value("revision"), "previous");
    import(&source, dir, None, || false)?;
    assert_eq!(
        Library::open(dir, None)?.packs[0].value("definition_tags_version"),
        "1"
    );
    Ok(())
}
