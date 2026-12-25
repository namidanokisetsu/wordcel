use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

fn managed_css(display: &DisplayPrefs) -> String {
    let appearance = &display.appearance;
    let (scheme, colors) = match appearance.theme.as_str() {
        "Ink" => ("dark", ["#191A1D", "#F5F5F7", "#A9CBFF", "#D1D5DD"]),
        "Paper" => ("light", ["#FCFCFD", "#1D2330", "#2453A1", "#495568"]),
        "Blue Hour" => ("dark", ["#111C2E", "#EEF4FF", "#92DFE8", "#B6C7E4"]),
        "Dracula" => ("dark", ["#100D17", "#F8F8F2", "#FF92D0", "#C8ACFF"]),
        "Light" => ("light", ["#F6F5EE", "#2B3434", "#315A57", "#52656A"]),
        _ => ("dark", ["#1E242D", "#EEEEF0", "#8DC5FA", "#B4CDE8"]),
    };
    let scale = f64::from(appearance.scale.clamp(70, 200)) / 100.;
    let parts = if display.show_parts_of_speech {
        "inline"
    } else {
        "none"
    };
    format!(
        ":root, .sample-body {{\n  color-scheme: {scheme};\n  --background: {};\n  --foreground: {};\n  --headword: {};\n  --reading: {};\n  --body-size: {:.2}px;\n  --heading-size: {:.2}px;\n  --reading-size: {:.2}px;\n  --sentence-size: {:.2}px;\n  --part-of-speech: {parts};\n}}\n",
        colors[0], colors[1], colors[2], colors[3], 15. * scale, 20. * scale, 16. * scale, 15. * scale
    )
}

impl Desktop {
    fn style_folder(&self, profile: &str) -> PathBuf {
        let name = if profile
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            && !profile.is_empty()
            && profile.len() <= 64
        {
            format!("profile-{profile}")
        } else {
            format!("profile-{:x}", Sha256::digest(profile))
        };
        self.settings_path.with_file_name("profiles").join(name)
    }

    pub(super) fn popup_styles(&self, profile: &str) -> (String, String) {
        let path = self.style_folder(profile).join("popup.css");
        let mut custom = String::new();
        if let Ok(file) = fs::File::open(path) {
            if file.take(262_145).read_to_string(&mut custom).is_err() || custom.len() > 262_144 {
                custom.clear();
            }
        }
        (managed_css(&self.display_prefs(profile)), custom)
    }

    pub(super) fn write_appearance(&self, profile: &str, display: &DisplayPrefs) -> Result<()> {
        let folder = self.style_folder(profile);
        fs::create_dir_all(&folder)?;
        let mut file = tempfile::NamedTempFile::new_in(&folder)?;
        file.write_all(managed_css(display).as_bytes())?;
        file.persist(folder.join("appearance.css"))?;
        Ok(())
    }

    pub(super) fn open_popup_css(&self, profile: &str) -> Result<()> {
        let folder = self.style_folder(profile);
        fs::create_dir_all(&folder)?;
        let path = folder.join("popup.css");
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        #[cfg(windows)]
        std::process::Command::new("notepad.exe")
            .arg(path)
            .spawn()?;
        #[cfg(target_os = "macos")]
        std::process::Command::new("open")
            .arg("-t")
            .arg(path)
            .spawn()?;
        Ok(())
    }
}
