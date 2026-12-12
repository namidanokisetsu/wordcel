use crate::{inventory::Library, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, ImageReader};
use lru::LruCache;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    path::PathBuf,
    sync::LazyLock,
    time::SystemTime,
};

pub(crate) static URI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^wordcel-image:/([a-z]{2,3}(?:-[a-z0-9]{2,8})*-[0-9a-f]{64})/([0-9a-f]{64}\.png)$")
        .unwrap()
});

pub struct Images {
    cache: LruCache<(PathBuf, SystemTime, u64), String>,
}
impl Default for Images {
    fn default() -> Self {
        Self {
            cache: LruCache::new(2.try_into().unwrap()),
        }
    }
}

impl Images {
    pub fn resolve(&mut self, library: &Library, uris: HashSet<String>) -> HashMap<String, String> {
        let mut manifests: HashMap<&str, HashSet<String>> = HashMap::new();
        let mut images = HashMap::new();
        for uri in &uris {
            let Some(parts) = URI.captures(uri) else {
                continue;
            };
            let stem = parts.get(1).unwrap().as_str();
            let Some(pack) = library
                .packs
                .iter()
                .find(|p| p.enabled && p.path.file_stem().and_then(|s| s.to_str()) == Some(stem))
            else {
                continue;
            };
            let manifest = manifests.entry(stem).or_insert_with(|| {
                serde_json::from_str(pack.value("image_files")).unwrap_or_default()
            });
            if !manifest.contains(&parts[2]) {
                continue;
            }
            let Some(root) = pack.path.parent().and_then(|p| p.canonicalize().ok()) else {
                continue;
            };
            if let Ok(data) = self.png(root.join(format!("{stem}.assets")).join(&parts[2])) {
                images.insert(uri.clone(), data);
            }
        }
        images
    }

    fn png(&mut self, path: PathBuf) -> Result<String> {
        if path.canonicalize()? != path {
            return Err("Invalid asset path".into());
        }
        let stat = path.metadata()?;
        if !stat.is_file() || stat.len() > 32 * 1024 * 1024 {
            return Err("Invalid asset".into());
        }
        let key = (path, stat.modified()?, stat.len());
        if let Some(data) = self.cache.get(&key) {
            return Ok(data.clone());
        }
        let mut reader = ImageReader::open(&key.0)?;
        reader.set_format(ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(1280);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let mut png = Cursor::new(Vec::new());
        reader
            .decode()?
            .to_rgba8()
            .write_to(&mut png, ImageFormat::Png)?;
        let data = format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png.into_inner())
        );
        self.cache.put(key, data.clone());
        Ok(data)
    }
}
