//! Minimal autostart integration without extra dependencies.
//!
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, plus the
//!   Startup-folder shortcut that older installers created.
//! - macOS: `~/Library/LaunchAgents/com.kaiyuan.lanprint.plist`
//! - Linux/UOS: `~/.config/autostart/lanprint.desktop`
//!
//! Windows historically had two independent mechanisms: the Run value written
//! by the app and a `lanPrint.lnk` shortcut written by the zip installer. Both
//! are kept in sync here, so turning autostart off always removes every entry
//! that could start the app at login.

use std::path::{Path, PathBuf};
use std::process::Command;

use tracing::warn;

#[cfg(windows)]
use tracing::debug;

use crate::error::{AppError, Result};

const APP_ID: &str = "lanPrint";

/// Create or remove every login entry for the current user.
pub fn set_enabled(enabled: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| AppError::Platform(e.to_string()))?;
    #[cfg(windows)]
    {
        set_enabled_windows(enabled, &exe)
    }
    #[cfg(target_os = "macos")]
    {
        set_enabled_macos(enabled, &exe)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        set_enabled_linux(enabled, &exe)
    }
}

/// Apply the saved setting on startup. This also removes a stale entry left by
/// an older build or installer, so the system always matches the setting shown
/// in the UI.
pub fn apply_on_startup(enabled: bool) {
    if let Err(err) = set_enabled(enabled) {
        warn!("could not update autostart: {err}");
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn set_enabled_windows(enabled: bool, exe: &Path) -> Result<()> {
    if enabled {
        let value = format!("\"{}\" --tray", exe.display());
        let status = reg(&[
            "add", RUN_KEY, "/v", APP_ID, "/t", "REG_SZ", "/d", &value, "/f",
        ])
        .status()
        .map_err(|e| AppError::Platform(format!("reg add: {e}")))?;
        if !status.success() {
            return Err(AppError::Platform("could not enable autostart".into()));
        }
        // The zip installer used a Startup-folder shortcut instead of the Run
        // value. Remove it so a single mechanism starts the app.
        remove_startup_shortcuts();
        if run_value().is_none() {
            return Err(AppError::Platform(
                "the autostart entry was not created".into(),
            ));
        }
    } else {
        // Missing values make `reg delete` fail; the verification below decides
        // whether the setting really took effect.
        let _ = reg(&["delete", RUN_KEY, "/v", APP_ID, "/f"]).status();
        remove_startup_shortcuts();
        if run_value().is_some() {
            return Err(AppError::Platform(
                "the autostart entry could not be removed".into(),
            ));
        }
    }
    Ok(())
}

/// Current command line stored in the Run key, if any.
#[cfg(windows)]
fn run_value() -> Option<String> {
    let mut cmd = hide_window(Command::new("reg"));
    let output = cmd.args(["query", RUN_KEY, "/v", APP_ID]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_run_value(&String::from_utf8_lossy(&output.stdout))
}

/// Extract the value data from `reg query` output for [`APP_ID`].
#[cfg(any(windows, test))]
fn parse_run_value(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(APP_ID)?;
        let value = rest.trim_start();
        value.starts_with("REG_").then(|| {
            value
                .split_once(char::is_whitespace)
                .map(|(_, data)| data.trim().to_string())
                .unwrap_or_default()
        })
    })
}

/// Shortcuts created by earlier versions of the Windows zip installer.
#[cfg(windows)]
fn startup_shortcuts() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(roaming) = dirs::data_dir() {
        paths.push(
            roaming
                .join("Microsoft/Windows/Start Menu/Programs/Startup")
                .join("lanPrint.lnk"),
        );
    }
    if let Some(program_data) = std::env::var_os("ProgramData") {
        paths.push(
            PathBuf::from(program_data)
                .join("Microsoft/Windows/Start Menu/Programs/StartUp")
                .join("lanPrint.lnk"),
        );
    }
    paths
}

#[cfg(windows)]
fn remove_startup_shortcuts() {
    for shortcut in startup_shortcuts() {
        if shortcut.exists() {
            match std::fs::remove_file(&shortcut) {
                Ok(()) => debug!("removed startup shortcut {}", shortcut.display()),
                Err(err) => warn!("could not remove {}: {err}", shortcut.display()),
            }
        }
    }
}

#[cfg(windows)]
fn reg(args: &[&str]) -> Command {
    let mut cmd = hide_window(Command::new("reg"));
    cmd.args(args);
    cmd
}

#[cfg(windows)]
fn hide_window(mut cmd: Command) -> Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
    cmd
}

#[cfg(target_os = "macos")]
fn set_enabled_macos(enabled: bool, exe: &Path) -> Result<()> {
    let path = plist_path();
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.kaiyuan.lanprint</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>--tray</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><false/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#,
            exe = exe.display()
        );
        std::fs::write(&path, plist)?;
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn plist_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/LaunchAgents/com.kaiyuan.lanprint.plist")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn set_enabled_linux(enabled: bool, exe: &Path) -> Result<()> {
    let path = desktop_path();
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=lanPrint\nComment=Cross-platform printer sharing\nExec=\"{}\" --tray\nX-GNOME-Autostart-enabled=true\nTerminal=false\n",
            exe.display()
        );
        std::fs::write(&path, desktop)?;
        let _ = Command::new("chmod")
            .args(["+x", &path.display().to_string()])
            .status();
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn desktop_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("autostart/lanprint.desktop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_run_value_output() {
        let output = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    lanPrint    REG_SZ    \"C:\\Program Files\\lanPrint\\lanPrint.exe\" --tray\r\n\r\n";
        assert_eq!(
            parse_run_value(output).as_deref(),
            Some("\"C:\\Program Files\\lanPrint\\lanPrint.exe\" --tray")
        );
        assert!(parse_run_value("").is_none());
        assert!(parse_run_value(
            "ERROR: The system was unable to find the specified registry key or value."
        )
        .is_none());
    }
}
