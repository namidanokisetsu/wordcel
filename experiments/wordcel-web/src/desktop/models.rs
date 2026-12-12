use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

fn registry(root: &Path) -> Result<Value> {
    let mut data = match fs::read(root.join("installation.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    let map = data
        .as_object_mut()
        .ok_or("Invalid translation installation.")?;
    for key in ["models", "custom_models"] {
        if !map.entry(key).or_insert(json!({})).is_object() {
            return Err("Invalid translation model list.".into());
        }
    }
    Ok(data)
}

pub(super) fn choices(root: &Path) -> Value {
    let mut items = json!({});
    if let Ok(data) = registry(root) {
        for (id, spec) in data["custom_models"].as_object().unwrap() {
            if id.starts_with("gguf:") && data["models"][id]["path"].is_string() {
                items[id] = spec["label"].clone();
            }
        }
    }
    items
}

mod download;
pub(super) use download::download;
fn model_folder(root: &Path) -> Result<PathBuf> {
    let dir = root.join("models");
    fs::create_dir_all(&dir)?;
    if !dir.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err("Invalid translation folder.".into());
    }
    Ok(dir)
}
fn lock(root: &Path) -> Result<fs::File> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("install.lock"))?;
    lock.try_lock()
        .map_err(|_| "Another installation is running.")?;
    Ok(lock)
}
pub(super) fn install(
    root: &Path,
    source: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<String> {
    let name = source
        .file_stem()
        .and_then(|v| v.to_str())
        .filter(|s| s.chars().count() <= 200)
        .ok_or("Invalid model name.")?;
    let mut file = fs::File::open(source)?;
    let size = file.metadata()?.len();
    if !file.metadata()?.is_file()
        || !source
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("gguf"))
    {
        return Err("Choose a GGUF file.".into());
    }
    let dir = model_folder(root)?;
    let mut stage = tempfile::NamedTempFile::new_in(&dir)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 4 * 1024 * 1024];
    let mut written = 0;
    let check = || -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err("Model import cancelled.".into());
        }
        Ok(())
    };
    loop {
        check()?;
        let n = file.read(&mut buf)?;
        if written == 0 && !buf[..n].starts_with(b"GGUF") {
            return Err("Invalid GGUF model.".into());
        }
        if n == 0 {
            break;
        }
        stage.write_all(&buf[..n])?;
        hash.update(&buf[..n]);
        written += n as u64;
        progress(written, size);
    }
    if written != size {
        return Err("Model changed during import.".into());
    }
    stage.as_file().sync_all()?;
    let digest = format!("{:x}", hash.finalize());
    let id = format!("gguf:{digest}");
    let filename = format!("custom-{digest}.gguf");
    let relative = format!("models/{filename}");
    let quant = regex::Regex::new(r"(?i)(?:^|[-_.])((?:Q|IQ|BF|F)[0-9][A-Z0-9_]*)")?;
    let quant = quant
        .captures(name)
        .and_then(|v| v.get(1))
        .map_or("unknown", |m| m.as_str());
    let _lock = lock(root)?;
    let mut data = registry(root)?;
    let custom = data["custom_models"].as_object().unwrap();
    if !custom.contains_key(&id) && custom.len() >= 64 {
        return Err("Remove a custom model first.".into());
    }
    let path = dir.join(&filename);
    check()?;
    if path.try_exists()? {
        if path.is_symlink() || !path.is_file() || fs::metadata(&path)?.len() != size {
            return Err("Conflicting model file.".into());
        }
        let mut existing = fs::File::open(&path)?;
        let mut previous = Sha256::new();
        loop {
            check()?;
            let n = existing.read(&mut buf)?;
            if n == 0 {
                break;
            }
            previous.update(&buf[..n]);
        }
        if format!("{:x}", previous.finalize()) != digest {
            return Err("Conflicting model contents.".into());
        }
        if custom.contains_key(&id) && data["models"][&id]["path"] == relative {
            return Ok(id);
        }
    }
    data["custom_models"][&id] = json!({"profile":id,"source":"local","file":filename,"path":relative,
        "size":size,"sha256":digest,"name":name,"label":name,"quantization":quant,
        "memory":size+2*1024*1024*1024u64,"source_file":source.file_name().unwrap().to_str()});
    data["models"][&id] = json!({"path":relative,"size":size,"sha256":digest});
    check()?;
    let created = !path.try_exists()?;
    if created {
        stage.persist_noclobber(&path)?;
    }
    if let Err(error) = save(&root.join("installation.json"), &data) {
        if created {
            let _ = fs::remove_file(path);
        }
        return Err(error);
    }
    Ok(id)
}

