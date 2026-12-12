use super::*;
use std::io::{Read, Write};
use std::time::Duration;
use wordcel_web::inventory::{recommendations, Recommendation};

pub(super) fn choices(language: &str) -> Vec<Value> {
    recommendations(language)
        .into_iter()
        .map(|d| json!({"id":d.identity(),"title":d.title}))
        .collect()
}

pub(super) fn download(
    item: &Recommendation,
    root: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let stage = archive(&agent(), &item.url, cancel, &mut progress)?;
    wordcel_web::import::recommended(stage.path(), root, item, || cancel.load(Ordering::Acquire))?;
    Ok(())
}

#[test]
#[ignore = "uses the public Wiktionary catalog"]
fn recommended_download() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let item = &recommendations("ady")[0];
    download(item, temp.path(), &AtomicBool::new(false), |_| {})?;
    let packs = Library::open(temp.path(), None)?;
    let pack = &packs.packs[0];
    assert_eq!(pack.value("resource_id"), item.identity());
    assert_eq!(pack.value("origin"), "recommended");
    assert_eq!(pack.value("source"), item.website);
    println!(
        "{} {} {}",
        pack.value("title"),
        pack.value("entries"),
        pack.value("sha256")
    );
    Ok(())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(native_tls())
        .user_agent("Wordcel/1.0 (https://github.com/namidanokisetsu/wordcel)")
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .build()
        .new_agent()
}
fn publisher(url: &str) -> Result<&str> {
    let parsed = url.parse::<ureq::http::Uri>()?;
    if parsed.scheme_str() != Some("https")
        || parsed.host().is_none()
        || parsed.authority().is_some_and(|s| s.as_str().contains('@'))
    {
        return Err("Invalid publisher URL.".into());
    }
    Ok(url)
}
fn archive(
    agent: &ureq::Agent,
    url: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<tempfile::NamedTempFile> {
    let mut response = agent
        .get(publisher(url)?)
        .call()
        .map_err(|_| "Cannot download dictionary.")?;
    let mut stage = tempfile::NamedTempFile::new()?;
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut bytes = 0;
    let mut reported = 0;
    let mut stream = response.body_mut().as_reader();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Download cancelled.".into());
        }
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > 2 * 1024 * 1024 * 1024 {
            return Err("Dictionary download exceeds 2 GB.".into());
        }
        stage.write_all(&buffer[..n])?;
        if bytes - reported >= 1024 * 1024 {
            progress(bytes);
            reported = bytes;
        }
    }
    stage.flush()?;
    progress(0);
    Ok(stage)
}

use wordcel_web::inventory::Pack;

fn index(pack: &Pack) -> Option<String> {
    let url = pack.value("index_url");
    if !url.is_empty() {
        return Some(url.into());
    }
    recommendations(pack.value("language"))
        .into_iter()
        .find(|d| d.identity() == pack.value("resource_id"))
        .map(|d| d.index_url())
}

fn revision<'a>(pack: &Pack, data: &'a Value) -> Result<Option<(&'a str, &'a str)>> {
    let (Some(rev), Some(url)) = (data["revision"].as_str(), data["downloadUrl"].as_str()) else {
        return Ok(None);
    };
    if rev.is_empty() || url.is_empty() {
        return Ok(None);
    }
    if data
        .get("sourceLanguage")
        .is_some_and(|l| l != pack.value("language"))
    {
        return Err("Publisher changed dictionary language.".into());
    }
    Ok(Some((rev, publisher(url)?)))
}

fn replace(
    root: &Path,
    pack: &Pack,
    path: &Path,
    expected: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    let metadata: Value = serde_json::from_reader(zip.by_name("index.json")?.take(256 * 1024))?;
    if metadata["revision"] != expected {
        return Err("Publisher revision changed. Check again.".into());
    }
    wordcel_web::import::install(path, root, None, Some(pack), || {
        cancel.load(Ordering::Acquire)
    })?;
    Ok(())
}

pub(super) fn updates(
    packs: Vec<Pack>,
    root: &Path,
    requested: Option<Value>,
    cancel: &AtomicBool,
) -> Value {
    let agent = agent();
    let mut rows = json!({});
    for pack in packs {
        let id = pack.value("resource_id");
        let expected = requested
            .as_ref()
            .and_then(|v| v.get(id))
            .and_then(Value::as_str);
        if requested.is_some() && expected.is_none() {
            continue;
        }
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let Some(url) = index(&pack) else {
            rows[id] = json!({"status":"Replace from ZIP"});
            continue;
        };
        let check = || -> Result<Value> {
            let data: Value = agent
                .get(publisher(&url)?)
                .call()
                .map_err(|_| "Publisher unavailable.")?
                .body_mut()
                .with_config()
                .limit(256 * 1024)
                .read_json()?;
            let Some((rev, url)) = revision(&pack, &data)? else {
                return Ok(json!({"status":"Replace from ZIP"}));
            };
            if rev == pack.value("revision") {
                return Ok(json!({"status":"Up to date"}));
            }
            if let Some(expected) = expected {
                if expected != rev {
                    return Err("Publisher revision changed. Check again.".into());
                }
                let stage = archive(&agent, url, cancel, |_| {})?;
                replace(root, &pack, stage.path(), rev, cancel)?;
                Ok(json!({"status":"Updated"}))
            } else {
                Ok(json!({"status":"Update available","revision":rev}))
            }
        };
        rows[id] = check().unwrap_or_else(|e| json!({"status":e.to_string()}));
    }
    rows
}

#[test]
fn opaque_revision_and_safe_replacement() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let fixture = |rev: &str, lang: &str| -> Result<PathBuf> {
        let path = root.join(format!("{rev}-{lang}.zip"));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        for (name, data) in [
            (
                "index.json",
                json!({"title":format!("Words [{rev}]"),"revision":rev,"format":3,"sourceLanguage":lang,
            "indexUrl":"https://example.org/index.json","downloadUrl":"https://example.org/words.zip"}),
            ),
            ("term_bank_1.json", json!([["cat", "", "", "", 0, [rev]]])),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            serde_json::to_writer(&mut zip, &data)?;
        }
        zip.finish()?;
        Ok(path)
    };
    wordcel_web::import::install(&fixture("release-a", "en")?, root, None, None, || false)?;
    let pack = &Library::open(root, None)?.packs[0];
    assert_eq!(
        revision(
            pack,
            &json!({"revision":"release-b","downloadUrl":"https://example.org/words.zip"})
        )?
        .unwrap()
        .0,
        "release-b"
    );
    let cancel = AtomicBool::new(false);
    let next = fixture("release-b", "en")?;
    assert!(replace(root, pack, &next, "release-c", &cancel).is_err());
    assert!(replace(
        root,
        pack,
        &fixture("release-b", "tr")?,
        "release-b",
        &cancel
    )
    .is_err());
    assert!(replace(root, pack, &next, "release-b", &AtomicBool::new(true)).is_err());
    assert_eq!(
        Library::open(root, None)?.packs[0].value("revision"),
        "release-a"
    );
    replace(root, pack, &next, "release-b", &cancel)?;
    let current = Library::open(root, None)?;
    assert_eq!(current.packs.len(), 1);
    assert_eq!(current.packs[0].value("revision"), "release-b");
    assert_eq!(
        current.packs[0].value("resource_id"),
        pack.value("resource_id")
    );
    Ok(())
}
