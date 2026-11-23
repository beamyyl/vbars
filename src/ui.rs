use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style as St},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph},
};

use crate::app::{App, Mode};
use crate::color::{self, ColorMode, Rgb, Scheme, WHITE};
use crate::settings::{ColorBy, Direction, Settings, Style};

/// Where the bars go across the screen, in cells (in braille dots for braille and line).
pub struct Layout {
    pub n: usize,
    pub bw: u32,
    pub gap: u32,
    pub offset: u32,
}

pub fn layout(s: &Settings, w: u16) -> Layout {
    let units = if matches!(s.style, Style::Braille | Style::Line) { w as u32 * 2 } else { w as u32 };
    let gap = s.gap as u32;
    let (mut n, bw) = match s.bars {
        None => {
            let bw = s.bar_width as u32;
            (((units + gap) / (bw + gap)).max(1), bw)
        }
        // a number of bars: they get as wide as fits
        Some(n) => {
            let n = (n as u32).min((units + gap) / (1 + gap)).max(1);
            (n, ((units + gap) / n).saturating_sub(gap).max(1))
        }
    };
    if s.stereo {
        n = (n - n % 2).max(2);
    }
    let used = n * bw + (n - 1) * gap;
    Layout { n: n as usize, bw, gap, offset: units.saturating_sub(used) / 2 }
}

const LOWER: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// Colors for one frame: what's the same for every cell, worked out once.
struct Paint<'a> {
    s: &'a Settings,
    t: f32,
    bg: Color,
    n: usize,
}

impl Paint<'_> {
    /// how far bar `i` is from the bass (0) to the treble (1): in stereo the bass is in the middle,
    /// so the colors mirror too
    fn band_pos(&self, i: usize) -> f32 {
        let n = self.n.max(2);
        if self.s.stereo {
            let half = n / 2;
            let j = if i < half { half - 1 - i } else { i - half };
            j as f32 / (half.max(2) - 1) as f32
        } else {
            i as f32 / (n - 1) as f32
        }
    }

    /// The bar's color at `up` (0 its foot, 1 the top of the screen), for a bar at `level`:
    /// (full color, shaded color).
    fn at(&self, fx: f32, up: f32, level: f32) -> (Rgb, Rgb) {
        let s = self.s;
        let fy = match s.color_by {
            ColorBy::Height => 1.0 - up,
            ColorBy::Bar => fx,
            ColorBy::Level => 1.0 - level,
        };
        let base = s.scheme.at(fx, fy, self.t, s.hue_speed);
        (base, base.scale(1.0 - s.shade * (1.0 - up)))
    }

    fn style(&self, full: Rgb, shaded: Rgb, up: f32) -> St {
        let s = self.s;
        // term mode picks normal / bright / dim from the full color: dimmed first, it'd be grey
        let rgb = if s.color_mode == ColorMode::Term { full } else { shaded };
        let bright = if s.shade == 0.0 { 0.6 } else { 0.2 + 0.8 * up };
        let (fg, dim) = color::to_term(rgb, s.color_mode, bright);
        let st = St::new().fg(fg).bg(self.bg);
        if dim { st.add_modifier(Modifier::DIM) } else { st }
    }

    fn peak_style(&self, fx: f32, up: f32) -> St {
        let (full, _) = self.at(fx, up, up);
        let rgb = self.s.peak_color.unwrap_or_else(|| full.lerp(WHITE, 0.55));
        let fg = match (self.s.color_mode, self.s.peak_color) {
            (ColorMode::Term, None) => Color::White,
            (m, _) => color::to_term(rgb, m, 1.0).0,
        };
        St::new().fg(fg).bg(self.bg).add_modifier(Modifier::BOLD)
    }
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    let s = &app.settings;
    let bg = s.background.map(|c| color::to_term(c, s.color_mode, 1.0).0).unwrap_or(Color::Reset);
    let buf = f.buffer_mut();
    if s.background.is_some() {
        buf.set_style(area, St::new().bg(bg));
    }
    let p = Paint { s, t: app.t, bg, n: app.motion.level.len() };
    if area.width > 0 && area.height > 0 {
        match s.style {
            Style::Bars => draw_bars(buf, app, &p, area),
            Style::Mirror => draw_mirror(buf, app, &p, area),
            Style::Braille => draw_braille(buf, app, &p, area),
            Style::Line => draw_line(buf, app, &p, area),
            Style::Wave => draw_wave(buf, app, &p, area),
        }
    }

    let bottom = Rect { y: area.bottom().saturating_sub(1), height: 1.min(area.height), ..area };
    match app.mode {
        Mode::Command => {
            let text = format!(":{}", app.cmd);
            let line = Line::from(Span::styled(text.clone(), St::new().fg(Color::White).bg(Color::Black)));
            f.render_widget(Clear, bottom);
            f.render_widget(Paragraph::new(line), bottom);
            let x = bottom.x + (text.chars().count() as u16).min(bottom.width.saturating_sub(1));
            f.set_cursor_position((x, bottom.y));
        }
        Mode::Help => draw_help(f, app, area),
        Mode::Normal => {
            let msg = app.flash().or_else(|| app.audio_error.clone().map(|e| (e, true)));
            if let Some((msg, err)) = msg {
                let w = (msg.chars().count() as u16 + 2).min(area.width);
                let r = Rect { x: area.right().saturating_sub(w), width: w, ..bottom };
                let st = if err { St::new().fg(Color::White).bg(Color::Red) } else { St::new().fg(Color::Black).bg(Color::Gray) };
                f.render_widget(Clear, r);
                f.render_widget(Paragraph::new(Span::styled(format!(" {msg} "), st)), r);
            }
        }
    }
}

