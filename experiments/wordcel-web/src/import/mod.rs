mod metadata;
mod terms;
mod thumbnail;
use crate::{inventory::legacy_identity, Result};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub(crate) use terms::gloss;
use zip::ZipArchive;

struct Archive {
    zip: ZipArchive<File>,
    warnings: BTreeSet<String>,
    images: BTreeMap<String, Option<(String, u32, u32)>>,
    stage: tempfile::TempDir,
    stem: String,
}

struct Rows<F>(F);

impl<'de, F: FnMut(Vec<Value>) -> Result<()>> serde::de::Visitor<'de> for Rows<F> {
    type Value = Result<()>;

    fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        out.write_str("a dictionary bank")
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(
        mut self,
        mut rows: A,
    ) -> std::result::Result<Self::Value, A::Error> {
        while let Some(row) = rows.next_element()? {
            if let Err(error) = (self.0)(row) {
                return Ok(Err(error));
            }
        }
        Ok(Ok(()))
    }
}

impl Archive {
    fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.extract(name, max, &mut bytes, &|| Ok(()))?;
        Ok(bytes)
    }

    fn extract(
        &mut self,
        name: &str,
        max: u64,
        output: &mut impl std::io::Write,
        check: &impl Fn() -> Result<()>,
    ) -> Result<()> {
        let mut file = self.zip.by_name(name)?;
        let size = file.size();
        if size > max {
            return Err("Dictionary asset is too large".into());
        }
        let mut written = 0;
        let mut buffer = vec![0; 65536];
        loop {
            check()?;
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    written += n as u64;
                    if written > size {
                        return Err("Invalid dictionary member size.".into());
                    }
                    output.write_all(&buffer[..n])?;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::InvalidData
                        && e.to_string() == "Invalid checksum" =>
                {
                    self.warnings.insert(name.into());
                    break;
                }
                Err(e) => return Err(e.into()),
            }
        }
        if written != size {
            return Err("Truncated dictionary member".into());
        }
        Ok(())
    }

    fn image(&mut self, name: &str) -> Result<Option<(String, u32, u32)>> {
        let Ok(raw) = self.read(name, 20 * 1024 * 1024) else {
            return Ok(None);
        };
        let Some(img) = decode_image(&raw) else {
            return Ok(None);
        };
        let img = thumbnail::thumbnail(img);
        let file = format!("{:x}.png", Sha256::digest(name.as_bytes()));
        img.save(self.stage.path().join(&file))?;
        Ok(Some((file, img.width(), img.height())))
    }

    fn prepare(&mut self, node: &mut Value) -> Result<()> {
        if let Some(children) = node.as_array_mut() {
            for child in children {
                self.prepare(child)?;
            }
        } else if node.is_object() {
            if node["type"] == "image" || node["tag"] == "img" {
                if let Some(name) = node["path"].as_str() {
                    if !name.starts_with('/')
                        && !name.contains(['\\', ':'])
                        && !name.split('/').any(|p| p == "..")
                        && image_path(name)
                    {
                        if !self.images.contains_key(name) {
                            let asset = self.image(name)?;
                            self.images.insert(name.into(), asset);
                        }
                        if let Some((file, w, h)) = &self.images[name] {
                            node["path"] = format!("wordcel-image:/{}/{file}", self.stem).into();
                            node["width"] = (*w).into();
                            node["height"] = (*h).into();
                        }
                    }
                }
            }
            if let Some(child) = node.get_mut("content") {
                self.prepare(child)?;
            }
        }
        Ok(())
    }

    fn banks(
        &mut self,
        db: &Connection,
        lang: &str,
        check: &impl Fn() -> Result<()>,
    ) -> Result<()> {
        let mut tags = terms::Tags::new();
        let mut writer = terms::Writer::new(db)?;
        for prefix in ["tag_bank_", "term_bank_", "term_meta_bank_", "kanji_bank_"] {
            let mut banks: Vec<_> = self
                .zip
                .file_names()
                .filter_map(|s| {
                    let n = s
                        .strip_prefix(prefix)?
                        .strip_suffix(".json")?
                        .parse::<u64>()
                        .ok()?;
                    Some((n, s.to_owned()))
                })
                .collect();
            banks.sort_by_key(|b| b.0);
            for (_, name) in banks {
                check()?;
                // Release the ZIP reader before resolving images from this same archive.
                let mut bank = tempfile::spooled_tempfile_in(4 * 1024 * 1024, self.stage.path());
                self.extract(&name, u64::MAX, &mut bank, check)?;
                bank.rewind()?;
                let mut json = serde_json::Deserializer::from_reader(std::io::BufReader::new(bank));
                serde::Deserializer::deserialize_seq(
                    &mut json,
                    Rows(|mut row: Vec<Value>| {
                        check()?;
                        match prefix {
                            "tag_bank_" => {
                                if let [Value::String(tag), category, _, Value::String(label), ..] =
                                    row.as_slice()
                                {
                                    let description = if label.is_empty() { tag } else { label };
                                    tags.insert(
                                        tag.clone(),
                                        (
                                            description.clone(),
                                            category.as_str().unwrap_or("").into(),
                                        ),
                                    );
                                }
                            }
                            "term_bank_" => {
                                if let Some(defs) = row.get_mut(5) {
                                    self.prepare(defs)?;
                                }
                                writer.insert(&mut row, lang, &tags)?;
                            }
                            "term_meta_bank_" => metadata::term_meta(db, &row, lang)?,
                            _ => metadata::kanji(db, &row)?,
                        }
                        Ok(())
                    }),
                )??;
                json.end()?;
            }
        }
        Ok(())
    }
}

