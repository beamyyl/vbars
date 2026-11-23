use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::audio::{Capture, Source};
use crate::color::{ColorMode, PRESETS};
use crate::dsp::{Analyzer, BIG, Motion, MotionParams, Scale};
use crate::settings::{self, ColorBy, Direction, OPTIONS, Settings, Style};
use crate::ui;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
    Help,
}

/// samples the wave style shows (about 21 ms at 48 kHz)
const WAVE: usize = 1024;

pub struct App {
    pub settings: Settings,
    capture: Capture,
    /// what `capture` was started with, to notice `:set source=...`
    capture_for: (Source, u32),
    analyzer: Analyzer,
    pub motion: Motion,
    /// the wave style's samples, scaled to -1..1
    pub wave: Vec<f32>,
    wave_loudest: f32,
    l: Vec<f32>,
    r: Vec<f32>,
    mono: Vec<f32>,
    bands: Vec<f32>,
    target: Vec<f32>,
    pub width: u16,
    pub frozen: bool,
    pub audio_error: Option<String>,
    pub mode: Mode,
    pub cmd: String,
    history: Vec<String>,
    history_idx: Option<usize>,
    /// seconds so far (stops while frozen), for rainbow / cycle
    pub t: f32,
    message: Option<(String, bool, Instant)>,
    pub quit: bool,
    color_before_rgb: Option<String>,
}

impl App {
    pub fn new(settings: Settings, width: u16) -> App {
        let capture = Capture::start(&settings.source, settings.rate);
        App {
            capture_for: (settings.source.clone(), settings.rate),
            settings,
            capture,
            analyzer: Analyzer::new(),
            motion: Motion::default(),
            wave: vec![],
            wave_loudest: 0.0,
            l: vec![],
            r: vec![],
            mono: vec![],
            bands: vec![],
            target: vec![],
            width,
            frozen: false,
            audio_error: None,
            mode: Mode::Normal,
            cmd: String::new(),
            history: vec![],
            history_idx: None,
            t: 0.0,
            message: None,
            quit: false,
            color_before_rgb: None,
        }
    }

    #[cfg(test)]
    pub fn feed(&mut self, data: &[f32]) {
        self.capture.feed(data);
    }

    pub fn listening(&self) -> &str {
        &self.capture.what
    }

    pub fn tick(&mut self, dt: f32) {
        let s = &self.settings;
        if self.capture_for != (s.source.clone(), s.rate) {
            // the old one stops when it's dropped here
            self.capture = Capture::start(&s.source, s.rate);
            self.capture_for = (s.source.clone(), s.rate);
            self.motion = Motion::default();
        }
        if self.frozen {
            return;
        }
        self.t += dt;
        let (_, err) = self.capture.snapshot(BIG, &mut self.l, &mut self.r);
        self.audio_error = err;
        self.mono.clear();
        self.mono.extend(self.l.iter().zip(&self.r).map(|(a, b)| (a + b) * 0.5));

        if s.style == Style::Wave {
            self.tick_wave(dt);
            return;
        }
        let n = ui::layout(s, self.width).n;
        let rate = self.capture.rate as f32;
        self.target.clear();
        if s.stereo {
            let half = n / 2;
            self.analyzer.spectrum(&self.l);
            self.analyzer.bands(&mut self.bands, half, rate, s.low, s.high, s.tilt);
            // bass in the middle: the left channel runs right to left
            self.target.extend(self.bands.iter().rev());
            self.analyzer.spectrum(&self.r);
            self.analyzer.bands(&mut self.bands, half, rate, s.low, s.high, s.tilt);
            self.target.extend(self.bands.iter());
        } else {
            self.analyzer.spectrum(&self.mono);
            self.analyzer.bands(&mut self.bands, n, rate, s.low, s.high, s.tilt);
            self.target.extend(self.bands.iter());
        }
        for v in self.target.iter_mut() {
            *v = s.scale.apply(*v);
        }
        let params = MotionParams {
            attack: s.attack,
            gravity: s.gravity,
            peak_hold: s.peak_hold,
            sens: s.sens,
            autosens: s.autosens,
            monstercat: s.monstercat,
            // anything quieter than about -54 dB is silence, not something to turn up
            floor: s.scale.apply(0.002),
        };
        self.motion.step(&mut self.target, dt, &params);
    }

