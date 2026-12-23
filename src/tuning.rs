//! Per-speaker distance, level and "not connected", saved per output, applied by a small PipeWire filter.
use crate::audio::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write as _, fs, io, thread::sleep, time::Duration};

const SPEED: f64 = 343.0; // metres per second, air at about 20 C
const UNIT: &str = "speaker-tuner";
pub const MAX_CHANNELS: usize = 8; // the filter's mixer has eight inputs

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Speaker { pub distance: f64, pub trim: f64, pub connected: bool }
impl Default for Speaker { fn default() -> Self { Speaker { distance: 2.5, trim: 0.0, connected: true } } }

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings { pub unit: String, pub outputs: BTreeMap<String, BTreeMap<String, Speaker>> }
impl Default for Settings { fn default() -> Self { Settings { unit: "m".into(), outputs: BTreeMap::new() } } }

impl Settings {
    fn file() -> std::path::PathBuf { conf_dir().join("settings.json") }
    pub fn load() -> Settings { fs::read(Self::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
    pub fn save(&self) -> io::Result<()> { write(&Self::file(), &serde_json::to_string_pretty(self)?) }
    pub fn metric(&self) -> bool { self.unit != "ft" }
    pub fn show(&self, m: f64) -> String { if self.metric() { format!("{m:.2} m") } else { format!("{:.1} ft", m / 0.3048) } }
    pub fn get(&self, o: &Output, c: &str) -> Speaker { self.outputs.get(&o.name).and_then(|e| e.get(c)).cloned().unwrap_or_default() }
    fn edit(&mut self, o: &Output, c: &str) -> &mut Speaker { self.outputs.entry(o.name.clone()).or_default().entry(c.into()).or_default() }
    pub fn change(&mut self, o: &Output, c: &str, dist: f64, trim: f64) {
        let e = self.edit(o, c);
        e.distance = ((e.distance + dist).clamp(0.3, 15.0) * 1e4).round() / 1e4;
        e.trim = ((e.trim + trim).clamp(-12.0, 0.0) * 10.0).round() / 10.0; // cut only
    }
    /// Refuses to disconnect the last speaker that isn't a subwoofer.
    pub fn flip_connected(&mut self, o: &Output, c: &str) -> bool {
        let left = o.raw.iter().any(|x| x != c && x != "lfe" && self.get(o, x).connected);
        let on = self.get(o, c).connected;
        if on && !left { return false; }
        self.edit(o, c).connected = !on;
        true
    }
    pub fn reset(&mut self, o: &Output) { self.outputs.remove(&o.name); }

    /// Seconds to hold this speaker back so it lands with the farthest one.
    pub fn delay(&self, o: &Output, c: &str) -> f64 {
        let me = self.get(o, c);
        if !me.connected { return 0.0; }
        let far = o.raw.iter().map(|x| self.get(o, x)).filter(|s| s.connected).fold(0.0, |a, s| f64::max(a, s.distance));
        (far - me.distance) / SPEED
    }

    /// Where a channel's sound goes: itself, or the nearest connected speakers.
    fn route(&self, o: &Output, c: &str) -> Vec<(String, f64)> {
        let on = |x: &str| o.raw.iter().any(|r| r == x) && self.get(o, x).connected;
        if on(c) { return vec![(c.into(), 1.0)]; }
        const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let front: &[(&str, f64)] = &[("front-left", H), ("front-right", H)];
        let options: Vec<Vec<(&str, f64)>> = match c {
            "front-center" | "lfe" | "mono" => vec![front.to_vec(), vec![("front-center", 1.0)]],
            "rear-center" => vec![vec![("rear-left", H), ("rear-right", H)], vec![("side-left", H), ("side-right", H)], front.to_vec()],
            _ => {
                let side = if c.contains("left") { "left" } else { "right" };
                let names: &[&str] = match c {
                    x if x.starts_with("rear") => &["side", "front"], x if x.starts_with("side") => &["rear", "front"],
                    x if x.ends_with("of-center") => &["front"], _ => &[],
                };
                let mut v: Vec<Vec<(&str, f64)>> = names.iter().map(|n| {
                    let full = format!("{n}-{side}");
                    vec![(SPEAKERS.iter().find(|s| s.pulse == full).unwrap().pulse, 1.0)]
                }).collect();
                v.push(vec![("front-center", 1.0)]);
                v
            }
        };
        if let Some(v) = options.into_iter().find(|v| v.iter().all(|(x, _)| on(x))) { return v.into_iter().map(|(x, g)| (x.into(), g)).collect(); }
        o.chans.iter().find(|x| *x != "lfe" && on(x)).map_or(vec![], |x| vec![(x.clone(), 1.0)])
    }

    /// fold[to][from] and level[to], in the output's own channel order. Together they never add up to more than 1,
    /// so tuning can't clip. A speaker that is used always carries its own sound at 1 in `fold`: PipeWire 0.3's
    /// mixer ignores the gain of a lone input, so levels are a separate step.
    fn gains(&self, o: &Output) -> (Vec<Vec<f64>>, Vec<f64>) {
        let n = o.raw.len();
        let mut g = vec![vec![0.0; n]; n];
        for (from, c) in o.raw.iter().enumerate() {
            for (to, gain) in self.route(o, c) {
                let k = o.raw.iter().position(|x| *x == to).unwrap();
                g[k][from] = gain;
            }
        }
        let mut level: Vec<f64> = o.raw.iter().map(|c| 10f64.powf(self.get(o, c).trim / 20.0)).collect();
        let top = g.iter().zip(&level).map(|(r, l)| r.iter().sum::<f64>() * l).fold(1.0, f64::max);
        level.iter_mut().for_each(|x| *x /= top);
        (g, level)
    }

    pub fn graph(&self, o: &Output, engine: &Engine) -> String {
        let ((g, level), names) = (self.gains(o), o.raw.iter().map(|c| pw(c)).collect::<Vec<_>>());
        let (mut nodes, mut links) = (String::new(), String::new());
        for (k, p) in names.iter().enumerate() {
            let gains: String = (0..names.len()).map(|i| format!(" \"Gain {}\" = {:.5}", i + 1, g[k][i])).collect();
            let half = level[k] / 2.0; // fed twice, so that the gain counts
            let _ = write!(nodes, "          {{ type = builtin name = in_{p} label = copy }}\n          {{ type = builtin name = mix_{p} label = mixer control = {{{gains} }} }}\n          {{ type = builtin name = level_{p} label = mixer control = {{ \"Gain 1\" = {half:.5} \"Gain 2\" = {half:.5} }} }}\n          {{ type = builtin name = delay_{p} label = delay config = {{ \"max-delay\" = 0.1 }} control = {{ \"Delay (s)\" = {:.6} }} }}\n", self.delay(o, &o.raw[k]));
            for (i, q) in names.iter().enumerate() { let _ = writeln!(links, "          {{ output = \"in_{q}:Out\" input = \"mix_{p}:In {}\" }}", i + 1); }
            let _ = writeln!(links, "          {{ output = \"mix_{p}:Out\" input = \"level_{p}:In 1\" }}\n          {{ output = \"mix_{p}:Out\" input = \"level_{p}:In 2\" }}\n          {{ output = \"level_{p}:Out\" input = \"delay_{p}:In\" }}");
        }
        let ins: String = names.iter().map(|p| format!("\"in_{p}:In\" ")).collect();
        let outs: String = names.iter().map(|p| format!("\"delay_{p}:Out\" ")).collect();
        let pos = format!("audio.channels = {}\n        audio.position = [ {} ]", names.len(), names.join(" "));
        let target = serde_json::to_string(&o.name).unwrap();
        // Not pinned to the output, so WirePlumber can chain it with other smart filters. See `go_first`.
        let (smart, pin) = if *engine == Engine::Smart {
            (format!("priority.session = 0\n        filter.smart = true\n        filter.smart.name = {NODE}\n        filter.smart.target = {{ node.name = {target} }}"), String::new())
        } else { ("priority.session = 0".into(), format!("target.object = {target}\n        node.dont-fallback = true")) };
        format!(r#"# Written by speaker-tuner. Edits are overwritten; use the app.
# output = {target}
context.properties = {{ log.level = 0 }}
context.spa-libs = {{
  audio.convert.* = audioconvert/libspa-audioconvert
  support.*       = support/libspa-support
}}
context.modules = [
  {{ name = libpipewire-module-rt args = {{ }} flags = [ ifexists nofail ] }}
  {{ name = libpipewire-module-protocol-native }}
  {{ name = libpipewire-module-client-node }}
  {{ name = libpipewire-module-adapter }}
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "Speaker Tuner"
      media.name = "Speaker Tuner"
      filter.graph = {{
        nodes = [
{nodes}        ]
        links = [
{links}        ]
        inputs = [ {ins}]
        outputs = [ {outs}]
      }}
      capture.props = {{
        node.name = {NODE}
        media.class = Audio/Sink
        {pos}
        {smart}
      }}
      playback.props = {{
        node.name = {NODE}_output
        node.passive = true
        {pos}
        {pin}
      }}
    }}
  }}
]
"#)
    }

    pub fn turn_on(&self, o: &Output, engine: &Engine) -> Result<(), String> {
        if let Engine::Off(why) = engine { return Err(why.clone()); }
        if o.raw.len() > MAX_CHANNELS { return Err(format!("Tuning works with up to {MAX_CHANNELS} channels.")); }
        let e = |e: io::Error| format!("Could not save: {e}");
        self.save().map_err(e)?;
        write(&graph_file(), &self.graph(o, engine)).map_err(e)?;
        let exe = ["/usr/bin/pipewire", "/usr/local/bin/pipewire"].into_iter().find(|p| fs::exists(p).unwrap_or(false)).unwrap_or("pipewire");
        let post = std::env::current_exe().ok().filter(|_| *engine == Engine::Smart).map_or(String::new(), |me| format!("ExecStartPost=-\"{}\" --go-first\n", me.display()));
        write(&unit_file(), &format!("[Unit]\nDescription=Speaker Tuner (per-speaker delay and level)\nAfter=pipewire.service wireplumber.service\nBindsTo=pipewire.service\n\n[Service]\nExecStart={exe} -c \"{}\"\n{post}Restart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=pipewire.service\n", graph_file().display())).map_err(e)?;
        let fail = "Could not start tuning. See: systemctl --user status speaker-tuner";
        ok(&["systemctl", "--user", "daemon-reload"]);
        ok(&["systemctl", "--user", "enable", UNIT]);
        if !ok(&["systemctl", "--user", "restart", UNIT]) || !(0..30).any(|_| { sleep(Duration::from_millis(100)); node_id().is_some() }) {
            turn_off();
            return Err(fail.into());
        }
        if *engine == Engine::Separate && !ok(&["pactl", "set-default-sink", NODE]) { turn_off(); return Err("Could not make Speaker Tuner the default output.".into()); }
        Ok(())
    }

    /// Save, and send new values to the running filter without interrupting the sound.
    pub fn push(&self, o: &Output, engine: &Engine) -> Result<(), String> {
        self.save().map_err(|e| format!("Could not save: {e}"))?;
        if !active(o) { return Ok(()); }
        write(&graph_file(), &self.graph(o, engine)).map_err(|e| format!("Could not save: {e}"))?;
        let id = node_id().ok_or("Tuning is not running.")?;
        let (g, level) = self.gains(o);
        for (k, c) in o.raw.iter().enumerate() { // one speaker at a time: older pw-cli drops long updates
            let (p, half) = (pw(c), level[k] / 2.0);
            let mut v = format!("\"delay_{p}:Delay (s)\" {:.6} \"level_{p}:Gain 1\" {half:.5} \"level_{p}:Gain 2\" {half:.5} ", self.delay(o, c));
            for (j, x) in g[k].iter().enumerate() { let _ = write!(v, "\"mix_{p}:Gain {}\" {x:.5} ", j + 1); }
            if !ok(&["pw-cli", "set-param", &id, "Props", &format!("{{ params = [ {v}] }}")]) { return Err("Could not send the change. Turn tuning off and on.".into()); }
        }
        Ok(())
    }
}

