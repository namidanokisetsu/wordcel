use super::{Engine, Provider};
use image::DynamicImage;
use std::sync::{atomic::AtomicBool, Arc};
use std::sync::{mpsc, OnceLock};
use wordcel_web::{ocr::Paragraph, Result};

struct Request {
    provider: Provider,
    stopped: Option<Arc<AtomicBool>>,
    image: Option<DynamicImage>,
    reply: mpsc::Sender<std::result::Result<Vec<Paragraph>, String>>,
}

// Keep Windows OCR and its WinRT apartment on the same thread for their entire lifetime.
fn worker() -> &'static mpsc::Sender<Request> {
    static QUEUE: OnceLock<mpsc::Sender<Request>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (send, requests) = mpsc::channel::<Request>();
        std::thread::spawn(move || {
            let mut active: Option<(Provider, Engine)> = None;
            for Request {
                provider,
                stopped,
                image,
                reply,
            } in requests
            {
                if active.as_ref().map(|(key, _)| key) != Some(&provider) {
                    match Engine::new(&provider) {
                        Ok(engine) => active = Some((provider, engine)),
                        Err(error) => {
                            let _ = reply.send(Err(error.to_string()));
                            continue;
                        }
                    }
                }
                let result = match image {
                    Some(image) => active
                        .as_ref()
                        .unwrap()
                        .1
                        .scan(image, stopped.as_deref())
                        .map_err(|e| e.to_string()),
                    None => Ok(Vec::new()),
                };
                let _ = reply.send(result);
            }
        });
        send
    })
}

pub(super) struct Recognizer {
    provider: Provider,
    pub(super) stopped: Option<Arc<AtomicBool>>,
}

impl Provider {
    pub fn preload(&self) {
        let _ = worker().send(Request {
            provider: self.clone(),
            stopped: None,
            image: None,
            reply: mpsc::channel().0,
        });
    }
}
impl Recognizer {
    pub(super) fn new(provider: &Provider) -> Result<Self> {
        let engine = Self {
            provider: provider.clone(),
            stopped: None,
        };
        engine.request(None)?;
        Ok(engine)
    }
    fn request(&self, image: Option<DynamicImage>) -> Result<Vec<Paragraph>> {
        let (reply, result) = mpsc::channel();
        worker()
            .send(Request {
                provider: self.provider.clone(),
                stopped: self.stopped.clone(),
                image,
                reply,
            })
            .map_err(|_| "OCR unavailable.")?;
        Ok(result.recv()??)
    }
    pub(super) fn scan(&self, image: DynamicImage) -> Result<Vec<Paragraph>> {
        self.request(Some(image))
    }
}