/// rows the bars may use
fn rows(s: &Settings, area: Rect) -> u16 {
    ((area.height as f32 * s.height).round() as u16).clamp(1, area.height)
}

fn draw_bars(buf: &mut Buffer, app: &App, p: &Paint, area: Rect) {
    let s = p.s;
    let lay = layout(s, area.width);
    let hb = rows(s, area);
    let down = s.direction == Direction::Down;
    // eighths of a cell standing up; hanging down there are only half blocks to draw with
    let steps: u32 = if down { 2 } else { 8 };
    for (i, (&v, &pk)) in app.motion.level.iter().zip(&app.motion.peak).enumerate() {
        let fx = p.band_pos(i);
        let x0 = area.x + (lay.offset + i as u32 * (lay.bw + lay.gap)) as u16;
        let units = (v * (hb as u32 * steps) as f32).round() as u32;
        let y_of = |r: u16| if down { area.y + r } else { area.bottom() - 1 - r };
        let put = |buf: &mut Buffer, y: u16, ch: char, st: St| {
            for x in x0..(x0 + lay.bw as u16).min(area.right()) {
                buf[(x, y)].set_char(ch).set_style(st);
            }
        };
        for r in 0..hb {
            let cu = units.saturating_sub(r as u32 * steps).min(steps);
            if cu == 0 {
                break;
            }
            let ch = if down { ['▀', '█'][cu as usize - 1] } else { LOWER[cu as usize] };
            let up = (r as f32 + 0.5) / hb as f32;
            let (full, shaded) = p.at(fx, up, v);
            put(buf, y_of(r), ch, p.style(full, shaded, up));
        }
        if s.peaks {
            let pu = (pk * (hb as u32 * 8) as f32).round() as u32;
            let top = (v * (hb as u32 * 8) as f32).round() as u32;
            let prow = pu.saturating_sub(1) / 8;
            // only above the bar's top cell
            if pu > 0 && (top == 0 || prow > top.saturating_sub(1) / 8) && prow < hb as u32 {
                let sub = pu - prow * 8;
                let ch = match (down, sub) {
                    (false, 1..=2) | (true, 7..=8) => '▁',
                    (false, 7..=8) | (true, 1..=2) => '▔',
                    _ => '─',
                };
                put(buf, y_of(prow as u16), ch, p.peak_style(fx, pk));
            }
        }
    }
}

