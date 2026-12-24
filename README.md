<div align="center">

<h1>MacDimScreen</h1>

<p><strong>A free, open-source f.lux alternative for Mac.</strong><br/>
Warms and dims your screen after sunset, including on M5 Macs, where f.lux no longer works.</p>

<a href="https://github.com/estevecastells/macdimscreen/releases/latest/download/MacDimScreen-macos-arm64.zip"><img src="https://img.shields.io/badge/Download_for_Mac-Apple_Silicon-0A84FF?style=for-the-badge&logo=apple&logoColor=white" alt="Download MacDimScreen for Mac (Apple Silicon)" height="44"/></a>

<p>
<a href="https://github.com/estevecastells/macdimscreen/releases/latest"><img src="https://img.shields.io/github/v/release/estevecastells/macdimscreen?label=latest&style=flat-square" alt="Latest release"/></a>
<img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat-square&logo=apple" alt="macOS 14 or later"/>
<a href="https://github.com/estevecastells/macdimscreen/actions/workflows/ci.yml"><img src="https://github.com/estevecastells/macdimscreen/actions/workflows/ci.yml/badge.svg" alt="CI"/></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="MIT license"/></a>
</p>

**Or install in one line** (no password, checksums verified):

</div>

```sh
curl -fsSL https://raw.githubusercontent.com/estevecastells/macdimscreen/main/scripts/get.sh | bash
```

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/panel-dark.png">
    <img src="docs/images/panel-light.png" width="320" alt="MacDimScreen menu bar panel at night: 3400K, morning transition at 8:20, extra warmth 40%, dimmed 15%, with Schedule, Pause and Off buttons and sliders for night colour, dimming and tint strength">
  </picture>
</p>

## Why not f.lux?

f.lux changes the screen colour through the display's gamma tables. On M5 Pro, M5 Max and MacBook Neo Macs running macOS 26, the display ignores those changes ([Apple bug FB22273730](https://developer.apple.com/forums/thread/819331)). f.lux keeps running, but your screen stays blue.

MacDimScreen gets the same result through parts of macOS that still work: Night Shift's colour engine, the Accessibility colour tint and a dimming overlay. It works on every Mac with Night Shift, not just the affected ones.

| | Night Shift | f.lux | MacDimScreen |
|---|---|---|---|
| Works on M5 Pro / Max (macOS 26) | ✅ | ❌ | ✅ |
| Warmer than 2700K | ❌ | ✅ | ✅ with Extra warmth |
| Open source | ❌ | ❌ | ✅ MIT |

## Features

- **Follows the sun.** Warms up gradually from sunset, and is back to normal colours by your wake time (or sunrise).
- **Switching from f.lux is painless.** On first run it imports your f.lux location, night colour and wake time.
- **Extra warmth** for an f.lux-style orange beyond Night Shift's limit.
- **Night dimming** for late nights, even below the lowest brightness.
- **Pause for an hour** or turn it off from the menu bar. Sliders preview live, even during the day.
- **Every app is tinted the same**, on built-in and external displays.
- **Updates itself.** New releases are checked, signature-verified and installed automatically (you can turn this off).
- **Leaves no trace.** Quitting or uninstalling restores your Night Shift and colour filter settings.

## Install

1. Run the one-line installer above, **or** download the app, move it to Applications, open it and click **Install Background Service**.
2. Quit f.lux (the installer does this for you).

The app isn't notarized yet. If you downloaded it in a browser, the first time you open it go to **System Settings → Privacy & Security** and click **Open Anyway**.

**Uninstall:** run `~/Library/Application\ Support/MacDimScreen/uninstall.sh` (add `--purge` to also delete settings), then delete the app.

### Homebrew

Installs `MacDimScreen.app` (for the companion `dimd` daemon, run the one-line installer above):

```sh
brew tap estevecastells/tap
brew install --cask --no-quarantine estevecastells/tap/macdimscreen
```

## Command line

```sh
dimctl status                     # what the screen is doing now
dimctl plan                       # today's schedule, hour by hour
dimctl pause 30                   # back to normal for 30 minutes
dimctl off / dimctl auto          # turn off, or back on the schedule
dimctl set --night 3000 --tint 40 --dim 20 --wake 07:30
```

Settings live in `~/Library/Application Support/MacDimScreen/config.toml`, and the log in `~/Library/Logs/MacDimScreen/dimd.log`.

<details>
<summary><b>How it works</b></summary>

```
 menu bar app (Swift) ──JSON over Unix socket──▶ dimd (Rust, runs as you, launchd agent)
   └ dimming overlay                                ├─▶ Night Shift: colour temperature
 dimctl (CLI) ──────────────────────────────────────┘└─▶ Color Filters: extra warmth
```

Every 15 seconds `dimd` works out the sun's position for your location and where you are between day and night, then sets Night Shift to the matching colour temperature. Transitions are eased and interpolated in mireds (1e6 / K), so they look even, and Night Shift fades each small step itself. If something else changes Night Shift, the daemon sets it back on the next tick.

- **Colour temperature:** Night Shift (CoreBrightness), set to an exact kelvin value in manual mode. It works in the display pipeline, so every app is tinted evenly.
- **Extra warmth:** the Accessibility Color Tint filter, in amber. macOS won't set it below 25 %, so it switches on in one small step instead of fading in.
- **Dimming:** a click-through black overlay drawn by the menu bar app. Black at opacity *a* multiplies brightness by (1 − *a*), so it's exact in every app.

Custom ColorSync profiles were tried and rejected: apps that colour-manage themselves, such as Chrome and Electron apps, cancel or double the shift.

</details>

## Limitations

- Night Shift's own colour range ends at 2700K. Extra warmth goes beyond that.
- The dimming overlay needs the menu bar app running. The colour works without it.
- Night Shift and the colour filter are controlled through private macOS APIs, so a future macOS update could break them. Errors are shown in the panel and in `dimctl status`.

## Development

```sh
make ci         # fmt, clippy, Rust tests, Swift checks, shellcheck, app bundle
make install    # build and install the background service from source
make run-app    # build and open the menu bar app
```

The schedule logic (`crates/dim-core`) has no OS calls and is fully unit-tested. The daemon (`crates/dimd`) is tested against fakes of Night Shift and the colour filter. See [CONTRIBUTING.md](CONTRIBUTING.md).

## More open-source macOS apps

- **[MacBrightness](https://github.com/estevecastells/macbrightness)** — External monitor brightness over DDC/CI from the menu bar and brightness keys (BetterDisplay alternative)
- **[MenuNest](https://github.com/estevecastells/menunest)** — Group macOS menu bar icons in a dropdown bar below the notch (Bartender / Ice alternative)
- **[MacFanOptimizer](https://github.com/estevecastells/macfanoptimizer)** — Automatic, temperature-driven fan control for Apple Silicon MacBooks (Macs Fan Control alternative)
- **[WebcamBright](https://github.com/estevecastells/webcam-bright)** — Auto exposure for your face instead of the window behind you on USB webcams
- **[MacDetour](https://github.com/estevecastells/macdetour)** — Menu bar switch that routes only blocked IPs through your own SSH tunnel
- **[Vroom](https://github.com/estevecastells/vroom)** — Record screen, camera and mic to your own Cloudflare R2 with instant share links (Loom alternative)

Install any of these via Homebrew: `brew tap estevecastells/tap` ([homebrew-tap](https://github.com/estevecastells/homebrew-tap)).

## License

[MIT](LICENSE). Not affiliated with f.lux or Apple.
