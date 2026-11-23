//! Getting sound in: what your speakers play (PipeWire or PulseAudio), a microphone, an mpd-style
//! fifo, or stdin. A thread reads it and keeps the last few thousand samples per channel.

use std::collections::VecDeque;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// samples kept per channel: enough for the biggest FFT
pub const KEEP: usize = 8192;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// PipeWire, else PulseAudio: what's playing
    Auto,
    /// PipeWire: what's playing, or one node (`pipewire:<name or serial>`)
    PipeWire(Option<String>),
    /// PulseAudio: what's playing, or one source (`pulse:<name>`)
    Pulse(Option<String>),
    /// the default microphone
    Mic,
    /// raw s16le stereo, like mpd's fifo output
    Fifo(PathBuf),
    /// raw s16le stereo on stdin
    Stdin,
}

impl Source {
    pub fn parse(s: &str) -> Option<Source> {
        let (kind, arg) = match s.split_once(':') {
            Some((k, a)) => (k, Some(a.to_string()).filter(|a| !a.is_empty())),
            None => (s, None),
        };
        Some(match (kind, arg) {
            ("auto", None) => Source::Auto,
            ("pipewire" | "pw", a) => Source::PipeWire(a),
            ("pulse" | "pulseaudio", a) => Source::Pulse(a),
            ("mic", None) => Source::Mic,
            ("fifo", Some(p)) => Source::Fifo(PathBuf::from(p)),
            ("stdin" | "-", None) => Source::Stdin,
            _ => return None,
        })
    }
}

#[derive(Default)]
struct Shared {
    l: VecDeque<f32>,
    r: VecDeque<f32>,
    last: Option<Instant>,
    error: Option<String>,
    /// set when the Capture is dropped: readers stop
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Copy)]
enum Fmt {
    F32,
    S16,
}

