<p align="center">
  <img src="app-icon.png" alt="PixelHub" width="112" height="112" />
</p>

<h1 align="center">PixelHub</h1>

<p align="center">
  <strong>The desktop companion for your Divoom devices.</strong><br/>
  Design the Times Gate screens, show live PC stats, switch to game screens while you play and control the device from your computer.<br/>
  Free and open source. Built with Tauri: Windows now, Linux next.
</p>

<p align="center">
  <a href="https://github.com/Pisyukaev/pixelhub/releases/latest"><img src="https://img.shields.io/github/v/release/Pisyukaev/pixelhub?style=flat-square&label=download" alt="Download" /></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square" alt="Windows 10 | 11" />
  <img src="https://img.shields.io/badge/Linux-planned-lightgrey?style=flat-square" alt="Linux: planned" />
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Pisyukaev/pixelhub?style=flat-square" alt="MIT license" /></a>
</p>

<p align="center">
  <a href="https://github.com/Pisyukaev/pixelhub/releases/latest"><strong>Download</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="README_RU.md">Русская версия</a>
</p>

<p align="center">
  <img src="docs/screenshots/screens-en.png" alt="PixelHub: editor for the five Times Gate screens" width="820" />
</p>

---

## Why

A Divoom device usually sits on the desk next to the computer, but it's set up from a phone. PixelHub moves that to the desktop and adds what the phone app can't do: your own screens with pictures and text, live values from your PC, game screens that turn on by themselves during a match, and a clock face with PC stats, which the official app removed. It runs in the tray and keeps the device up to date in the background.

## Features

### Screen editor (Times Gate)
- Set a picture or **animated GIF** on each of the five 128×128 screens: from a file (PNG, JPG, GIF, BMP, WEBP) or a link.
- Add text on top: fonts, size, alignment, drag it on the preview. Static and live texts work over both still pictures and animated GIFs.
- **Live values**: put `{cpu}`, `{gpu_temp}`, `{ram}`, power draw, clocks, VRAM, fan and liquid cooler pump speeds (`{fan_pump}`), network speed, time or date into a text, and the device redraws them every 2 seconds without flicker.
- **Profiles**: save several sets of screens (along with brightness, ambient light and PC Monitor state) and switch between them on the device page, from the tray menu or with global hotkeys.
- The preview shows exactly what the device will get. Screens are re-sent when the app starts.

### Game screens
- **Dota 2**: when a match starts, the screens switch to your animated hero portrait with live HP/MP bars, gold, items, KDA and score. When it ends, your own screens and dials come back.
- **Counter-Strike 2**: shows health, armor/helmet/defuse kit, active weapon & ammo with official icons, money/equipment, KDA/MVP, round score, and a bomb planted/defusing countdown alert.
- Choose what each screen shows: start from a preset and customize any screen (for example hero, gold, items, KDA or match in Dota 2; vitals, weapon, money, bomb or score in CS2). A screen set to "Don't change" keeps its dial or picture during the match.
- Uses Valve's official Game State Integration: PixelHub writes the config into the game folder with one click. No memory reading, nothing that touches the game.

<p align="center">
  <img src="docs/screenshots/dota2-en.png" alt="Dota 2 game screens: hero, gold, items, KDA, match" width="820" />
</p>

### Now playing (Times Gate)
- Shows the track currently playing on Windows (Spotify, browsers, VLC, Media Player, etc.) with album cover art, title, artist, and play/pause status.
- Automatically yields to active game screens and pauses/resumes PC Monitor when sharing a screen.

### Dial gallery & AstroToo
- **Dial gallery & widget settings**: browse the Divoom watchface gallery by category or search, apply dials to any device (or to a chosen Times Gate screen), and configure widget settings and playlists right from your PC.
- **AstroToo**: live screen snapshot, 480×480 visual watchface editor (layers, fonts, colors, background upload, **animated image elements** via GIF / animated WebP / DIVM, cloud share), screen power, brightness, 12/24-hour time, and brightness schedule & sleep settings.

### Tools
- Countdown timer with quick presets, Pomodoro timer (configurable work/break cycles and sound chime), stopwatch, and noise meter (dB).

### PC Monitor
- CPU, GPU and RAM load, CPU and GPU **temperatures**, disk usage.
- Sends metrics to the device every 2 seconds, also while the window is minimized to the tray.
- Switches the chosen screen to the PC Monitor clock face for you.
- Shows when the last send succeeded and, if the CPU temperature is missing, why.

<p align="center">
  <img src="docs/screenshots/pc-monitor-en.png" alt="PC Monitor page with CPU, GPU, RAM and disk stats" width="820" />
</p>

### On the device now
See what each screen shows right now: dials picked in the Divoom app (with previews from the Divoom cloud), whole-device themes, or what PixelHub sent.

