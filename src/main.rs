//! Speaker Tuner: see, test and time-align your speakers on Linux, from Steam.
mod audio; mod install; mod pad; mod player; mod tuning; mod ui;
use audio::*;
use std::process::exit;
use tuning::Settings;

const HELP: &str = "Speaker Tuner: see, test and time-align your speakers.

  speaker-tuner                 open the full-screen app
  --windowed                    open it in a window
  --install                     install for this user and add it to Steam
  --uninstall                   turn tuning off and remove it
  --info                        print the output, its formats and the tuning
  --play SPEAKER|all            play a test, e.g. front-left
  --set SPEAKER=METRES[,DB]     set a distance and level, e.g. rear-left=1.8,-2
  --connected SPEAKER=yes|no    say whether a speaker exists
  --on / --off                  turn tuning on or off
  --sink NAME                   use this output instead of the default one
  --version";

fn die(m: impl std::fmt::Display) -> ! { eprintln!("{m}"); exit(1) }

fn main() {
    let (mut sink, mut windowed, mut todo) = (None, false, vec![]);
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        let (k, mut v) = match x.split_once('=') { Some((k, v)) if k.starts_with("--") => (k.to_string(), Some(v.to_string())), _ => (x, None) };
        let mut val = || v.take().or_else(|| a.next()).unwrap_or_else(|| die(format!("{k} needs a value")));
        match k.as_str() {
            "--sink" => sink = Some(val()),
            "--windowed" => windowed = true,
            "--set" | "--connected" | "--play" => { let v = val(); todo.push((k, v)) }
            "--info" | "--on" | "--off" => todo.push((k, String::new())),
            "--install" => return install::install().unwrap_or_else(|e| die(e)),
            "--uninstall" => return install::uninstall().unwrap_or_else(|e| die(e)),
            "--go-first" => return tuning::go_first(), // run by the service
            "--version" => return println!("speaker-tuner {}", env!("CARGO_PKG_VERSION")),
            "--help" | "-h" => return println!("{HELP}"),
            _ => die(format!("Unknown option {k}\n\n{HELP}")),
        }
    }
    if todo.is_empty() { return ui::run_app(sink, windowed).unwrap_or_else(|e| die(e)); }

    let o = Output::find(sink.as_deref()).unwrap_or_else(|| die(sink.map_or("No sound output found.".into(), |s| format!("No output named {s}"))));
    let (engine, mut s) = (Engine::detect(), Settings::load());
    let known = |c: &str| if !o.raw.iter().any(|x| x == c) { die(format!("{c} is not one of: {}", o.chans.join(", "))) };
    for (k, v) in &todo {
        match k.as_str() {
            "--set" => {
                let (c, v) = v.split_once('=').unwrap_or_else(|| die("Use --set SPEAKER=METRES[,DB]"));
                known(c);
                let num = |x: &str| x.parse::<f64>().ok().filter(|x| x.is_finite()).unwrap_or_else(|| die(format!("{x} is not a number")));
                let (d, db) = v.split_once(',').map_or((v, None), |(d, t)| (d, Some(num(t))));
                let me = s.get(&o, c);
                s.change(&o, c, num(d) - me.distance, db.map_or(0.0, |t| t - me.trim));
            }
            "--connected" => {
                let (c, v) = v.split_once('=').unwrap_or_else(|| die("Use --connected SPEAKER=yes|no"));
                known(c);
                let want = match v { "yes" => true, "no" => false, _ => die("Use yes or no") };
                if s.get(&o, c).connected != want && !s.flip_connected(&o, c) { die("At least one speaker has to stay connected."); }
            }
            _ => {}
        }
    }
    let has = |k: &str| todo.iter().any(|t| t.0 == k);
    if has("--set") || has("--connected") { s.push(&o, &engine).unwrap_or_else(|e| die(e)); }
    if has("--off") { tuning::turn_off(); }
    if has("--on") { s.turn_on(&o, &engine).unwrap_or_else(|e| die(e)); }
    for (_, c) in todo.iter().filter(|t| t.0 == "--play") {
        let chans = if c == "all" { o.chans.clone() } else { known(c); vec![c.clone()] };
        let p = player::Player::new(|| {});
        let through = if engine == Engine::Separate && tuning::active(&o) { NODE } else { &o.name };
        let good = p.play(&o, through, chans).join().unwrap_or(false);
        player::cleanup(&p);
        if !good { die("Could not play the test sound. Is paplay installed?"); }
    }
    if has("--info") {
        println!("{} | {} | {}", o.desc, o.layout(), o.spec);
        for c in &o.chans {
            let me = s.get(&o, c);
            if me.connected { println!("  {c:<22} {:5.2} m  delay {:5.2} ms  level {:5.1} dB", me.distance, s.delay(&o, c) * 1000.0, me.trim); }
            else { println!("  {c:<22} not connected"); }
        }
        for f in o.formats() { println!("  format{} {}", if f.current { "*" } else { " " }, f.name); }
        println!("tuning: {}", match &engine { Engine::Off(why) => why.as_str(), _ if tuning::active(&o) => "on", _ => "off" });
    }
}
