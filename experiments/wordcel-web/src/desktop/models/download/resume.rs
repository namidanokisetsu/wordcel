use super::*;
use tempfile::{NamedTempFile, TempPath};
use ureq::http::Response;

impl Asset {
    pub(super) fn resume<R: Read>(
        &self,
        dir: &Path,
        cancel: &AtomicBool,
        advance: impl FnMut(u64),
        mut request: impl FnMut(u64, Option<&str>) -> Result<Response<R>>,
    ) -> Result<NamedTempFile> {
        let path = dir.join(format!(".{}.part", self.digest));
        let meta = path.with_extension("part.json");
        if path.is_symlink() || meta.is_symlink() {
            return Err("Invalid download path.".into());
        }
        let saved = fs::read(&meta)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .unwrap_or_default();
        let mut offset = if saved["url"] == self.url && saved["size"] == self.size {
            fs::metadata(&path).map(|m| m.len()).unwrap_or_default()
        } else {
            0
        };
        if offset > self.size {
            offset = 0
        }
        let validator = saved["validator"].as_str();
        let mut body: Box<dyn Read + '_> = Box::new(std::io::empty());
        while offset < self.size {
            check(cancel)?;
            let response = request(offset, validator.filter(|_| offset > 0))?;
            let status = response.status().as_u16();
            let headers = response.headers();
            let header = |key: &str| headers.get(key).and_then(|h| h.to_str().ok());
            let tag = header("etag")
                .filter(|v| !v.starts_with("W/"))
                .or_else(|| header("last-modified"));
            let expected = format!("bytes {offset}-{}/{}", self.size - 1, self.size);
            match status {
                200 => offset = 0,
                206 if header("content-range") == Some(expected.as_str())
                    && (offset == 0 || validator.is_none() || tag == validator) => {}
                206 | 416 if offset > 0 => {
                    offset = 0;
                    continue;
                }
                _ => return Err(format!("Cannot download {} (HTTP {status}).", self.name()).into()),
            }
            if header("content-length")
                .is_some_and(|s| s.parse::<u64>().ok() != Some(self.size - offset))
            {
                return Err("Unexpected download size.".into());
            }
            if offset == 0 {
                if path.try_exists()? {
                    fs::remove_file(&path)?;
                }
                fs::File::create_new(&path)?;
            }
            save(
                &meta,
                &json!({"url":self.url,"size":self.size,"validator":tag}),
            )?;
            body = Box::new(response.into_body());
            break;
        }
        let mut file = fs::OpenOptions::new().read(true).append(true).open(&path)?;
        let prefix = fs::File::open(&path)?.take(offset);
        if let Err(e) = self.verify(prefix.chain(body), &mut file, offset, cancel, advance) {
            check(cancel)?;
            if file.metadata()?.len() >= self.size {
                drop(file);
                fs::remove_file(&path)?;
                fs::remove_file(&meta)?;
            }
            return Err(e);
        }
        file.sync_all()?;
        check(cancel)?;
        fs::remove_file(&meta)?;
        Ok(NamedTempFile::from_parts(
            file,
            TempPath::try_from_path(path)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ASSET: Asset = Asset {
        url: "https://example.invalid/fixture",
        size: 3,
        digest: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };
    fn response(
        code: u16,
        range: &str,
        tag: &str,
        data: &'static str,
    ) -> Result<Response<&'static [u8]>> {
        Ok(Response::builder()
            .status(code)
            .header("etag", tag)
            .header("content-range", range)
            .body(data.as_bytes())?)
    }

    #[test]
    fn cancelled_body_resumes_with_validator_or_restarts() {
        for case in [
            "valid",
            "ignored",
            "changed",
            "wrong range",
            "unsatisfiable",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let cancel = AtomicBool::new(false);
            let stop = |_| cancel.store(true, Ordering::Release);
            assert!(ASSET
                .resume(dir.path(), &cancel, stop, |_, _| response(
                    200, "", "v1", "a"
                ))
                .is_err());
            cancel.store(false, Ordering::Release);
            let mut received = 0;
            let mut calls = 0;
            let stage = ASSET
                .resume(
                    dir.path(),
                    &cancel,
                    |n| received += n,
                    |offset, validator| {
                        calls += 1;
                        if calls == 2 {
                            assert_eq!((offset, validator), (0, None));
                            return response(200, "", "v2", "abc");
                        }
                        assert_eq!((offset, validator), (1, Some("v1")));
                        match case {
                            "valid" => response(206, "bytes 1-2/3", "v1", "bc"),
                            "ignored" => response(200, "", "v1", "abc"),
                            "changed" => response(206, "bytes 1-2/3", "v2", "xx"),
                            "wrong range" => response(206, "bytes 0-2/3", "v1", "xxx"),
                            _ => response(416, "bytes */3", "v1", ""),
                        }
                    },
                )
                .unwrap();
            assert_eq!(received, 3);
            let dest = dir.path().join("model");
            stage.persist_noclobber(&dest).unwrap();
            assert_eq!(fs::read(dest).unwrap(), b"abc");
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        }
    }

    #[test]
    fn incomplete_body_is_retained_and_bad_hash_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        assert!(ASSET
            .resume(
                dir.path(),
                &cancel,
                |_| {},
                |_, _| response(200, "", "v1", "ab")
            )
            .is_err());
        assert!(ASSET
            .resume(
                dir.path(),
                &cancel,
                |_| {},
                |offset, _| {
                    assert_eq!(offset, 2);
                    response(206, "bytes 2-2/3", "v1", "x")
                }
            )
            .is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn complete_partial_is_verified_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let interrupted = ASSET.resume(
            dir.path(),
            &cancel,
            |_| cancel.store(true, Ordering::Release),
            |_, _| response(200, "", "v1", "abc"),
        );
        assert!(interrupted.is_err());
        cancel.store(false, Ordering::Release);
        let mut total = 0;
        let stage = ASSET
            .resume::<&[u8]>(
                dir.path(),
                &cancel,
                |n| total += n,
                |_, _| panic!("unexpected request"),
            )
            .unwrap();
        assert_eq!(total, 3);
        assert_eq!(fs::read(stage.path()).unwrap(), b"abc");
    }
}