fn draw_mirror(buf: &mut Buffer, app: &App, p: &Paint, area: Rect) {
    let s = p.s;
    let lay = layout(s, area.width);
    let half = (rows(s, area) / 2).max(1);
    let mid = area.y + area.height / 2;
    for (i, (&v, &pk)) in app.motion.level.iter().zip(&app.motion.peak).enumerate() {
        let fx = p.band_pos(i);
        let x0 = area.x + (lay.offset + i as u32 * (lay.bw + lay.gap)) as u16;
        let units = (v * (half as u32 * 2) as f32).round() as u32;
        let put = |buf: &mut Buffer, y: u16, ch: char, st: St| {
            if y < area.y || y >= area.bottom() {
                return;
            }
            for x in x0..(x0 + lay.bw as u16).min(area.right()) {
                buf[(x, y)].set_char(ch).set_style(st);
            }
        };
        for r in 0..half {
            let cu = units.saturating_sub(r as u32 * 2).min(2);
            if cu == 0 {
                break;
            }
            let up = (r as f32 + 0.5) / half as f32;
            let (full, shaded) = p.at(fx, up, v);
            let st = p.style(full, shaded, up);
            put(buf, mid.wrapping_sub(1 + r), if cu == 2 { '█' } else { '▄' }, st);
            put(buf, mid + r, if cu == 2 { '█' } else { '▀' }, st);
        }
        if s.peaks {
            let pu = (pk * (half as u32 * 2) as f32).round() as u32;
            let prow = pu.saturating_sub(1) / 2;
            if pu > 0 && (units == 0 || prow > units.saturating_sub(1) / 2) && prow < half as u32 {
                let st = p.peak_style(fx, pk);
                let far = pu - prow * 2 == 2;
                put(buf, mid.wrapping_sub(1 + prow as u16), if far { '▔' } else { '▁' }, st);
                put(buf, mid + prow as u16, if far { '▁' } else { '▔' }, st);
            }
        }
    }
}

/// A grid of braille dots, two across and four down per cell.
struct Dots {
    w: u16,
    h: u16,
    bits: Vec<u8>,
    /// a peak dot is the only thing in the cell
    peak: Vec<bool>,
}

impl Dots {
    fn new(w: u16, h: u16) -> Dots {
        let n = w as usize * h as usize;
        Dots { w, h, bits: vec![0; n], peak: vec![false; n] }
    }

    /// dot column `x`, dot row `y` counted from the top
    fn set(&mut self, x: u32, y: u32, peak: bool) {
        let (cx, cy) = (x / 2, y / 4);
        if cx >= self.w as u32 || cy >= self.h as u32 {
            return;
        }
        const BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        let i = cy as usize * self.w as usize + cx as usize;
        let was = self.bits[i];
        self.bits[i] |= BIT[(y % 4) as usize][(x % 2) as usize];
        self.peak[i] = peak && (was == 0 || self.peak[i]);
    }

    /// Draw the cells, colored by `color(cell x, cell y, is a peak)`.
    fn render(&self, buf: &mut Buffer, area: Rect, mut style: impl FnMut(u16, u16, bool) -> St) {
        for cy in 0..self.h.min(area.height) {
            for cx in 0..self.w.min(area.width) {
                let i = cy as usize * self.w as usize + cx as usize;
                if self.bits[i] == 0 {
                    continue;
                }
                let ch = char::from_u32(0x2800 + self.bits[i] as u32).unwrap();
                let st = style(cx, cy, self.peak[i]);
                buf[(area.x + cx, area.y + cy)].set_char(ch).set_style(st);
            }
        }
    }
}

/// the bars' rows, at the bottom (or the top, hanging down)
fn bars_area(s: &Settings, area: Rect) -> Rect {
    let h = rows(s, area);
    let y = if s.direction == Direction::Down { area.y } else { area.bottom() - h };
    Rect { y, height: h, ..area }
}

/// which bar a dot column belongs to, and where in it (0..1)
fn bar_at(lay: &Layout, x: u32) -> Option<(usize, f32)> {
    let x = x.checked_sub(lay.offset)?;
    let i = (x / (lay.bw + lay.gap)) as usize;
    let within = x % (lay.bw + lay.gap);
    (i < lay.n).then_some((i, within as f32 / lay.bw as f32)).filter(|_| within < lay.bw)
}

