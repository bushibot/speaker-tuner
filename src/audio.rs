//! Everything that reads the sound system: outputs, formats, what the screen or receiver accepts.
use serde_json::Value;
use std::{collections::HashMap, env, fs, path::PathBuf, process::{Command, Output as Done, Stdio}};

pub const NODE: &str = "speaker_tuner";

pub struct Spk { pub pulse: &'static str, pub pw: &'static str, pub label: &'static str, pub angle: f32 }
macro_rules! spk { ($($p:literal $w:literal $l:literal $a:literal),* $(,)?) => { &[$(Spk { pulse: $p, pw: $w, label: $l, angle: $a }),*] } }
/// In the order speakers are shown and tested. Angle: 0 is in front, clockwise.
pub const SPEAKERS: &[Spk] = spk![
    "mono" "MONO" "Mono" 0.0, "front-left" "FL" "Front left" -30.0, "front-left-of-center" "FLC" "Front left center" -15.0,
    "front-center" "FC" "Center" 0.0, "front-right-of-center" "FRC" "Front right center" 15.0, "front-right" "FR" "Front right" 30.0,
    "side-left" "SL" "Side left" -90.0, "side-right" "SR" "Side right" 90.0, "rear-left" "RL" "Rear left" -120.0,
    "rear-center" "RC" "Rear center" 180.0, "rear-right" "RR" "Rear right" 120.0, "lfe" "LFE" "Subwoofer" 74.0,
];
pub fn spk(c: &str) -> Option<&'static Spk> { SPEAKERS.iter().find(|s| s.pulse == c) }
pub fn label(c: &str) -> &str { spk(c).map_or(c, |s| s.label) }
pub fn pw(c: &str) -> String { spk(c).map_or_else(|| c.to_uppercase(), |s| s.pw.into()) }

pub fn home() -> PathBuf { env::var_os("HOME").unwrap_or_default().into() }
pub fn conf_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| home().join(".config"), PathBuf::from).join("speaker-tuner")
}
pub fn graph_file() -> PathBuf { conf_dir().join("tuned.conf") }

/// A command without Steam's overlay and runtime libraries, answering in English.
pub fn cmd(a: &[&str]) -> Command {
    let mut c = Command::new(a[0]);
    c.args(&a[1..]).env_remove("LD_PRELOAD").env_remove("LD_LIBRARY_PATH").env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    c
}
pub fn run(a: &[&str]) -> Option<Done> { cmd(a).output().ok() }
pub fn ok(a: &[&str]) -> bool { run(a).is_some_and(|o| o.status.success()) }
pub fn text(a: &[&str]) -> String { run(a).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() }
pub fn list(what: &str) -> Vec<Value> {
    match serde_json::from_str(&text(&["pactl", "-f", "json", "list", what])) { Ok(Value::Array(v)) => v, _ => vec![] }
}
fn s(v: &Value) -> String { v.as_str().unwrap_or_default().into() }

#[derive(Clone, PartialEq, Debug)]
pub enum Engine {
    /// WirePlumber 0.5+: the filter sits invisibly in front of the real output.
    Smart,
    /// Older: the filter is a separate output that becomes the default.
    Separate,
    /// No tuning here, and why.
    Off(String),
}

impl Engine {
    pub fn detect() -> Engine {
        let server = text(&["pactl", "info"]);
        if server.is_empty() { return Engine::Off("Can't reach the sound server. Is pactl installed?".into()); }
        if !server.contains("PipeWire") { return Engine::Off("Tuning needs PipeWire. This system uses PulseAudio.".into()); }
        if run(&["systemctl", "--user", "is-active", "default.target"]).is_none() { return Engine::Off("Tuning needs systemd.".into()); }
        if smart_version(&text(&["wireplumber", "--version"])) { Engine::Smart } else { Engine::Separate }
    }
}
fn smart_version(t: &str) -> bool {
    let v = t.lines().filter_map(|l| l.split_whitespace().last()).filter_map(|w| {
        let mut p = w.split('.').map(|x| x.parse::<u32>());
        Some((p.next()?.ok()?, p.next()?.ok()?))
    }).last();
    v.is_some_and(|v| v >= (0, 5))
}

#[derive(Clone, Default, Debug)]
pub struct Hdmi { pub name: String, pub pcm: u32, pub formats: Vec<String> }

#[derive(Clone, Default, Debug)]
pub struct Output {
    pub name: String, pub desc: String, pub spec: String, pub volume: String,
    /// Channels in the order the output wants them, and in the order we show them.
    pub raw: Vec<String>, pub chans: Vec<String>,
    pub device: String, pub hdmi: Option<Hdmi>,
}

