//! Options: the same `name=value` words on the command line (`--color=pink`), in vbarsrc
//! (`set color=pink`) and at the `:` prompt (`:set color=pink`).

use std::path::PathBuf;

use crate::audio::Source;
use crate::color::{self, ColorMode, Rgb, Scheme};
use crate::dsp::Scale;

/// enums named by a word: `name()`, `parse()`, `next()` / `prev()`
macro_rules! words {
    ($t:ident { $($v:ident = $s:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $t { $($v),+ }
        impl $t {
            pub const ALL: &[$t] = &[$($t::$v),+];
            pub const NAMES: &[&str] = &[$($s),+];
            pub fn name(self) -> &'static str {
                match self { $($t::$v => $s),+ }
            }
            pub fn parse(s: &str) -> Option<$t> {
                Self::ALL.iter().copied().find(|x| x.name() == s)
            }
            pub fn step(self, back: bool) -> $t {
                let n = Self::ALL.len();
                let i = Self::ALL.iter().position(|&x| x == self).unwrap();
                Self::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
            }
        }
    };
}

words!(Style {
    Bars = "bars",
    Mirror = "mirror",
    Braille = "braille",
    Line = "line",
    Wave = "wave",
});

words!(ColorBy {
    Height = "height",
    Bar = "bar",
    Level = "level",
});

words!(Direction {
    Up = "up",
    Down = "down",
});

pub struct Settings {
    pub style: Style,
    /// None: as many as fit
    pub bars: Option<u16>,
    pub bar_width: u16,
    pub gap: u16,
    /// left channel on the left, right on the right, bass in the middle
    pub stereo: bool,
    pub direction: Direction,
    /// fraction of the screen the bars may use
    pub height: f32,

    pub color_name: String,
    pub scheme: Scheme,
    pub color_by: ColorBy,
    /// how much darker a bar is at its foot than at the top of the screen (0..1)
    pub shade: f32,
    pub peaks: bool,
    /// None: the bars' color, nearly white
    pub peak_color: Option<Rgb>,
    pub color_mode: ColorMode,
    pub background: Option<Rgb>,
    pub hue_speed: f32,

    pub sens: f32,
    pub autosens: bool,
    pub scale: Scale,
    pub low: f32,
    pub high: f32,
    pub tilt: f32,
    pub attack: f32,
    pub gravity: f32,
    pub peak_hold: f32,
    pub monstercat: f32,

    pub source_name: String,
    pub source: Source,
    /// sample rate of fifo / stdin input
    pub rate: u32,
    pub fps: u32,
    pub status: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: Style::Bars,
            bars: None,
            bar_width: 2,
            gap: 1,
            stereo: true,
            direction: Direction::Up,
            height: 1.0,
            color_name: "vaporwave".into(),
            scheme: Scheme::parse("vaporwave").unwrap(),
            color_by: ColorBy::Height,
            shade: 0.3,
            peaks: true,
            peak_color: None,
            color_mode: ColorMode::detect(),
            background: None,
            hue_speed: 40.0,
            sens: 1.0,
            autosens: true,
            scale: Scale::Sqrt,
            low: 50.0,
            high: 12000.0,
            tilt: 1.5,
            attack: 30.0,
            gravity: 3.0,
            peak_hold: 0.5,
            monstercat: 0.0,
            source_name: "auto".into(),
            source: Source::Auto,
            rate: 44100,
            fps: 60,
            status: true,
        }
    }
}

/// option names, for Tab at the prompt and the help
pub const OPTIONS: &[&str] = &[
    "style", "bars", "barwidth", "gap", "stereo", "direction", "height", "color", "colorby", "shade", "peaks",
    "peakcolor", "colormode", "bg", "huespeed", "sens", "autosens", "scale", "lowcut", "highcut", "tilt", "attack",
    "gravity", "peakhold", "monstercat", "source", "rate", "fps", "status",
];

const FLAGS: &[&str] = &["stereo", "peaks", "autosens", "status"];

pub fn config_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("vbars").join("vbarsrc")
}

fn num<T: std::str::FromStr>(v: &str, what: &str) -> Result<T, String> {
    v.trim().parse().map_err(|_| format!("{what}: not a number: {v}"))
}

fn one_of<T>(v: &str, what: &str, parse: fn(&str) -> Option<T>, names: &[&str]) -> Result<T, String> {
    parse(v).ok_or_else(|| format!("{what}: {}, not {v}", names.join(", ")))
}

