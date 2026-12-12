use crate::Result;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

type Metadata = BTreeMap<String, String>;

#[derive(Serialize, Clone)]
pub struct Pack {
    pub path: PathBuf,
    pub metadata: Metadata,
    pub enabled: bool,
}

impl Pack {
    pub fn value(&self, key: &str) -> &str {
        self.metadata.get(key).map(String::as_str).unwrap_or("")
    }
}

pub struct Library {
    pub packs: Vec<Pack>,
    defaults: Value,
    pub errors: Vec<String>,
    pub(crate) databases: Vec<Connection>,
}

pub(crate) fn legacy_identity(language: &str, title: &str, index: &str) -> String {
    let lang = if language == "cmn" { "zh" } else { language };
    let wiktionary = format!("https://huggingface.co/datasets/daxida/wty-release/resolve/main/latest/dict/{lang}/en/wty-{lang}-en.zip?download=true");
    let wiktionary_title = format!("wty-{lang}-en");
    let mut candidates = vec![];
    if language == "ja" {
        candidates.extend([
            ("JMdict [", "https://github.com/yomidevs/jmdict-yomitan/releases/latest/download/JMdict_english.zip", "", false),
            ("KANJIDIC", "https://github.com/yomidevs/jmdict-yomitan/releases/latest/download/KANJIDIC_english.zip", "", false),
            ("Jiten", "https://api.jiten.moe/api/frequency-list/download", "https://api.jiten.moe/api/frequency-list/index", true),
            ("Wadoku Pitch Accent", "https://github.com/classicsc/wadoku-pitch-dictionary-for-yomitan/releases/latest/download/wadoku-pitch.zip", "https://github.com/classicsc/wadoku-pitch-dictionary-for-yomitan/releases/latest/download/index.json", false),
        ]);
    }
    if include_str!("dictionary_languages.txt")
        .split_whitespace()
        .any(|code| code == language)
    {
        candidates.push((&wiktionary_title, &wiktionary, "", false));
    }
    let mut origin = if index.is_empty() { title } else { index };
    for (name, url, expected, exact) in candidates {
        if (if exact {
            title == name
        } else {
            title.starts_with(name)
        }) && (index.is_empty()
            || index == expected
            || expected.is_empty() && index == format!("{}.json", url.trim_end_matches(".zip")))
        {
            origin = url;
            break;
        }
    }
    format!("{:x}", Sha256::digest(format!("{language}:{origin}")))
}

fn open(path: &Path) -> Result<(Pack, Connection, i128)> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA cache_size=-2048")?;
    let mut metadata: Metadata = db
        .prepare("SELECT key,value FROM metadata")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if metadata.get("schema_version").map(String::as_str) != Some("3") {
        return Err("Unsupported dictionary pack; reimport its ZIP".into());
    }
    let title = metadata.get("title").ok_or("Missing dictionary title")?;
    let language = metadata
        .get("language")
        .ok_or("Missing dictionary language")?;
    if metadata.get("resource_id").is_none_or(String::is_empty) {
        let id = legacy_identity(
            language,
            title,
            metadata.get("index_url").map(String::as_str).unwrap_or(""),
        );
        metadata.insert("resource_id".into(), id);
    }
    let stamp = match metadata.get("imported_at_ns") {
        Some(value) => value.parse()?,
        None => fs::metadata(path)?
            .modified()?
            .duration_since(UNIX_EPOCH)?
            .as_nanos() as i128,
    };
    Ok((
        Pack {
            path: path.into(),
            metadata,
            enabled: true,
        },
        db,
        stamp,
    ))
}