fn draw_braille(buf: &mut Buffer, app: &App, p: &Paint, area: Rect) {
    let s = p.s;
    let lay = layout(s, area.width);
    let area = bars_area(s, area);
    let dh = area.height as u32 * 4;
    let down = s.direction == Direction::Down;
    let mut dots = Dots::new(area.width, area.height);
    // the dot row, counting `r` from the bars' feet
    let row = |r: u32| if down { r } else { dh - 1 - r };
    for x in 0..area.width as u32 * 2 {
        let Some((i, _)) = bar_at(&lay, x) else { continue };
        let units = (app.motion.level[i] * dh as f32).round() as u32;
        for r in 0..units.min(dh) {
            dots.set(x, row(r), false);
        }
        let pu = (app.motion.peak[i] * dh as f32).round() as u32;
        if s.peaks && pu > units + 1 && pu <= dh {
            dots.set(x, row(pu - 1), true);
        }
    }
    let levels = &app.motion;
    dots.render(buf, area, |cx, cy, peak| {
        let i = bar_at(&lay, cx as u32 * 2).or_else(|| bar_at(&lay, cx as u32 * 2 + 1)).map_or(0, |b| b.0);
        let fx = p.band_pos(i);
        let from_top = (cy as f32 + 0.5) / area.height as f32;
        let up = if down { from_top } else { 1.0 - from_top };
        if peak {
            p.peak_style(fx, up)
        } else {
            let (full, shaded) = p.at(fx, up, levels.level[i]);
            p.style(full, shaded, up)
        }
    });
}

/// A connected line of dots through `ys` (one dot row per dot column, from the top).
fn polyline(dots: &mut Dots, ys: &[u32]) {
    for (x, &y) in ys.iter().enumerate() {
        // reach halfway to each neighbour's dot, so the line has no breaks on steep slopes
        let (mut a, mut b) = (y, y);
        for n in [x.checked_sub(1), Some(x + 1)].into_iter().flatten().filter_map(|i| ys.get(i)) {
            a = a.min((y + n) / 2);
            b = b.max((y + n).div_ceil(2));
        }
        for yy in a..=b {
            dots.set(x as u32, yy, false);
        }
    }
}

fn draw_line(buf: &mut Buffer, app: &App, p: &Paint, area: Rect) {
    let s = p.s;
    let lay = layout(s, area.width);
    let area = bars_area(s, area);
    let dh = area.height as u32 * 4;
    let down = s.direction == Direction::Down;
    let lv = &app.motion.level;
    if lv.is_empty() {
        return;
    }
    // between bar centres, a smooth line
    let step = (lay.bw + lay.gap) as f32;
    let centre = |i: usize| lay.offset as f32 + i as f32 * step + lay.bw as f32 / 2.0;
    let dw = area.width as u32 * 2;
    let mut ys = Vec::with_capacity(dw as usize);
    for x in 0..dw {
        let fi = ((x as f32 - centre(0)) / step).clamp(0.0, (lv.len() - 1) as f32);
        let i = fi as usize;
        let t = fi - i as f32;
        let t = t * t * (3.0 - 2.0 * t);
        let v = lv[i] * (1.0 - t) + lv[(i + 1).min(lv.len() - 1)] * t;
        let r = (v * (dh - 1) as f32).round() as u32;
        ys.push(if down { r } else { dh - 1 - r });
    }
    let mut dots = Dots::new(area.width, area.height);
    polyline(&mut dots, &ys);
    dots.render(buf, area, |cx, cy, _| {
        let i = ((cx as f32 * 2.0 - centre(0)) / step).round().clamp(0.0, (lv.len() - 1) as f32) as usize;
        let fx = p.band_pos(i);
        let from_top = (cy as f32 + 0.5) / area.height as f32;
        let up = if down { from_top } else { 1.0 - from_top };
        let (full, shaded) = p.at(fx, up, lv[i]);
        p.style(full, shaded, up)
    });
}

