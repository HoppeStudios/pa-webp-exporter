# PA WebP Exporter

Turn recorded NinjaTrader sessions into animated WebP, with entries, exits and rolling account P&L.

**[Website](https://hoppestudios.github.io/pa-webp-exporter/)** · **[Download Windows EXE](https://github.com/HoppeStudios/pa-webp-exporter/releases/download/v1.2.0/PA-WebP-Exporter-windows-x64.exe)** · **[Releases](https://github.com/HoppeStudios/pa-webp-exporter/releases)** · **[Donate on Ko-fi](https://ko-fi.com/hoppestudios)**

Native Rust · Windows x64 · Version 1.2.0 · Standalone EXE

## Use

1. Download the EXE from Releases and run it. No Python or browser runtime is needed.
2. Select your NinjaTrader user-data folder. The app detects the Windows Documents folder by default.
3. Search the downloaded-instrument dropdown, choose one or more symbols, and click a recorded calendar date. The app selects an exact recorded contract automatically.
4. Choose price only, all accounts or specific accounts. Set an unknown account's SIM/LIVE type manually if needed.
5. Set the cash hours, playback length, resolution and visible layers. Click **Export WebP** to save directly to the output folder. Each selected instrument gets its own file.

**Preview layout** prepares an in-app player with Play/Pause, Restart and a scrubber. Export does not require Preview first. Existing files are preserved through numbered filenames.

## Replay and accounts

- Recorded Last ticks are revealed chronologically; candles and the expanding chart do not show future prices.
- Entries and exits appear at their actual times. Nearby fill labels avoid candles and markers; markers have a one-pixel white outline.
- Up to eight independent account books, account names/colors/tags, optional combined P&L, and money/points/both units.
- Points account for position size and recorded fees. Accounts never close one another's positions.
- Built-in NT8 Sim/Playback names can be classified as SIM. Other accounts stay unclassified until the user chooses a type; real-money status is never guessed from a live-looking name.
- Duration: 5–600 seconds. Width: 960, 1120, 1280 or 1600 pixels. Successful WebP outputs stay below 10 MB; motion sampling and resolution can be reduced to fit. Complex sessions may require a shorter export.

## Rendering and resource settings

The chart can render on compatible hardware through DirectX 12 or Vulkan. GPU detection tries available hardware without vendor-specific names. **Auto** reports a CPU fallback when hardware initialization fails; **GPU required** reports an error instead.

Quiet (25/25), Balanced (60/60), Maximum (100/100), and Custom provide separate CPU/GPU settings:

- CPU: Windows process-rate cap during export. 0% blocks new previews and exports; 100% runs without a cap.
- GPU: paced render/readback submission duty budget. 0% disables GPU work. It is not a device-wide utilization cap.
- WebP encoding still runs on the CPU. Other applications are never limited.

GPU exports have been exercised on an AMD RX 6800/Vulkan system; all other driver/adapter combinations have not been validated. Some final native GUI interaction and DPI scenarios remain unverified. See [validation](docs/public/validation.md).

## Data processor

Convert NT8 recordings into UTF-8 `ticks.csv` and one-minute `bars-1m.csv`, with UTC timestamps, integer microseconds, OHLCV, trade count, source/output hashes and a completion manifest. Process the selected date or every recorded date for selected instruments. Full recorded source day is the default; optional cash-only processing uses the selected local cash hours.

The app reads NRD Market Replay, historical Tick Last NCD, and the native executions database without modifying them. Historical timestamp interpretation uses the selected source timezone. Contract selection uses recorded activity; it does not splice or back-adjust contracts. Missing data is reported rather than invented.

## Command line

```powershell
& '.\PA-WebP-Exporter-windows-x64.exe' --build-info --result-file version.json
& '.\PA-WebP-Exporter-windows-x64.exe' export --instrument MNQ --date 2026-09-21 --account all --pnl-units both --renderer auto --cpu-limit 60 --gpu-limit 60 --output replay.webp
& '.\PA-WebP-Exporter-windows-x64.exe' process --instrument MNQ --date 2026-09-21 --cash-only --output processed
& '.\PA-WebP-Exporter-windows-x64.exe' licenses --output licenses.txt
```

Close the GUI before a CLI export using the same settings root. Use `--settings-root` for a separate, isolated configuration. Preferences live under `%LOCALAPPDATA%/PAWebPExporter`; the EXE can be moved without carrying private data beside it.

## Source and build

The current application is in `rust/`. Cargo.lock pins dependencies; fonts, timezones, icon, SQLite, renderers, WebP codec and dependency notices are embedded. The executable contains no development test harness or synthetic fixtures; modules under `cfg(test)` are excluded from release builds.

[Build instructions](docs/public/build.md) · [Architecture](docs/public/architecture.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

The product website is static HTML/CSS/JavaScript in `website/dist`, deployed by the GitHub Pages workflow. Its chart uses clearly labelled illustrative data and contains no personal trades. No persistent local web server or startup job is required.

## Credits and licensing

By HoppeStudios. This is an independent companion, not affiliated with NinjaTrader, LLC. Decoder provenance and third-party permissions are retained in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and the embedded dependency notices. Font licenses are included with the assets. First-party source is published without an open-source license grant at this time.

Support is optional: **[ko-fi.com/hoppestudios](https://ko-fi.com/hoppestudios)**.