### Device control
- Brightness, screen on/off, mirror mode, 12/24-hour time, °C/°F, reboot.
- **Brightness schedule & power saving**: set day and night brightness (or turn screens off at night) per device, and automatically turn screens off when the PC is locked, goes to sleep or turns its display off.
- **Ambient light** (Times Gate): turn the light on or off, set its brightness, pick one of 12 effects and a color.
- Online status of each device in the sidebar and on the home page. If the device doesn't accept a change, PixelHub tells you instead of failing silently.

### AI Assistant Status
- Displays live multi-agent coding assistant status across Times Gate, AstroToo, and Pixoo/Ditoo with 6 built-in animated pixel-art mascots (plus custom PNG/GIF sprites).
- One-click hook setup for Claude Code, Antigravity, Gemini CLI, Cursor, Codex CLI, and OpenCode, plus a universal local webhook (`127.0.0.1:47633`).
- Privacy-first: discards prompts, file paths, and command arguments; keeps only status, folder name, short tool/model labels, and metrics in memory.

### MCP Server (AI Assistants)
Let Claude Desktop, Claude Code, Cursor, LM Studio, or other MCP clients control your Divoom devices and read PC metrics locally — with no extra API keys or cloud LLMs. The server uses Streamable HTTP on `127.0.0.1:47636/mcp`, is **off by default**, and requires a random per-install access token (`Authorization: Bearer <token>`, `X-Api-Key: <token>`, or `?token=<token>`).

**Setup**
1. Open **Settings → MCP Server (AI Assistants)** and turn it on.
2. Copy the universal connection prompt from Settings and paste it into your AI agent:

```text
Connect the local PixelHub MCP server (Streamable HTTP):
- Name: pixelhub
- URL: http://127.0.0.1:47636/mcp
- Auth header: Authorization: Bearer <TOKEN> (also accepts X-Api-Key: <TOKEN> or ?token=<TOKEN>)
- If the client supports only stdio MCP, use the bridge:
  npx -y mcp-remote http://127.0.0.1:47636/mcp --header "Authorization: Bearer <TOKEN>"

After connecting, verify it works by calling list_devices.
```

Tools include `list_devices`, `get_device_screens`, `get_system_metrics`, `set_brightness`, `set_screen_power`, `set_ambient_light`, `send_screen_text`, `send_screen_image`, `select_dial`, and `set_pc_monitor`. They work across all Divoom devices through one unified pipeline (Times Gate 5×128×128, AstroToo 480×480 with native `astrotoo_items`, Pixoo 64/32/16/Max/Mini, Ditoo*, etc.), support vector `shapes`, local/inline backgrounds, return PNG preview images so the agent can refine layouts, and support `save: true` to persist screens across restarts. Live placeholders (Times Gate) and PC Monitor only update while PixelHub is running.

### Local HTTP API
- Optional, token-protected local HTTP API (`127.0.0.1:47635`, **off by default**; opt-in LAN access) for scripts, Home Assistant, OBS, and CI integrations.
- Control brightness and screen power, send static or animated images and text to screens, and switch profiles.

### App
- Finds your devices automatically through the Divoom cloud, or add one by its IP address. Devices are remembered, so they are listed and get their screens even when the Divoom cloud is down.
- Follows a device to a new IP address (DHCP) and sends its settings and screens there.
- **Backup & restore**: export all settings, profiles and stored screen pictures to a file and restore them on another PC or after a reinstall.
- Tray mode, launch at startup, dark and light themes.
- English and Russian.
- Built-in updates.

<p align="center">
  <img src="docs/screenshots/home-en.png" alt="Home page with the found devices" width="820" />
</p>

## Supported devices

| Device | Status |
|---|---|
| **Times Gate** | Fully supported and tested |
| **AstroToo** | Supported: live preview, dial gallery & widget settings, 480×480 watchface editor, power, brightness, time format and schedule |
| Pixoo, Ditoo and other Wi-Fi Divoom devices | Found and listed; dial gallery & basic control. Screen editor, game screens and Now playing are Times Gate only |