pub(super) fn remove(root: &Path, id: &str) -> Result<()> {
    let digest = id
        .strip_prefix("gguf:")
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Invalid model.")?;
    let _lock = lock(root)?;
    let mut data = registry(root)?;
    let filename = format!("custom-{digest}.gguf");
    let relative = format!("models/{filename}");
    if data["custom_models"][id]["source"] != "local"
        || data["custom_models"][id]["path"] != relative
        || data["models"][id]["path"] != relative
        || data["models"][id]["sha256"] != digest
    {
        return Err("Not an imported local model.".into());
    }
    let dir = model_folder(root)?;
    let target = dir.join(filename);
    let temp = tempfile::tempdir_in(&dir)?;
    let staged = temp.path().join("model.gguf");
    let present = target.try_exists()?;
    if present {
        if target.is_symlink() || !target.is_file() {
            return Err("Invalid model file.".into());
        }
        fs::rename(&target, &staged)?;
    }
    for key in ["custom_models", "models"] {
        data[key].as_object_mut().unwrap().remove(id);
    }
    if let Err(e) = save(&root.join("installation.json"), &data) {
        if present {
            let _retained = temp.keep();
            fs::rename(&staged, &target)?;
            fs::remove_dir(_retained)?;
        }
        return Err(e);
    }
    temp.close()?;
    Ok(())
}

#[test]
fn local_model_matches_qt_identity_and_preserves_installation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let input = root.join("Local-Q4_K_M.gguf");
    fs::write(&input, b"GGUFfixture")?;
    save(
        &root.join("installation.json"),
        &json!({"backend":"cpu","models":{"compact":{"size":1}}}),
    )?;
    let cancel = AtomicBool::new(false);
    assert!(install(root, &input, &cancel, |_, _| cancel
        .store(true, Ordering::Release))
    .is_err());
    assert_eq!(fs::read_dir(root.join("models"))?.count(), 0);
    cancel.store(false, Ordering::Release);
    let id = install(root, &input, &cancel, |_, _| {})?;
    assert_eq!(
        id,
        "gguf:006770b014ffd382cd06d5148bb662d33f0b7448a316d85bfd415356b5f2aef1"
    );
    assert_eq!(choices(root)[&id], "Local-Q4_K_M");
    let data = registry(root)?;
    assert_eq!(data["custom_models"][&id]["quantization"], "Q4_K_M");
    assert_eq!(data["models"]["compact"]["size"], 1);
    assert_eq!(data["backend"], "cpu");
    assert_eq!(id, install(root, &input, &cancel, |_, _| {})?);
    fs::write(&input, b"bad")?;
    assert!(install(root, &input, &cancel, |_, _| {}).is_err());
    assert_eq!(registry(root)?, data);
    assert!(remove(root, "compact").is_err());
    assert!(remove(root, "gguf:../other").is_err());
    remove(root, &id)?;
    assert!(choices(root).get(&id).is_none());
    assert_eq!(fs::read_dir(root.join("models"))?.count(), 0);
    assert_eq!(registry(root)?["models"]["compact"]["size"], 1);
    assert_eq!(fs::read(&input)?, b"bad");
    Ok(())
}
