# Validation for 1.2.0

The development suite contains 28 checks covering binary decoding/refusals, FIFO account isolation and combined totals, scaling/reversals/carry/fees, quantity-aware points, account classification persistence, DST, no future candles, event timing and playback holds, expanding ranges, label clearance, marker outlines, rollover selection, CSV precision/OHLCV/hashes/cancellation, output preservation, full WebP roundtrip, locking and settings compatibility.

Real recorded-session checks exercised native NRD/NCD equivalence, read-only execution reconciliation, full CSV tick/minute aggregation, complete animation decode, and exact event-frame pixels. Private recordings, account details, receipts and machine diagnostics are intentionally not included in this repository. Source tests use synthetic examples.

A 70-second 1280x720 export was measured at roughly 47 seconds with Maximum settings and 59 seconds with Balanced settings on one RX6800/Vulkan PC. A short 960x540 sample took about nine seconds. These are examples, not guarantees for other data/hardware; CPU encoding, driver behavior, resolution and fitting retries affect elapsed time.

Known acceptance limits: other GPU vendors/drivers, device loss, some final native GUI interaction and non-100% DPI were not comprehensively tested. GPU fallback is explicitly reported and GPU-required mode can refuse unavailable hardware. This app cannot place orders.