Own a Pixoo or another Divoom device? [Open an issue](https://github.com/Pisyukaev/pixelhub/issues) and tell me what works. That's the fastest way to get it supported.

## Installation

### Platforms

| Platform | Status |
|---|---|
| **Windows 10 / 11** | Installer in every release |
| **Linux** | Planned. PixelHub is built on Tauri to be cross-platform, but there are no Linux releases yet and some sensors (temperatures) are Windows-only for now. You can [build it from source](#building-from-source) |

### Windows

1. Download the `.exe` installer from the [latest release](https://github.com/Pisyukaev/pixelhub/releases/latest).
2. Run it. Windows may show a SmartScreen warning because the installer isn't code-signed yet: click **More info → Run anyway**.
3. Open PixelHub. Your devices show up on the home page.

**Requirements**
- The device and the PC are on the same network.
- The device is linked to your account in the Divoom app. Devices are found through the Divoom cloud, the same way the Divoom app finds them. If yours isn't found, add it with **Add by IP**.

**What the Windows installer sets up.** It asks for administrator rights because it also installs:
- **Hardware Monitor service** (`HardwareMonitorCli`): a small background Windows service, based on [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), that reads temperatures and GPU data. Reading sensors needs elevated rights, so it runs as a service and not inside the app.
- **[PawnIO](https://github.com/namazso/PawnIO.Setup) driver**, which LibreHardwareMonitor needs to read the CPU temperature. If PawnIO is already installed (FanControl and other tools use it too), it is left as it is.
- **Windows Firewall rule** for PixelHub: the device downloads live values and game screens from the app over your local network.

Uninstalling removes the service and the firewall rule. PawnIO can be shared with other apps, so the uninstaller offers to remove it only if PixelHub's installer was the one that installed it, and keeps it unless you answer Yes (a silent uninstall keeps it). You can always remove it under Windows → Apps.

**Updating from 0.1.x.** Before 1.0 the app was called Divoom Monitor. The update installs PixelHub into `C:\Program Files\PixelHub`, removes the old app and keeps your settings and screens.

## FAQ

**The device isn't found.**
Check that it's on the same Wi-Fi network as the PC and linked to your Divoom account. If it was just powered on, wait a minute and search again. You can also add it by IP address (look it up in your router's list of devices).

**The device shows as offline.**
PixelHub checks each device every few seconds. When the device answers again, for example after it was unplugged, PixelHub turns PC Monitor back on and re-sends your screens.

**Settings show as unknown, or the app asks for a "local token".**
Newer Times Gate firmware only returns settings with a local token. Find it in the Divoom app under the device's settings (Wi-Fi devices → device settings → Local token) and paste it on the **Control** tab. Changes are applied even without it; you just won't see the current values.

**No temperatures.**
The PC Monitor page says why. Check that the `HardwareMonitorCli` service is running (Windows → Services) and that PawnIO is installed (Windows → Apps). Reinstalling PixelHub sets up both.

**Live values or game screens are stuck on "loading…".**
The device downloads them from your PC, so PixelHub must be running and allowed through the firewall. On a public network profile, check that the PixelHub firewall rule is enabled.

**Is it safe for Dota 2 and CS2?**
Yes. Game State Integration is a Valve feature made for tools like this: the game sends its state to the app itself. PixelHub doesn't read game memory or change game files besides that one config.

**Does it send my data anywhere?**
No telemetry. The app talks to your devices on the local network and to the Divoom cloud to find devices and dial previews. For game screens it downloads hero and item images from Steam's CDN. It checks GitHub for updates.

## Building from source

You need [Node.js](https://nodejs.org/) (LTS), [pnpm](https://pnpm.io/), [Rust](https://www.rust-lang.org/tools/install) and, for the temperature service on Windows, the [.NET 8 SDK](https://dotnet.microsoft.com/download/dotnet/8.0). On Linux, also install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/#linux) and use `pnpm start:linux` instead of `pnpm start`.

```bash
git clone https://github.com/Pisyukaev/pixelhub.git
cd pixelhub
pnpm install
pnpm build:sidecar   # temperature service (Windows)
pnpm sidecar:install # optional, asks for admin: PawnIO and the service, for CPU temperature in dev
pnpm start           # run in development mode
pnpm tauri build     # build the installer
```

For UI work, `pnpm dev` serves the frontend at http://localhost:1420 with mocked devices, so no hardware or Rust is needed.

Copy `.env.example` to `.env` to point development builds at the sidecar (`LHM_SIDECAR_PATH`, default `sidecar/HardwareMonitorCli.exe`).

**Stack:** Tauri 2 and Rust (device protocol, image processing), Vue 3, TypeScript and Element Plus (UI), a .NET sidecar on LibreHardwareMonitor (sensors).

## Contributing

Bug reports, device reports and ideas are welcome in [Issues](https://github.com/Pisyukaev/pixelhub/issues). If PixelHub is useful to you, a ⭐ helps other Divoom owners find it.

## Credits

- [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor): sensor readings.
- [servoom](https://github.com/fabkury/servoom): how Divoom's dial preview format works.
- [Divoom API docs](http://doc.divoom-gz.com/web/#/12).

PixelHub is an independent project and isn't affiliated with or endorsed by Divoom. Dota 2 and Counter-Strike 2 are trademarks of Valve Corporation.

## License

[MIT](LICENSE)
