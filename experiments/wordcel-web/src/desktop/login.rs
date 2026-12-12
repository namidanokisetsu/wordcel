use super::*;

pub(super) fn available(options: &Options) -> bool {
    if !options.writable || options.report.is_some() || options.exit_on_close {
        return false;
    }
    let Some(dirs) = ProjectDirs::from("org", "Wordcel", "Wordcel Rust Dev") else {
        return false;
    };
    if options.root != dirs.data_local_dir() {
        return false;
    }
    let Ok(path) = std::env::current_exe() else {
        return false;
    };
    #[cfg(windows)]
    return path.file_name().is_some_and(|v| v == "wordcel.exe");
    #[cfg(target_os = "macos")]
    return !path.starts_with("/Volumes") && path.ends_with("Contents/MacOS/wordcel");
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

#[cfg(windows)]
pub(super) fn registration(change: Option<bool>) -> Result<bool> {
    use windows_registry::CURRENT_USER;
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Wordcel Rust Dev";
    let command = format!(r#""{}" --background"#, std::env::current_exe()?.display());
    let current = CURRENT_USER
        .open(RUN)
        .and_then(|key| key.get_string(NAME))
        .ok();
    let enabled = current.as_deref() == Some(&command);
    match change {
        Some(true) if !enabled => CURRENT_USER.create(RUN)?.set_string(NAME, command)?,
        Some(false) if enabled => CURRENT_USER.create(RUN)?.remove_value(NAME)?,
        _ => return Ok(enabled),
    }
    Ok(change == Some(true))
}

#[cfg(target_os = "macos")]
pub(super) fn registration(change: Option<bool>) -> Result<bool> {
    use std::io::Write;
    let dirs = directories::BaseDirs::new().ok_or("Missing home folder.")?;
    let folder = dirs.home_dir().join("Library/LaunchAgents");
    let path = folder.join("org.wordcel.rust-dev.plist");
    let exe = std::env::current_exe()?;
    let bundle = exe
        .ancestors()
        .nth(3)
        .ok_or("Missing application bundle.")?;
    let name = bundle
        .to_str()
        .ok_or("Invalid bundle name.")?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let agent = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>org.wordcel.rust-dev</string>
<key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-g</string><string>{name}</string><string>--args</string><string>--background</string></array>
<key>RunAtLoad</key><true/>
<key>LimitLoadToSessionType</key><string>Aqua</string>
</dict></plist>"#
    );
    let enabled = fs::read_to_string(&path).ok().as_ref() == Some(&agent);
    match change {
        Some(true) if !enabled => {
            fs::create_dir_all(&folder)?;
            let mut file = tempfile::NamedTempFile::new_in(&folder)?;
            file.write_all(agent.as_bytes())?;
            file.persist(path)?;
        }
        Some(false) if enabled => fs::remove_file(path)?,
        _ => return Ok(enabled),
    }
    Ok(change == Some(true))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) fn registration(_: Option<bool>) -> Result<bool> {
    Ok(false)
}
