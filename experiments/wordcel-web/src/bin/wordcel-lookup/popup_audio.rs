use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;
use wordcel_web::audio::playback::{AudioRequest, Player, Settings};
use wordcel_web::Result;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Request {
    Settings,
    Play { audio: AudioRequest },
}

pub fn serve(resources: &Path, settings_path: &Path, profile: &str) -> Result<()> {
    let mut player = Player::default();
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let settings: Value = std::fs::read(settings_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let audio_settings = Settings::from_profile(&settings, profile);
        let response = match serde_json::from_str(&line) {
            Ok(Request::Settings) => json!({
                "audio": audio_settings.description("tr", resources),
                "replay": settings["shortcuts"][profile]["replay"].as_str().unwrap_or("KeyR"),
            }),
            Ok(Request::Play { audio }) => player
                .perform(resources, audio, &audio_settings, || false)
                .unwrap_or_else(|error| json!({"error":error.to_string()})),
            Err(error) => json!({"error":error.to_string()}),
        };
        serde_json::to_writer(&mut output, &response)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
