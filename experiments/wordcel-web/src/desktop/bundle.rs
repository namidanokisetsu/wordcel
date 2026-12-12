use super::*;
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

#[derive(Deserialize, Serialize)]
struct Manifest {
    schema: u8,
    platform: String,
    units: Vec<Unit>,
}
#[derive(Deserialize, Serialize)]
struct Unit {
    root: String,
    path: String,
    directory: bool,
    files: Vec<Item>,
}
#[derive(Deserialize, Serialize)]
struct Item {
    path: String,
    size: u64,
    sha256: String,
    executable: bool,
}

fn platform() -> &'static str {
    if cfg!(windows) {
        "win32-amd64"
    } else if cfg!(target_arch = "aarch64") {
        "darwin-arm64"
    } else {
        "darwin-x86_64"
    }
}
fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err("Transfer cancelled.".into());
    }
    Ok(())
}
fn copy(mut from: impl Read, mut to: impl Write, cancel: &AtomicBool) -> Result<(u64, String)> {
    let mut buffer = vec![0; 1024 * 1024];
    let mut hash = Sha256::new();
    let mut size = 0;
    loop {
        check(cancel)?;
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        to.write_all(&buffer[..n])?;
        size += n as u64;
    }
    Ok((size, format!("{:x}", hash.finalize())))
}
fn name(path: &Path) -> Result<String> {
    Ok(path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("Invalid dictionary name.")?
        .into())
}
fn snapshot(source: &Path, target: &Path, cancel: &AtomicBool) -> Result<()> {
    let db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut dest = Connection::open(target)?;
    let backup = Backup::new(&db, &mut dest)?;
    loop {
        check(cancel)?;
        match backup.step(256)? {
            StepResult::Done => return Ok(()),
            StepResult::More => continue,
            _ => return Err("Dictionary is busy.".into()),
        }
    }
}

fn export(library: &Path, path: &Path, cancel: &AtomicBool) -> Result<()> {
    let parent = path.parent().ok_or("Invalid export location.")?;
    if parent.canonicalize()?.starts_with(library.canonicalize()?)
        || path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case("zip"))
    {
        return Err("Choose a ZIP outside the dictionary folder.".into());
    }
    let packs = Library::open(library, None)?;
    if packs.packs.is_empty() {
        return Err("No dictionaries installed.".into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    let mut archive = ZipWriter::new(temp.as_file_mut());
    let mut manifest = Manifest {
        schema: 1,
        platform: platform().into(),
        units: vec![],
    };
    let opts = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1));
    for pack in packs.packs {
        let stage = tempfile::tempdir_in(parent)?;
        let db = stage.path().join("file");
        snapshot(&pack.path, &db, cancel)?;
        for source in [pack.path.with_extension("assets"), pack.path] {
            if !source.try_exists()? {
                continue;
            }
            if source.is_symlink() {
                return Err("Linked dictionary.".into());
            }
            let directory = source.is_dir();
            let paths = if directory {
                fs::read_dir(&source)?
                    .map(|e| e.map(|v| v.path()))
                    .collect::<std::io::Result<Vec<_>>>()?
            } else {
                vec![db.clone()]
            };
            let mut unit = Unit {
                root: "library".into(),
                path: name(&source)?,
                directory,
                files: vec![],
            };
            for file in paths {
                if !file.is_file() || file.is_symlink() {
                    return Err("Invalid dictionary media.".into());
                }
                let path = name(&file)?;
                archive.start_file(
                    format!("resources/{}/{path}", manifest.units.len()),
                    opts.large_file(fs::metadata(&file)?.len() >= 4_000_000_000),
                )?;
                let (size, sha256) = copy(fs::File::open(file)?, &mut archive, cancel)?;
                unit.files.push(Item {
                    path,
                    size,
                    sha256,
                    executable: false,
                });
            }
            manifest.units.push(unit);
        }
    }
    archive.start_file("manifest.json", opts)?;
    serde_json::to_writer(&mut archive, &manifest)?;
    archive.finish()?.sync_all()?;
    check(cancel)?;
    temp.persist(path)?;
    Ok(())
}