    /// The newest WAVE samples, starting where the sound crosses zero going up, so the picture
    /// holds still on steady notes.
    fn tick_wave(&mut self, dt: f32) {
        let m = &self.mono;
        let search = m.len() - WAVE - 1;
        let from = m.len() - 2 * WAVE;
        let start = (from..search).rev().find(|&i| m[i] <= 0.0 && m[i + 1] > 0.0).unwrap_or(search);
        let win = &m[start..start + WAVE];
        let loud = win.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        self.wave_loudest = if loud > self.wave_loudest { loud } else { (self.wave_loudest * 0.5f32.powf(dt / 3.0)).max(loud) };
        let s = &self.settings;
        let gain = if s.autosens { s.sens * 0.9 / self.wave_loudest.max(0.01) } else { s.sens };
        self.wave.clear();
        self.wave.extend(win.iter().map(|v| (v * gain).clamp(-1.0, 1.0)));
    }

    pub fn info(&mut self, s: impl Into<String>) {
        self.message = Some((s.into(), false, Instant::now()));
    }

    pub fn err(&mut self, s: impl Into<String>) {
        self.message = Some((s.into(), true, Instant::now()));
    }

    /// the message to show in the corner, while it is fresh
    pub fn flash(&self) -> Option<(String, bool)> {
        let (msg, err, at) = self.message.as_ref()?;
        let keep = if *err { 4.0 } else { 1.5 };
        if !self.settings.status && !err {
            return None;
        }
        (at.elapsed() < Duration::from_secs_f32(keep)).then(|| (msg.clone(), *err))
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        match self.mode {
            Mode::Help => self.mode = Mode::Normal,
            Mode::Command => self.key_command(k),
            Mode::Normal => self.key_normal(k),
        }
    }