impl Settings {
    /// One option: `name=value`, `name` (on), `noname` (off), `name!` (toggle).
    pub fn set(&mut self, word: &str) -> Result<(), String> {
        let (key, val) = match word.split_once('=') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (word.trim(), None),
        };
        let flag = |k: &str| -> Option<(&'static str, Option<bool>)> {
            FLAGS.iter().find_map(|&name| {
                if k == name {
                    Some((name, Some(true)))
                } else if k.strip_prefix("no") == Some(name) {
                    Some((name, Some(false)))
                } else if k.strip_suffix('!') == Some(name) || k.strip_prefix("inv") == Some(name) {
                    Some((name, None))
                } else {
                    None
                }
            })
        };
        let Some(v) = val else {
            if let Some((name, on)) = flag(key) {
                let slot = match name {
                    "stereo" => &mut self.stereo,
                    "peaks" => &mut self.peaks,
                    "autosens" => &mut self.autosens,
                    _ => &mut self.status,
                };
                *slot = on.unwrap_or(!*slot);
                return Ok(());
            }
            return match key {
                "" => Ok(()),
                "mono" => {
                    self.stereo = false;
                    Ok(())
                }
                _ if OPTIONS.contains(&key) => Err(format!("{key} needs a value: {key}=...")),
                _ => Err(format!("unknown option: {key}")),
            };
        };
        match key {
            "style" => self.style = one_of(v, key, Style::parse, Style::NAMES)?,
            "bars" => {
                self.bars = match v {
                    "auto" | "0" => None,
                    _ => Some(num::<u16>(v, key)?.clamp(2, 1024)),
                }
            }
            "barwidth" | "width" => self.bar_width = num::<u16>(v, key)?.clamp(1, 64),
            "gap" => self.gap = num::<u16>(v, key)?.min(32),
            "direction" | "dir" => self.direction = one_of(v, key, Direction::parse, Direction::NAMES)?,
            "height" => self.height = num::<f32>(v, key)?.clamp(0.05, 1.0),
            "color" | "colour" => {
                self.scheme = Scheme::parse(v).ok_or_else(|| {
                    format!("color: a name (vbars --list), #rrggbb or a gradient #top:#bottom, not {v}")
                })?;
                self.color_name = v.to_ascii_lowercase();
            }
            "colorby" => self.color_by = one_of(v, key, ColorBy::parse, ColorBy::NAMES)?,
            "shade" => self.shade = num::<f32>(v, key)?.clamp(0.0, 1.0),
            "peakcolor" => {
                self.peak_color = match v {
                    "auto" | "" => None,
                    _ => Some(Rgb::parse(v).ok_or(format!("peakcolor: #rrggbb or auto, not {v}"))?),
                }
            }
            "colormode" => self.color_mode = ColorMode::parse(v).ok_or("colormode: truecolor, 256 or term")?,
            "bg" | "background" => {
                self.background = match v {
                    "none" | "transparent" | "" => None,
                    _ => Some(Rgb::parse(v).ok_or(format!("bg: #rrggbb or none, not {v}"))?),
                }
            }
            "huespeed" => self.hue_speed = num(v, key)?,
            "sens" | "sensitivity" => self.sens = num::<f32>(v, key)?.clamp(0.05, 20.0),
            "scale" => self.scale = one_of(v, key, Scale::parse, &["linear", "sqrt", "log"])?,
            "lowcut" => self.low = num::<f32>(v, key)?.clamp(10.0, 2000.0),
            "highcut" => self.high = num::<f32>(v, key)?.clamp(500.0, 24000.0),
            "tilt" => self.tilt = num::<f32>(v, key)?.clamp(-12.0, 12.0),
            "attack" => self.attack = num::<f32>(v, key)?.clamp(1.0, 1000.0),
            "gravity" => self.gravity = num::<f32>(v, key)?.clamp(0.1, 100.0),
            "peakhold" => self.peak_hold = num::<f32>(v, key)?.clamp(0.0, 10.0),
            "monstercat" => {
                let m = num::<f32>(v, key)?;
                if m != 0.0 && m <= 1.0 {
                    return Err("monstercat: 0 (off), or above 1 (1.5 is gentle, 3 steep)".into());
                }
                self.monstercat = m.min(10.0);
            }
            "source" => {
                self.source = Source::parse(v).ok_or(
                    "source: auto, pipewire, pulse, mic, fifo:<path>, stdin (or pipewire:<node>, pulse:<source>)",
                )?;
                self.source_name = v.to_string();
            }
            "rate" => self.rate = num::<u32>(v, key)?.clamp(8000, 384000),
            "fps" => self.fps = num::<u32>(v, key)?.clamp(5, 240),
            "channels" => {
                self.stereo = match v {
                    "stereo" | "2" => true,
                    "mono" | "1" => false,
                    _ => return Err("channels: stereo or mono".into()),
                }
            }
            _ if flag(key).is_some() => return Err(format!("{key} is on/off: {key} or no{key}")),
            _ => return Err(format!("unknown option: {key}")),
        }
        if self.high <= self.low * 1.5 {
            self.high = self.low * 2.0;
        }
        Ok(())
    }

    /// vbarsrc with every option, commented, set to the current values: what `:w` and
    /// `vbars --write-config` write, and `vbars --print-config` prints.
    pub fn to_rc(&self) -> String {
        let onoff = |b: bool, name: &str| if b { name.to_string() } else { format!("no{name}") };
        let colormode = if self.color_mode == ColorMode::detect() {
            format!("\" set colormode={}", self.color_mode.name())
        } else {
            format!("set colormode={}", self.color_mode.name())
        };
        let colors: Vec<&str> = color::PRESETS.iter().map(|(n, _)| *n).collect();
        format!(
            r#"" vbarsrc: options for vbars, run at startup. :w inside vbars writes this file with what you
" see on screen; vbars --print-config shows it. Lines starting with " or # are comments.
" On/off options: `set name` is on, `set noname` off. Command-line options override this file.

" --- shape -------------------------------------------------------------------------------------

" bars, mirror (up and down from the middle), braille (fine dots), line, or wave (oscilloscope)
set style={style}
" how many bars: auto fits as many as the width allows, or a number
set bars={bars}
" each bar's width and the gap between bars, in cells (in dots for braille and line)
set barwidth={barwidth}
set gap={gap}
" stereo: left channel on the left, right on the right, bass in the middle. nostereo: mono
set {stereo}
" up: bars stand on the bottom; down: they hang from the top
set direction={direction}
" how much of the screen the bars may use, 0.05 to 1
set height={height}

" --- color -------------------------------------------------------------------------------------

" a name: {colors}
" or #rrggbb, or a top-to-bottom gradient #top:#bottom (set color=#ff00aa:#00ffee)
set color={color}
" what the gradient follows: height (the screen, top to bottom), bar (left to right), or
" level (each bar takes one color from how loud it is)
set colorby={colorby}
" how much darker a bar is at its foot, 0 (flat) to 1
set shade={shade}
" a mark that stays at each bar's recent highest, then falls
set {peaks}
" the peaks' color: #rrggbb, or auto (the bars' color, nearly white)
set peakcolor={peakcolor}
" how fast rainbow and cycle go round, in degrees per second
set huespeed={huespeed}
" truecolor, 256, or term: only your terminal's 16 colors, so the bars follow your theme
" (pywal, wallust...). Unset: detected from $COLORTERM
{colormode}
" fill the background with #rrggbb; none keeps your terminal's (transparent) background
set bg={bg}

" --- sound -------------------------------------------------------------------------------------

" where the sound comes from: auto (what's playing, through PipeWire or else PulseAudio),
" pipewire, pulse, mic, fifo:<path> (mpd's fifo output), or stdin. pipewire:<node> or
" pulse:<source> listen to one device (wpctl status / pactl list sources short name them)
set source={source}
" the sample rate of a fifo or stdin (they're read as 16-bit stereo)
set rate={rate}
" turn the bars up or down; with autosens, it's relative to the loudest recent sound
set sens={sens}
" keep the bars filling the screen however loud the music is
set {autosens}
" how loudness becomes height: linear (punchy), sqrt (between), log (even, shows quiet detail)
set scale={scale}
" the lowest and highest frequency shown, in Hz
set lowcut={low}
set highcut={high}
" lift the treble by this many dB per octave (music is mostly bass; 0 is flat)
set tilt={tilt}

" --- motion ------------------------------------------------------------------------------------

" how fast bars rise (higher: snappier; 5 is smooth)
set attack={attack}
" how fast they fall: screen heights per second, per second
set gravity={gravity}
" seconds a peak waits before falling
set peakhold={peakhold}
" 0 is off; above 1, bars slope down from loud ones instead of standing alone (1.5 gentle, 3 steep)
set monstercat={monstercat}
" frames per second (5 to 240)
set fps={fps}
" show what a key changed, in the corner
set {status}
"#,
            style = self.style.name(),
            bars = self.bars.map(|b| b.to_string()).unwrap_or("auto".into()),
            barwidth = self.bar_width,
            gap = self.gap,
            stereo = onoff(self.stereo, "stereo"),
            direction = self.direction.name(),
            height = self.height,
            colors = colors.join(", "),
            color = self.color_name,
            colorby = self.color_by.name(),
            shade = self.shade,
            peaks = onoff(self.peaks, "peaks"),
            peakcolor = self.peak_color.map(Rgb::hex).unwrap_or("auto".into()),
            huespeed = self.hue_speed,
            bg = self.background.map(Rgb::hex).unwrap_or("none".into()),
            source = self.source_name,
            rate = self.rate,
            sens = self.sens,
            autosens = onoff(self.autosens, "autosens"),
            scale = self.scale.name(),
            low = self.low,
            high = self.high,
            tilt = self.tilt,
            attack = self.attack,
            gravity = self.gravity,
            peakhold = self.peak_hold,
            monstercat = self.monstercat,
            fps = self.fps,
            status = onoff(self.status, "status"),
        )
    }

    /// `:set` with no arguments
    pub fn summary(&self) -> String {
        format!(
            "style={} color={} colorby={} bars={} barwidth={} gap={} {} sens={}{} scale={} source={}",
            self.style.name(),
            self.color_name,
            self.color_by.name(),
            self.bars.map(|b| b.to_string()).unwrap_or("auto".into()),
            self.bar_width,
            self.gap,
            if self.stereo { "stereo" } else { "mono" },
            self.sens,
            if self.autosens { "" } else { " noautosens" },
            self.scale.name(),
            self.source_name,
        )
    }

    /// `c` / `C`: the next or previous color preset
    pub fn step_color(&mut self, back: bool) {
        let n = color::PRESETS.len();
        let i = color::PRESETS.iter().position(|(name, _)| *name == self.color_name);
        let j = match (i, back) {
            (None, _) => 0,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        let _ = self.set(&format!("color={}", color::PRESETS[j].0));
    }

    /// vbarsrc: `set a=1 b=2` lines, `"` or `#` comments. Returns the errors, with line numbers.
    pub fn load_rc(&mut self) -> Vec<String> {
        let Ok(rc) = std::fs::read_to_string(config_file()) else { return vec![] };
        let mut errs = vec![];
        for (i, line) in rc.lines().enumerate() {
            let line = line.trim().trim_start_matches(':');
            if line.is_empty() || line.starts_with('"') || line.starts_with('#') {
                continue;
            }
            if let Err(e) = self.command_set(line) {
                errs.push(format!("vbarsrc line {}: {e}", i + 1));
            }
        }
        errs
    }

    /// `set a=1 b=2`
    pub fn command_set(&mut self, line: &str) -> Result<(), String> {
        let rest = line
            .strip_prefix("set ")
            .or_else(|| line.strip_prefix("se "))
            .ok_or_else(|| format!("not a set line: {line}"))?;
        for word in rest.split_whitespace() {
            self.set(word)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let mut s = Settings::default();
        s.set("style=mirror").unwrap();
        assert_eq!(s.style, Style::Mirror);
        assert!(s.set("style=pie").is_err());
        s.set("nostereo").unwrap();
        assert!(!s.stereo);
        s.set("stereo!").unwrap();
        assert!(s.stereo);
        s.set("bars=40").unwrap();
        assert_eq!(s.bars, Some(40));
        s.set("bars=auto").unwrap();
        assert_eq!(s.bars, None);
        s.set("color=#ff0000:#0000ff").unwrap();
        assert!(matches!(s.scheme, Scheme::Gradient(..)));
        assert!(s.set("color=puce").is_err());
        assert!(s.set("monstercat=1").is_err());
        s.set("source=fifo:/tmp/mpd.fifo").unwrap();
        assert!(matches!(s.source, Source::Fifo(_)));
        assert!(s.set("bogus=1").is_err());
        assert!(s.set("peaks=3").is_err());
        s.command_set("set sens=2 scale=log").unwrap();
        assert_eq!((s.sens, s.scale), (2.0, Scale::Log));
        assert_eq!(Style::Wave.step(false), Style::Bars);
    }

    #[test]
    fn rc_round_trip() {
        let mut a = Settings::default();
        a.command_set("set color=sunset style=braille bars=48 nopeaks direction=down bg=#101010 monstercat=1.5")
            .unwrap();
        let mut b = Settings::default();
        for line in a.to_rc().lines().filter(|l| l.starts_with("set ")) {
            b.command_set(line).unwrap();
        }
        assert_eq!(b.color_name, "sunset");
        assert_eq!(b.style, Style::Braille);
        assert_eq!(b.bars, Some(48));
        assert!(!b.peaks);
        assert_eq!(b.direction, Direction::Down);
        assert_eq!(b.background, Some(Rgb(16, 16, 16)));
        assert_eq!(b.monstercat, 1.5);
    }

    #[test]
    fn template_has_everything() {
        let rc = Settings::default().to_rc();
        for opt in OPTIONS {
            let found = rc.contains(&format!("set {opt}=")) || rc.contains(&format!("set {opt}\n"));
            assert!(found, "{opt} is missing from the template");
        }
        let mut s = Settings::default();
        for line in rc.lines().filter_map(|l| l.strip_prefix("\" set ")) {
            s.command_set(&format!("set {line}")).unwrap();
        }
    }
}