impl Library {
    pub fn open(directory: &Path, preferences: Option<&Value>) -> Result<Self> {
        let saved: Value = fs::read(directory.join("preferences.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let mut errors = Vec::new();
        let mut newest = indexmap::IndexMap::new();
        let files = match fs::read_dir(directory) {
            Ok(entries) => entries
                .map(|e| e.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let mut files: Vec<_> = files
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "sqlite3"))
            .collect();
        files.sort();
        files.sort_by_cached_key(|p| {
            std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok())
        });
        for path in files {
            if path.with_extension("removing").exists() {
                continue;
            }
            match open(&path) {
                Ok((pack, db, stamp)) => {
                    let id = pack.value("resource_id").to_owned();
                    if newest.get(&id).is_some_and(|(_, _, old)| *old >= stamp) {
                        continue;
                    }
                    newest.shift_remove(&id);
                    newest.insert(id, (pack, db, stamp));
                }
                Err(error) => errors.push(format!("{}: {error}", path.display())),
            }
        }
        let (packs, databases) = newest.into_values().map(|(pack, db, _)| (pack, db)).unzip();
        let mut library = Self {
            packs,
            databases,
            errors,
            defaults: saved,
        };
        library.configure(preferences);
        Ok(library)
    }

    pub fn configure(&mut self, preferences: Option<&Value>) {
        let preferences = preferences.unwrap_or(&self.defaults);
        let strings = |key: &str| {
            preferences[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        };
        let order = strings("order");
        let disabled = strings("disabled");
        // A pack and its prepared SQLite statements must move together.
        let mut pairs: Vec<_> = self.packs.drain(..).zip(self.databases.drain(..)).collect();
        for (pack, _) in &mut pairs {
            let name = pack.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            pack.enabled =
                !disabled.contains(&pack.value("resource_id")) && !disabled.contains(&name);
        }
        pairs.sort_by_cached_key(|(pack, _)| {
            let name = pack.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let rank = [pack.value("resource_id"), name]
                .iter()
                .find_map(|k| order.iter().position(|v| v == k));
            (rank.unwrap_or(order.len()), pack.value("title").to_owned())
        });
        for (pack, db) in pairs {
            self.packs.push(pack);
            self.databases.push(db);
        }
    }

    pub fn active(&self, language: &str, target: Option<&str>) -> Vec<usize> {
        self.packs
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.enabled
                    && p.value("language") == language
                    && target.is_none_or(|t| p.value("target_language") == t)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

pub fn remove(
    directory: &Path,
    identity: &str,
    refresh: impl FnOnce() -> Result<()>,
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    let root = directory.canonicalize()?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".import.lock"))?;
    lock.lock()?;
    let mut paths = Vec::new();
    for file in fs::read_dir(&root)? {
        let path = file?.path();
        if path.extension().is_none_or(|e| e != "sqlite3") || path.canonicalize()? != path {
            continue;
        }
        let Ok((pack, _, _)) = open(&path) else {
            continue;
        };
        if pack.value("resource_id") != identity {
            continue;
        }
        let assets = path.with_extension("assets");
        paths.push(path);
        if assets.try_exists()? {
            if assets.canonicalize()? != assets || !assets.is_dir() {
                return Err("Invalid dictionary assets directory.".into());
            }
            paths.push(assets);
        }
    }
    if paths.is_empty() {
        return Err("Dictionary no longer exists.".into());
    }
    let stage = tempfile::Builder::new().prefix(REMOVAL).tempdir_in(&root)?;
    let pending = stage.path().join("pending");
    fs::create_dir(&pending)?;
    let stage = stage.keep();
    let result = (|| -> Result<()> {
        for path in paths
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "sqlite3"))
        {
            use std::io::Write;
            let mut marker = tempfile::NamedTempFile::new_in(&root)?;
            marker.write_all(stage.file_name().unwrap().as_encoded_bytes())?;
            marker.as_file().sync_all()?;
            marker.persist_noclobber(path.with_extension("removing"))?;
        }
        refresh()?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        for path in &paths {
            let target = pending.join(path.file_name().unwrap());
            loop {
                if cancelled() {
                    return Err("Removal cancelled.".into());
                }
                match fs::rename(path, &target) {
                    Ok(()) => break,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::PermissionDenied
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(50))
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
        // One rename commits all revisions before any file can be deleted.
        fs::rename(&pending, stage.join("committed"))?;
        Ok(())
    })();
    restore_markers(&root)?;
    if result.is_err() {
        let _ = fs::remove_dir(pending);
        let _ = fs::remove_dir(stage);
    }
    result
}

const REMOVAL: &str = ".wordcel-remove-";

pub fn recover_library(directory: &Path) -> Result<()> {
    if !directory.join(".import.lock").try_exists()? {
        return Ok(());
    }
    let root = directory.canonicalize()?;
    let lock = fs::File::options()
        .write(true)
        .open(root.join(".import.lock"))?;
    lock.lock()?;
    restore_markers(&root)?;
    // A hot SQLite journal needs a writable connection before normal read-only lookup.
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let journal = entry.path();
        if journal.extension().is_none_or(|e| e != "sqlite3-journal")
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let Some((_, hash)) = journal
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.rsplit_once('-'))
        else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let pack = journal.with_extension("sqlite3");
        if !pack.is_file() || pack.canonicalize()? != pack {
            continue;
        }
        let recovered = Connection::open_with_flags(
            pack,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .and_then(|db| db.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(())));
        if let Err(error) = recovered {
            eprintln!("Dictionary recovery: {error}");
        }
    }
    Ok(())
}

fn restore_markers(root: &Path) -> Result<()> {
    let mut finished = std::collections::BTreeSet::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let marker = entry.path();
        if marker.extension().is_none_or(|e| e != "removing")
            || !entry.file_type()?.is_file()
            || entry.metadata()?.len() > 80
        {
            continue;
        }
        let Ok(name) = String::from_utf8(fs::read(&marker)?) else {
            continue;
        };
        if !name
            .strip_prefix(REMOVAL)
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            continue;
        }
        let stage = root.join(name);
        let pending = stage.join("pending");
        if stage.canonicalize()? != stage {
            return Err("Invalid removal directory.".into());
        }
        let rollback = pending.try_exists()?;
        let files = if rollback {
            pending
        } else {
            stage.join("committed")
        };
        if files.canonicalize()? != files || !files.is_dir() {
            return Err("Invalid recovery directory.".into());
        }
        // Keep the marker until both members are handled, even after a second interruption.
        for ext in ["assets", "sqlite3"] {
            let original = marker.with_extension(ext);
            let moved = files.join(original.file_name().unwrap());
            if !moved.try_exists()? {
                continue;
            }
            if moved.canonicalize()? != moved {
                return Err("Invalid staged dictionary.".into());
            }
            if rollback {
                if original.symlink_metadata().is_ok() {
                    return Err("Dictionary changed during recovery.".into());
                }
                fs::rename(moved, original)?;
            } else if ext == "assets" {
                fs::remove_dir_all(moved)?;
            } else {
                fs::remove_file(moved)?;
            }
        }
        fs::remove_file(marker)?;
        finished.insert((files, stage));
    }
    for (files, stage) in finished {
        let _ = fs::remove_dir(files);
        let _ = fs::remove_dir(stage);
    }
    Ok(())
}