    fn key_normal(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let s = &mut self.settings;
        let msg: String = match k.code {
            KeyCode::Char('c') if ctrl => {
                self.quit = true;
                return;
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                self.quit = true;
                return;
            }
            KeyCode::Char(' ') | KeyCode::Char('0') => {
                self.frozen = !self.frozen;
                (if self.frozen { "frozen" } else { "going" }).into()
            }
            KeyCode::Char(c @ ('s' | 'S')) => {
                s.style = s.style.step(c == 'S');
                format!("style {}", s.style.name())
            }
            KeyCode::Char(c @ ('c' | 'C')) => {
                s.step_color(c == 'C');
                self.color_before_rgb = None;
                format!("color {}", s.color_name)
            }
            KeyCode::Char(c @ ('r' | 'R')) => {
                let want = if c == 'r' { "rainbow" } else { "cycle" };
                if s.color_name == want {
                    let back = self.color_before_rgb.take().unwrap_or("vaporwave".into());
                    let _ = s.set(&format!("color={back}"));
                } else {
                    if s.color_name != "rainbow" && s.color_name != "cycle" {
                        self.color_before_rgb = Some(s.color_name.clone());
                    }
                    let _ = s.set(&format!("color={want}"));
                }
                format!("color {}", s.color_name)
            }
            KeyCode::Char('y') => {
                s.color_by = s.color_by.step(false);
                format!("color by {}", s.color_by.name())
            }
            KeyCode::Up | KeyCode::Char('+') | KeyCode::Char('=') => {
                s.sens = (s.sens * 1.15).min(20.0);
                format!("sens {:.2}", s.sens)
            }
            KeyCode::Down | KeyCode::Char('-') | KeyCode::Char('_') => {
                s.sens = (s.sens / 1.15).max(0.05);
                format!("sens {:.2}", s.sens)
            }
            KeyCode::Char('a') => {
                s.autosens = !s.autosens;
                (if s.autosens { "autosens on" } else { "autosens off" }).into()
            }
            KeyCode::Char(']') => {
                s.bar_width = (s.bar_width + 1).min(64);
                s.bars = None;
                format!("bar width {}", s.bar_width)
            }
            KeyCode::Char('[') => {
                s.bar_width = s.bar_width.saturating_sub(1).max(1);
                s.bars = None;
                format!("bar width {}", s.bar_width)
            }
            KeyCode::Char('}') => {
                s.gap = (s.gap + 1).min(32);
                format!("gap {}", s.gap)
            }
            KeyCode::Char('{') => {
                s.gap = s.gap.saturating_sub(1);
                format!("gap {}", s.gap)
            }
            KeyCode::Char('p') => {
                s.peaks = !s.peaks;
                (if s.peaks { "peaks on" } else { "peaks off" }).into()
            }
            KeyCode::Char('o') => {
                s.stereo = !s.stereo;
                (if s.stereo { "stereo" } else { "mono" }).into()
            }
            KeyCode::Char('d') => {
                s.direction = s.direction.step(false);
                (if s.direction == Direction::Up { "bars stand up" } else { "bars hang down" }).into()
            }
            KeyCode::Char('g') => {
                s.gravity = (s.gravity * 1.4).min(100.0);
                format!("gravity {:.1}", s.gravity)
            }
            KeyCode::Char('G') => {
                s.gravity = (s.gravity / 1.4).max(0.1);
                format!("gravity {:.1}", s.gravity)
            }
            KeyCode::Char('k') => {
                const STEPS: [f32; 4] = [0.0, 1.5, 2.5, 4.0];
                let i = STEPS.iter().position(|&m| m == s.monstercat).map_or(1, |i| (i + 1) % 4);
                s.monstercat = STEPS[i];
                if s.monstercat == 0.0 { "monstercat off".into() } else { format!("monstercat {}", s.monstercat) }
            }
            KeyCode::Char('l') => {
                let i = Scale::ALL.iter().position(|&x| x == s.scale).unwrap();
                s.scale = Scale::ALL[(i + 1) % Scale::ALL.len()];
                format!("scale {}", s.scale.name())
            }
            KeyCode::Char('m') => {
                s.color_mode = match s.color_mode {
                    ColorMode::Truecolor => ColorMode::Palette256,
                    ColorMode::Palette256 => ColorMode::Term,
                    ColorMode::Term => ColorMode::Truecolor,
                };
                format!("colormode {}", s.color_mode.name())
            }
            KeyCode::Char('?') | KeyCode::F(1) => {
                self.mode = Mode::Help;
                return;
            }
            KeyCode::Char(':') => {
                self.mode = Mode::Command;
                self.cmd.clear();
                self.history_idx = None;
                return;
            }
            _ => return,
        };
        self.info(msg);
    }

    fn key_command(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Char('c') if ctrl => self.mode = Mode::Normal,
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let line = std::mem::take(&mut self.cmd);
                if !line.trim().is_empty() {
                    self.history.retain(|h| h != &line);
                    self.history.push(line.clone());
                }
                self.execute(&line);
            }
            KeyCode::Backspace => {
                if self.cmd.pop().is_none() {
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Char('u') if ctrl => self.cmd.clear(),
            KeyCode::Char('w') if ctrl => {
                let t = self.cmd.trim_end().len();
                let cut = self.cmd[..t].rfind([' ', '=']).map(|i| i + 1).unwrap_or(0);
                self.cmd.truncate(cut);
            }
            KeyCode::Up | KeyCode::Down => {
                if self.history.is_empty() {
                    return;
                }
                let n = self.history.len();
                let i = match (self.history_idx, k.code == KeyCode::Up) {
                    (None, true) => n - 1,
                    (None, false) => return,
                    (Some(i), true) => i.saturating_sub(1),
                    (Some(i), false) if i + 1 >= n => {
                        self.history_idx = None;
                        self.cmd.clear();
                        return;
                    }
                    (Some(i), false) => i + 1,
                };
                self.history_idx = Some(i);
                self.cmd = self.history[i].clone();
            }
            KeyCode::Tab => self.complete(),
            KeyCode::Char(c) => self.cmd.push(c),
            _ => {}
        }
    }

