//! `dream-vision` — multimodal image input (Phase 7, System 10).
//!
//! Two honest tiers, always labelled:
//!
//! 1. **AI vision** — when `OPENAI_API_KEY` is set, the image is
//!    sent (base64) to a vision-capable chat model
//!    (`gpt-4o-mini` by default, `DREAM_VISION_MODEL` to override)
//!    at `OPENAI_BASE_URL` (OpenAI-compatible). The answer is the
//!    model's own words, labelled `vision: ai`.
//! 2. **Local analysis** — always available when the file can be
//!    read: format, dimensions (parsed from the PNG/JPEG/GIF/BMP
//!    headers, no decoding library needed), file size, and
//!    dominant colours sampled from real pixels via `ffmpeg`
//!    (raw RGB24, quantised into buckets). Labelled
//!    `vision: local` — explicitly "not AI vision".
//!
//! OCR reuses the system `tesseract` binary when installed
//! (Phase 4); otherwise an honest error, never invented text.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageAnalysis {
    pub path: String,
    pub format: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bit_depth: Option<u32>,
    pub color_type: Option<String>,
    pub size_bytes: u64,
    /// Top dominant colours as #rrggbb with share of sampled pixels.
    pub dominant_colors: Vec<(String, f64)>,
    pub metadata: HashMap<String, String>,
    /// "local" — this struct is always the local tier.
    pub tier: String,
}

impl ImageAnalysis {
    /// One-paragraph human-readable summary of the local analysis.
    pub fn describe(&self) -> String {
        let mut s = format!(
            "Local image analysis (not AI vision): {} image",
            self.format
        );
        if let (Some(w), Some(h)) = (self.width, self.height) {
            s.push_str(&format!(", {}x{} px", w, h));
        }
        s.push_str(&format!(", {} bytes", self.size_bytes));
        if let Some(bd) = self.bit_depth {
            s.push_str(&format!(", {}-bit", bd));
        }
        if let Some(ct) = &self.color_type {
            s.push_str(&format!(", {}", ct));
        }
        if !self.dominant_colors.is_empty() {
            let cols: Vec<String> = self
                .dominant_colors
                .iter()
                .map(|(c, share)| format!("{} ({:.0}%)", c, share * 100.0))
                .collect();
            s.push_str(&format!(". Dominant colours: {}", cols.join(", ")));
        }
        if !self.metadata.is_empty() {
            let kv: Vec<String> = self
                .metadata
                .iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect();
            s.push_str(&format!(". Metadata: {}", kv.join(", ")));
        }
        s.push('.');
        s
    }
}

fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be_u16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

/// Parsed image header: (format, width, height, bit depth, colour type).
pub type ImageHeader = (
    String,
    Option<u32>,
    Option<u32>,
    Option<u32>,
    Option<String>,
);

/// Parse PNG/JPEG/GIF/BMP headers for dimensions. Returns
/// (format, width, height, bit_depth, color_type).
pub fn parse_image_header(bytes: &[u8]) -> Result<ImageHeader> {
    // PNG: 8-byte signature, then IHDR chunk.
    if bytes.len() >= 24
        && bytes[0..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
        && &bytes[12..16] == b"IHDR"
    {
        let w = be_u32(&bytes[16..20]);
        let h = be_u32(&bytes[20..24]);
        let bit_depth = Some(bytes[24] as u32);
        let color_type = match bytes[25] {
            0 => Some("grayscale".to_string()),
            2 => Some("truecolor RGB".to_string()),
            3 => Some("indexed".to_string()),
            4 => Some("grayscale+alpha".to_string()),
            6 => Some("truecolor RGBA".to_string()),
            _ => None,
        };
        return Ok(("PNG".to_string(), Some(w), Some(h), bit_depth, color_type));
    }
    // JPEG: scan markers for a SOFn frame.
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        let mut i = 2usize;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            if i + 4 > bytes.len() {
                break;
            }
            let len = be_u16(&bytes[i + 2..i + 4]) as usize;
            if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC
            {
                if i + 9 <= bytes.len() {
                    let bit_depth = Some(bytes[i + 4] as u32);
                    let h = be_u16(&bytes[i + 5..i + 7]) as u32;
                    let w = be_u16(&bytes[i + 7..i + 9]) as u32;
                    return Ok((
                        "JPEG".to_string(),
                        Some(w),
                        Some(h),
                        bit_depth,
                        Some("YCbCr".to_string()),
                    ));
                }
                break;
            }
            if len < 2 {
                break;
            }
            i += 2 + len;
        }
        return Ok(("JPEG".to_string(), None, None, None, None));
    }
    // GIF87a / GIF89a.
    if bytes.len() >= 13 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Ok(("GIF".to_string(), Some(w), Some(h), None, None));
    }
    // BMP: "BM", width/height at offsets 18/22 (little-endian).
    if bytes.len() >= 26 && &bytes[0..2] == b"BM" {
        let w = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        let h = u32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
        return Ok(("BMP".to_string(), Some(w), Some(h.abs_diff(0)), None, None));
    }
    Err(anyhow!(
        "unsupported image format (need PNG, JPEG, GIF or BMP header)"
    ))
}

