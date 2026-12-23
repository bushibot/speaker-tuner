//! Plays each speaker's name (if espeak-ng is installed) and a burst of noise, one speaker at a time.
use crate::audio::*;
use std::{fs, path::{Path, PathBuf}, process::Child, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering::SeqCst}}, thread, time::Duration};

const RATE: usize = 48000;

#[derive(Default)]
struct Inner { turn: AtomicU64, now: Mutex<Option<String>>, child: Mutex<Option<Child>> }
#[derive(Clone)]
pub struct Player { i: Arc<Inner>, dir: PathBuf, changed: Arc<dyn Fn() + Send + Sync> }

impl Player {
    pub fn new(changed: impl Fn() + Send + Sync + 'static) -> Player {
        let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = base.join(format!("speaker-tuner-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        Player { i: Arc::default(), dir, changed: Arc::new(changed) }
    }
    pub fn now(&self) -> Option<String> { self.i.now.lock().unwrap().clone() }
    pub fn stop(&self) {
        self.i.turn.fetch_add(1, SeqCst);
        if let Some(c) = self.i.child.lock().unwrap().as_mut() { let _ = c.kill(); }
        *self.i.now.lock().unwrap() = None;
    }
    pub fn play(&self, o: &Output, through: &str, chans: Vec<String>) -> thread::JoinHandle<bool> {
        self.stop();
        let (me, o, through) = (self.clone(), o.clone(), through.to_string());
        let turn = self.i.turn.load(SeqCst);
        thread::spawn(move || {
            let mine = || me.i.turn.load(SeqCst) == turn;
            let mut good = true;
            for c in chans {
                let Some(file) = me.clip(&o, &c) else { good = false; break };
                {
                    let mut child = me.i.child.lock().unwrap();
                    if !mine() { return good; }
                    *child = cmd(&["paplay", &format!("--device={through}"), "--client-name=Speaker Tuner",
                                   &format!("--channel-map={}", o.raw.join(",")), &file.to_string_lossy()]).spawn().ok();
                    if child.is_none() { good = false; break; }
                    *me.i.now.lock().unwrap() = Some(c);
                }
                (me.changed)();
                loop {
                    thread::sleep(Duration::from_millis(20));
                    if !mine() { return good; }
                    match me.i.child.lock().unwrap().as_mut().map(|c| c.try_wait()) {
                        Some(Ok(None)) => {}
                        Some(Ok(Some(st))) => { good &= st.success(); break }
                        _ => { good = false; break }
                    }
                }
                thread::sleep(Duration::from_millis(150));
            }
            if mine() { *me.i.now.lock().unwrap() = None; }
            (me.changed)();
            good
        })
    }
    fn clip(&self, o: &Output, c: &str) -> Option<PathBuf> {
        let path = self.dir.join(format!("{c}-{}.wav", o.raw.join("_").len() * 100 + o.raw.len()));
        if path.exists() { return Some(path); }
        let k = o.raw.iter().position(|x| x == c)?;
        let mut sig = if c == "lfe" { vec![] } else { self.speech(label(c)) };
        if !sig.is_empty() { sig.extend(vec![0.0; RATE / 8]); }
        sig.extend(burst(c == "lfe"));
        fs::write(&path, wav(o.raw.len(), k, &sig)).ok()?;
        Some(path)
    }
    fn speech(&self, words: &str) -> Vec<f32> {
        let f = self.dir.join("voice.wav");
        let said = ["espeak-ng", "espeak"].iter().any(|e| ok(&[e, "-v", "en-us", "-s", "140", "-w", &f.to_string_lossy(), words]));
        if said { read_voice(&f).unwrap_or_default() } else { vec![] }
    }
}
impl Drop for Inner { fn drop(&mut self) { if let Some(c) = self.child.lock().unwrap().as_mut() { let _ = c.kill(); } } }
pub fn cleanup(p: &Player) { p.stop(); let _ = fs::remove_dir_all(&p.dir); }

/// espeak's 16-bit mono WAV, resampled to 48 kHz and evened out.
fn read_voice(f: &Path) -> Option<Vec<f32>> {
    let b = fs::read(f).ok()?;
    let rate = u32::from_le_bytes(b.get(24..28)?.try_into().ok()?) as usize;
    let at = b.windows(4).position(|w| w == b"data")? + 8;
    let a: Vec<f32> = b.get(at..)?.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32).collect();
    let top = a.iter().fold(1.0f32, |m, x| m.max(x.abs()));
    if rate == 0 || a.len() < 2 { return None; }
    Some((0..a.len() * RATE / rate).map(|i| {
        let x = i as f64 * rate as f64 / RATE as f64;
        let j = (x as usize).min(a.len() - 2);
        (a[j] + (a[j + 1] - a[j]) * (x - j as f64) as f32) / top * 0.3
    }).collect())
}
fn burst(sub: bool) -> Vec<f32> {
    let n = if sub { RATE * 26 / 10 } else { RATE * 3 / 2 };
    let (mut b0, mut b1, mut b2, mut seed) = (0.0f32, 0.0f32, 0.0f32, 0x2545F491u32);
    (0..n).map(|i| {
        let env = (i as f32 / 2400.0).min((n - i) as f32 / 2400.0).min(1.0);
        let y = if sub { 0.2 * (std::f32::consts::TAU * 50.0 * i as f32 / RATE as f32).sin() } else {
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
            let x = seed as f32 / u32::MAX as f32 * 2.0 - 1.0; // pink-ish noise
            b0 = 0.99765 * b0 + x * 0.099046; b1 = 0.963 * b1 + x * 0.2965164; b2 = 0.57 * b2 + x * 1.0526913;
            0.05 * (b0 + b1 + b2 + x * 0.1848)
        };
        y * env
    }).collect()
}
fn wav(ch: usize, k: usize, sig: &[f32]) -> Vec<u8> {
    let size = (sig.len() * ch * 2) as u32;
    let mut w = Vec::with_capacity(size as usize + 44);
    w.extend(b"RIFF"); w.extend((size + 36).to_le_bytes()); w.extend(b"WAVEfmt "); w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes()); w.extend((ch as u16).to_le_bytes()); w.extend((RATE as u32).to_le_bytes());
    w.extend(((RATE * ch * 2) as u32).to_le_bytes()); w.extend((ch as u16 * 2).to_le_bytes()); w.extend(16u16.to_le_bytes());
    w.extend(b"data"); w.extend(size.to_le_bytes());
    for y in sig { for c in 0..ch { w.extend(if c == k { (y.clamp(-1.0, 1.0) * 32767.0) as i16 } else { 0 }.to_le_bytes()); } }
    w
}