impl Output {
    /// `want` or the default output. When our own filter is the default, the output behind it.
    pub fn find(want: Option<&str>) -> Option<Output> {
        let sinks = list("sinks");
        let mut name = want.map_or_else(|| text(&["pactl", "get-default-sink"]), String::from);
        if name == NODE { name = tuned_target().unwrap_or_default(); }
        let sink = sinks.iter().find(|x| x["name"] == *name)
            .or_else(|| if want.is_some() { None } else { sinks.iter().find(|x| x["name"] != NODE) })?;
        let p = &sink["properties"];
        let raw: Vec<String> = s(&sink["channel_map"]).split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
        let mut chans = raw.clone();
        chans.sort_by_key(|c| SPEAKERS.iter().position(|k| k.pulse == *c).unwrap_or(99));
        let volume = if sink["mute"] == true { "muted".into() } else {
            sink["volume"].as_object().and_then(|m| m.values().next()).map_or("?".into(), |v| s(&v["value_percent"]).trim().into())
        };
        let hdmi = if s(&sink["name"]).contains("hdmi") || s(&p["device.profile.name"]).contains("hdmi") {
            p["alsa.card"].as_str().and_then(hdmi_info)
        } else { None };
        Some(Output { name: s(&sink["name"]), desc: s(&sink["description"]), spec: s(&sink["sample_specification"]),
                      volume, raw, chans, device: s(&p["device.name"]), hdmi })
    }

    pub fn layout(&self) -> String {
        let (n, lfe) = (self.raw.len(), self.raw.iter().any(|c| c == "lfe"));
        match (n, lfe) {
            (1, _) => "Mono", (2, _) => "Stereo 2.0", (3, true) => "Stereo 2.1", (4, false) => "Quad 4.0", (5, true) => "Surround 4.1",
            (5, _) => "Surround 5.0", (6, _) => "Surround 5.1", (7, _) => "Surround 6.1", (8, _) => "Surround 7.1",
            _ => return format!("{n} channels"),
        }.into()
    }

    pub fn formats(&self) -> Vec<Format> {
        list("cards").iter().find(|c| !self.device.is_empty() && c["name"] == *self.device).map_or(vec![], card_formats)
    }
}