/// Sample real pixels with ffmpeg: scale to at most 64x64, dump
/// raw RGB24, quantise each channel to 4 bits, count buckets.
/// Returns the top 5 colours as (#rrggbb, share). Empty when
/// ffmpeg is missing — the caller says so honestly.
pub fn dominant_colors(path: &Path, width: Option<u32>, height: Option<u32>) -> Vec<(String, f64)> {
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w.min(64), h.min(64)),
        _ => (64, 64),
    };
    let out = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
            &path.display().to_string(),
            "-vf",
            &format!("scale={}:{}:force_original_aspect_ratio=decrease", w, h),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output();
    let Ok(out) = out else { return Vec::new() };
    if !out.status.success() || out.stdout.len() < 3 {
        return Vec::new();
    }
    let mut counts: HashMap<(u8, u8, u8), usize> = HashMap::new();
    let mut total = 0usize;
    for px in out.stdout.as_chunks::<3>().0 {
        let q = (px[0] & 0xF0, px[1] & 0xF0, px[2] & 0xF0);
        *counts.entry(q).or_insert(0) += 1;
        total += 1;
    }
    if total == 0 {
        return Vec::new();
    }
    let mut buckets: Vec<((u8, u8, u8), usize)> = counts.into_iter().collect();
    buckets.sort_by_key(|b| std::cmp::Reverse(b.1));
    buckets
        .into_iter()
        .take(5)
        .map(|((r, g, b), n)| {
            (
                format!("#{:02x}{:02x}{:02x}", r | 0x08, g | 0x08, b | 0x08),
                n as f64 / total as f64,
            )
        })
        .collect()
}

/// EXIF/metadata via ffprobe when present; empty map otherwise.
fn probe_metadata(path: &Path) -> HashMap<String, String> {
    let mut meta = HashMap::new();
    let Ok(out) = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            &path.display().to_string(),
        ])
        .output()
    else {
        return meta;
    };
    if !out.status.success() {
        return meta;
    }
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
        if let Some(tags) = v
            .get("format")
            .and_then(|f| f.get("tags"))
            .and_then(|t| t.as_object())
        {
            for (k, v) in tags {
                if let Some(s) = v.as_str() {
                    meta.insert(k.clone(), s.to_string());
                }
            }
        }
    }
    meta
}

/// Full local analysis of an image file.
pub fn analyze_local(path: &Path) -> Result<ImageAnalysis> {
    let bytes =
        std::fs::read(path).map_err(|e| anyhow!("cannot read image {}: {}", path.display(), e))?;
    if bytes.is_empty() {
        return Err(anyhow!("image file {} is empty", path.display()));
    }
    let (format, width, height, bit_depth, color_type) = parse_image_header(&bytes)?;
    let colors = dominant_colors(path, width, height);
    Ok(ImageAnalysis {
        path: path.display().to_string(),
        format,
        width,
        height,
        bit_depth,
        color_type,
        size_bytes: bytes.len() as u64,
        dominant_colors: colors,
        metadata: probe_metadata(path),
        tier: "local".to_string(),
    })
}

/// Is a vision-capable provider configured? (OpenAI-compatible
/// chat completions with image input; key from the environment.)
pub fn vision_provider_available() -> bool {
    std::env::var("OPENAI_API_KEY")
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false)
}

