//! Pure builders, encoders, and parsers for the Divoom Bluetooth Classic
//! (RFCOMM/SPP) binary protocol used by Timebox Evo (16×16) and Pixoo Max
//! (32×32).
//!
//! Framing, escaping, checksums, and image encoding follow
//! `panoramicdata/Divoom.Api` and `RomRider/node-divoom-timebox-evo`
//! (`PROTOCOL.md`). Keeping this module free of I/O lets unit tests pin the
//! exact wire bytes against `Divoom.Api`'s test vectors.

use std::collections::HashMap;

use image::RgbaImage;

use crate::divoom_protocol::normalize_hex_color;

// ---------------------------------------------------------------------------
// Protocol constants
// ---------------------------------------------------------------------------

pub const CMD_RESPONSE: u8 = 0x04;
pub const CMD_SET_DATE_TIME: u8 = 0x18;
pub const CMD_SET_STATIC_IMAGE: u8 = 0x44;
pub const CMD_SET_CHANNEL: u8 = 0x45;
pub const CMD_GET_SETTINGS: u8 = 0x46;
pub const CMD_SET_ANIMATION_FRAME: u8 = 0x49;
pub const CMD_SET_TEMPERATURE_UNIT: u8 = 0x4C;
pub const CMD_SET_BRIGHTNESS: u8 = 0x74;

pub const CHANNEL_CLOCK: u8 = 0x00;
pub const CHANNEL_LIGHTING: u8 = 0x01;
#[allow(dead_code)]
pub const CHANNEL_CLOUD: u8 = 0x02;
#[allow(dead_code)]
pub const CHANNEL_VJ_EFFECTS: u8 = 0x03;
#[allow(dead_code)]
pub const CHANNEL_VISUALIZATION: u8 = 0x04;
#[allow(dead_code)]
pub const CHANNEL_ANIMATION: u8 = 0x05;
#[cfg(test)]
pub const CHANNEL_SCOREBOARD: u8 = 0x06;

pub const ANIMATION_PACKET_SIZE: usize = 400;
/// Leave headroom below `u16::MAX` (65535) for the length field in `0x49`.
pub const MAX_ANIMATION_BYTES: usize = 65_000;

const DIVOOM_BT_NAME_FRAGMENTS: &[&str] =
    &["timebox", "pixoo", "ditoo", "divoom", "tivoo", "zooe"];

// ---------------------------------------------------------------------------
// MAC address & model helpers
// ---------------------------------------------------------------------------

/// Accepts `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF`, or 12 hex characters and
/// returns uppercase `AA:BB:CC:DD:EE:FF`.
pub fn normalize_bt_address(addr: &str) -> Result<String, String> {
    let clean: String = addr
        .trim()
        .chars()
        .filter(|c| *c != ':' && *c != '-')
        .collect();
    if clean.len() != 12 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "Invalid Bluetooth address {:?}, expected AA:BB:CC:DD:EE:FF",
            addr
        ));
    }
    let upper = clean.to_ascii_uppercase();
    Ok(format!(
        "{}:{}:{}:{}:{}:{}",
        &upper[0..2],
        &upper[2..4],
        &upper[4..6],
        &upper[6..8],
        &upper[8..10],
        &upper[10..12]
    ))
}

/// Parses a Bluetooth MAC address into the low 48 bits of a `u64` in
/// big-endian octet order (matching Windows `BLUETOOTH_ADDRESS.ullLong` and
/// `SOCKADDR_BTH.btAddr`).
pub fn parse_bt_address_u64(addr: &str) -> Result<u64, String> {
    let normalized = normalize_bt_address(addr)?;
    let hex = normalized.replace(':', "");
    u64::from_str_radix(&hex, 16)
        .map_err(|e| format!("Invalid Bluetooth address {:?}: {}", addr, e))
}

/// Formats a 48-bit Bluetooth address (`ullLong`) as uppercase `AA:BB:CC:DD:EE:FF`.
pub fn format_bt_address_u64(addr: u64) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        (addr >> 40) & 0xFF,
        (addr >> 32) & 0xFF,
        (addr >> 24) & 0xFF,
        (addr >> 16) & 0xFF,
        (addr >> 8) & 0xFF,
        addr & 0xFF,
    )
}

/// True if a Bluetooth device name looks like a Divoom device.
pub fn is_divoom_bt_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    DIVOOM_BT_NAME_FRAGMENTS.iter().any(|f| lower.contains(f))
}

