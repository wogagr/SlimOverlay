# Slim Overlay 2

A standalone, portable Windows hardware overlay & system utility written in Rust with zero external dependencies.

Displays a single slim, fixed-width line at the top-right of your selected monitor(s)—sized to fit within the Windows title bar height and offset to the left of the Minimize, Maximize, and Close buttons:

```text
CPU  23%  54°C  65W | RAM 16.4/64G [████  ] | GPU  42%  61°C 148W | VRAM  6.2/32G [██    ] | NET ↓12.4M ↑ 420K | DSK  16.7M/s | PWR  213W
```

## Features

- **Single portable `.exe`**: Copy `target\release\SlimOverlay.exe` anywhere and run it—no installer and no runtime required.
- **Title-bar slim & non-intrusive**:
  - Fixed-width layout that never resizes when values change.
  - Per-Monitor V2 DPI aware, capped to fit inside the Windows title bar (~24px logical at 100% scale) with **UI Scaling (100%–200%)**.
  - Positioned at the top-right with preset margins (`152px` default, `184px`, `12px`) or a **Custom Pixel Offset** dialog.
  - Click-through, always-on-top, hidden from Alt+Tab/taskbar, and **auto-hides on mouse hover**.
  - Optional **Show PC Name** toggle to display the computer name as the first item in the top bar.
- **Live Power Draw (W)**: Optional CPU package power (PawnIO RAPL), per-GPU power (NVML), and combined system total (`Off`, `Total Power Only`, or `CPU + GPU + Total`).
- **Multi-GPU & 0–100% RAM/VRAM bars**: Color-coded usage bars and support for monitoring **All GPUs** or any individual GPU.
- **Live Usage Graph**: Optional combined or **Separate Mini Graphs** over the last 120 samples for CPU, RAM, GPU, VRAM, Network In/Out, and Disk Read/Write, with an independent **Always on Top** toggle.
- **System Info Card**: Optional compact card below the overlay showing Clock/Date, Uptime, Local IP, TCP connections, Tasks/Threads/Handles, Commit charge, and `C:` free space.
- **Clickable Drives Bar**: Optional mounted-drives bar with color-coded pie charts—click any drive to open it in File Explorer.
- **Network & Disk throughput**: Live download/upload datarate and combined disk read/write throughput.
- **Multi-monitor support**: Show on Primary only, All monitors, or any custom combination of monitors.
- **Always Show All Taskbar Icons**: Promotes Windows 11/10 notification area icons out of the overflow chevron automatically.
- **One-Click Native RGB Lighting**: Set all system RGB (Gigabyte IT5711 motherboard via USB HID / LampArray, ASUS GPU via NVAPI I2C, and Kingston FURY DDR5 RAM via embedded PawnIO PIIX4 SMBus) to **Off**, **Red**, **Green**, or **Blue** with **20% / 50% / 100% brightness** directly from the tray menu—no external RGB software required.
- **Start with Windows**: Automatically uses an elevated ONLOGON scheduled task when enabled as Administrator (for UAC-free PawnIO CPU temp) or `HKCU\...\Run` otherwise.
- **Portable settings**: Saved to `SlimOverlay.ini` next to the `.exe`.

## Building

```powershell
cargo build --release
```

The portable executable is output to `target\release\SlimOverlay.exe`.
