# Architecture

| Module | Responsibility |
| --- | --- |
| gui | Native egui window, calendar/search/selection, player, background workers and cancellation |
| model / settings | Market/session/options types, defaulted preferences, atomic settings and native runtime lock |
| data / decode | Read-only NRD/NCD and SQLite readers, integrity and source identity |
| rollover | One activity-selected exact recorded contract per date |
| replay / pnl | Chronological partial candles, frame/event timing, separate FIFO account books and combined states |
| labels | Precomputed nearby offsets checked against candle and marker geometry through label lifetime |
| render / gpu | SVG chart scene, CPU resvg or portable hardware Vello/wgpu rendering and frame readback |
| resources | Resource presets, Windows CPU rate-control job, paced GPU submissions |
| export | Bounded animated WebP, full decode and selected event-pixel verification, atomic output and audit |
| processor | Portable tick/minute CSV and manifests, atomic dataset publication |

Renderer selection does not change trade accounting. GPU results are read back for CPU WebP encoding. Successful output publication follows integrity checks; source recordings and execution databases are never changed.

Development test modules and the retained update experiment are behind `cfg(test)` and are not compiled into the shipping executable. No order placement, login, telemetry or network service is required by the exporter. The product website is separate static presentation code and uses illustrative data.