/// Best-effort model name inferred from the Bluetooth advertised name.
pub fn infer_bt_model_from_name(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("pixoo-max") || lower.contains("pixoo max") || lower.contains("pixoomax") {
        "Pixoo Max"
    } else if lower.contains("ditoo") {
        "Ditoo"
    } else if lower.contains("timebox") {
        "Timebox Evo"
    } else if lower.contains("pixoo") {
        "Pixoo 16"
    } else {
        "Timebox Evo"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtMatrixSize {
    Size16,
    Size32,
}

impl BtMatrixSize {
    pub fn dimension(self) -> u32 {
        match self {
            BtMatrixSize::Size16 => 16,
            BtMatrixSize::Size32 => 32,
        }
    }

    pub fn from_u8(value: u8) -> Result<Self, String> {
        match value {
            16 => Ok(BtMatrixSize::Size16),
            32 => Ok(BtMatrixSize::Size32),
            other => Err(format!(
                "Unsupported Bluetooth matrix size {}, expected 16 or 32",
                other
            )),
        }
    }
}

#[allow(dead_code)]
pub fn bt_matrix_size_for_model(model: &str) -> BtMatrixSize {
    let lower = model.to_ascii_lowercase();
    if lower.contains("max") || lower.contains("32") {
        BtMatrixSize::Size32
    } else {
        BtMatrixSize::Size16
    }
}

// ---------------------------------------------------------------------------
// Framing & response parsing
// ---------------------------------------------------------------------------

/// Wraps a logical payload as `01 LLLL PAYLOAD CRCR 02`.
/// `LLLL` is `payload.len() + 2` (2-byte LE) and `CRCR` is the wrapping sum of
/// the two length bytes plus all payload bytes (2-byte LE).
pub fn build_frame(payload: &[u8]) -> Vec<u8> {
    build_frame_inner(payload, false)
}

/// Same as [`build_frame`], escaping payload bytes `0x01..=0x03` as
/// `[0x03, b + 0x03]`. Length and checksum count logical bytes (matching
/// `Divoom.Api`'s `CommandBuilder::AddWithEscaping`).
#[allow(dead_code)]
pub fn build_frame_escaped(payload: &[u8]) -> Vec<u8> {
    build_frame_inner(payload, true)
}

fn build_frame_inner(payload: &[u8], escape: bool) -> Vec<u8> {
    let length = (payload.len() + 2) as u16;
    let len_lo = (length & 0xFF) as u8;
    let len_hi = (length >> 8) as u8;

    let mut checksum: u16 = (len_lo as u16).wrapping_add(len_hi as u16);
    let mut out = Vec::with_capacity(payload.len() + 6);
    out.push(0x01);
    out.push(len_lo);
    out.push(len_hi);

    for &b in payload {
        checksum = checksum.wrapping_add(b as u16);
        if escape && matches!(b, 0x01 | 0x02 | 0x03) {
            out.push(0x03);
            out.push(b + 0x03);
        } else {
            out.push(b);
        }
    }

    out.push((checksum & 0xFF) as u8);
    out.push((checksum >> 8) as u8);
    out.push(0x02);
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtResponse {
    pub command: u8,
    pub is_ok: bool,
    pub data: Vec<u8>,
}

/// Parses consecutive response frames from a raw Bluetooth stream.
/// Stops at the first malformed, truncated, or bad-CRC frame and returns
/// all valid frames parsed before it.
pub fn parse_frames(stream: &[u8]) -> Vec<BtResponse> {
    let mut responses = Vec::new();
    let mut pos = 0usize;

    while pos < stream.len() {
        // Every frame begins with 0x01.
        if stream[pos] != 0x01 {
            break;
        }
        // Minimum frame: 01 len_lo len_hi crc_lo crc_hi 02 (6 bytes).
        if stream.len() - pos < 6 {
            break;
        }

        let len_lo = stream[pos + 1];
        let len_hi = stream[pos + 2];
        let length = u16::from_le_bytes([len_lo, len_hi]) as usize;
        if length < 2 {
            break;
        }

        // Wire bytes after `01 len_lo len_hi`: `length` bytes (payload + 2 CRC) + `02`.
        let frame_end = pos + 3 + length + 1;
        if frame_end > stream.len() {
            break;
        }
        if stream[frame_end - 1] != 0x02 {
            break;
        }

        let wire_payload_len = length - 2;
        let wire_payload = &stream[pos + 3..pos + 3 + wire_payload_len];
        let crc_lo = stream[pos + 3 + wire_payload_len];
        let crc_hi = stream[pos + 3 + wire_payload_len + 1];
        let expected_crc = u16::from_le_bytes([crc_lo, crc_hi]);

        // Unescape payload bytes (`0x03, x` -> `x - 0x03`).
        let mut payload = Vec::with_capacity(wire_payload_len);
        let mut escaped = false;
        let mut bad_escape = false;
        for &b in wire_payload {
            if escaped {
                if b < 0x03 {
                    bad_escape = true;
                    break;
                }
                payload.push(b - 0x03);
                escaped = false;
            } else if b == 0x03 {
                escaped = true;
            } else {
                payload.push(b);
            }
        }
        if bad_escape || escaped {
            break;
        }

        let mut sum: u16 = (len_lo as u16).wrapping_add(len_hi as u16);
        for &b in &payload {
            sum = sum.wrapping_add(b as u16);
        }
        if sum != expected_crc {
            break;
        }

        // Device responses start with 0x04 <cmd> <status> ...
        if payload.len() >= 3 && payload[0] == CMD_RESPONSE {
            responses.push(BtResponse {
                command: payload[1],
                is_ok: payload[2] == 0x55,
                data: payload[3..].to_vec(),
            });
        }

        pos = frame_end;
    }

    responses
}

/// Space-separated uppercase hex string for diagnostics.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Formats up to `max_bytes` as uppercase hex, appending `... (N bytes)` if truncated.
pub fn to_hex_truncated(bytes: &[u8], max_bytes: usize) -> String {
    if bytes.len() <= max_bytes {
        to_hex(bytes)
    } else {
        format!("{} ... ({} bytes)", to_hex(&bytes[..max_bytes]), bytes.len())
    }
}

// ---------------------------------------------------------------------------
// Command builders & settings parser
// ---------------------------------------------------------------------------

pub fn cmd_get_settings() -> Vec<u8> {
    build_frame(&[CMD_GET_SETTINGS])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtParsedSettings {
    pub channel: Option<u8>,
    pub brightness: Option<u8>,
}

/// Parses `0x46` (`GetSettings`) responses following `Divoom.Api/Models/DeviceSettings.cs`.
/// Returns `None` when the responses carry no data bytes at all.
pub fn parse_bt_settings(responses: &[BtResponse]) -> Option<BtParsedSettings> {
    let bytes: Vec<u8> = responses
        .iter()
        .flat_map(|r| r.data.iter().copied())
        .collect();
    if bytes.is_empty() {
        return None;
    }

    let channel = bytes.first().copied();
    // Byte 6 or byte 10 carries brightness depending on firmware variant.
    let brightness = bytes
        .get(10)
        .or_else(|| bytes.get(6))
        .copied()
        .map(|b| b.min(100));

    Some(BtParsedSettings {
        channel,
        brightness,
    })
}

pub fn cmd_set_brightness(brightness: u8) -> Vec<u8> {
    build_frame(&[CMD_SET_BRIGHTNESS, brightness.min(100)])
}

pub fn cmd_set_channel(channel: u8) -> Vec<u8> {
    build_frame(&[CMD_SET_CHANNEL, channel])
}

pub fn cmd_set_clock(
    time24: bool,
    clock_type: u8,
    show_time: bool,
    show_weather: bool,
    show_temp: bool,
    show_calendar: bool,
    rgb: [u8; 3],
) -> Vec<u8> {
    build_frame(&[
        CMD_SET_CHANNEL,
        CHANNEL_CLOCK,
        u8::from(time24),
        clock_type,
        u8::from(show_time),
        u8::from(show_weather),
        u8::from(show_temp),
        u8::from(show_calendar),
        rgb[0],
        rgb[1],
        rgb[2],
    ])
}

pub fn cmd_set_lighting(rgb: [u8; 3], brightness: u8, pattern: u8, power_on: bool) -> Vec<u8> {
    build_frame(&[
        CMD_SET_CHANNEL,
        CHANNEL_LIGHTING,
        rgb[0],
        rgb[1],
        rgb[2],
        brightness.min(100),
        pattern,
        u8::from(power_on),
    ])
}

pub fn cmd_set_temperature_unit(fahrenheit: bool) -> Vec<u8> {
    build_frame(&[CMD_SET_TEMPERATURE_UNIT, u8::from(fahrenheit)])
}

pub fn cmd_set_date_time(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> Vec<u8> {
    build_frame(&[
        CMD_SET_DATE_TIME,
        (year & 0xFF) as u8,
        (year >> 8) as u8,
        month,
        day,
        hour,
        minute,
        second,
    ])
}

pub fn parse_hex_rgb(color: &str) -> Result<[u8; 3], String> {
    let normalized = normalize_hex_color(color)
        .ok_or_else(|| format!("Invalid color {:?}, expected #rrggbb", color))?;
    let r = u8::from_str_radix(&normalized[1..3], 16).map_err(|e| e.to_string())?;
    let g = u8::from_str_radix(&normalized[3..5], 16).map_err(|e| e.to_string())?;
    let b = u8::from_str_radix(&normalized[5..7], 16).map_err(|e| e.to_string())?;
    Ok([r, g, b])
}

// ---------------------------------------------------------------------------
// Image & animation encoding
// ---------------------------------------------------------------------------

pub fn rgba_to_rgb_pixels(img: &RgbaImage) -> Vec<[u8; 3]> {
    img.pixels().map(|p| [p[0], p[1], p[2]]).collect()
}

/// Reduces `pixels` to at most 256 unique RGB colors using median cut.
/// Returns the input unchanged when it already has `<= 256` unique colors.
pub fn quantize_to_256(pixels: &[[u8; 3]]) -> Vec<[u8; 3]> {
    let mut unique: HashMap<[u8; 3], ()> = HashMap::new();
    for &p in pixels {
        unique.insert(p, ());
        if unique.len() > 256 {
            break;
        }
    }
    if unique.len() <= 256 {
        return pixels.to_vec();
    }

    // Median-cut buckets store pixel indices into `pixels`.
    let mut buckets: Vec<Vec<usize>> = vec![(0..pixels.len()).collect()];
    while buckets.len() < 256 {
        // Split the bucket with the widest color channel range.
        let split_pos = buckets
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .map(|(i, b)| {
                let (range, axis) = widest_channel(pixels, b);
                (i, range, axis)
            })
            .max_by_key(|&(_, range, _)| range);

        let Some((idx, range, axis)) = split_pos else {
            break;
        };
        if range == 0 {
            break;
        }

        let mut bucket = buckets.swap_remove(idx);
        bucket.sort_unstable_by_key(|&pi| pixels[pi][axis]);
        let mid = bucket.len() / 2;
        let right = bucket.split_off(mid);
        buckets.push(bucket);
        buckets.push(right);
    }

    let mut out = vec![[0u8; 3]; pixels.len()];
    for bucket in buckets {
        if bucket.is_empty() {
            continue;
        }
        let (mut sr, mut sg, mut sb) = (0u64, 0u64, 0u64);
        for &pi in &bucket {
            sr += pixels[pi][0] as u64;
            sg += pixels[pi][1] as u64;
            sb += pixels[pi][2] as u64;
        }
        let n = bucket.len() as u64;
        let avg = [
            ((sr + n / 2) / n).min(255) as u8,
            ((sg + n / 2) / n).min(255) as u8,
            ((sb + n / 2) / n).min(255) as u8,
        ];
        for pi in bucket {
            out[pi] = avg;
        }
    }
    out
}

fn widest_channel(pixels: &[[u8; 3]], indices: &[usize]) -> (u8, usize) {
    let (mut min_r, mut max_r) = (255u8, 0u8);
    let (mut min_g, mut max_g) = (255u8, 0u8);
    let (mut min_b, mut max_b) = (255u8, 0u8);
    for &i in indices {
        let [r, g, b] = pixels[i];
        min_r = min_r.min(r);
        max_r = max_r.max(r);
        min_g = min_g.min(g);
        max_g = max_g.max(g);
        min_b = min_b.min(b);
        max_b = max_b.max(b);
    }
    let rr = max_r - min_r;
    let rg = max_g - min_g;
    let rb = max_b - min_b;
    if rr >= rg && rr >= rb {
        (rr, 0)
    } else if rg >= rb {
        (rg, 1)
    } else {
        (rb, 2)
    }
}

fn build_palette(pixels: &[[u8; 3]], pad_to_256: bool) -> (Vec<[u8; 3]>, Vec<usize>) {
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut index_map: HashMap<[u8; 3], usize> = HashMap::new();
    let mut indices = Vec::with_capacity(pixels.len());

    for &px in pixels {
        let idx = *index_map.entry(px).or_insert_with(|| {
            let next = palette.len();
            palette.push(px);
            next
        });
        indices.push(idx);
    }

    while pad_to_256 && palette.len() < 256 {
        palette.push([0, 0, 0]);
    }

    (palette, indices)
}

/// Encodes a 16×16 frame (Timebox Evo) as:
/// `AA LLLL TTTT 00 00 COLOR_DATA(768) PIXEL_DATA(256)` (1031 bytes total).
pub fn encode_image_frame_16x16(pixels: &[[u8; 3]], frame_time_ms: u16) -> Result<Vec<u8>, String> {
    if pixels.len() != 16 * 16 {
        return Err(format!(
            "Expected 256 pixels for 16x16 image, got {}",
            pixels.len()
        ));
    }

    let quantized = quantize_to_256(pixels);
    let (palette, indices) = build_palette(&quantized, true);
    let image_length: u16 = 7 + (palette.len() * 3 + indices.len()) as u16;

    let mut out = Vec::with_capacity(image_length as usize);
    out.push(0xAA);
    out.push((image_length & 0xFF) as u8);
    out.push((image_length >> 8) as u8);
    out.push((frame_time_ms & 0xFF) as u8);
    out.push((frame_time_ms >> 8) as u8);
    out.push(0x00); // reset palette
    out.push(if palette.len() == 256 {
        0x00
    } else {
        palette.len() as u8
    });

    for color in &palette {
        out.extend_from_slice(color);
    }
    for idx in indices {
        out.push(idx as u8);
    }
    Ok(out)
}

/// Encodes a 32×32 frame (Pixoo Max) as:
/// `AA LLLL TTTT 03 NNNN COLOR_DATA PIXEL_DATA` with unpadded palette and
/// LSB-first packed pixel indices.
pub fn encode_image_frame_32x32(pixels: &[[u8; 3]], frame_time_ms: u16) -> Result<Vec<u8>, String> {
    if pixels.len() != 32 * 32 {
        return Err(format!(
            "Expected 1024 pixels for 32x32 image, got {}",
            pixels.len()
        ));
    }

    let quantized = quantize_to_256(pixels);
    let (palette, indices) = build_palette(&quantized, false);
    let bpp = ((palette.len() as f64).log2().ceil() as u32).max(1);

    let mut packed = Vec::with_capacity((indices.len() * bpp as usize).div_ceil(8));
    let mut acc: u32 = 0;
    let mut bit_count: u32 = 0;
    for idx in indices {
        acc |= (idx as u32) << bit_count;
        bit_count += bpp;
        while bit_count >= 8 {
            packed.push((acc & 0xFF) as u8);
            acc >>= 8;
            bit_count -= 8;
        }
    }
    if bit_count > 0 {
        packed.push((acc & 0xFF) as u8);
    }

    let image_length: u16 = 8 + (palette.len() * 3 + packed.len()) as u16;
    let color_count = palette.len() as u16;

    let mut out = Vec::with_capacity(image_length as usize);
    out.push(0xAA);
    out.push((image_length & 0xFF) as u8);
    out.push((image_length >> 8) as u8);
    out.push((frame_time_ms & 0xFF) as u8);
    out.push((frame_time_ms >> 8) as u8);
    out.push(0x03);
    out.push((color_count & 0xFF) as u8);
    out.push((color_count >> 8) as u8);

    for color in &palette {
        out.extend_from_slice(color);
    }
    out.extend_from_slice(&packed);
    Ok(out)
}

pub fn encode_image_frame(
    size: BtMatrixSize,
    pixels: &[[u8; 3]],
    frame_time_ms: u16,
) -> Result<Vec<u8>, String> {
    match size {
        BtMatrixSize::Size16 => encode_image_frame_16x16(pixels, frame_time_ms),
        BtMatrixSize::Size32 => encode_image_frame_32x32(pixels, frame_time_ms),
    }
}

/// Builds a `0x44` static image frame: `44 00 0A 0A 04 <image_bytes>`.
pub fn cmd_set_static_image(image_bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(5 + image_bytes.len());
    payload.extend_from_slice(&[CMD_SET_STATIC_IMAGE, 0x00, 0x0A, 0x0A, 0x04]);
    payload.extend_from_slice(image_bytes);
    build_frame(&payload)
}

/// Splits concatenated animation frame bytes into 400-byte `0x49` packets.
pub fn cmd_set_animation(frame_bytes_list: &[Vec<u8>]) -> Result<Vec<Vec<u8>>, String> {
    let total_len: usize = frame_bytes_list.iter().map(|f| f.len()).sum();
    if total_len == 0 {
        return Err("Animation contains no frame data".to_string());
    }
    if total_len > u16::MAX as usize {
        return Err(format!(
            "Animation data too large ({} bytes, max {})",
            total_len,
            u16::MAX
        ));
    }

    let mut all = Vec::with_capacity(total_len);
    for frame in frame_bytes_list {
        all.extend_from_slice(frame);
    }

    let packet_count = all.len().div_ceil(ANIMATION_PACKET_SIZE);
    if packet_count > 256 {
        return Err(format!(
            "Animation requires {} packets (max 256)",
            packet_count
        ));
    }

    let len_u16 = total_len as u16;
    let len_lo = (len_u16 & 0xFF) as u8;
    let len_hi = (len_u16 >> 8) as u8;

    let mut packets = Vec::with_capacity(packet_count);
    for (idx, chunk) in all.chunks(ANIMATION_PACKET_SIZE).enumerate() {
        let mut payload = Vec::with_capacity(4 + chunk.len());
        payload.push(CMD_SET_ANIMATION_FRAME);
        payload.push(len_lo);
        payload.push(len_hi);
        payload.push(idx as u8);
        payload.extend_from_slice(chunk);
        packets.push(build_frame(&payload));
    }
    Ok(packets)
}

// ---------------------------------------------------------------------------
// Tests (vectors from panoramicdata/Divoom.Api)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_frame(payload: &[u8]) -> Vec<u8> {
        build_frame(payload)
    }

    #[test]
    fn framing_set_brightness_matches_divoom_api_vector() {
        // LL = 2 + 2 = 4; CRC = 0x04 + 0x00 + 0x74 + 0x32 = 0xAA
        assert_eq!(
            cmd_set_brightness(50),
            vec![0x01, 0x04, 0x00, 0x74, 0x32, 0xAA, 0x00, 0x02]
        );
    }

    #[test]
    fn framing_checksum_carries_into_high_byte() {
        // CRC = 0x04 + 0xFF + 0xFF = 0x0202
        assert_eq!(
            build_frame(&[0xFF, 0xFF]),
            vec![0x01, 0x04, 0x00, 0xFF, 0xFF, 0x02, 0x02, 0x02]
        );
    }

    #[test]
    fn framing_empty_payload() {
        assert_eq!(build_frame(&[]), vec![0x01, 0x02, 0x00, 0x02, 0x00, 0x02]);
    }

    #[test]
    fn framing_escaping_escapes_0x01_to_0x03_only() {
        for (value, escaped) in [(0x01u8, 0x04u8), (0x02, 0x05), (0x03, 0x06)] {
            assert_eq!(
                build_frame_escaped(&[value]),
                vec![0x01, 0x03, 0x00, 0x03, escaped, 0x03 + value, 0x00, 0x02]
            );
        }
        assert_eq!(
            build_frame_escaped(&[0x04]),
            vec![0x01, 0x03, 0x00, 0x04, 0x07, 0x00, 0x02]
        );
    }

    #[test]
    fn parse_single_response_frame() {
        let frame = raw_frame(&[0x04, 0x46, 0x55, 0x05, 0x10]);
        let responses = parse_frames(&frame);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].command, CMD_GET_SETTINGS);
        assert!(responses[0].is_ok);
        assert_eq!(responses[0].data, vec![0x05, 0x10]);
    }

    #[test]
    fn parse_back_to_back_frames() {
        let mut stream = raw_frame(&[0x04, 0x08, 0x55, 0x07]);
        stream.extend(raw_frame(&[0x04, 0x09, 0x55, 0x0A]));
        let responses = parse_frames(&stream);
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0].command, 0x08);
        assert_eq!(responses[0].data, vec![0x07]);
        assert_eq!(responses[1].command, 0x09);
        assert_eq!(responses[1].data, vec![0x0A]);
    }

    #[test]
    fn parse_unescapes_payload_bytes() {
        // Matches Divoom.Api Reader_UnescapesPayloadBytes: LL counts wire bytes.
        let wire_payload = [0x04u8, 0x09, 0x55, 0x03, 0x04];
        let length = (wire_payload.len() + 2) as u8;
        let crc = (length as u16) + 0x04 + 0x09 + 0x55 + 0x01;
        let mut frame = vec![0x01, length, 0x00];
        frame.extend_from_slice(&wire_payload);
        frame.push((crc & 0xFF) as u8);
        frame.push((crc >> 8) as u8);
        frame.push(0x02);

        let responses = parse_frames(&frame);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].command, 0x09);
        assert!(responses[0].is_ok);
        assert_eq!(responses[0].data, vec![0x01]);
    }

    #[test]
    fn parse_rejects_bad_crc_start_and_truncation() {
        let mut bad_crc = raw_frame(&[0x04, 0x46, 0x55, 0x05]);
        let idx = bad_crc.len() - 3;
        bad_crc[idx] ^= 0xFF;
        assert!(parse_frames(&bad_crc).is_empty());

        let mut bad_start = raw_frame(&[0x04, 0x46, 0x55, 0x05]);
        bad_start[0] = 0x07;
        assert!(parse_frames(&bad_start).is_empty());

        let truncated = raw_frame(&[0x04, 0x46, 0x55, 0x05]);
        assert!(parse_frames(&truncated[..truncated.len() - 2]).is_empty());
    }

    #[test]
    fn parse_not_ok_status() {
        let frame = raw_frame(&[0x04, 0x74, 0x00]);
        let responses = parse_frames(&frame);
        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0].command, CMD_SET_BRIGHTNESS);
        assert!(!responses[0].is_ok);
        assert!(responses[0].data.is_empty());
    }

    #[test]
    fn parse_bt_settings_extracts_channel_and_brightness() {
        assert!(parse_bt_settings(&[]).is_none());
        let resp = vec![BtResponse {
            command: CMD_GET_SETTINGS,
            is_ok: true,
            data: vec![0x05, 0, 0, 0, 0, 0, 0x32],
        }];
        let s = parse_bt_settings(&resp).unwrap();
        assert_eq!(s.channel, Some(0x05));
        assert_eq!(s.brightness, Some(50));

        let resp_long = vec![BtResponse {
            command: CMD_GET_SETTINGS,
            is_ok: true,
            data: vec![
                0x00, 0x00, 0x00, 0xFF, 0x00, 0xFF, 0x64, 0x00, 0x01, 0x0B, 0x40,
            ],
        }];
        let s2 = parse_bt_settings(&resp_long).unwrap();
        assert_eq!(s2.channel, Some(0x00));
        assert_eq!(s2.brightness, Some(0x40));
    }

    #[test]
    fn encode_16x16_half_red_half_blue_matches_divoom_api_vector() {
        let red = [255u8, 0, 0];
        let blue = [0u8, 0, 255];
        let mut pixels = vec![red; 128];
        pixels.extend(vec![blue; 128]);

        let bytes = encode_image_frame_16x16(&pixels, 300).unwrap();
        assert_eq!(bytes.len(), 7 + 256 * 3 + 256);
        assert_eq!(&bytes[..7], &[0xAA, 0x07, 0x04, 0x2C, 0x01, 0x00, 0x00]);
        assert_eq!(&bytes[7..13], &[0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF]);
        assert!(bytes[13..7 + 768].iter().all(|&b| b == 0));
        let pix = &bytes[7 + 768..];
        assert!(pix[..128].iter().all(|&b| b == 0));
        assert!(pix[128..].iter().all(|&b| b == 1));
    }

    #[test]
    fn encode_16x16_with_256_unique_colors() {
        let pixels: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, (255 - i) as u8, 7]).collect();
        let bytes = encode_image_frame_16x16(&pixels, 0).unwrap();
        assert_eq!(&bytes[3..5], &[0x00, 0x00]);
        assert_eq!(&bytes[7 + 3 * 200..7 + 3 * 200 + 3], &[200, 55, 7]);
        assert_eq!(
            &bytes[7 + 768..],
            &(0u8..=255).collect::<Vec<u8>>()[..]
        );
    }

    #[test]
    fn encode_32x32_three_colors_matches_pixoo_max_vector() {
        let red = [255u8, 0, 0];
        let blue = [0u8, 0, 255];
        let green = [0u8, 255, 0];
        let mut pixels = vec![red, blue, green];
        pixels.extend(vec![red; 1021]);

        let bytes = encode_image_frame_32x32(&pixels, 0).unwrap();
        assert_eq!(bytes.len(), 8 + 9 + 256);
        assert_eq!(
            &bytes[..8],
            &[0xAA, 0x11, 0x01, 0x00, 0x00, 0x03, 0x03, 0x00]
        );
        assert_eq!(
            &bytes[8..17],
            &[0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00]
        );
        assert_eq!(bytes[17], 0x24);
        assert!(bytes[18..].iter().all(|&b| b == 0));
    }

    #[test]
    fn encode_32x32_single_color_uses_one_bpp() {
        let pixels = vec![[0u8, 0, 255]; 1024];
        let bytes = encode_image_frame_32x32(&pixels, 0).unwrap();
        assert_eq!(bytes.len(), 8 + 3 + 128);
        assert_eq!(&bytes[5..8], &[0x03, 0x01, 0x00]);
    }

    #[test]
    fn encode_32x32_quantizes_more_than_256_colors() {
        let pixels: Vec<[u8; 3]> = (0..1024)
            .map(|i| [(i % 256) as u8, ((i / 4) % 256) as u8, ((i * 7) % 256) as u8])
            .collect();
        let bytes = encode_image_frame_32x32(&pixels, 100).unwrap();
        assert_eq!(bytes[0], 0xAA);
        let declared_len = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
        let palette_count = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
        assert_eq!(declared_len, bytes.len());
        assert!(palette_count >= 1 && palette_count <= 256);
    }

    #[test]
    fn animation_splits_into_400_byte_packets() {
        let f1 = encode_image_frame_16x16(&vec![[255, 0, 0]; 256], 100).unwrap();
        let f2 = encode_image_frame_16x16(&vec![[0, 0, 255]; 256], 200).unwrap();
        let total = f1.len() + f2.len();
        let packets = cmd_set_animation(&[f1, f2]).unwrap();
        assert_eq!(packets.len(), total.div_ceil(ANIMATION_PACKET_SIZE));

        for (i, pkt) in packets.iter().enumerate() {
            assert_eq!(pkt[0], 0x01);
            assert_eq!(pkt[pkt.len() - 1], 0x02);
            assert_eq!(pkt[3], CMD_SET_ANIMATION_FRAME);
            assert_eq!(u16::from_le_bytes([pkt[4], pkt[5]]) as usize, total);
            assert_eq!(pkt[6], i as u8);
            // Payload chunk is pkt[7..pkt.len()-3]
            let chunk_len = pkt.len() - 10;
            if i + 1 < packets.len() {
                assert_eq!(chunk_len, ANIMATION_PACKET_SIZE);
            } else {
                assert!(chunk_len > 0 && chunk_len <= ANIMATION_PACKET_SIZE);
            }
        }
    }

    #[test]
    fn mac_address_normalization_and_roundtrip() {
        let norm = normalize_bt_address("aa-bb-cc-dd-ee-ff").unwrap();
        assert_eq!(norm, "AA:BB:CC:DD:EE:FF");
        assert_eq!(normalize_bt_address("0123456789ab").unwrap(), "01:23:45:67:89:AB");
        let val = parse_bt_address_u64("aa:bb:cc:dd:ee:ff").unwrap();
        assert_eq!(val, 0xAA_BB_CC_DD_EE_FF);
        assert_eq!(format_bt_address_u64(val), "AA:BB:CC:DD:EE:FF");
        assert!(normalize_bt_address("not-a-mac").is_err());
    }

    #[test]
    fn command_builders_wire_format() {
        assert_eq!(cmd_get_settings(), raw_frame(&[0x46]));
        assert_eq!(cmd_set_brightness(150), cmd_set_brightness(100));
        assert_eq!(cmd_set_channel(CHANNEL_SCOREBOARD), raw_frame(&[0x45, 0x06]));
        assert_eq!(cmd_set_temperature_unit(true), raw_frame(&[0x4C, 0x01]));
        assert_eq!(
            cmd_set_date_time(2026, 12, 19, 16, 30, 5),
            raw_frame(&[0x18, 0xEA, 0x07, 12, 19, 16, 30, 5])
        );
        let static_img = cmd_set_static_image(&[0xAA, 0x01]);
        assert_eq!(&static_img[3..10], &[0x44, 0x00, 0x0A, 0x0A, 0x04, 0xAA, 0x01]);
    }
}
