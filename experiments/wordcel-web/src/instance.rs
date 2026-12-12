use interprocess::local_socket::{prelude::*, Listener, ListenerOptions, Stream};
use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};
use wordcel_web::Result;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Launch {
    pub text: String,
    pub scan: bool,
}

pub struct Owner {
    _lock: File,
    listener: Listener,
    key: u128,
}

fn name(key: u128) -> io::Result<interprocess::local_socket::Name<'static>> {
    use sha2::Digest;
    let id = format!("{:x}", sha2::Sha256::digest(key.to_le_bytes()));
    format!("wordcel-rust-{}", &id[..32])
        .to_ns_name::<interprocess::local_socket::GenericNamespaced>()
}

fn forward(path: &Path, request: &Launch) -> Result<()> {
    let key = fs::read_to_string(path)?.parse::<u128>()?;
    let mut stream = Stream::connect(name(key)?)?;
    let mut bytes = serde_json::to_vec(&(key.to_string(), request))?;
    bytes.push(b'\n');
    stream.write_all(&bytes)?;
    Ok(())
}

pub fn acquire(
    root: &Path,
    text: &str,
    scan: bool,
    background: bool,
    forwardable: bool,
) -> Result<Option<Owner>> {
    fs::create_dir_all(root)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("instance.lock"))?;
    let endpoint = root.join("instance.endpoint");
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            if background {
                return Ok(None);
            }
            if !forwardable {
                return Err("This data directory is already in use.".into());
            }

            let request = Launch {
                text: text.chars().take(2000).collect(),
                scan,
            };
            let deadline = Instant::now() + Duration::from_secs(1);
            loop {
                match forward(&endpoint, &request) {
                    Ok(()) => return Ok(None),
                    Err(e) if Instant::now() >= deadline => return Err(e),
                    _ => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        }
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let key = {
        let mut buf = [0; 16];
        getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
        u128::from_le_bytes(buf)
    };
    let listener = ListenerOptions::new().name(name(key)?).create_sync()?;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    write!(tmp, "{key}")?;
    tmp.persist(endpoint)?;
    Ok(Some(Owner {
        _lock: file,
        listener,
        key,
    }))
}

impl Owner {
    pub fn next(&self) -> io::Result<Launch> {
        let mut stream = self.listener.accept()?;
        stream.set_nonblocking(true)?;
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut bytes = Vec::new();
        let mut chunk = [0; 1024];
        while bytes.len() < 16384 && Instant::now() < deadline {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    bytes.extend_from_slice(&chunk[..n]);
                    if bytes.last() == Some(&b'\n') {
                        let (key, mut request): (String, Launch) = serde_json::from_slice(&bytes)?;
                        if key != self.key.to_string() {
                            break;
                        }
                        request.text = request.text.chars().take(2000).collect();
                        return Ok(request);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("Incomplete launch request"))
    }
}
#[test]
fn forwards_text_and_releases_lock() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let owner = acquire(root, "", false, false, true)?.unwrap();
    assert!(acquire(root, "猫", false, false, true)?.is_none());
    assert_eq!(owner.next()?.text, "猫");
    assert!(acquire(root, "", false, true, true)?.is_none());
    assert!(acquire(root, "", true, false, true)?.is_none());
    assert!(owner.next()?.scan);
    assert!(acquire(root, "", false, false, false).is_err());
    drop(owner);
    assert!(acquire(root, "", false, false, true)?.is_some());
    Ok(())
}
