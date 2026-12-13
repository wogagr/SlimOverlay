# Slim Overlay 2

A standalone, portable Windows hardware overlay & system utility written in Rust with zero external dependencies.

Displays a single slim, fixed-width line at the top-right of your selected monitor(s)—sized to fit within the Windows title bar height and offset to the left of the Minimize, Maximize, and Close buttons:

```text
CPU  23%  54°C | RAM 16.4/64G [████  ] | GPU  42%  61°C | VRAM  6.2/32G [██    ] | NET ↓12.4M ↑ 420K | DSK  16.7M/s
```

## Features

- **Single portable `.exe`**: Copy `target\release\slim-overlay-2.exe` anywhere and run it—no installer and no runtime required.
- **Title-bar slim & non-intrusive**:
  - Fixed-width layout that never resizes when values change.
  - Per-Monitor V2 DPI aware, capped to fit inside the Windows title bar (~24px logical).
  - Positioned at the top-right with a default `152px` logical right margin to clear Minimize / Maximize / Close buttons.
  - Click-through, always-on-top, hidden from Alt+Tab/taskbar, and **auto-hides on mouse hover**.
- **0–100% RAM & VRAM bars**: Color-coded usage bars toggleable from the tray menu.
- **Live Usage Graph**: Optional multi-line history graph (CPU, RAM, GPU, and VRAM over the last 120 samples) rendered directly below the overlay bar, with an independent **Graph Always on Top** toggle (either always visible above windows or pinned behind apps on the desktop).
- **Network & Disk throughput**: Live download/upload datarate and combined disk read/write throughput.
- **Multi-monitor support**: Show on Primary only, All monitors, or any custom combination of monitors.
- **Always Show All Taskbar Icons**: Promotes Windows 11/10 notification area icons out of the overflow chevron automatically.
- **One-Click Native RGB Lighting**: Set all system RGB (Gigabyte IT5711 motherboard via USB HID / LampArray, ASUS GPU via NVAPI I2C, and Kingston FURY DDR5 RAM via embedded PawnIO PIIX4 SMBus) to **Off**, **Red**, **Green**, or **Blue** with **20% / 50% / 100% brightness** directly from the tray menu—no external RGB software required.
- **Start with Windows**: Automatically uses an elevated ONLOGON scheduled task when enabled as Administrator (for UAC-free PawnIO CPU temp) or `HKCU\...\Run` otherwise.
- **Portable settings**: Saved to `slim-overlay-2.ini` next to the `.exe`.

## Building

```powershell
cargo build --release
```

The portable executable is output to `target\release\slim-overlay-2.exe`.
