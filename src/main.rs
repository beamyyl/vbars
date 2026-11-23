mod app;
mod audio;
mod color;
mod dsp;
mod settings;
mod ui;

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::App;
use settings::Settings;

const USAGE: &str = "\
vbars - an audio visualizer for your terminal, with a transparent background

usage: vbars [options]

  -s, --style S        bars, mirror, braille, line or wave                [bars]
  -c, --color C        a name (vbars --list), #rrggbb, a gradient #top:#bottom,
                       rainbow, or cycle (RGB through every hue)          [vaporwave]
  -i, --source SRC     auto, pipewire, pulse, mic, fifo:<path>, stdin     [auto]
  -l, --list           list the colors and styles
  --print-config       print a vbarsrc with every option, set as they are now
  --write-config       save that as ~/.config/vbars/vbarsrc (if you don't have one yet);
                       other options on the line go in too: vbars -c pink --write-config
  --OPTION=VALUE       any option below, like in vbarsrc; --noOPTION turns one off
  -h, --help           this help
  -V, --version        version

options (also :set at the : prompt, and `set` lines in ~/.config/vbars/vbarsrc):
  style=bars|mirror|braille|line|wave  bars=auto|N  barwidth=2  gap=1  stereo
  direction=up|down  height=1  color=...  colorby=height|bar|level  shade=0.3
  peaks  peakcolor=auto|#rrggbb  huespeed=40  colormode=truecolor|256|term  bg=none|#rrggbb
  source=auto  rate=44100  sens=1  autosens  scale=linear|sqrt|log  lowcut=50
  highcut=12000  tilt=1.5  attack=30  gravity=3  peakhold=0.5  monstercat=0  fps=60  status

keys: s style, c color, r rainbow, R cycle, y color by, ↑ ↓ sensitivity, a autosens,
      ] [ bar width, } { gap, p peaks, o stereo/mono, d up/down, g G gravity,
      k monstercat, l scale, m color mode, Space freeze, : commands, :w saves,
      ? help, q quit";

fn main() -> anyhow::Result<()> {
    let mut settings = Settings::default();
    let rc_errors = settings.load_rc();
    let mut config_action: Option<&str> = None;

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| anyhow::anyhow!("{name} needs a value"));
        let res = match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("vbars {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-l" | "--list" => {
                list();
                return Ok(());
            }
            "--print-config" => {
                config_action = Some("print");
                Ok(())
            }
            "--write-config" => {
                config_action = Some("write");
                Ok(())
            }
            "-s" | "--style" => settings.set(&format!("style={}", value(&a)?)),
            "-c" | "--color" | "--colour" => settings.set(&format!("color={}", value(&a)?)),
            "-i" | "--source" => settings.set(&format!("source={}", value(&a)?)),
            _ => match a.strip_prefix("--") {
                Some(opt) if opt.contains('=') || !settings::OPTIONS.contains(&opt) => settings.set(opt),
                Some(opt) => settings.set(&format!("{opt}={}", value(&a)?)),
                None => Err(format!("unknown argument: {a} (vbars --help)")),
            },
        };
        res.map_err(anyhow::Error::msg)?;
    }

    match config_action {
        Some("print") => {
            print!("{}", settings.to_rc());
            return Ok(());
        }
        Some(_) => {
            let path = settings::config_file();
            if path.exists() {
                anyhow::bail!("{} already exists; :w inside vbars rewrites it, vbars --print-config shows it", path.display());
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, settings.to_rc())?;
            println!("wrote {}", path.display());
            return Ok(());
        }
        None => {}
    }

    let mut terminal = ratatui::init();
    let size = terminal.size()?;
    let mut app = App::new(settings, size.width);
    if let Some(e) = rc_errors.first() {
        app.err(e.clone());
    }
    let res = run(&mut terminal, &mut app);
    ratatui::restore();
    res
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    let mut last = Instant::now();
    loop {
        let frame = Duration::from_secs_f32(1.0 / app.settings.fps as f32);
        let started = Instant::now();
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;
        app.width = terminal.size()?.width;
        app.tick(dt);
        terminal.draw(|f| ui::draw(f, app))?;

        loop {
            let left = frame.saturating_sub(started.elapsed());
            if !event::poll(left)? {
                break;
            }
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => app.on_key(k),
                Event::Resize(..) => break,
                _ => {}
            }
            if app.quit {
                return Ok(());
            }
        }
    }
}

fn list() {
    println!("colors (c / C step through them; or #rrggbb, or a gradient #top:#bottom):");
    for (name, def) in color::PRESETS {
        let scheme = color::Scheme::parse(def).unwrap();
        println!("  {}  {name:<10} {def}", ui::swatch(&scheme));
    }
    println!("\nstyles (s / S step through them):");
    for (name, desc) in [
        ("bars", "bars standing on the bottom (direction=down hangs them from the top)"),
        ("mirror", "bars growing up and down from the middle"),
        ("braille", "fine bars of braille dots, four times the detail"),
        ("line", "a smooth line over the spectrum"),
        ("wave", "the sound itself, like an oscilloscope"),
    ] {
        println!("  {name:<10} {desc}");
    }
}

#[cfg(test)]
mod preview {
    /// `VBARS_RAW=capture.f32 cargo test preview -- --ignored --nocapture`: draw a few frames
    /// of raw f32 stereo 48 kHz sound, in every style, as text.
    #[test]
    #[ignore]
    fn frames() {
        use crate::settings::Settings;
        let Ok(path) = std::env::var("VBARS_RAW") else { return };
        let bytes = std::fs::read(path).unwrap();
        let data: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let mut s = Settings::default();
        if let Ok(extra) = std::env::var("VBARS_SET") {
            s.command_set(&format!("set {extra}")).unwrap();
        }
        s.command_set("set source=fifo:/nonexistent rate=48000").unwrap();
        let style = s.style;
        let mut app = crate::app::App::new(s, 100);
        app.settings.style = style;
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 20)).unwrap();
        let fifo_feed = |app: &mut crate::app::App, upto: usize| app.feed(&data[..upto * 2]);
        for (k, secs) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            let upto = ((secs * 48000.0) as usize).min(data.len() / 2);
            // run up to this point at 60 fps
            let start = if k == 0 { 4096 } else { (((secs - 1.0) * 48000.0) as usize).min(upto) };
            for at in (start..upto).step_by(800) {
                fifo_feed(&mut app, at);
                app.tick(1.0 / 60.0);
            }
            term.draw(|f| crate::ui::draw(f, &app)).unwrap();
            let buf = term.backend().buffer().clone();
            if let Ok(dump) = std::env::var("VBARS_DUMP") {
                let mut out = String::new();
                for y in 0..buf.area.height {
                    for x in 0..buf.area.width {
                        let c = &buf[(x, y)];
                        if let ratatui::style::Color::Rgb(r, g, b) = c.fg {
                            out += &format!("{x} {y} {} {r} {g} {b}\n", c.symbol().chars().next().unwrap() as u32);
                        }
                    }
                }
                std::fs::write(format!("{dump}.{k}"), out).unwrap();
            }
            println!("--- {secs}s");
            for y in 0..buf.area.height {
                let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
                println!("|{row}|");
            }
        }
    }
}