/// Describe an image with a vision model. Returns the model's own
/// description, labelled `ai`. Errors honestly when no provider
/// key is configured or the call fails.
pub fn describe_with_provider(path: &Path, prompt: &str) -> Result<String> {
    let key = std::env::var("OPENAI_API_KEY").map_err(|_| {
        anyhow!("no vision provider configured: set OPENAI_API_KEY (or use local analysis)")
    })?;
    let base = std::env::var("OPENAI_BASE_URL")
        .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
    let model = std::env::var("DREAM_VISION_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string());
    let bytes = std::fs::read(path)?;
    let mime = if path.extension().map(|e| e == "png").unwrap_or(false) {
        "image/png"
    } else {
        "image/jpeg"
    };
    // Base64 without a crate: tiny encoder here.
    let b64 = base64_encode(&bytes);
    let body = serde_json::json!({
        "model": model,
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": prompt},
                {"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", mime, b64)}}
            ]
        }],
        "max_tokens": 500,
    });
    let text = dream_http::post_json(
        &format!("{}/chat/completions", base.trim_end_matches('/')),
        &body,
        &[("Authorization", &format!("Bearer {}", key))],
    )?;
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| anyhow!("vision provider returned unparseable JSON: {}", e))?;
    let desc = v
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .ok_or_else(|| anyhow!("vision provider response had no text content"))?;
    Ok(desc.to_string())
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// OCR an image with the system `tesseract` binary (Phase 4).
/// Honest error when tesseract is not installed.
pub fn ocr(path: &Path) -> Result<String> {
    let out = std::process::Command::new("tesseract")
        .args([&path.display().to_string(), "stdout"])
        .output()
        .map_err(|e| {
            anyhow!(
                "tesseract is not installed ({}). Install tesseract-ocr to use OCR; nothing was recognised.",
                e
            )
        })?;
    if !out.status.success() {
        return Err(anyhow!(
            "tesseract failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal 2x1 red PNG (signature + IHDR + IEND; no IDAT
    /// needed for header parsing).
    fn red_png_bytes() -> Vec<u8> {
        let mut b = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0,
            0, 0, 2, // width 2
            0, 0, 0, 1, // height 1
            8, 2, 0, 0, 0, // 8-bit, truecolor
            0, 0, 0, 0,
        ];
        b.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
        b
    }

    #[test]
    fn png_header_parses() {
        let (fmt, w, h, depth, ct) = parse_image_header(&red_png_bytes()).unwrap();
        assert_eq!(fmt, "PNG");
        assert_eq!(w, Some(2));
        assert_eq!(h, Some(1));
        assert_eq!(depth, Some(8));
        assert_eq!(ct.as_deref(), Some("truecolor RGB"));
    }

    #[test]
    fn gif_header_parses() {
        let mut b = b"GIF89a".to_vec();
        b.extend_from_slice(&[3, 0, 4, 0, 0, 0, 0]);
        let (fmt, w, h, _, _) = parse_image_header(&b).unwrap();
        assert_eq!(fmt, "GIF");
        assert_eq!(w, Some(3));
        assert_eq!(h, Some(4));
    }

    #[test]
    fn bmp_header_parses() {
        let mut b = vec![0u8; 26];
        b[0] = b'B';
        b[1] = b'M';
        b[18..22].copy_from_slice(&5u32.to_le_bytes());
        b[22..26].copy_from_slice(&6u32.to_le_bytes());
        let (fmt, w, h, _, _) = parse_image_header(&b).unwrap();
        assert_eq!(fmt, "BMP");
        assert_eq!(w, Some(5));
        assert_eq!(h, Some(6));
    }

    #[test]
    fn garbage_is_not_an_image() {
        assert!(parse_image_header(b"hello world, not an image at all").is_err());
    }

    #[test]
    fn base64_roundtrip_spot_check() {
        assert_eq!(base64_encode(b"Man"), "TWFu");
        assert_eq!(base64_encode(b"Ma"), "TWE=");
        assert_eq!(base64_encode(b"M"), "TQ==");
        assert_eq!(base64_encode(b""), "");
    }

    #[test]
    fn local_analysis_describes_dimensions() {
        let dir = std::env::temp_dir().join(format!(
            "dream-vision-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("red.png");
        std::fs::write(&p, red_png_bytes()).unwrap();
        let a = analyze_local(&p).unwrap();
        assert_eq!(a.format, "PNG");
        assert_eq!(a.width, Some(2));
        assert_eq!(a.tier, "local");
        let desc = a.describe();
        assert!(desc.contains("2x1"));
        assert!(desc.contains("not AI vision"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_analysis_rejects_empty_file() {
        let dir = std::env::temp_dir().join(format!(
            "dream-vision-test2-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("empty.png");
        std::fs::write(&p, b"").unwrap();
        assert!(analyze_local(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn provider_describe_without_key_errors_honestly() {
        if std::env::var("OPENAI_API_KEY").is_ok() {
            return; // key present: skip (live call not made in tests)
        }
        let dir = std::env::temp_dir().join(format!(
            "dream-vision-test3-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("red.png");
        std::fs::write(&p, red_png_bytes()).unwrap();
        let err = describe_with_provider(&p, "describe this").unwrap_err();
        assert!(err.to_string().contains("OPENAI_API_KEY"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
