# vbars

An audio visualizer for your terminal, made to sit in a rice next to
vrain: the same colors, a transparent background, and
everything can be changed live with a vim-style `:` command line. It shows whatever your computer is
playing, with nothing to set up on PipeWire or PulseAudio.

## Install

```sh
make install                  # ~/.local/bin
sudo make install             # /usr/bin
```

Building needs a Rust toolchain (edition 2024). To run, it needs `pw-record` (PipeWire) or `parec`
(PulseAudio), unless you feed it from a fifo or stdin.

## Usage

```sh
vbars                         # vaporwave bars of whatever is playing
vbars -s mirror -c fire       # bars growing out from the middle, yellow to red
vbars -s braille -c rainbow   # fine braille bars, a hue per bar
vbars -s wave -c ice          # an oscilloscope
vbars --bars=24 --gap=2       # 24 wide bars
vbars -i mic                  # your microphone instead
vbars -i fifo:/tmp/mpd.fifo   # mpd's fifo output (16-bit stereo, rate=44100)
vbars --list                  # every color and style, with samples
```

Any option below also works on the command line as `--name=value` (`--gravity=5`, `--bg=#1e1e2e`),
and `--noname` turns one off (`--nopeaks`).

### Keys

| Keys | Action |
| --- | --- |
| `s` `S` | next / previous style: bars, mirror, braille, line, wave |
| `c` `C` | next / previous color |
| `r` / `R` | rainbow (a hue per bar) / cycle (everything through every hue). Press again to go back |
| `y` | what the colors follow: height, bar, level |
| `↑` `↓` / `+` `-` | more / less sensitive |
| `a` | autosens on / off |
| `]` `[` | wider / narrower bars |
| `}` `{` | more / less gap between bars |
| `p` | peaks on / off |
| `o` | stereo / mono |
| `d` | bars stand up / hang down |
| `g` `G` | bars fall faster / slower |
| `k` | monstercat smoothing: off, 1.5, 2.5, 4 |
| `l` | scale: linear, sqrt, log |
| `m` | color mode: truecolor, 256, term |
| `Space` `0` | freeze |
| `:` | command line (below) |
| `?` `F1` | help |
| `q` `Esc` `Ctrl-c` | quit |

### Commands

| Command | Action |
| --- | --- |
| `:set color=#ff79c6 gap=0` | change options, several at once (`:set` alone shows the current ones) |
| `:color=pink`, `:nopeaks` | the same, without the `set` |
| `:w` | save everything as it is now to `~/.config/vbars/vbarsrc` |
| `:reset` | back to the defaults |
| `:q` `:wq` | quit (`:wq` saves first) |

`Tab` completes option names and their values (`:set style=br` → `braille`), and `↑` / `↓` go
through earlier commands.

## Options

### Shape

| Option | Default | Meaning |
| --- | --- | --- |
| `style=...` | `bars` | `bars`, `mirror` (up and down from the middle), `braille` (fine dots), `line`, `wave` (oscilloscope) |
| `bars=auto` | `auto` | how many bars; `auto` fits as many as the width allows at `barwidth` |
| `barwidth=2` | `2` | in cells (in braille dots for braille and line) |
| `gap=1` | `1` | between bars, the same way |
| `stereo` / `nostereo` | on | left channel on the left, right on the right, bass in the middle. `mono` works too |
| `direction=up` | `up` | `down` hangs the bars from the top |
| `height=1` | `1` | how much of the screen the bars may use (0.05 to 1) |

### Color

| Option | Default | Meaning |
| --- | --- | --- |
| `color=...` | `vaporwave` | a name, `#rrggbb`, a top-to-bottom gradient `#top:#bottom`, `rainbow` or `cycle` |
| `colorby=height` | `height` | what a gradient follows: `height` (the screen), `bar` (bass to treble), `level` (each bar one color, by how loud it is) |
| `shade=0.3` | `0.3` | how much darker bars are at their foot, 0 (flat) to 1 |
| `peaks` / `nopeaks` | on | a mark at each bar's recent highest, which falls after a moment |
| `peakcolor=auto` | `auto` | `auto` is the bar's color, nearly white |
| `colormode=...` | detected | `truecolor`, `256`, or `term`: only your terminal's 16 colors, so the bars follow your theme (pywal, wallust, base16...) |
| `bg=none` | `none` | fill the background with `#rrggbb` instead of leaving it transparent |
| `huespeed=40` | `40` | degrees per second, for `rainbow` and `cycle` |

**Colors:** all of vrain's: green, cyan, blue, purple, magenta, pink, red, orange, yellow, white,
rainbow, cycle, and the gradients vaporwave, sunset, ocean, toxic, fire and ice. Gradients whose
ends are far apart in hue (vaporwave's pink and cyan) are mixed in OKLCH, so they pass through
violet instead of going grey in the middle. `vbars --list` shows them all.

### Sound

| Option | Default | Meaning |
| --- | --- | --- |
| `source=auto` | `auto` | `auto` (what's playing, through PipeWire, else PulseAudio), `pipewire`, `pulse`, `mic`, `fifo:<path>`, `stdin`. `pipewire:<node>` or `pulse:<source>` listen to one device |
| `rate=44100` | `44100` | the sample rate of a fifo or stdin (read as 16-bit stereo) |
| `sens=1` | `1` | turn the bars up or down |
| `autosens` / `noautosens` | on | keep the bars filling the screen however loud the music is |
| `scale=sqrt` | `sqrt` | how loudness becomes height: `linear` (punchy), `sqrt`, `log` (even, shows quiet detail) |
| `lowcut=50` `highcut=12000` | | the frequencies shown, in Hz |
| `tilt=1.5` | `1.5` | lift the treble by this many dB per octave (music is mostly bass) |

### Motion

| Option | Default | Meaning |
| --- | --- | --- |
| `attack=30` | `30` | how fast bars rise; 5 is smooth |
| `gravity=3` | `3` | how fast they fall, in screen heights per second² |
| `peakhold=0.5` | `0.5` | seconds a peak waits before it falls |
| `monstercat=0` | `0` | above 1, bars slope down from loud ones instead of standing alone (1.5 gentle, 3 steep) |
| `fps=60` | `60` | frames per second (5-240) |
| `status` / `nostatus` | on | show what a key changed, in the corner |

## vbarsrc

`~/.config/vbars/vbarsrc` holds `set` lines, run at startup. Lines starting with `"` or `#` are
comments. Three ways to get one with every option in it, each explained:

- `:w` inside vbars saves what's on screen (and overwrites the file, like vim).
- `vbars --write-config` writes one, but won't overwrite yours. Other options on the line go in too:
  `vbars -s mirror -c fire --write-config`.
- `vbars --print-config` only prints it.

```vim
" fine sunset dots that follow the bass more slowly
set style=braille color=sunset colorby=level
set attack=8 gravity=1.5 monstercat=1.5
set nostatus
```

Command-line options override vbarsrc.

## mpd

Add a fifo output to `mpd.conf`, then `vbars -i fifo:/tmp/mpd.fifo`:

```
audio_output {
    type   "fifo"
    name   "vbars"
    path   "/tmp/mpd.fifo"
    format "44100:16:2"
}
```
