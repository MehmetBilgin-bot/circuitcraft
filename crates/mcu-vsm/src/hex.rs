//! Intel HEX firmware loader (public format). Input is treated as hostile:
//! every record is length- and checksum-checked and the image size is bounded.

use crate::{Result, VsmError};

/// Largest accepted flash image (1 MiB covers AVR and STM32F4 targets).
pub const MAX_IMAGE: usize = 1 << 20;

/// Parses Intel HEX text into a flat byte image starting at address 0.
/// Unwritten bytes are `0xFF` (erased flash).
pub fn parse_intel_hex(text: &str) -> Result<Vec<u8>> {
    parse_intel_hex_at(text, 0)
}

/// Parses Intel HEX text of a flash that starts at `base` into a flat
/// image. Files for STM32 chips place the program either there
/// (0x08000000) or at address 0, where the flash shows as well; both work.
pub fn parse_intel_hex_at(text: &str, base: u32) -> Result<Vec<u8>> {
    let mut image: Vec<u8> = Vec::new();
    let mut upper: u32 = 0;
    let mut saw_eof = false;
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let err = |m: &str| VsmError::Firmware {
            line,
            message: m.to_owned(),
        };
        let rec = raw.trim();
        if rec.is_empty() {
            continue;
        }
        if saw_eof {
            return Err(err("data after end-of-file record"));
        }
        let hex = rec
            .strip_prefix(':')
            .ok_or_else(|| err("record must start with ':'"))?;
        if hex.len() % 2 != 0 || hex.len() < 10 {
            return Err(err("malformed record length"));
        }
        let bytes: Vec<u8> = (0..hex.len() / 2)
            .map(|k| {
                hex.get(2 * k..2 * k + 2)
                    .and_then(|s| u8::from_str_radix(s, 16).ok())
            })
            .collect::<Option<_>>()
            .ok_or_else(|| err("invalid hex digit"))?;
        let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        if sum != 0 {
            return Err(err("checksum mismatch"));
        }
        let (Some(&len), Some(&hi), Some(&lo), Some(&kind)) =
            (bytes.first(), bytes.get(1), bytes.get(2), bytes.get(3))
        else {
            return Err(err("truncated record"));
        };
        let data = bytes
            .get(4..4 + usize::from(len))
            .ok_or_else(|| err("record shorter than its length field"))?;
        if bytes.len() != 5 + usize::from(len) {
            return Err(err("record length does not match length field"));
        }
        match kind {
            0x00 => {
                let addr = upper
                    .checked_add(u32::from(hi) << 8 | u32::from(lo))
                    .ok_or_else(|| err("address overflow"))?;
                let addr = addr.checked_sub(base).unwrap_or(addr);
                let start = usize::try_from(addr).map_err(|_| err("address overflow"))?;
                let end = start + data.len();
                if end > MAX_IMAGE {
                    return Err(VsmError::Limit(format!(
                        "firmware image larger than {MAX_IMAGE} bytes"
                    )));
                }
                if image.len() < end {
                    image.resize(end, 0xFF);
                }
                if let Some(dst) = image.get_mut(start..end) {
                    dst.copy_from_slice(data);
                }
            }
            0x01 => saw_eof = true,
            0x02 | 0x04 => {
                let (Some(&a), Some(&b)) = (data.first(), data.get(1)) else {
                    return Err(err("segment/linear address record needs 2 bytes"));
                };
                let v = u32::from(a) << 8 | u32::from(b);
                upper = if kind == 0x02 { v << 4 } else { v << 16 };
            }
            0x03 | 0x05 => {} // start address: irrelevant for flat images
            _ => return Err(err("unknown record type")),
        }
    }
    if !saw_eof {
        return Err(VsmError::Firmware {
            line: 0,
            message: "missing end-of-file record".into(),
        });
    }
    Ok(image)
}

/// Writes a flash image as Intel HEX: 16-byte data records, an extended
/// linear address record above 64 KiB, and the end-of-file record.
/// Trailing erased bytes (0xFF) are left out.
pub fn write_intel_hex(image: &[u8]) -> String {
    write_intel_hex_at(image, 0)
}

/// Writes the image of a flash that starts at `base`, a multiple of 16.
pub fn write_intel_hex_at(image: &[u8], base: u32) -> String {
    use std::fmt::Write as _;
    let used = image.iter().rposition(|b| *b != 0xFF).map_or(0, |k| k + 1);
    let mut out = String::new();
    let mut upper = 0u32;
    let record = |out: &mut String, kind: u8, address: u16, data: &[u8]| {
        let [hi, lo] = address.to_be_bytes();
        let mut sum = (data.len() as u8)
            .wrapping_add(hi)
            .wrapping_add(lo)
            .wrapping_add(kind);
        let _ = write!(out, ":{:02X}{address:04X}{kind:02X}", data.len());
        for b in data {
            sum = sum.wrapping_add(*b);
            let _ = write!(out, "{b:02X}");
        }
        let _ = writeln!(out, "{:02X}", sum.wrapping_neg());
    };
    for (k, chunk) in image.get(..used).unwrap_or(&[]).chunks(16).enumerate() {
        let address = base.wrapping_add((k * 16) as u32);
        if address >> 16 != upper {
            upper = address >> 16;
            record(&mut out, 4, 0, &(upper as u16).to_be_bytes());
        }
        record(&mut out, 0, (address & 0xFFFF) as u16, chunk);
    }
    record(&mut out, 1, 0, &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_image() {
        // rjmp .-2 (0xCFFF) at 0x0000 followed by EOF.
        let img = parse_intel_hex(":02000000FFCF30\n:00000001FF\n").unwrap();
        assert_eq!(img, vec![0xFF, 0xCF]);
    }

    #[test]
    fn rejects_hostile_records() {
        for bad in [
            "",
            "02000000FFCF30\n:00000001FF",
            ":02000000FFCF31\n:00000001FF",
            ":0200000\n",
            ":FF000000FF01\n:00000001FF",
            ":02000000ZZCF30\n:00000001FF",
            ":00000001FF\n:00000001FF",
            ":020000040010EA\n:02000000FFCF30\n:00000001FF",
        ] {
            assert!(parse_intel_hex(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn written_hex_reads_back() {
        let image: Vec<u8> = (0..70_000u32).map(|k| (k * 7 % 251) as u8).collect();
        let text = write_intel_hex(&image);
        assert!(text.ends_with(":00000001FF\n"));
        assert!(text.contains(":020000040001F9\n"));
        assert_eq!(parse_intel_hex(&text).unwrap(), image);
        assert_eq!(
            write_intel_hex(&[0x0C, 0x94, 0xFF, 0xFF]),
            ":020000000C945E\n:00000001FF\n"
        );
    }
}