fn draw_wave(buf: &mut Buffer, app: &App, p: &Paint, area: Rect) {
    let s = p.s;
    let h = rows(s, area);
    let area = Rect { y: area.y + (area.height - h) / 2, height: h, ..area };
    let dh = area.height as u32 * 4;
    let dw = area.width as usize * 2;
    let w = &app.wave;
    if w.len() < 2 {
        return;
    }
    let mid = (dh - 1) as f32 / 2.0;
    let ys: Vec<u32> = (0..dw)
        .map(|x| {
            let v = w[x * (w.len() - 1) / (dw - 1).max(1)];
            (mid - v * mid).round().clamp(0.0, (dh - 1) as f32) as u32
        })
        .collect();
    let mut dots = Dots::new(area.width, area.height);
    polyline(&mut dots, &ys);
    dots.render(buf, area, |cx, cy, _| {
        let fx = cx as f32 / area.width.max(2).saturating_sub(1) as f32;
        // "up" is how far from the middle line
        let up = ((cy as f32 + 0.5) * 4.0 - mid).abs() / (mid + 1.0);
        let fx = if s.stereo { (2.0 * fx - 1.0).abs() } else { fx };
        let (full, shaded) = p.at(fx, up, up);
        p.style(full, shaded, up)
    });
}

const HELP: &[(&str, &str)] = &[
    ("s  S", "next / previous style: bars, mirror, braille, line, wave"),
    ("c  C", "next / previous color"),
    ("r  R", "rainbow / cycling RGB"),
    ("y", "color by: height, bar, level"),
    ("↑ ↓  + -", "more / less sensitive"),
    ("a", "autosens on / off"),
    ("]  [", "wider / narrower bars"),
    ("}  {", "more / less gap"),
    ("p", "peaks on / off"),
    ("o", "stereo / mono"),
    ("d", "bars stand up / hang down"),
    ("g  G", "faster / slower falling"),
    ("k", "monstercat: off, 1.5, 2.5, 4"),
    ("l", "scale: linear, sqrt, log"),
    ("m", "color mode: truecolor, 256, term (your theme's colors)"),
    ("0  Space", "freeze"),
    (":", "command line: :set color=#ff79c6  :w saves  :q quits"),
    ("?", "this help"),
    ("q  Esc", "quit"),
];

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let mut lines: Vec<Line> = HELP
        .iter()
        .map(|(k, d)| {
            Line::from(vec![
                Span::styled(format!(" {k:<10}"), St::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                Span::raw(*d),
            ])
        })
        .collect();
    lines.push(Line::raw(""));
    let mut row = String::new();
    for word in app.settings.summary().split(' ') {
        if !row.is_empty() && row.len() + word.len() > 64 {
            lines.push(Line::styled(format!(" {row}"), St::new().fg(Color::DarkGray)));
            row.clear();
        }
        if !row.is_empty() {
            row.push(' ');
        }
        row.push_str(word);
    }
    if !row.is_empty() {
        lines.push(Line::styled(format!(" {row}"), St::new().fg(Color::DarkGray)));
    }
    lines.push(Line::styled(format!(" listening to {}; any key closes this", app.listening()), St::new().fg(Color::DarkGray)));
    let w = lines.iter().map(|l| l.width() as u16).max().unwrap_or(0).saturating_add(4).min(area.width);
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, r);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" vbars ")
        .style(St::new().fg(Color::White).bg(Color::Black));
    f.render_widget(Paragraph::new(lines).block(block), r);
}

/// A little bar chart of a color, for `vbars --list`.
pub fn swatch(scheme: &Scheme) -> String {
    const H: [f32; 8] = [0.35, 0.6, 0.9, 1.0, 0.75, 0.5, 0.65, 0.3];
    let mut out = String::new();
    for (i, &h) in H.iter().enumerate() {
        let fx = i as f32 / 7.0;
        let c = scheme.at(fx, 1.0 - h, 1.5, 40.0);
        let ch = LOWER[(h * 8.0).round() as usize];
        out += &format!("\x1b[38;2;{};{};{}m{ch}", c.0, c.1, c.2);
    }
    out + "\x1b[0m"
}