pub struct Capture {
    shared: Arc<Mutex<Shared>>,
    child: Option<Child>,
    pub rate: u32,
    /// what it's listening to, for the status line
    pub what: String,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.lock().unwrap().stop.store(true, Ordering::Relaxed);
        if let Some(c) = &mut self.child {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn spawn(cmd: &str, args: &[String]) -> std::io::Result<Child> {
    Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
}

fn pipewire_args(monitor: bool, target: Option<&str>, rate: u32) -> Vec<String> {
    let mut a: Vec<String> = vec!["--raw".into()];
    let props = if monitor {
        "{ stream.capture.sink=true node.name=vbars media.name=vbars }"
    } else {
        "{ node.name=vbars media.name=vbars }"
    };
    a.extend(["-P".into(), props.into()]);
    if let Some(t) = target {
        a.extend(["--target".into(), t.into()]);
    }
    let rate = rate.to_string();
    for (k, v) in [("--latency", "10ms"), ("--format", "f32"), ("--rate", &rate), ("--channels", "2")] {
        a.extend([k.into(), v.into()]);
    }
    a.push("-".into());
    a
}

fn pulse_args(device: &str, rate: u32) -> Vec<String> {
    vec![
        format!("--device={device}"),
        "--format=float32le".into(),
        format!("--rate={rate}"),
        "--channels=2".into(),
        "--latency-msec=10".into(),
        "--client-name=vbars".into(),
    ]
}

impl Capture {
    /// Start listening. `rate` is used for the fifo / stdin; PipeWire and Pulse run at 48 kHz.
    pub fn start(source: &Source, fifo_rate: u32) -> Capture {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut cap = Capture { shared: shared.clone(), child: None, rate: 48000, what: String::new() };
        let fail = |cap: &mut Capture, msg: String| {
            shared.lock().unwrap().error = Some(msg);
            cap.what = "nothing".into();
        };
        let run = |cap: &mut Capture, cmd: &str, args: Vec<String>, what: String| -> std::io::Result<()> {
            let mut child = spawn(cmd, &args)?;
            let out = child.stdout.take().unwrap();
            let sh = cap.shared.clone();
            let label = what.clone();
            std::thread::spawn(move || {
                pump(out, &sh, Fmt::F32);
                sh.lock().unwrap().error = Some(format!("{label} stopped (:set source=... picks another)"));
            });
            cap.child = Some(child);
            cap.what = what;
            Ok(())
        };
        match source {
            Source::Auto => {
                let pw = run(&mut cap, "pw-record", pipewire_args(true, None, 48000), "pipewire".into());
                if pw.is_err() && run(&mut cap, "parec", pulse_args("@DEFAULT_MONITOR@", 48000), "pulse".into()).is_err() {
                    fail(&mut cap, "no pw-record or parec found: install pipewire or pulseaudio-utils, or use source=fifo:<path>".into());
                }
            }
            Source::PipeWire(t) => {
                let what = t.as_ref().map(|t| format!("pipewire:{t}")).unwrap_or("pipewire".into());
                if let Err(e) = run(&mut cap, "pw-record", pipewire_args(t.is_none(), t.as_deref(), 48000), what) {
                    fail(&mut cap, format!("pw-record: {e}"));
                }
            }
            Source::Pulse(d) => {
                let dev = d.clone().unwrap_or("@DEFAULT_MONITOR@".into());
                let what = d.as_ref().map(|d| format!("pulse:{d}")).unwrap_or("pulse".into());
                if let Err(e) = run(&mut cap, "parec", pulse_args(&dev, 48000), what) {
                    fail(&mut cap, format!("parec: {e}"));
                }
            }
            Source::Mic => {
                let pw = run(&mut cap, "pw-record", pipewire_args(false, None, 48000), "mic".into());
                if pw.is_err() && run(&mut cap, "parec", pulse_args("@DEFAULT_SOURCE@", 48000), "mic".into()).is_err() {
                    fail(&mut cap, "no pw-record or parec found for the microphone".into());
                }
            }
            Source::Fifo(path) => {
                cap.rate = fifo_rate;
                cap.what = format!("fifo:{}", path.display());
                let sh = cap.shared.clone();
                let path = path.clone();
                let stop = sh.lock().unwrap().stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        // opening a fifo waits for a writer; at EOF (mpd paused, restarted) wait again
                        match std::fs::File::open(&path) {
                            Ok(f) => pump(f, &sh, Fmt::S16),
                            Err(e) => {
                                sh.lock().unwrap().error = Some(format!("{}: {e}", path.display()));
                                std::thread::sleep(Duration::from_secs(1));
                            }
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                });
            }
            Source::Stdin => {
                cap.rate = fifo_rate;
                cap.what = "stdin".into();
                let sh = cap.shared.clone();
                std::thread::spawn(move || {
                    pump(std::io::stdin().lock(), &sh, Fmt::S16);
                    sh.lock().unwrap().error = Some("stdin ended".into());
                });
            }
        }
        cap
    }

    /// The newest `n` samples of each channel into `l` and `r` (zeros in front if there are fewer
    /// yet). Returns how long ago sound last came in, and the error, if it stopped.
    pub fn snapshot(&self, n: usize, l: &mut Vec<f32>, r: &mut Vec<f32>) -> (Option<Duration>, Option<String>) {
        let sh = self.shared.lock().unwrap();
        for (src, dst) in [(&sh.l, &mut *l), (&sh.r, &mut *r)] {
            dst.clear();
            let have = src.len().min(n);
            dst.resize(n - have, 0.0);
            dst.extend(src.range(src.len() - have..));
        }
        (sh.last.map(|t| t.elapsed()), sh.error.clone())
    }
}

#[cfg(test)]
impl Capture {
    /// replace what's been heard with these interleaved stereo samples
    pub fn feed(&self, data: &[f32]) {
        let mut sh = self.shared.lock().unwrap();
        let from = data.len().saturating_sub(KEEP * 2) / 2 * 2;
        sh.l = data[from..].iter().step_by(2).copied().collect();
        sh.r = data[from + 1..].iter().step_by(2).copied().collect();
        sh.error = None;
    }
}

/// Read interleaved stereo until the stream ends.
fn pump(mut input: impl Read, shared: &Mutex<Shared>, fmt: Fmt) {
    let size = match fmt {
        Fmt::F32 => 4,
        Fmt::S16 => 2,
    };
    let frame = size * 2;
    let mut buf = vec![0u8; 16384];
    let mut have = 0;
    loop {
        if shared.lock().unwrap().stop.load(Ordering::Relaxed) {
            return;
        }
        let n = match input.read(&mut buf[have..]) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        have += n;
        let whole = have / frame * frame;
        let sample = |b: &[u8]| match fmt {
            Fmt::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Fmt::S16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        };
        {
            let mut sh = shared.lock().unwrap();
            for f in buf[..whole].chunks_exact(frame) {
                sh.l.push_back(sample(&f[..size]));
                sh.r.push_back(sample(&f[size..]));
            }
            let extra = sh.l.len().saturating_sub(KEEP);
            sh.l.drain(..extra);
            sh.r.drain(..extra);
            sh.last = Some(Instant::now());
            sh.error = None;
        }
        buf.copy_within(whole..have, 0);
        have -= whole;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        assert_eq!(Source::parse("auto"), Some(Source::Auto));
        assert_eq!(Source::parse("pipewire"), Some(Source::PipeWire(None)));
        assert_eq!(Source::parse("pw:alsa_output.x"), Some(Source::PipeWire(Some("alsa_output.x".into()))));
        assert_eq!(Source::parse("fifo:/tmp/mpd.fifo"), Some(Source::Fifo("/tmp/mpd.fifo".into())));
        assert_eq!(Source::parse("fifo"), None);
        assert_eq!(Source::parse("speakers"), None);
    }

    #[test]
    fn pumping() {
        let sh = Mutex::new(Shared::default());
        let mut bytes = vec![];
        for (l, r) in [(16384i16, -16384i16), (0, 32767)] {
            bytes.extend(l.to_le_bytes());
            bytes.extend(r.to_le_bytes());
        }
        bytes.push(7); // half a frame: dropped
        pump(&bytes[..], &sh, Fmt::S16);
        let sh = sh.lock().unwrap();
        assert_eq!(sh.l, [0.5, 0.0]);
        assert_eq!(sh.r[0], -0.5);
    }
}
