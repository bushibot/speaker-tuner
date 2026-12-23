//! Reads the controller through the kernel's joystick device. Steam's virtual pad wins when there is one.
use crate::ui::Act;
use std::{fs::{self, File}, io::Read, os::fd::AsRawFd, thread, time::{Duration, Instant}};

pub fn watch(send: impl Fn(Act) + Send + 'static) {
    thread::spawn(move || loop {
        if let Some(f) = find() { read(f, &send); }
        thread::sleep(Duration::from_secs(1));
    });
}
fn find() -> Option<File> {
    let mut all: Vec<_> = fs::read_dir("/dev/input").ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("js")).filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        let name = fs::read_to_string(format!("/sys/class/input/{n}/device/name")).ok()?;
        Some((!name.contains("X-Box 360 pad"), n, e.path()))
    }).collect();
    all.sort();
    all.into_iter().find_map(|(_, _, p)| File::open(p).ok())
}
fn read(mut f: File, send: &impl Fn(Act)) {
    let mut held: Option<(Act, Instant)> = None;
    loop {
        let wait = held.map_or(1000, |(_, t)| t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
        let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd, for a file that outlives the call.
        let n = unsafe { libc::poll(&mut p, 1, wait) };
        if n > 0 {
            let mut b = [0u8; 8];
            if f.read_exact(&mut b).is_err() { return; }
            let v = i16::from_le_bytes([b[4], b[5]]);
            match (b[6], b[7]) { // 0x80 marks the state at start-up, which is ignored
                (1, k) if v != 0 => if let Some(a) = button(k) { send(a) },
                (2, axis @ (6 | 7)) => {
                    held = None;
                    if v.unsigned_abs() > 16000 {
                        let a = match (axis, v > 0) { (6, false) => Act::Left, (6, true) => Act::Right, (_, false) => Act::Up, _ => Act::Down };
                        send(a);
                        if matches!(a, Act::Up | Act::Down) { held = Some((a, Instant::now() + Duration::from_millis(400))); }
                    }
                }
                _ => {}
            }
        }
        if let Some((a, t)) = held && Instant::now() >= t { send(a); held = Some((a, Instant::now() + Duration::from_millis(70))); }
    }
}
fn button(k: u8) -> Option<Act> {
    Some(match k { 0 => Act::Test, 1 => Act::Back, 2 => Act::All, 3 => Act::Toggle, 4 => Act::Quieter, 5 => Act::Louder,
                   6 => Act::Unit, 7 => Act::Formats, 9 => Act::Connected, 10 => Act::Reset, _ => return None })
}