fn decode_image(raw: &[u8]) -> Option<image::DynamicImage> {
    use av1oxide::avif;
    const MAX_PIXELS: u64 = 40_000_000;
    if avif::probe(raw) {
        let config = avif::AvifDecodeConfig {
            n_threads: 1,
            max_pixels: MAX_PIXELS,
            allocation_limit: Some(512 * 1024 * 1024),
            ..Default::default()
        };
        let pixels = avif::decode_with(raw, &config).ok()?.to_rgba8().ok()?;
        return image::RgbaImage::from_raw(pixels.width, pixels.height, pixels.pixels)
            .map(image::DynamicImage::ImageRgba8);
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(raw))
        .with_guessed_format()
        .ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    image::load_from_memory(raw).ok()
}

fn image_path(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "bmp", "webp", "gif", "avif"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

fn current(
    dest: &Path,
    lang: &str,
    digest: &str,
    replacement: Option<&str>,
    has_images: bool,
) -> Result<bool> {
    if !dest.try_exists()? {
        return Ok(false);
    }
    let directory = dest.parent().unwrap().canonicalize()?;
    if dest.canonicalize()? != directory.join(dest.file_name().unwrap()) {
        return Err("Invalid dictionary path.".into());
    }
    let db = Connection::open_with_flags(dest, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let fields = db
        .prepare("SELECT key,value FROM metadata")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    let field = |key: &str| fields.get(key).map(String::as_str).unwrap_or("");
    if field("sha256") != digest || field("language") != lang {
        return Err("Dictionary identity mismatch.".into());
    }
    if let Some(expected) = replacement {
        let actual = if field("resource_id").is_empty() {
            legacy_identity(lang, field("title"), field("index_url"))
        } else {
            field("resource_id").to_owned()
        };
        if expected != actual {
            return Err("This ZIP is already installed as another dictionary.".into());
        }
    }
    if field("schema_version") != "3"
        || field("definition_tags_version") != "1"
        || (lang == "ar"
            && (field("form_metadata_version") != "1" || field("arabic_alias_version") != "1"))
    {
        return Ok(false);
    }
    if !has_images {
        return Ok(true);
    }
    if field("media_version") != "1" || fields.get("image_failures").is_some_and(|n| n != "0") {
        return Ok(false);
    }
    let Ok(files) = serde_json::from_str::<Vec<String>>(field("image_files")) else {
        return Ok(false);
    };
    if Some(files.len()) != field("images").parse().ok() {
        return Ok(false);
    }
    let assets = directory.join(dest.with_extension("assets").file_name().unwrap());
    let pattern = Regex::new(r"^[0-9a-f]{64}\.png$")?;
    for name in files {
        if !pattern.is_match(&name) {
            return Ok(false);
        }
        let path = assets.join(name);
        if !path.is_file() {
            return Ok(false);
        }
        if path.canonicalize()? != path {
            return Err("Invalid dictionary image path.".into());
        }
    }
    Ok(true)
}

fn timestamp(directory: &Path) -> Result<u128> {
    let mut stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    for file in fs::read_dir(directory)? {
        let path = file?.path();
        if !path.extension().is_some_and(|s| s == "sqlite3") {
            continue;
        }
        let Ok(db) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            continue;
        };
        if let Ok(value) = db.query_row(
            "SELECT value FROM metadata WHERE key='imported_at_ns'",
            [],
            |row| row.get::<_, String>(0),
        ) {
            if let Ok(n) = value.parse::<u128>() {
                stamp = stamp.max(n.saturating_add(1))
            }
        }
    }
    Ok(stamp)
}

pub fn import(
    path: &Path,
    directory: &Path,
    language: Option<&str>,
    cancelled: impl Fn() -> bool,
) -> Result<PathBuf> {
    install_archive(path, directory, language, None, None, false, cancelled)
}

pub fn install(
    path: &Path,
    directory: &Path,
    language: Option<&str>,
    selected: Option<&crate::inventory::Pack>,
    cancelled: impl Fn() -> bool,
) -> Result<PathBuf> {
    install_archive(path, directory, language, selected, None, true, cancelled)
}

pub fn recommended(
    path: &Path,
    directory: &Path,
    item: &crate::inventory::Recommendation,
    cancelled: impl Fn() -> bool,
) -> Result<PathBuf> {
    install_archive(
        path,
        directory,
        Some(&item.language),
        None,
        Some(item),
        false,
        cancelled,
    )
}

fn install_archive(
    path: &Path,
    directory: &Path,
    language: Option<&str>,
    selected: Option<&crate::inventory::Pack>,
    recommended: Option<&crate::inventory::Recommendation>,
    profile_import: bool,
    cancelled: impl Fn() -> bool,
) -> Result<PathBuf> {
    let started = std::time::Instant::now();
    let check = || -> Result<()> {
        if cancelled() {
            Err("Dictionary import cancelled.".into())
        } else {
            Ok(())
        }
    };
    let mut source = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        check()?;
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    let digest = format!("{:x}", hash.finalize());
    source.rewind()?;
    fs::create_dir_all(directory)?;
    let mut archive = Archive {
        zip: ZipArchive::new(source)?,
        warnings: BTreeSet::new(),
        images: BTreeMap::new(),
        stage: tempfile::tempdir_in(directory)?,
        stem: String::new(),
    };
    let index: Value = serde_json::from_slice(&archive.read("index.json", u64::MAX)?)?;
    let field = |k: &str| index[k].as_str().unwrap_or("");
    let title = field("title");
    if title.trim().is_empty() {
        return Err("Dictionary index has no title.".into());
    }
    if !matches!(
        index.get("format").unwrap_or(&index["version"]).as_u64(),
        Some(1..=3)
    ) {
        return Err("Unsupported Yomitan dictionary version.".into());
    }
    if recommended.is_some_and(|item| !item.matches(title)) {
        return Err("Downloaded dictionary title does not match the catalog.".into());
    }
    let catalog_id = recommended.map(|item| item.identity());
    let replacement = selected
        .map(|pack| pack.value("resource_id"))
        .or(catalog_id.as_deref());
    if let Some(expected) = language.filter(|_| profile_import && selected.is_none()) {
        if index["sourceLanguage"]
            .as_str()
            .is_some_and(|tag| !tag.is_empty() && !tag.eq_ignore_ascii_case(expected))
        {
            return Err("Dictionary language does not match this profile.".into());
        }
    }
    let language = selected
        .map(|pack| pack.value("language"))
        .or(language)
        .or_else(|| index["sourceLanguage"].as_str().filter(|s| !s.is_empty()))
        .unwrap_or("ja")
        .trim()
        .to_ascii_lowercase();
    let lang = language.as_str();
    if !Regex::new(r"^[a-z]{2,3}(-[a-z0-9]{2,8})*$")?.is_match(lang) {
        return Err("Invalid dictionary language.".into());
    }
    if selected.is_some() && index.get("sourceLanguage").is_some_and(|v| v != lang) {
        return Err("Replacement dictionary must use the same language.".into());
    }
    archive.stem = format!("{lang}-{digest}");
    let dest = directory.join(format!("{}.sqlite3", archive.stem));
    let has_images = archive.zip.file_names().any(image_path);
    if current(&dest, lang, &digest, replacement, has_images)? {
        return Ok(dest);
    }
    let assets = dest.with_extension("assets");
    let tmp = tempfile::NamedTempFile::new_in(directory)?;
    let db = Connection::open(tmp.path())?;
    db.execute_batch(include_str!("schema.sql"))?;
    db.execute_batch("BEGIN")?;
    let ready = std::time::Instant::now();
    archive.banks(&db, lang, &check)?;
    let loaded = std::time::Instant::now();
    check()?;
    db.execute_batch(include_str!("indexes.sql"))?;
    let mut meta = BTreeMap::<&str, String>::new();
    if lang == "ar" {
        use rusqlite::functions::FunctionFlags;
        db.create_scalar_function(
            "arabic_key",
            1,
            FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
            |ctx| Ok(crate::arabic::spelling(&ctx.get::<String>(0)?)),
        )?;
        db.execute_batch(include_str!("arabic.sql"))?;
        meta.insert("arabic_alias_version", "1".into());
    }
    let mut count = 0;
    for table in ["terms", "forms", "frequencies", "kanji", "pitches"] {
        let n = db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })?;
        count += n;
        meta.insert(
            if table == "terms" { "entries" } else { table },
            n.to_string(),
        );
    }
    if count == 0 {
        return Err("Dictionary contains no usable entries.".into());
    }
    if let Some(pack) = selected {
        for key in ["entries", "forms", "frequencies", "kanji", "pitches"] {
            if pack.value(key).parse::<u64>().unwrap_or_default() > 0 && meta[key] == "0" {
                return Err(
                    format!("Replacement is missing the installed dictionary's {key}.").into(),
                );
            }
        }
        if pack.value("target_language") != field("targetLanguage") {
            return Err("Replacement dictionary must use the same definition language.".into());
        }
    }
    let mut files: Vec<_> = archive
        .images
        .values()
        .flatten()
        .map(|(f, _, _)| f)
        .collect();
    files.sort();
    for (name, value) in [
        ("schema_version", "3"),
        ("title", title),
        ("language", lang),
        ("target_language", field("targetLanguage")),
        (
            "frequency_mode",
            index["frequencyMode"].as_str().unwrap_or("rank-based"),
        ),
        ("revision", field("revision")),
        ("sha256", &digest),
        ("form_metadata_version", "1"),
        ("definition_tags_version", "1"),
        ("media_version", "1"),
        (
            "origin",
            selected.map_or(
                if recommended.is_some() {
                    "recommended"
                } else {
                    "imported"
                },
                |p| p.metadata.get("origin").map_or("unknown", String::as_str),
            ),
        ),
        ("index_url", field("indexUrl")),
        ("download_url", field("downloadUrl")),
        (
            "source",
            selected
                .map(|p| p.value("source"))
                .or_else(|| recommended.map(|item| item.website))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| field("url")),
        ),
        ("publisher", field("author")),
    ] {
        meta.insert(name, value.into());
    }
    meta.insert(
        "resource_id",
        replacement
            .map(str::to_owned)
            .unwrap_or_else(|| legacy_identity(lang, title, field("indexUrl"))),
    );
    meta.insert("image_files", serde_json::to_string(&files)?);
    meta.insert("images", files.len().to_string());
    meta.insert(
        "image_failures",
        (archive.images.len() - files.len()).to_string(),
    );
    meta.insert(
        "checksum_warnings",
        serde_json::to_string(&archive.warnings)?,
    );
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(".import.lock"))?;
    lock.lock()?;
    if current(&dest, lang, &digest, replacement, has_images)? {
        return Ok(dest);
    }
    check()?;
    meta.insert("imported_at_ns", timestamp(directory)?.to_string());
    for (k, v) in meta {
        db.execute("INSERT INTO metadata VALUES(?,?)", [k, &v])?;
    }
    db.execute_batch("COMMIT")?;
    if db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok" {
        return Err("Dictionary integrity check failed.".into());
    }
    drop(db);
    let indexed = std::time::Instant::now();
    let repair = dest.try_exists()?;
    if !repair {
        tmp.as_file().sync_all()?;
    }
    let flushed = std::time::Instant::now();
    check()?;
    let mut added = vec![];
    let mut created = false;
    let publish = || -> Result<()> {
        if !files.is_empty() && !assets.try_exists()? {
            fs::rename(archive.stage.path(), &assets)?;
            created = true;
            added.extend(files.iter().map(|name| assets.join(name)));
        } else if !files.is_empty() {
            if assets.canonicalize()? != directory.canonicalize()?.join(assets.file_name().unwrap())
            {
                return Err("Invalid dictionary assets directory.".into());
            }
            for file in files {
                check()?;
                let target = assets.join(file);
                if target.try_exists()? {
                    if !target.is_file()
                        || target.canonicalize()? != assets.canonicalize()?.join(file)
                    {
                        return Err("Invalid dictionary image path.".into());
                    }
                } else {
                    fs::rename(archive.stage.path().join(file), &target)?;
                    added.push(target);
                }
            }
        }
        check()?;
        if repair {
            // SQLite readers keep the old file open on Windows. A backup updates it atomically.
            use rusqlite::backup::{Backup, StepResult};
            let source = Connection::open_with_flags(tmp.path(), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            // macOS temporary roots often pass through /var. Only the pack must not be a link.
            let existing_path = directory.canonicalize()?.join(dest.file_name().unwrap());
            let mut existing = Connection::open_with_flags(
                existing_path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?;
            let backup = Backup::new(&source, &mut existing)?;
            loop {
                check()?;
                match backup.step(256)? {
                    StepResult::More => continue,
                    StepResult::Done => break,
                    _ => return Err("Dictionary is busy. Retry the import.".into()),
                }
            }
        } else {
            tmp.persist_noclobber(&dest)?;
        }
        Ok(())
    };
    if let Err(e) = publish() {
        for file in added {
            let _ = fs::remove_file(file);
        }
        if created {
            let _ = fs::remove_dir(assets);
        }
        return Err(e);
    }
    if std::env::var("WORDCEL_TIMING").as_deref() == Ok("1") {
        let end = std::time::Instant::now();
        eprintln!(
            "import prepare_ms={} rows_ms={} index_check_ms={} sync_ms={} publish_ms={} elapsed_ms={}",
            (ready - started).as_millis(),
            (loaded - ready).as_millis(),
            (indexed - loaded).as_millis(),
            (flushed - indexed).as_millis(),
            (end - flushed).as_millis(),
            (end - started).as_millis()
        );
    }
    Ok(dest)
}
