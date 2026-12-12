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
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(native_tls())
        .user_agent("Wordcel/1.0 (https://github.com/namidanokisetsu/wordcel)")
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .build()
        .new_agent();
    let mut response = agent
        .get(&item.url)
        .call()
        .map_err(|_| format!("Cannot download {}.", item.title))?;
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
