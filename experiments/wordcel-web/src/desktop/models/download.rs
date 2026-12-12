use super::*;
mod resume;
struct Asset {
    url: &'static str,
    size: u64,
    digest: &'static str,
}
fn model(id: &str) -> Option<Asset> {
    match id {
"quality"=>Some(Asset{url:"https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q8_0.gguf",size:8725748608,digest:"f116ef733c802630375183ba5f6c8f92506f2d354ed708f5b2b9efb7cf621849"}),
"lightweight"=>Some(Asset{url:"https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q8_0.gguf",size:1908528448,digest:"03e246991a57d31fe01ac203331e032eabd327ffd0098e570411b811f6119af8"}),
"compact"=>Some(Asset{url:"https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf",size:1348432160,digest:"bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942"}),
_=>None}
}
fn archives(key: &str) -> Result<&'static [Asset]> {
    match key {
"win-x64-cuda"=>Ok(&[Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/llama-b11146-bin-win-cuda-13.4-x64.zip",size:149758833,digest:"b1866c0ce76bc7bfb0c24b33e9a37e9669f1be18539b12c74ce361f81c41f047"},Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/cudart-llama-bin-win-cuda-13.4-x64.zip",size:423535356,digest:"738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668"}]),
"mac-arm64"=>Ok(&[Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/llama-b11146-bin-macos-arm64.tar.gz",size:11189714,digest:"1ad3f9eff80edb9dbef4259ad564d1720612ef7eea48fa4afed0e54f5f3d5711"}]),
"mac-x64"=>Ok(&[Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/llama-b11146-bin-macos-x64.tar.gz",size:11237237,digest:"305f0e3a17d2c01eb205cd0a62128357f1ec3b55329cb084d94e5ec0115d7a3b"}]),
"win-x64-cpu"=>Ok(&[Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/llama-b11146-bin-win-cpu-x64.zip",size:18560055,digest:"14cf1303ca9ac3abd94816850532f9f9a69ac66fbaca3776fc6f9061c2fac1d1"}]),
"win-x64-vulkan"=>Ok(&[Asset{url:"https://github.com/ggml-org/llama.cpp/releases/download/b11146/llama-b11146-bin-win-vulkan-x64.zip",size:32127004,digest:"55a378aa095b466979d85075234f66d7655c7a7483222af0c006c0e55b4d7bd6"}]),
_=>Err("Unsupported translation backend.".into())}
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err("Download cancelled.".into());
    }
    Ok(())
}

impl Asset {
    fn name(&self) -> &str {
        self.url.rsplit('/').next().unwrap()
    }
    fn verify(
        &self,
        mut source: impl Read,
        mut output: impl Write,
        prefix: u64,
        cancel: &AtomicBool,
        mut advance: impl FnMut(u64),
    ) -> Result<()> {
        let mut hash = Sha256::new();
        let mut buf = vec![0; 256 * 1024];
        let mut size = 0;
        loop {
            check(cancel)?;
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > self.size {
                return Err("Unexpected download size.".into());
            }
            hash.update(&buf[..n]);
            // The retained prefix contributes to the digest but is already on disk.
            if size > prefix {
                let fresh = n.min((size - prefix) as usize);
                output.write_all(&buf[n - fresh..n])?;
            }
            advance(n as u64);
        }
        if size != self.size || format!("{:x}", hash.finalize()) != self.digest {
            return Err(format!("{} failed verification.", self.name()).into());
        }
        Ok(())
    }

    fn fetch(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        advance: impl FnMut(u64),
    ) -> Result<tempfile::NamedTempFile> {
        use std::time::Duration;
        check(cancel)?;
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .tls_config(super::super::native_tls())
            .build()
            .new_agent();
        self.resume(dir, cancel, advance, |offset, validator| {
            let mut request = agent.get(self.url).header("Accept-Encoding", "identity");
            if offset > 0 {
                request = request.header("Range", format!("bytes={offset}-"));
                if let Some(tag) = validator {
                    request = request.header("If-Range", tag);
                }
            }
            request
                .call()
                .map(|response| response.map(|body| body.into_reader()))
                .map_err(|_| format!("Cannot download {}.", self.name()).into())
        })
    }
}

#[cfg(windows)]
fn unpack(file: tempfile::NamedTempFile, dest: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(file.path())?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if !entry.is_file() {
            continue;
        }
        let path = entry.enclosed_name().ok_or("Invalid archive.")?;
        let name = path.file_name().ok_or("Missing filename.")?;
        if name == "llama-server.exe"
            || path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("dll"))
        {
            let mut out = fs::File::create_new(dest.join(name))?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn unpack(file: tempfile::NamedTempFile, dest: &Path) -> Result<()> {
    // Preserve the internal dylib symlinks in the pinned macOS distribution.
    if !std::process::Command::new("/usr/bin/tar")
        .arg("-xzf")
        .arg(file.path())
        .arg("-C")
        .arg(dest)
        .status()?
        .success()
    {
        return Err("Cannot unpack translation runtime.".into());
    }
    Ok(())
}

fn server(dir: &Path) -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name() == name {
            return Ok(entry.path());
        }
        if entry.file_type()?.is_dir() && entry.path().join(name).is_file() {
            return Ok(entry.path().join(name));
        }
    }
    Err("Missing translation runtime.".into())
}

pub(in crate::desktop) fn download(
    root: &Path,
    id: &str,
    backend: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<String> {
    fs::create_dir_all(root)?;
    let _lock = lock(root)?;
    let mut data = registry(root)?;
    let backend = match backend {
        "automatic" if cfg!(windows) => "vulkan",
        "automatic" if cfg!(target_arch = "aarch64") => "metal",
        "automatic" => "cpu",
        "cpu" => "cpu",
        "cuda" | "vulkan" if cfg!(windows) => backend,
        _ => return Err("Unsupported translation backend.".into()),
    };
    let key = if cfg!(windows) {
        format!("win-x64-{backend}")
    } else if cfg!(target_arch = "aarch64") {
        "mac-arm64".into()
    } else {
        "mac-x64".into()
    };
    let assets = archives(&key)?;
    let spec = model(id);
    if spec.is_none() && !(id.starts_with("gguf:") && data["models"][id]["path"].is_string()) {
        return Err("Choose a model.".into());
    }
    let total = assets.iter().map(|a| a.size).sum::<u64>() + spec.as_ref().map_or(0, |m| m.size);
    let mut bytes = 0;
    let mut advance = |n| {
        bytes += n;
        progress(bytes, total)
    };
    let runtime = root.join(format!("runtime-b11146-{key}"));
    let mut staged = None;
    let executable = if runtime.try_exists()? {
        if runtime.is_symlink() {
            return Err("Invalid translation folder.".into());
        }
        advance(assets.iter().map(|a| a.size).sum());
        server(&runtime)?
    } else {
        let dir = tempfile::tempdir_in(root)?;
        for asset in assets {
            unpack(asset.fetch(root, cancel, &mut advance)?, dir.path())?;
        }
        let target = runtime.join(server(dir.path())?.strip_prefix(dir.path())?);
        staged = Some(dir);
        target
    };
    if !data["runtimes"].is_null() && !data["runtimes"].is_object() {
        return Err("Invalid runtime list.".into());
    }
    data["runtimes"][backend] =
        json!({"executable":executable.strip_prefix(root)?,"release":"b11146","backend":backend});
    data["automatic_backend"] = json!(backend);
    let mut pending = None;
    if let Some(asset) = spec {
        let dir = model_folder(root)?;
        let target = dir.join(asset.name());
        if target.try_exists()? {
            if target.is_symlink() || !target.is_file() {
                return Err("Conflicting model file.".into());
            }
            asset.verify(
                fs::File::open(&target)?,
                std::io::sink(),
                0,
                cancel,
                &mut advance,
            )?;
        } else {
            pending = Some((asset.fetch(&dir, cancel, &mut advance)?, target));
        }
        data["models"][id] = json!({"path":format!("models/{}",asset.name()),"size":asset.size,"sha256":asset.digest});
    }
    check(cancel)?;
    if let Some(dir) = staged {
        fs::rename(dir.path(), &runtime)?;
    }
    if let Some((stage, target)) = pending {
        stage.persist_noclobber(target)?;
    }
    save(&root.join("installation.json"), &data)?;
    Ok(id.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_download_only() {
        let asset = Asset {
            url: "test",
            size: 3,
            digest: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        for (input, cancel, valid) in [
            ("abc", false, true),
            ("ab", false, false),
            ("abcd", false, false),
            ("bad", false, false),
            ("abc", true, false),
        ] {
            assert_eq!(
                asset
                    .verify(
                        input.as_bytes(),
                        std::io::sink(),
                        0,
                        &AtomicBool::new(cancel),
                        |_| {}
                    )
                    .is_ok(),
                valid
            );
        }
    }
    #[test]
    #[ignore = "downloads the pinned translation runtime"]
    fn runtime_download() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        save(
            &root.join("installation.json"),
            &json!({"models":{"gguf:test":{"path":"models/test.gguf"}}}),
        )
        .unwrap();
        let id = if std::env::var_os("WORDCEL_TEST_COMPACT").is_some() {
            "compact"
        } else {
            "gguf:test"
        };
        let cancel = AtomicBool::new(false);
        let interrupted = download(root, id, "automatic", &cancel, |bytes, _| {
            if bytes >= 1024 * 1024 {
                cancel.store(true, Ordering::Release)
            }
        });
        assert!(interrupted.is_err() && cancel.load(Ordering::Acquire));
        assert!(registry(root).unwrap()["runtimes"].is_null());
        assert!(root
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|ext| ext == "part")));
        cancel.store(false, Ordering::Release);
        let mut final_progress = (0, 0);
        download(root, id, "automatic", &cancel, |bytes, total| {
            final_progress = (bytes, total)
        })
        .unwrap();
        assert_eq!(final_progress.0, final_progress.1);
        assert!(final_progress.0 > 0);
        assert!(!root
            .read_dir()
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|ext| ext == "part")));
        let data = registry(root).unwrap();
        let key = data["automatic_backend"].as_str().unwrap();
        assert!(root
            .join(data["runtimes"][key]["executable"].as_str().unwrap())
            .is_file());
    }
}