    /// Tab: option names after `set `, and the values of options that have a list of them
    fn complete(&mut self) {
        let start = self.cmd.rfind(' ').map(|i| i + 1).unwrap_or(0);
        let word = self.cmd[start..].to_string();
        let cands: Vec<String> = if let Some((key, val)) = word.split_once('=') {
            let names: Vec<&str> = match key {
                "color" => PRESETS.iter().map(|(n, _)| *n).collect(),
                "style" => Style::NAMES.to_vec(),
                "colorby" => ColorBy::NAMES.to_vec(),
                "direction" => Direction::NAMES.to_vec(),
                "colormode" => vec!["truecolor", "256", "term"],
                "scale" => vec!["linear", "sqrt", "log"],
                "source" => vec!["auto", "pipewire", "pulse", "mic", "fifo:", "stdin"],
                "bars" => vec!["auto"],
                _ => vec![],
            };
            names.into_iter().filter(|n| n.starts_with(val)).map(|n| format!("{key}={n}")).collect()
        } else if start == 0 {
            ["set", "w", "q", "reset", "help"].iter().filter(|c| c.starts_with(&word)).map(|c| c.to_string()).collect()
        } else {
            OPTIONS.iter().filter(|o| o.starts_with(&word)).map(|o| format!("{o}=")).collect()
        };
        match cands.len() {
            0 => {}
            1 => {
                self.cmd.truncate(start);
                self.cmd.push_str(&cands[0]);
                if start == 0 {
                    self.cmd.push(' ');
                }
            }
            _ => {
                let common = cands.iter().skip(1).fold(cands[0].clone(), |acc, c| {
                    acc.chars().zip(c.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect()
                });
                if common.len() > word.len() {
                    self.cmd.truncate(start);
                    self.cmd.push_str(&common);
                }
                let shown: Vec<&str> = cands.iter().map(|c| c.rsplit('=').next().unwrap_or(c)).collect();
                self.info(shown.join(" "));
            }
        }
    }

    pub fn execute(&mut self, line: &str) {
        let line = line.trim();
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match cmd {
            "" => {}
            "q" | "q!" | "quit" | "qa" | "x" => self.quit = true,
            "wq" => {
                self.write();
                self.quit = true;
            }
            "w" | "write" => self.write(),
            "help" | "h" => self.mode = Mode::Help,
            "reset" => {
                self.settings = Settings::default();
                self.info("back to the defaults (:w saves them)");
            }
            "set" | "se" if rest.trim().is_empty() => {
                let s = self.settings.summary();
                self.info(s);
            }
            "set" | "se" => match self.settings.command_set(line) {
                Ok(()) => self.info(rest.trim().to_string()),
                Err(e) => self.err(e),
            },
            // `:color=pink`, `:nopeaks`: a set without the set
            _ => {
                let first = line.split_whitespace().next().unwrap_or_default();
                let key = first.split('=').next().unwrap_or("");
                let bare = key.trim_start_matches("no").trim_start_matches("inv").trim_end_matches('!');
                if OPTIONS.contains(&key) || OPTIONS.contains(&bare) || key == "mono" {
                    self.execute(&format!("set {line}"));
                } else {
                    self.err(format!("not a command: {cmd} (try :set, :w, :q, :reset)"));
                }
            }
        }
    }

    fn write(&mut self) {
        let path = settings::config_file();
        let res = path
            .parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| std::fs::write(&path, self.settings.to_rc()));
        match res {
            Ok(_) => self.info(format!("saved {}", tilde(&path))),
            Err(e) => self.err(format!("{}: {e}", path.display())),
        }
    }
}

fn tilde(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}