pub fn tuned_target() -> Option<String> {
    let g = fs::read_to_string(graph_file()).ok()?;
    let line = g.lines().find_map(|l| l.trim().strip_prefix("# output = "))?;
    serde_json::from_str(line).ok()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Format { pub profile: String, pub name: String, pub current: bool, pub loses_mic: bool }

/// One entry per output format. Keeps the microphone half of the current profile when the card can.
fn card_formats(card: &Value) -> Vec<Format> {
    let halves = |p: &str| {
        let part = |k: &str| p.split('+').find(|x| x.starts_with(k)).map(String::from);
        (part("output:"), part("input:"))
    };
    let active = s(&card["active_profile"]);
    let (cur_out, cur_in) = halves(&active);
    let Some(profiles) = card["profiles"].as_object() else { return vec![] };
    let mut best: Vec<(String, u8, i64, Format)> = vec![];
    for (id, p) in profiles {
        let (Some(out), inp) = halves(id) else { continue };
        if p["sinks"] != 1 || p["available"] == false || p["available"] == "no" { continue; }
        // Same microphone, then any microphone, then none. Without one in use, plain output wins.
        let rank = match (&cur_in, &inp) { (a, b) if a == b => 3, (Some(_), Some(_)) => 2, (None, _) => 1, (Some(_), None) => 0 };
        let desc = s(&p["description"]);
        let name = desc.split(" + ").find(|x| x.contains("Output") || x.contains("Duplex")).unwrap_or(&desc).replace(" Duplex", "").replace(" Output", "");
        let f = Format { profile: id.clone(), name, current: cur_out.as_ref() == Some(&out), loses_mic: rank == 0 };
        let pr = p["priority"].as_i64().unwrap_or(0);
        match best.iter_mut().find(|b| b.0 == out) {
            Some(b) if rank > b.1 => *b = (out, rank, pr, f),
            Some(_) => {}
            None => best.push((out, rank, pr, f)),
        }
    }
    best.sort_by_key(|b| -b.2);
    best.into_iter().map(|b| b.3).collect()
}

/// What the connected screen or receiver says it accepts.
fn hdmi_info(card: &str) -> Option<Hdmi> {
    let mut files: Vec<_> = fs::read_dir(format!("/proc/asound/card{card}")).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("eld"))).collect();
    files.sort();
    files.iter().find_map(|f| parse_eld(&fs::read_to_string(f).ok()?))
}
fn parse_eld(t: &str) -> Option<Hdmi> {
    let m: HashMap<&str, &str> = t.lines().filter_map(|l| l.split_once(char::is_whitespace)).map(|(k, v)| (k, v.trim())).collect();
    if m.get("monitor_present") != Some(&"1") || m.get("eld_valid") != Some(&"1") { return None; }
    let mut h = Hdmi { name: m.get("monitor_name").unwrap_or(&"").to_string(), ..Default::default() };
    for i in 0..m.get("sad_count").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) {
        let k = m.get(format!("sad{i}_coding_type").as_str()).unwrap_or(&"");
        let k = k.split_once(']').map_or(*k, |x| x.1.trim());
        let inner = k.split_once('(').and_then(|x| x.1.rsplit_once(')')).map(|x| x.0);
        let k = inner.filter(|x| x.contains("Dolby")).unwrap_or_else(|| k.split('/').next().unwrap());
        if k == "LPCM" {
            h.pcm = h.pcm.max(m.get(format!("sad{i}_channels").as_str()).and_then(|v| v.parse().ok()).unwrap_or(0));
        } else if !k.is_empty() && !k.contains("DSD") && !h.formats.iter().any(|x| x == k) { h.formats.push(k.into()); }
    }
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn card(active: &str) -> Value {
        json!({"active_profile": active, "profiles": {
            "output:analog-stereo+input:analog-stereo": {"description": "Analog Stereo Duplex", "sinks": 1, "priority": 6565, "available": true},
            "output:analog-stereo+input:iec958-stereo": {"description": "Analog Stereo Output + Digital Stereo (IEC958) Input", "sinks": 1, "priority": 6555, "available": true},
            "output:analog-stereo": {"description": "Analog Stereo Output", "sinks": 1, "priority": 6500, "available": true},
            "output:analog-surround-51+input:analog-stereo": {"description": "Analog Surround 5.1 Output + Analog Stereo Input", "sinks": 1, "priority": 1365, "available": true},
            "output:analog-surround-51": {"description": "Analog Surround 5.1 Output", "sinks": 1, "priority": 1300, "available": true},
            "output:hdmi-stereo": {"description": "HDMI", "sinks": 1, "priority": 9000, "available": false},
            "input:analog-stereo": {"description": "Analog Stereo Input", "sinks": 0, "priority": 65, "available": true},
            "off": {"description": "Off", "sinks": 0, "priority": 0, "available": true}}})
    }
    #[test] fn formats_keep_the_microphone() {
        let f = card_formats(&card("output:analog-surround-51+input:analog-stereo"));
        assert_eq!(f.iter().map(|x| x.profile.as_str()).collect::<Vec<_>>(),
                   ["output:analog-stereo+input:analog-stereo", "output:analog-surround-51+input:analog-stereo"]);
        assert_eq!(f.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Analog Stereo", "Analog Surround 5.1"]);
        assert!(f[1].current && !f[0].current && f.iter().all(|x| !x.loses_mic));
    }
    #[test] fn formats_without_a_microphone_stay_that_way() {
        let f = card_formats(&card("output:analog-stereo"));
        assert_eq!(f.iter().map(|x| x.profile.as_str()).collect::<Vec<_>>(), ["output:analog-stereo", "output:analog-surround-51"]);
    }
    #[test] fn wireplumber_versions() {
        assert!(!smart_version("wireplumber\nCompiled with libwireplumber 0.4.13\nLinked with libwireplumber 0.4.13"));
        assert!(smart_version("wireplumber\nCompiled with libwireplumber 0.5.18\nLinked with libwireplumber 0.5.18"));
        assert!(!smart_version(""));
    }
    #[test] fn receiver_details() {
        let h = parse_eld("monitor_present\t\t1\neld_valid\t\t1\nmonitor_name\t\tAVR\nsad_count\t\t3\nsad0_coding_type\t[0x1] LPCM\nsad0_channels\t\t8\nsad1_coding_type\t[0xa] E-AC-3/DD+ (Dolby Digital Plus)\nsad1_channels\t\t8\nsad2_coding_type\t[0x7] DTS\n").unwrap();
        assert_eq!((h.name.as_str(), h.pcm, h.formats.join(",").as_str()), ("AVR", 8, "Dolby Digital Plus,DTS"));
    }
}
