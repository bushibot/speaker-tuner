//! Copies the program into place, adds a menu entry, and asks a running Steam to add it.
use crate::{audio::*, tuning};
use std::{env, fs, os::unix::fs::PermissionsExt, path::PathBuf};

fn bin() -> PathBuf { home().join(".local/bin/speaker-tuner") }
fn menu() -> PathBuf {
    env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map_or_else(|| home().join(".local/share"), PathBuf::from).join("applications/speaker-tuner.desktop")
}

pub fn install() -> Result<(), String> {
    let e = |e: std::io::Error| format!("Could not install: {e}");
    let me = env::current_exe().map_err(e)?;
    fs::create_dir_all(bin().parent().unwrap()).map_err(e)?;
    fs::create_dir_all(menu().parent().unwrap()).map_err(e)?;
    if me != fs::canonicalize(bin()).unwrap_or_default() {
        let new = bin().with_extension("new"); // the old one may be running
        fs::copy(&me, &new).map_err(e)?;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(e)?;
        fs::rename(&new, bin()).map_err(e)?;
    }
    fs::write(menu(), format!("[Desktop Entry]\nType=Application\nName=Speaker Tuner\nComment=See, test and time-align your speakers\nExec=\"{}\"\nIcon=audio-speakers\nCategories=AudioVideo;Audio;Settings;\n", bin().display())).map_err(e)?;
    fs::set_permissions(menu(), fs::Permissions::from_mode(0o755)).map_err(e)?;
    println!("Installed to {}", bin().display());
    let missing: Vec<_> = ["pactl", "paplay", "pw-cli"].into_iter().filter(|c| run(&[c, "--version"]).is_none()).collect();
    if !missing.is_empty() { println!("Missing: {}. Install your system's pulseaudio-utils and pipewire tools.", missing.join(", ")); }
    if ["espeak-ng", "espeak"].iter().all(|c| run(&[c, "--version"]).is_none()) { println!("Optional: install espeak-ng to hear each speaker's name."); }
    if in_steam() { println!("It is already in Steam."); return Ok(()); }
    if !ok(&["pgrep", "-x", "steam"]) { println!("Steam isn't running. Start Steam and run --install again to add it there."); return Ok(()); }
    // The same request SteamOS's "Add to Steam" sends.
    let url: String = menu().to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let _ = fs::write(env::temp_dir().join("addnonsteamgamefile"), "");
    println!("{}", if ok(&["steam", &format!("steam://addnonsteamgame/{url}")]) { "Asked Steam to add it. Look for Speaker Tuner in your library." }
             else { "Steam didn't answer. In Steam use Games > Add a Non-Steam Game." });
    Ok(())
}
fn in_steam() -> bool {
    fs::read_dir(home().join(".local/share/Steam/userdata")).into_iter().flatten().flatten()
        .filter_map(|d| fs::read(d.path().join("config/shortcuts.vdf")).ok())
        .any(|b| b.windows(18).any(|w| w == b"/bin/speaker-tuner"))
}

pub fn uninstall() -> Result<(), String> {
    tuning::turn_off();
    for f in [bin(), menu(), tuning::unit_file(), graph_file()] {
        if let Err(e) = fs::remove_file(&f) && e.kind() != std::io::ErrorKind::NotFound { return Err(format!("Could not remove {}: {e}", f.display())); }
    }
    ok(&["systemctl", "--user", "daemon-reload"]);
    println!("Removed. Your settings are still in {}. Remove the Steam entry from Steam itself.", conf_dir().display());
    Ok(())
}
