use super::Settings;
use crate::Result;
use serde_json::Value;
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

#[derive(PartialEq)]
struct Launch {
    executable: PathBuf,
    model: PathBuf,
    cpu: bool,
    keep_warm: bool,
}

fn inside(root: &Path, path: &Value) -> Result<PathBuf> {
    let relative = Path::new(path.as_str().ok_or("Missing translation file.")?);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("Invalid translation path.".into());
    }
    let file = root.join(relative).canonicalize()?;
    if !file.starts_with(root) || !file.is_file() {
        return Err("Invalid translation file.".into());
    }
    Ok(file)
}

impl Launch {
    fn installed(root: &Path, settings: &Settings) -> Result<Self> {
        let root = root
            .canonicalize()
            .map_err(|_| "Install the local translation model first.")?;
        let registry: Value = serde_json::from_slice(
            &fs::read(root.join("installation.json"))
                .map_err(|_| "Missing translation installation.")?,
        )?;
        let backend = match settings.backend.as_str() {
            "automatic" => registry["automatic_backend"].as_str().unwrap_or(""),
            value => value,
        };
        let runtime = registry["runtimes"]
            .get(backend)
            .or_else(|| {
                (settings.backend == "automatic"
                    || settings.backend == "cpu"
                    || registry["backend"] == backend)
                    .then_some(&registry)
            })
            .ok_or("Install the selected translation backend.")?;
        let executable = inside(&root, &runtime["executable"])?;
        let name = if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        if executable.file_name().is_none_or(|s| s != name)
            || !executable
                .strip_prefix(&root)?
                .components()
                .next()
                .is_some_and(|s| {
                    s.as_os_str()
                        .to_string_lossy()
                        .starts_with("runtime-b11146-")
                })
        {
            return Err("Unsupported translation runtime.".into());
        }
        let info = &registry["models"][&settings.profile];
        let model =
            inside(&root, &info["path"]).map_err(|_| "Install the selected translation model.")?;
        if model.extension().is_none_or(|s| s != "gguf")
            || info["size"].as_u64() != Some(model.metadata()?.len())
        {
            return Err("The translation model is incomplete.".into());
        }
        Ok(Self {
            executable,
            model,
            cpu: backend == "cpu",
            keep_warm: settings.keep_warm,
        })
    }

    fn start(self) -> Result<Server> {
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| "Cannot start local translation.")?;
        let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut cmd = Command::new(&self.executable);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let child = cmd
            .current_dir(self.executable.parent().unwrap())
            .env("LLAMA_API_KEY", &key)
            .arg("--model")
            .arg(&self.model)
            .args([
                "--alias",
                "hy-mt3",
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "-ngl",
                if self.cpu { "0" } else { "99" },
                "--ctx-size",
                "8192",
                "--parallel",
                "1",
                "--sleep-idle-seconds",
                if self.keep_warm { "-1" } else { "60" },
                "--cache-ram",
                "0",
                "--no-context-shift",
                "--jinja",
                "--no-webui",
                "--no-agent",
                "--log-disable",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Server {
            launch: self,
            child,
            endpoint: format!("http://127.0.0.1:{port}/v1"),
            key,
        })
    }
}

struct Server {
    launch: Launch,
    child: Child,
    endpoint: String,
    key: String,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn defaults(root: &Path) -> Settings {
    for name in ["quality", "lightweight", "compact"] {
        let settings = Settings {
            provider: "server".into(),
            profile: name.into(),
            enabled: true,
            ..Default::default()
        };
        if Launch::installed(root, &settings).is_ok() {
            return settings;
        }
    }
    Settings::default()
}

#[derive(Default)]
pub struct Manager(Mutex<Option<Server>>);
impl Manager {
    pub fn stop(&self) {
        self.0.lock().unwrap().take();
    }
    pub fn prepare(
        &self,
        root: &Path,
        settings: &mut Settings,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        if settings.provider != "server" || !settings.auto_start {
            return Ok(());
        }
        let launch = Launch::installed(root, settings)?;
        let started = Instant::now();
        let auth;
        {
            let mut slot = self.0.lock().unwrap();
            if cancelled.load(Ordering::Acquire) {
                return Err("Cancelled.".into());
            }
            if let Some(server) = slot.as_mut() {
                if launch != server.launch || server.child.try_wait()?.is_some() {
                    slot.take();
                }
            }
            if slot.is_none() {
                *slot = Some(launch.start()?);
            }
            let server = slot.as_ref().unwrap();
            settings.endpoint = server.endpoint.clone();
            settings.model = "hy-mt3".into();
            auth = format!("Bearer {}", server.key);
        }
        let probe: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(1)))
            .build()
            .into();
        while started.elapsed() < Duration::from_secs(120) {
            if cancelled.load(Ordering::Acquire) {
                return Err("Cancelled.".into());
            }
            {
                let mut slot = self.0.lock().unwrap();
                let server = slot
                    .as_mut()
                    .filter(|s| s.endpoint == settings.endpoint)
                    .ok_or("Translation stopped.")?;
                if server.child.try_wait()?.is_some() {
                    return Err("Local model failed to start.".into());
                }
            }
            if probe
                .get(format!("{}/models", settings.endpoint))
                .header("Authorization", &auth)
                .call()
                .is_ok_and(|r| r.status() == 200)
            {
                settings.authorization = Some(auth);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("Translation model startup timed out.".into())
    }
}

#[test]
fn registry_confines_the_executable_and_model_to_the_installation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let exe = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    fs::create_dir(root.join("runtime-b11146-test"))?;
    let runtime = format!("runtime-b11146-test/{exe}");
    fs::write(root.join(&runtime), [])?;
    fs::write(root.join("model.gguf"), b"GGUF")?;
    let settings = Settings {
        provider: "server".into(),
        ..Default::default()
    };
    let save = |path: &str, file: &str| {
        fs::write(
            root.join("installation.json"),
            serde_json::json!({
                "executable":path,"models":{"compact":{"path":file,"size":4}}
            })
            .to_string(),
        )
    };
    save(&runtime, "model.gguf")?;
    assert!(Launch::installed(root, &settings).is_ok());
    let detected = defaults(root);
    assert!(detected.enabled && detected.profile == "compact");
    save(&runtime, "../model.gguf")?;
    assert!(!defaults(root).enabled);
    assert!(Launch::installed(root, &settings).is_err());
    save(&runtime, "model.gguf")?;
    fs::write(root.join("model.gguf"), b"GG")?;
    assert!(Launch::installed(root, &settings).is_err());
    fs::write(root.join(exe), [])?;
    fs::write(root.join("model.gguf"), b"GGUF")?;
    save(exe, "model.gguf")?;
    assert!(Launch::installed(root, &settings).is_err());
    Ok(())
}