fn import(library: &Path, path: &Path, cancel: &AtomicBool) -> Result<()> {
    let mut archive = ZipArchive::new(fs::File::open(path)?)?;
    let manifest: Manifest = {
        let entry = archive.by_name("manifest.json")?;
        if entry.size() > 16 * 1024 * 1024 {
            return Err("Resource manifest too large.".into());
        }
        serde_json::from_reader(entry.take(16 * 1024 * 1024))?
    };
    if manifest.schema != 1 || manifest.platform != platform() {
        return Err("Incompatible resource archive.".into());
    }
    let stage = tempfile::tempdir_in(library)?;
    let mut plan = vec![];
    let mut targets = IndexSet::new();
    let media = regex::Regex::new(r"^[0-9a-f]{64}\.png$")?;
    let mut dbs = 0;
    for (index, unit) in manifest.units.into_iter().enumerate() {
        if unit.root != "library" {
            continue;
        }
        let filename = &unit.path;
        if filename.starts_with('.')
            || filename.contains(['/', '\\', ':', '\0'])
            || !filename.ends_with(if unit.directory {
                ".assets"
            } else {
                ".sqlite3"
            })
            || !targets.insert(filename.to_lowercase())
        {
            return Err("Invalid dictionary destination.".into());
        }
        if !unit.directory {
            if unit.files.len() != 1 || unit.files[0].path != "file" {
                return Err("Invalid dictionary file.".into());
            }
            dbs += 1;
        }
        let dest = library.join(filename);
        let staged = stage.path().join(filename);
        if unit.directory {
            fs::create_dir(&staged)?
        }
        for item in unit.files {
            if item.executable || unit.directory && !media.is_match(&item.path) {
                return Err("Invalid dictionary asset.".into());
            }
            let entry = archive.by_name(&format!("resources/{index}/{}", item.path))?;
            if !entry.is_file() || entry.is_symlink() || entry.size() != item.size {
                return Err("Invalid dictionary archive.".into());
            }
            let output = if unit.directory {
                staged.join(&item.path)
            } else {
                staged.clone()
            };
            let (size, digest) = copy(
                entry.take(item.size.saturating_add(1)),
                fs::File::create_new(output)?,
                cancel,
            )?;
            if size != item.size || digest != item.sha256 {
                return Err("Dictionary checksum mismatch.".into());
            }
            if dest.try_exists()? {
                let existing = if unit.directory {
                    dest.join(&item.path)
                } else {
                    dest.clone()
                };
                if dest.is_symlink()
                    || existing.is_symlink()
                    || !existing.is_file()
                    || copy(fs::File::open(&existing)?, std::io::sink(), cancel)?.1 != digest
                {
                    return Err(
                        format!("{filename} already exists with different contents.").into(),
                    );
                }
            }
        }
        if !dest.try_exists()? {
            plan.push((!unit.directory, staged, dest))
        }
    }
    if dbs == 0 {
        return Err("No dictionaries in this archive.".into());
    }
    if targets
        .iter()
        .filter(|s| s.ends_with(".assets"))
        .any(|s| !targets.contains(&format!("{}.sqlite3", s.trim_end_matches(".assets"))))
    {
        return Err("Missing dictionary for media.".into());
    }
    let test = Library::open(stage.path(), None)?;
    if !test.errors.is_empty() || test.packs.len() != dbs {
        return Err("Invalid dictionary packs.".into());
    }
    drop(test);
    check(cancel)?;
    plan.sort_by_key(|item| item.0);
    for (i, (database, from, to)) in plan.iter().enumerate() {
        let publish = if *database {
            fs::hard_link(from, to)
        } else if to.exists() || to.is_symlink() {
            Err(std::io::ErrorKind::AlreadyExists.into())
        } else {
            fs::rename(from, to)
        };
        if let Err(e) = publish {
            for (file, staged, published) in plan[..i].iter().rev() {
                if *file {
                    let _ = fs::remove_file(published);
                } else {
                    let _ = fs::rename(published, staged);
                }
            }
            return Err(e.into());
        }
    }
    Ok(())
}
pub(super) fn transfer(
    directory: &Path,
    path: &Path,
    exporting: bool,
    cancel: &AtomicBool,
) -> Result<()> {
    fs::create_dir_all(directory)?;
    let lock = fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(directory.join(".import.lock"))?;
    lock.try_lock().map_err(|_| "Another import is running.")?;
    if exporting {
        export(directory, path, cancel)
    } else {
        import(directory, path, cancel)
    }
}

#[test]
fn dictionary_transfer() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let src = root.join("src");
    let dst = root.join("dst");
    let zip = root.join("pack.zip");
    let cancel = AtomicBool::new(false);
    fs::create_dir(&src)?;
    Connection::open(src.join("en.sqlite3"))?.execute_batch("CREATE TABLE metadata(key,value);INSERT INTO metadata VALUES('schema_version','3'),('language','en'),('title','Words');")?;
    fs::write(src.join("preferences.json"), "private")?;
    let asset = PathBuf::from("en.assets").join(format!("{}.png", "b".repeat(64)));
    fs::create_dir(src.join("en.assets"))?;
    fs::write(src.join(&asset), b"image")?;
    transfer(&src, &zip, true, &cancel)?;
    assert!(transfer(&dst, &zip, false, &AtomicBool::new(true)).is_err());
    assert!(!dst.join("en.sqlite3").exists());
    transfer(&dst, &zip, false, &cancel)?;
    transfer(&dst, &zip, false, &cancel)?;
    assert!(!dst.join("preferences.json").exists());
    assert_eq!(fs::read(dst.join(&asset))?, b"image");
    fs::write(dst.join(&asset), b"local")?;
    assert!(transfer(&dst, &zip, false, &cancel).is_err());
    assert_eq!(fs::read(dst.join(&asset))?, b"local");
    Ok(())
}

#[test]
#[ignore = "uses the pinned resource archive fixture"]
fn reference_transfer() -> Result<()> {
    let root = PathBuf::from(std::env::var("WORDCEL_BUNDLE_FIXTURE")?);
    let cancel = AtomicBool::new(false);
    let dst = root.join("rust");
    transfer(&dst, &root.join("qt.zip"), false, &cancel)?;
    transfer(&dst, &root.join("rust.zip"), true, &cancel)
}
