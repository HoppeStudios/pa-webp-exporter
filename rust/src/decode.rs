//! Read-only NT8 binary formats; MIT provenance retained in THIRD-PARTY-NOTICES.
use crate::model::{Tick, EPOCH};
use anyhow::{bail, ensure, Context, Result};
use chrono::TimeZone;
use chrono_tz::Tz;
fn be(buf: &[u8], pos: &mut usize, size: usize) -> Result<i64> {
    let bytes = buf
        .get(*pos..pos.checked_add(size).context("Record overflow")?)
        .context("Truncated record")?;
    *pos += size;
    let mut value = 0_u64;
    for byte in bytes {
        value = (value << 8) | u64::from(*byte)
    }
    Ok(i64::try_from(value).context("Record integer overflow")?)
}
fn i64le(buf: &[u8], offset: usize) -> i64 {
    i64::from_le_bytes(buf[offset..offset + 8].try_into().unwrap())
}
fn i32le(buf: &[u8], offset: usize) -> i64 {
    i32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap()) as i64
}
fn f64le(buf: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(buf[offset..offset + 8].try_into().unwrap())
}
pub fn nrd(raw: &[u8]) -> Result<Vec<Tick>> {
    ensure!(raw.len() >= 3520, "Replay file is shorter than its header");
    let mut count = [0_i64; 12];
    let mut first = [0_i64; 12];
    let mut t0 = [0_i64; 12];
    let mut sums_expected = [0_i64; 12];
    let mut tick = 0.;
    for slot in 0..44 {
        let o = slot * 80;
        let n = i32le(raw, o + 8);
        ensure!(n >= 0, "Negative event count");
        if slot >= 12 {
            ensure!(n == 0, "Unsupported replay header slot");
            continue;
        };
        count[slot] = n;
        t0[slot] = i64le(raw, o + 56);
        sums_expected[slot] = i64le(raw, o + 72);
        if n > 0 {
            let size = f64le(raw, o + 44);
            ensure!(size.is_finite() && size > 0., "Invalid tick size");
            if tick == 0. {
                tick = size
            } else {
                ensure!((tick - size).abs() < 1e-10, "Inconsistent tick sizes")
            }
        }
    }
    ensure!(count[2] > 0, "No Last trades in the replay");
    ensure!(
        (count.iter().sum::<i64>() as usize) < raw.len() / 3 + 44,
        "Replay count exceeds file size"
    );
    for slot in 0..12 {
        first[slot] = (f64le(raw, slot * 80 + 28) / tick).round() as i64;
    }
    let mut stamp = (0..12)
        .filter(|s| count[*s] > 0)
        .map(|s| t0[s])
        .min()
        .unwrap();
    let mut current = first;
    let mut seen = [0_i64; 12];
    let mut sums = [0_i64; 12];
    let mut lows = [i64::MAX; 10];
    let mut highs = [i64::MIN; 10];
    let mut out = Vec::with_capacity(count[2] as usize);
    let mut pos = 3520;
    while pos < raw.len() {
        let head = raw.get(pos..pos + 3).context("Truncated replay event")?;
        let m1 = head[0];
        let m2 = head[1];
        let info = head[2];
        pos += 3;
        let tc = m1 & 3;
        if m1 & 4 != 0 {
            let size = match tc {
                0 => 8,
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let delta = be(raw, &mut pos, size)?;
            let delta = if tc == 0 {
                delta
            } else {
                delta
                    .checked_mul(10_000_000)
                    .context("Timestamp overflow")?
            };
            stamp = stamp.checked_add(delta).context("Timestamp overflow")?;
        } else if tc != 0 {
            let size = match tc {
                1 => 1,
                2 => 2,
                _ => 4,
            };
            stamp = stamp
                .checked_add(be(raw, &mut pos, size)?)
                .context("Timestamp overflow")?;
        }
        let bits = m1 & 0x18;
        let l1 = info & 0xc0 == 0xc0;
        let slot: usize;
        let mut value;
        if l1 {
            let mut s = (m2 >> 5) as usize;
            let mut nibble = m2 & 31;
            if nibble == 31 {
                s += 8;
                nibble = 0
            };
            ensure!(s <= 9, "Unknown replay market data type");
            slot = s;
            value = current[slot];
            let delta = if nibble > 0 {
                if nibble <= 14 {
                    nibble as i64 - 15
                } else {
                    nibble as i64 - 14
                }
            } else {
                match bits {
                    8 => -15,
                    16 => be(raw, &mut pos, 1)? - 0x80,
                    24 => be(raw, &mut pos, 4)? - 0x80000000,
                    _ => 0,
                }
            };
            value = value.checked_add(delta).context("Price overflow")?;
        } else {
            slot = if m2 & 0x80 != 0 { 11 } else { 10 };
            value = current[slot];
            if bits != 0 {
                let (size, bias) = match bits {
                    8 => (1, 0x80),
                    16 => (2, 0x8000),
                    _ => (4, 0x80000000),
                };
                value = value
                    .checked_add(be(raw, &mut pos, size)? - bias)
                    .context("Price overflow")?
            }
        }
        current[slot] = value;
        let vc = (m1 >> 5) as usize;
        ensure!(vc < 7, "Unknown replay volume encoding");
        let size = [0, 1, 1, 1, 1, 2, 4][vc];
        let volume = be(raw, &mut pos, size)? * [1, 1, 100, 500, 1000, 1, 1][vc];
        seen[slot] += 1;
        sums[slot] = sums[slot].checked_add(volume).context("Volume overflow")?;
        if l1 {
            lows[slot] = lows[slot].min(value);
            highs[slot] = highs[slot].max(value);
            if slot == 2 {
                ensure!(out.len() < count[2] as usize, "Last count exceeds header");
                out.push(Tick {
                    t: (stamp - EPOCH).div_euclid(10),
                    p: value as f64 * tick,
                    v: volume,
                })
            }
        }
    }
    ensure!(
        seen == count && sums == sums_expected,
        "Replay counts or volumes differ from header"
    );
    for s in 0..10 {
        if seen[s] > 0 {
            ensure!(
                lows[s] as f64 * tick >= f64le(raw, s * 80 + 20) - 1e-6
                    && highs[s] as f64 * tick <= f64le(raw, s * 80 + 12) + 1e-6,
                "Price outside replay header bounds"
            )
        }
    }
    ensure!(
        out.windows(2).all(|p| p[0].t <= p[1].t),
        "Replay timestamps are out of order"
    );
    Ok(out)
}
pub fn ncd(raw: &[u8], tz: Tz) -> Result<Vec<Tick>> {
    ensure!(raw.len() >= 28 && i32le(raw, 0) == 1, "Invalid NCD header");
    let tick = f64le(raw, 4);
    let mut price = (f64le(raw, 12) / tick).round() as i64;
    let mut time = i64le(raw, 20);
    ensure!(tick.is_finite() && tick > 0., "Invalid NCD tick size");
    let mut out = Vec::new();
    let mut pos = 28;
    while pos < raw.len() {
        let h = raw.get(pos..pos + 2).context("Truncated NCD tick")?;
        let b1 = h[0];
        let b2 = h[1];
        pos += 2;
        let delta = match b1 & 7 {
            0 => 0,
            1 => be(raw, &mut pos, 1)?,
            2 => be(raw, &mut pos, 2)?,
            3 => be(raw, &mut pos, 4)?,
            4 => be(raw, &mut pos, 8)?,
            5 => be(raw, &mut pos, 1)? * 10_000_000,
            6 => be(raw, &mut pos, 2)? * 10_000_000,
            _ => bail!("Unsupported NCD timestamp"),
        };
        time = time.checked_add(delta).context("NCD timestamp overflow")?;
        price += match b1 >> 6 {
            0 => 0,
            1 => (b2 & 31) as i64 - 16,
            2 => be(raw, &mut pos, 1)? - 0x80,
            _ => be(raw, &mut pos, 4)? - 0x80000000,
        };
        let spread = (b1 >> 3) & 7;
        if spread >= 6 {
            be(raw, &mut pos, (spread - 5) as usize)?;
        }
        let volume = match b2 >> 5 {
            1 => be(raw, &mut pos, 1)?,
            2 => be(raw, &mut pos, 1)? * 100,
            5 => be(raw, &mut pos, 2)?,
            _ => bail!("Unverified NCD volume encoding"),
        };
        let naive = chrono::DateTime::from_timestamp_micros((time - EPOCH).div_euclid(10))
            .context("Invalid NCD timestamp")?
            .naive_utc();
        let utc = if let Some(date) = tz.from_local_datetime(&naive).latest() {
            date.timestamp_micros()
        } else {
            tz.from_local_datetime(&(naive + chrono::Duration::hours(1)))
                .single()
                .context("Unsupported historical timezone transition")?
                .timestamp_micros()
                - 3_600_000_000
        };
        out.push(Tick {
            t: utc,
            p: price as f64 * tick,
            v: volume,
        });
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_refused() {
        assert!(nrd(&[0; 100]).is_err());
        assert!(ncd(&[0; 10], chrono_tz::UTC).is_err());
    }
    #[test]
    fn be_is_checked() {
        let mut p = 0;
        assert_eq!(be(&[0x12, 0x34], &mut p, 2).unwrap(), 0x1234);
        assert!(be(&[0], &mut p, 1).is_err());
    }
}