pub fn unit_file() -> std::path::PathBuf { home().join(".config/systemd/user/speaker-tuner.service") }
fn write(p: &std::path::Path, t: &str) -> io::Result<()> {
    fs::create_dir_all(p.parent().unwrap())?;
    let new = p.with_extension("new");
    fs::write(&new, t)?;
    fs::rename(new, p)
}
/// Tells other smart filters on this output (a bass filter, say) to come after ours. Filters are often pinned to the
/// output, so whatever sits behind them is skipped. Set on them because WirePlumber 0.5 ignores `filter.smart.before`
/// on ours. A filter that starts later goes behind ours anyway.
pub fn go_first() {
    let Some(output) = tuned_target() else { return };
    if !(0..50).any(|_| { sleep(Duration::from_millis(100)); node_id().is_some() }) { return; }
    let all: serde_json::Value = serde_json::from_str(&text(&["pw-dump"])).unwrap_or_default();
    for n in all.as_array().into_iter().flatten() {
        let p = &n["info"]["props"];
        if p["filter.smart.name"].as_str().is_none_or(|x| x == NODE) { continue; }
        let t = &p["filter.smart.target"];
        if !(t.is_null() || t["node.name"] == *output || t.as_str().is_some_and(|t| t.contains(&output))) { continue; }
        let now = &p["filter.smart.after"];
        let mut after: Vec<String> = now.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .or_else(|| serde_json::from_str(now.as_str()?).ok()).unwrap_or_default();
        if !after.iter().any(|x| x == NODE) { after.push(NODE.into()); }
        ok(&["pw-metadata", "-n", "filters", &n["id"].to_string(), "filter.smart.after", &serde_json::to_string(&after).unwrap(), "Spa:String:JSON"]);
    }
}
fn node_id() -> Option<String> {
    list("sinks").iter().find(|x| x["name"] == NODE).and_then(|x| {
        let id = &x["properties"]["object.id"];
        id.as_str().map(String::from).or_else(|| id.as_u64().map(|n| n.to_string()))
    })
}
pub fn active(o: &Output) -> bool {
    text(&["systemctl", "--user", "is-active", UNIT]) == "active" && tuned_target().as_deref() == Some(&o.name)
}
pub fn turn_off() {
    if text(&["pactl", "get-default-sink"]) == NODE && let Some(t) = tuned_target() { ok(&["pactl", "set-default-sink", &t]); }
    ok(&["systemctl", "--user", "disable", "--now", UNIT]);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn out(c: &[&str]) -> Output {
        let v: Vec<String> = c.iter().map(|x| x.to_string()).collect();
        Output { name: "x".into(), raw: v.clone(), chans: v, ..Default::default() }
    }
    const S51: &[&str] = &["front-left", "front-right", "front-center", "lfe", "rear-left", "rear-right"];
    #[test] fn nearer_speakers_wait() {
        let (o, mut s) = (out(S51), Settings::default());
        s.change(&o, "rear-left", -1.5, -6.0);
        assert!((s.delay(&o, "rear-left") - 1.5 / 343.0).abs() < 1e-9);
        assert_eq!(s.delay(&o, "front-left"), 0.0);
        let (g, l) = s.gains(&o);
        assert!((l[4] - 0.5012).abs() < 1e-3 && l[0] == 1.0 && g[0][0] == 1.0 && g[0][1] == 0.0);
    }
    #[test] fn missing_speakers_fold_and_never_clip() {
        let (o, mut s) = (out(S51), Settings::default());
        for c in ["front-center", "lfe", "rear-left", "rear-right"] { assert!(s.flip_connected(&o, c)); }
        let (g, l) = s.gains(&o);
        for k in 2..6 { assert!(g[k].iter().all(|x| *x == 0.0)); }
        for from in 0..6 { assert!(g[0][from] + g[1][from] > 0.0, "channel {from} lost"); }
        assert!(g.iter().zip(&l).all(|(r, l)| r.iter().sum::<f64>() * l <= 1.0 + 1e-9));
        assert!(g[0][4] > 0.0 && g[1][4] == 0.0, "rear left belongs on the left");
        assert!(s.flip_connected(&o, "front-left") && !s.flip_connected(&o, "front-right"));
        assert!((0..6).all(|f| s.gains(&o).0[1][f] > 0.0));
    }
    #[test] fn old_settings_still_load() {
        let s: Settings = serde_json::from_str(r#"{"unit":"ft","outputs":{"x":{"front-left":{"distance":2.0,"trim":-1.0}}}}"#).unwrap();
        assert!(s.get(&out(S51), "front-left") == Speaker { distance: 2.0, trim: -1.0, connected: true } && !s.metric());
    }
}
