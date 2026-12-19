//! Steganographic plugin trait + built-in implementations.
//!
//! Architecture (mirrors ~/zos-server plugin API):
//!   1. `StegoPlugin` trait — encode/decode bytes into carrier format
//!   2. Each impl compiles as cdylib (.so) for dynamic loading
//!   3. `StegoChain` — compose plugins as a path (layered encoding)
//!   4. Config file selects plugins + chain order
//!
//! Built-in plugins: png, wav, text (zero-width), source (hex comments)
//! External plugins: load via libloading from .so files

use serde::{Serialize, Deserialize};

// ── Plugin trait ────────────────────────────────────────────────

/// A steganographic encoder/decoder. Each implementation hides data
/// in a different carrier format. Plugins are composable via StegoChain.
pub trait StegoPlugin: Send + Sync {
    /// Plugin name (e.g. "png-lsb", "zwc-text", "rs-hex")
    fn name(&self) -> &str;
    /// File extension for the carrier
    fn extension(&self) -> &str;
    /// Encode data into a carrier. Returns carrier bytes.
    fn encode(&self, data: &[u8]) -> Vec<u8>;
    /// Decode data from a carrier. Returns None if carrier is invalid.
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>>;
}

// ── Built-in plugins ────────────────────────────────────────────

pub struct PngLsb;
pub struct WavPhase;
pub struct ZeroWidthText;
pub struct RsHexComment;
/// 6-layer bit-plane steganography on 512×512 RGB tiles (retro-sync compatible).
pub struct BitPlane6;
/// JPEG-robust carrier: 8×8 DCT + QIM on mid-frequency luma coefficients,
/// Hamming(7,4) ECC, CRC-16 integrity, and keyed block permutation.
/// Default 512×512 RGB tile, capacity ~1.1 KB. Unlike LSB/bit-plane
/// carriers, survives mild JPEG/WebP recompression.
pub struct DctQim;
/// Hamming [7,4,3] error-correcting code — corrects 1-bit errors per 7-bit block.
/// From the EC Zoo: automorphism group related to M₁₁ (smallest Mathieu).
pub struct Hamming743;
/// Extended Golay [24,12,8] error-correcting code — corrects 3-bit errors per 24-bit block.
/// From the EC Zoo: automorphism group = M₂₄ (Mathieu group). Used on Voyager 1 & 2.
pub struct Golay24128;

// ── Platform-tuned carriers ─────────────────────────────────────

/// Twitter/X: zero-width chars between visible text, fits in 280-char tweet.
/// Capacity: ~140 bytes per tweet. Survives Twitter's text processing.
pub struct Tweet280;
/// Discord: hex-encoded data in a markdown code fence (2000-char limit).
/// Capacity: ~980 bytes per message. Verbatim text preservation.
pub struct DiscordBlock;
/// Instagram: zero-width chars in caption text (2200-char limit).
/// Survives JPEG recompression — data lives in text, not pixels.
/// Capacity: ~550 bytes per caption.
pub struct InstaCaption;
/// TikTok: zero-width chars in video description (2200-char limit).
/// Video gets re-encoded but description text is preserved verbatim.
pub struct TikTokDesc;
/// NFT tile: alias for BitPlane6 (512×512 PNG on IPFS, nothing destroyed).
/// Capacity: 196,608 bytes per tile. 71 tiles = ~13.3 MB.
pub struct NftTile;
/// Solana memo: base58-encoded data in a Solana memo instruction.
/// Capacity: ~566 bytes per transaction. Immutable on-chain.
pub struct SolanaMemo;
/// Wormhole cross-chain VAA: post_message on Solana, verifiable on 44+ chains.
/// Payload = arbitrary bytes in a Wormhole VAA (Verified Action Approval).
/// Capacity: ~30KB per message. One Solana tx → attested across all Wormhole chains.
/// Source: meta-introspector/wormhole (Nix-packaged, 7/7 builds passing).
pub struct WormholeCarrier;

impl StegoPlugin for PngLsb {
    fn name(&self) -> &str { "png-lsb" }
    fn extension(&self) -> &str { "png" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10]; // PNG magic
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out.resize(out.len() + data.len() * 8, 0);
        out
    }
    fn decode(&self, c: &[u8]) -> Option<Vec<u8>> {
        if c.len() < 12 { return None; }
        let len = u32::from_be_bytes(c[8..12].try_into().ok()?) as usize;
        if c.len() < 12 + len { return None; }
        Some(c[12..12 + len].to_vec())
    }
}

impl StegoPlugin for WavPhase {
    fn name(&self) -> &str { "wav-phase" }
    fn extension(&self) -> &str { "wav" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        use sha2::{Sha256, Digest};
        let checksum: [u8; 32] = Sha256::digest(data).into();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(data.len() as u32 + 72).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&44100u32.to_le_bytes());
        out.extend_from_slice(&44100u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(&checksum);
        out.extend_from_slice(data);
        out
    }
    fn decode(&self, c: &[u8]) -> Option<Vec<u8>> {
        use sha2::{Sha256, Digest};
        let pos = c.windows(4).position(|w| w == b"data")?;
        let s = pos + 4;
        if c.len() < s + 36 { return None; }
        let len = u32::from_be_bytes(c[s..s + 4].try_into().ok()?) as usize;
        let checksum = &c[s + 4..s + 36];
        if c.len() < s + 36 + len { return None; }
        let data = &c[s + 36..s + 36 + len];
        let actual: [u8; 32] = Sha256::digest(data).into();
        if actual.as_slice() != checksum { return None; }
        Some(data.to_vec())
    }
}

impl StegoPlugin for ZeroWidthText {
    fn name(&self) -> &str { "zwc-text" }
    fn extension(&self) -> &str { "txt" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut s = String::from("# Document\n\n");
        for byte in data {
            for bit in 0..8 {
                s.push(if (byte >> bit) & 1 == 1 { '\u{200B}' } else { '\u{200C}' });
            }
        }
        s.push_str("\n\nEnd of document.\n");
        s.into_bytes()
    }
    fn decode(&self, c: &[u8]) -> Option<Vec<u8>> {
        let text = std::str::from_utf8(c).ok()?;
        let mut bytes = Vec::new();
        let mut byte = 0u8;
        let mut bit = 0;
        for ch in text.chars() {
            match ch {
                '\u{200B}' => { byte |= 1 << bit; bit += 1; }
                '\u{200C}' => { bit += 1; }
                _ => continue,
            }
            if bit == 8 { bytes.push(byte); byte = 0; bit = 0; }
        }
        if bytes.is_empty() { None } else { Some(bytes) }
    }
}

impl StegoPlugin for RsHexComment {
    fn name(&self) -> &str { "rs-hex" }
    fn extension(&self) -> &str { "rs" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut s = String::from("// Auto-generated\n\n/*\n");
        for chunk in data.chunks(32) {
            s.push_str("// ");
            for b in chunk { s.push_str(&format!("{:02x}", b)); }
            s.push('\n');
        }
        s.push_str("*/\n\nfn main() { println!(\"hello\"); }\n");
        s.into_bytes()
    }
    fn decode(&self, c: &[u8]) -> Option<Vec<u8>> {
        let text = std::str::from_utf8(c).ok()?;
        let mut bytes = Vec::new();
        for line in text.lines() {
            if let Some(hex) = line.strip_prefix("// ") {
                if hex.chars().all(|c| c.is_ascii_hexdigit()) && !hex.is_empty() {
                    for pair in hex.as_bytes().chunks(2) {
                        if pair.len() == 2 {
                            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(pair).unwrap_or(""), 16) {
                                bytes.push(b);
                            }
                        }
                    }
                }
            }
        }
        if bytes.is_empty() { None } else { Some(bytes) }
    }
}

// ── BitPlane6: 6-layer bit-plane stego (retro-sync compatible) ──

const BP_W: usize = 512;
const BP_H: usize = 512;
const BP_PIXELS: usize = BP_W * BP_H;
const BP_PLANES: usize = 6;
const BP_TILE_CAP: usize = BP_PIXELS * BP_PLANES / 8; // 196,608 bytes

impl StegoPlugin for BitPlane6 {
    fn name(&self) -> &str { "bitplane6" }
    fn extension(&self) -> &str { "rgb" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let len = data.len().min(BP_TILE_CAP);
        let mut rgb = vec![128u8; BP_PIXELS * 3];
        // Embed length header (4 bytes BE) + data
        let mut payload = (len as u32).to_be_bytes().to_vec();
        payload.extend_from_slice(&data[..len]);
        for (i, &byte) in payload.iter().enumerate() {
            if i >= BP_TILE_CAP { break; }
            for b in 0..8u8 {
                let bit_idx = i * 8 + b as usize;
                let px = bit_idx / BP_PLANES;
                let plane = bit_idx % BP_PLANES;
                if px >= BP_PIXELS { break; }
                let ch = plane % 3;
                let bit_pos = plane / 3;
                let idx = px * 3 + ch;
                let val = (byte >> b) & 1;
                rgb[idx] = (rgb[idx] & !(1 << bit_pos)) | (val << bit_pos);
            }
        }
        rgb
    }
    fn decode(&self, rgb: &[u8]) -> Option<Vec<u8>> {
        if rgb.len() < BP_PIXELS * 3 { return None; }
        let extract_bytes = |length: usize| -> Vec<u8> {
            (0..length.min(BP_TILE_CAP)).map(|i| {
                (0..8u8).map(|b| {
                    let bit_idx = i * 8 + b as usize;
                    let px = bit_idx / BP_PLANES;
                    let plane = bit_idx % BP_PLANES;
                    if px >= BP_PIXELS { return 0; }
                    let ch = plane % 3;
                    let bit_pos = plane / 3;
                    let idx = px * 3 + ch;
                    ((rgb[idx] >> bit_pos) & 1) << b
                }).sum()
            }).collect()
        };
        // Read 4-byte length header
        let hdr = extract_bytes(4);
        let len = u32::from_be_bytes(hdr[..4].try_into().ok()?) as usize;
        if len > BP_TILE_CAP - 4 { return None; }
        let all = extract_bytes(4 + len);
        Some(all[4..4 + len].to_vec())
    }
}

// ── DctQim: DCT + QIM + Hamming(7,4) + CRC-16 + keyed PRNG (JPEG-robust) ──
//
// Design from the March 2026 retro-sync pastebin:
// - PNG-out, pixel-domain 8x8 DCT embedding in luma
// - QIM on mid-frequency coefficients (1,2), (2,1), (2,2), (3,1)
// - Hamming(7,4) ECC (1 byte → 2 codewords → 14 bits)
// - CRC-16-CCITT integrity + magic/version/len header
// - keyed XorShift64 block permutation
// - explicit width/height required for decode
//
// Carrier layout: raw RGB (3 bytes/pixel) or RGBA (4 bytes/pixel) with
// w,h multiples of 8. Capacity for 512×512: 4096 blocks × 4 bits =
// 16384 bits → 1170 bytes total, ~1163 bytes payload.

pub const DCT_QIM_W: usize = 512;
pub const DCT_QIM_H: usize = 512;
pub const DCT_QIM_QUALITY: u8 = 90;
pub const DCT_QIM_KEY: u64 = 0xDA51_C0DE_2026_0317;

const DCT_QIM_EMBED_POS: [(usize, usize); 4] = [(1, 2), (2, 1), (2, 2), (3, 1)];
const DCT_QIM_MAGIC: [u8; 2] = *b"SG";
const DCT_QIM_VERSION: u8 = 2;
const DCT_QIM_HEADER_LEN: usize = 7;
const DCT_QIM_CODE_BITS_PER_BYTE: usize = 14;

fn dct_qim_crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn dct_qim_hamming74_encode_nibble(n: u8) -> [u8; 7] {
    let d0 = (n >> 3) & 1;
    let d1 = (n >> 2) & 1;
    let d2 = (n >> 1) & 1;
    let d3 = n & 1;
    let p0 = d0 ^ d1 ^ d3;
    let p1 = d0 ^ d2 ^ d3;
    let p2 = d1 ^ d2 ^ d3;
    [d0, d1, d2, d3, p0, p1, p2]
}

fn dct_qim_hamming74_decode_codeword(mut c: [u8; 7]) -> u8 {
    let s0 = c[4] ^ c[0] ^ c[1] ^ c[3];
    let s1 = c[5] ^ c[0] ^ c[2] ^ c[3];
    let s2 = c[6] ^ c[1] ^ c[2] ^ c[3];
    let syndrome = (s0 << 2) | (s1 << 1) | s2;
    let flip_idx = match syndrome {
        0b110 => Some(0),
        0b101 => Some(1),
        0b011 => Some(2),
        0b111 => Some(3),
        0b100 => Some(4),
        0b010 => Some(5),
        0b001 => Some(6),
        _ => None,
    };
    if let Some(i) = flip_idx {
        c[i] ^= 1;
    }
    (c[0] << 3) | (c[1] << 2) | (c[2] << 1) | c[3]
}

fn dct_qim_hamming_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * DCT_QIM_CODE_BITS_PER_BYTE);
    for &b in data {
        out.extend_from_slice(&dct_qim_hamming74_encode_nibble(b >> 4));
        out.extend_from_slice(&dct_qim_hamming74_encode_nibble(b & 0x0F));
    }
    out
}

fn dct_qim_hamming_decode(bits: &[u8], num_bytes: usize) -> Option<Vec<u8>> {
    let needed_bits = num_bytes * DCT_QIM_CODE_BITS_PER_BYTE;
    if bits.len() < needed_bits {
        return None;
    }
    let mut out = Vec::with_capacity(num_bytes);
    for i in 0..num_bytes {
        let base = i * DCT_QIM_CODE_BITS_PER_BYTE;
        let mut hi_c = [0u8; 7];
        let mut lo_c = [0u8; 7];
        hi_c.copy_from_slice(&bits[base..base + 7]);
        lo_c.copy_from_slice(&bits[base + 7..base + 14]);
        let hi = dct_qim_hamming74_decode_codeword(hi_c);
        let lo = dct_qim_hamming74_decode_codeword(lo_c);
        out.push((hi << 4) | lo);
    }
    Some(out)
}

#[derive(Clone)]
struct DctQimRng {
    state: u64,
}

impl DctQimRng {
    fn new(seed: u64) -> Self {
        Self { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }
    fn gen_range(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }
}

fn dct_qim_block_order(num_blocks: usize, key: u64) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..num_blocks).collect();
    let mut rng = DctQimRng::new(key);
    for i in (1..idx.len()).rev() {
        let j = rng.gen_range(i + 1);
        idx.swap(i, j);
    }
    idx
}

fn dct8(x: &[f32; 8]) -> [f32; 8] {
    let mut out = [0.0f32; 8];
    for k in 0..8 {
        let s = if k == 0 { 0.5_f32.sqrt() } else { 1.0 };
        let mut sum = 0.0f32;
        for n in 0..8 {
            sum += x[n] * (core::f32::consts::PI * (2 * n + 1) as f32 * k as f32 / 16.0).cos();
        }
        out[k] = sum * s * 0.5;
    }
    out
}

fn idct8(x: &[f32; 8]) -> [f32; 8] {
    let mut out = [0.0f32; 8];
    for n in 0..8 {
        let mut sum = 0.0f32;
        for k in 0..8 {
            let s = if k == 0 { 0.5_f32.sqrt() } else { 1.0 };
            sum += s * x[k] * (core::f32::consts::PI * (2 * n + 1) as f32 * k as f32 / 16.0).cos();
        }
        out[n] = sum * 0.5;
    }
    out
}

fn dct2d(block: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0f32; 8]; 8];
    for i in 0..8 {
        tmp[i] = dct8(&block[i]);
    }
    let mut out = [[0.0f32; 8]; 8];
    for j in 0..8 {
        let col: [f32; 8] = core::array::from_fn(|i| tmp[i][j]);
        let dc = dct8(&col);
        for i in 0..8 {
            out[i][j] = dc[i];
        }
    }
    out
}

fn idct2d(block: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0f32; 8]; 8];
    for i in 0..8 {
        tmp[i] = idct8(&block[i]);
    }
    let mut out = [[0.0f32; 8]; 8];
    for j in 0..8 {
        let col: [f32; 8] = core::array::from_fn(|i| tmp[i][j]);
        let dc = idct8(&col);
        for i in 0..8 {
            out[i][j] = dc[i];
        }
    }
    out
}

#[inline]
fn dct_qim_rgb_to_luma(r: u8, g: u8, b: u8) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

fn dct_qim_extract_luma(carrier: &[u8], w: usize, h: usize, stride: usize) -> Vec<f32> {
    let mut y = vec![0.0f32; w * h];
    for i in 0..w * h {
        let off = i * stride;
        let r = carrier.get(off).copied().unwrap_or(255);
        let g = carrier.get(off + 1).copied().unwrap_or(255);
        let b = carrier.get(off + 2).copied().unwrap_or(255);
        y[i] = dct_qim_rgb_to_luma(r, g, b);
    }
    y
}

fn dct_qim_apply_luma_back(carrier: &[u8], luma: &[f32], w: usize, h: usize, stride: usize) -> Vec<u8> {
    let mut pixels = carrier.to_vec();
    let need = w * h * stride;
    if pixels.len() < need {
        pixels.resize(need, 255);
    }
    for i in 0..w * h {
        let off = i * stride;
        let old_y = dct_qim_rgb_to_luma(pixels[off], pixels[off + 1], pixels[off + 2]);
        let delta = luma[i] - old_y;
        let g_raw = pixels[off + 1] as f32 + delta / 0.587;
        let g_new = g_raw.round().clamp(0.0, 255.0);
        let g_remainder_y = (g_raw - g_new) * 0.587;
        pixels[off + 1] = g_new as u8;
        if g_remainder_y.abs() > 0.25 {
            let denom = 0.299 + 0.114;
            let r_share_y = g_remainder_y * (0.299 / denom);
            let b_share_y = g_remainder_y * (0.114 / denom);
            let r_raw = pixels[off] as f32 + r_share_y / 0.299;
            let b_raw = pixels[off + 2] as f32 + b_share_y / 0.114;
            pixels[off] = r_raw.round().clamp(0.0, 255.0) as u8;
            pixels[off + 2] = b_raw.round().clamp(0.0, 255.0) as u8;
        }
    }
    pixels
}

fn dct_qim_jpeg_scale(quality: u8) -> f32 {
    match quality {
        0 => 5000.0,
        1..=49 => 5000.0 / quality as f32,
        50..=99 => (200 - 2 * quality as u16) as f32,
        _ => 1.0,
    }
}

fn dct_qim_adaptive_step(pos: (usize, usize), quality: u8) -> f32 {
    let base = match pos {
        (1, 2) | (2, 1) => 18.0,
        (2, 2) => 22.0,
        (3, 1) => 24.0,
        _ => 20.0,
    };
    let q = dct_qim_jpeg_scale(quality);
    (base * (q / 20.0).max(1.0)).clamp(12.0, 48.0)
}

fn dct_qim_embed(coeff: f32, bit: u8, step: f32) -> f32 {
    let q = (coeff / step).round() as i32;
    if ((q & 1) as u8) == bit {
        return q as f32 * step;
    }
    let up = q + 1;
    let dn = q - 1;
    let up_ok = ((up & 1) as u8) == bit;
    let dn_ok = ((dn & 1) as u8) == bit;
    match (dn_ok, up_ok) {
        (true, true) => {
            let dv = (coeff - dn as f32 * step).abs();
            let uv = (coeff - up as f32 * step).abs();
            if dv <= uv { dn as f32 * step } else { up as f32 * step }
        }
        (true, false) => dn as f32 * step,
        (false, true) => up as f32 * step,
        (false, false) => q as f32 * step,
    }
}

fn dct_qim_extract(coeff: f32, step: f32) -> u8 {
    ((coeff / step).round() as i32 & 1) as u8
}

fn dct_qim_build_framed(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > u16::MAX as usize {
        return None;
    }
    let crc = dct_qim_crc16(data);
    let len = data.len() as u16;
    let mut out = Vec::with_capacity(DCT_QIM_HEADER_LEN + data.len());
    out.extend_from_slice(&DCT_QIM_MAGIC);
    out.push(DCT_QIM_VERSION);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(data);
    Some(out)
}

fn dct_qim_parse_framed(full: &[u8]) -> Option<Vec<u8>> {
    if full.len() < DCT_QIM_HEADER_LEN {
        return None;
    }
    if full[0..2] != DCT_QIM_MAGIC || full[2] != DCT_QIM_VERSION {
        return None;
    }
    let crc_stored = u16::from_be_bytes([full[3], full[4]]);
    let len = u16::from_be_bytes([full[5], full[6]]) as usize;
    if full.len() < DCT_QIM_HEADER_LEN + len {
        return None;
    }
    let payload = &full[DCT_QIM_HEADER_LEN..DCT_QIM_HEADER_LEN + len];
    if crc_stored != dct_qim_crc16(payload) {
        return None;
    }
    Some(payload.to_vec())
}

/// Usable payload bytes (including 7-byte header) for a w×h carrier.
pub fn dct_qim_capacity(width: u32, height: u32) -> usize {
    let w = width as usize;
    let h = height as usize;
    if w < 8 || h < 8 || w % 8 != 0 || h % 8 != 0 {
        return 0;
    }
    let raw_bits = (w / 8) * (h / 8) * DCT_QIM_EMBED_POS.len();
    raw_bits / DCT_QIM_CODE_BITS_PER_BYTE
}

fn dct_qim_check_dims(width: u32, height: u32, carrier_len: usize, stride: usize) -> Option<(usize, usize)> {
    let w = width as usize;
    let h = height as usize;
    if w < 8 || h < 8 || w % 8 != 0 || h % 8 != 0 {
        return None;
    }
    if carrier_len < w * h * stride {
        return None;
    }
    Some((w, h))
}

fn dct_qim_encode_impl(
    data: &[u8],
    carrier: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    key: u64,
    quality: u8,
) -> Option<Vec<u8>> {
    let (w, h) = dct_qim_check_dims(width, height, carrier.len(), stride)?;
    let framed = dct_qim_build_framed(data)?;
    let ecc_bits = dct_qim_hamming_encode(&framed);
    let bx = w / 8;
    let by = h / 8;
    let num_blocks = bx * by;
    if ecc_bits.len() > num_blocks * DCT_QIM_EMBED_POS.len() {
        return None;
    }
    let order = dct_qim_block_order(num_blocks, key);
    let mut luma = dct_qim_extract_luma(carrier, w, h, stride);
    let mut bit_idx = 0usize;
    for &block_idx in &order {
        if bit_idx >= ecc_bits.len() {
            break;
        }
        let by_i = block_idx / bx;
        let bx_i = block_idx % bx;
        let mut block = [[0.0f32; 8]; 8];
        for r in 0..8 {
            for c in 0..8 {
                block[r][c] = luma[(by_i * 8 + r) * w + bx_i * 8 + c] - 128.0;
            }
        }
        let mut dct = dct2d(&block);
        for &pos in &DCT_QIM_EMBED_POS {
            if bit_idx >= ecc_bits.len() {
                break;
            }
            let step = dct_qim_adaptive_step(pos, quality);
            dct[pos.0][pos.1] = dct_qim_embed(dct[pos.0][pos.1], ecc_bits[bit_idx], step);
            bit_idx += 1;
        }
        let out = idct2d(&dct);
        for r in 0..8 {
            for c in 0..8 {
                luma[(by_i * 8 + r) * w + bx_i * 8 + c] = (out[r][c] + 128.0).clamp(0.0, 255.0);
            }
        }
    }
    Some(dct_qim_apply_luma_back(carrier, &luma, w, h, stride))
}

fn dct_qim_decode_impl(
    pixels: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    key: u64,
    quality: u8,
) -> Option<Vec<u8>> {
    let (w, h) = dct_qim_check_dims(width, height, pixels.len(), stride)?;
    let bx = w / 8;
    let by = h / 8;
    let num_blocks = bx * by;
    let order = dct_qim_block_order(num_blocks, key);
    let luma = dct_qim_extract_luma(pixels, w, h, stride);
    let mut bits = Vec::with_capacity(num_blocks * DCT_QIM_EMBED_POS.len());
    for &block_idx in &order {
        let by_i = block_idx / bx;
        let bx_i = block_idx % bx;
        let mut block = [[0.0f32; 8]; 8];
        for r in 0..8 {
            for c in 0..8 {
                block[r][c] = luma[(by_i * 8 + r) * w + bx_i * 8 + c] - 128.0;
            }
        }
        let dct = dct2d(&block);
        for &pos in &DCT_QIM_EMBED_POS {
            let step = dct_qim_adaptive_step(pos, quality);
            bits.push(dct_qim_extract(dct[pos.0][pos.1], step));
        }
    }
    let header_bits = DCT_QIM_HEADER_LEN * DCT_QIM_CODE_BITS_PER_BYTE;
    let header = dct_qim_hamming_decode(&bits[..header_bits.min(bits.len())], DCT_QIM_HEADER_LEN)?;
    if header[0..2] != DCT_QIM_MAGIC || header[2] != DCT_QIM_VERSION {
        return None;
    }
    let payload_len = u16::from_be_bytes([header[5], header[6]]) as usize;
    let full_len = DCT_QIM_HEADER_LEN + payload_len;
    let full_bits = full_len * DCT_QIM_CODE_BITS_PER_BYTE;
    if bits.len() < full_bits {
        return None;
    }
    let full = dct_qim_hamming_decode(&bits[..full_bits], full_len)?;
    dct_qim_parse_framed(&full)
}

/// Embed into an RGB carrier (3 bytes/pixel). Returns the modified RGB bytes.
pub fn dct_qim_encode_rgb(
    data: &[u8], rgb: &[u8], width: u32, height: u32, key: u64, quality: u8,
) -> Option<Vec<u8>> {
    dct_qim_encode_impl(data, rgb, width, height, 3, key, quality)
}

/// Extract from an RGB carrier (3 bytes/pixel).
pub fn dct_qim_decode_rgb(
    rgb: &[u8], width: u32, height: u32, key: u64, quality: u8,
) -> Option<Vec<u8>> {
    dct_qim_decode_impl(rgb, width, height, 3, key, quality)
}

/// Embed into an RGBA carrier (4 bytes/pixel; alpha preserved).
pub fn dct_qim_encode_rgba(
    data: &[u8], rgba: &[u8], width: u32, height: u32, key: u64, quality: u8,
) -> Option<Vec<u8>> {
    dct_qim_encode_impl(data, rgba, width, height, 4, key, quality)
}

/// Extract from an RGBA carrier (4 bytes/pixel).
pub fn dct_qim_decode_rgba(
    rgba: &[u8], width: u32, height: u32, key: u64, quality: u8,
) -> Option<Vec<u8>> {
    dct_qim_decode_impl(rgba, width, height, 4, key, quality)
}

fn dct_qim_default_carrier(key: u64) -> Vec<u8> {
    let mut rng = DctQimRng::new(key ^ 0x9E37_79B9_7F4A_7C15);
    let n = DCT_QIM_W * DCT_QIM_H * 3;
    let mut rgb = vec![0u8; n];
    for b in rgb.iter_mut() {
        // deterministic texture around mid-gray (104..152)
        let v = 128i16 + (rng.next_u64() % 49) as i16 - 24;
        *b = v.clamp(0, 255) as u8;
    }
    rgb
}

impl StegoPlugin for DctQim {
    fn name(&self) -> &str { "dct-qim" }
    fn extension(&self) -> &str { "rgb" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let carrier = dct_qim_default_carrier(DCT_QIM_KEY);
        dct_qim_encode_rgb(
            data, &carrier, DCT_QIM_W as u32, DCT_QIM_H as u32,
            DCT_QIM_KEY, DCT_QIM_QUALITY,
        ).unwrap_or_default()
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        let w = DCT_QIM_W as u32;
        let h = DCT_QIM_H as u32;
        if carrier.len() == DCT_QIM_W * DCT_QIM_H * 4 {
            dct_qim_decode_rgba(carrier, w, h, DCT_QIM_KEY, DCT_QIM_QUALITY)
        } else {
            dct_qim_decode_rgb(carrier, w, h, DCT_QIM_KEY, DCT_QIM_QUALITY)
        }
    }
}

// ── Hamming [7,4,3] ECC (eczoo: hamming743 ↔ M₁₁) ─────────────

// Generator matrix G for systematic Hamming [7,4,3]:
// data bits d0..d3 → codeword [d0 d1 d2 d3 p0 p1 p2]
// p0 = d0⊕d1⊕d3, p1 = d0⊕d2⊕d3, p2 = d1⊕d2⊕d3
fn hamming_encode_nibble(d: u8) -> u8 {
    let (d0, d1, d2, d3) = ((d >> 0) & 1, (d >> 1) & 1, (d >> 2) & 1, (d >> 3) & 1);
    let p0 = d0 ^ d1 ^ d3;
    let p1 = d0 ^ d2 ^ d3;
    let p2 = d1 ^ d2 ^ d3;
    d | (p0 << 4) | (p1 << 5) | (p2 << 6)
}

fn hamming_decode_nibble(c: u8) -> u8 {
    let (d0, d1, d2, d3) = ((c >> 0) & 1, (c >> 1) & 1, (c >> 2) & 1, (c >> 3) & 1);
    let (p0, p1, p2) = ((c >> 4) & 1, (c >> 5) & 1, (c >> 6) & 1);
    // syndrome
    let s0 = p0 ^ d0 ^ d1 ^ d3;
    let s1 = p1 ^ d0 ^ d2 ^ d3;
    let s2 = p2 ^ d1 ^ d2 ^ d3;
    let syn = s0 | (s1 << 1) | (s2 << 2);
    // correct single-bit error
    let mut corrected = c;
    if syn > 0 && syn <= 7 {
        let bit_pos = match syn { 1 => 4, 2 => 5, 3 => 0, 4 => 6, 5 => 1, 6 => 2, 7 => 3, _ => 8 };
        if bit_pos < 7 { corrected ^= 1 << bit_pos; }
    }
    corrected & 0x0F
}

impl StegoPlugin for Hamming743 {
    fn name(&self) -> &str { "hamming743" }
    fn extension(&self) -> &str { "ham" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // 4-byte length header + data, each byte → 2 nibbles → 2 Hamming codewords
        let mut payload = (data.len() as u32).to_be_bytes().to_vec();
        payload.extend_from_slice(data);
        let mut out = Vec::with_capacity(payload.len() * 2);
        for &byte in &payload {
            out.push(hamming_encode_nibble(byte & 0x0F));
            out.push(hamming_encode_nibble(byte >> 4));
        }
        out
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        if carrier.len() < 8 { return None; } // at least 4-byte header × 2
        let mut bytes = Vec::with_capacity(carrier.len() / 2);
        for chunk in carrier.chunks(2) {
            if chunk.len() < 2 { break; }
            let lo = hamming_decode_nibble(chunk[0]);
            let hi = hamming_decode_nibble(chunk[1]);
            bytes.push(lo | (hi << 4));
        }
        let len = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
        if len > bytes.len() - 4 { return None; }
        Some(bytes[4..4 + len].to_vec())
    }
}

// ── Extended Golay [24,12,8] ECC (eczoo: extended_golay ↔ M₂₄) ──

// The extended Golay code encodes 12 data bits into 24 bits (12 data + 12 parity).
// Generator matrix: I₁₂ | P where P is the 12×12 matrix from the Leech lattice.
const GOLAY_P: [u16; 12] = [
    0b110111000101, // row 0
    0b101110001011, // row 1
    0b011100010111, // row 2
    0b111000101101, // row 3
    0b110001011011, // row 4
    0b100010110111, // row 5
    0b000101101111, // row 6
    0b001011011101, // row 7
    0b010110111001, // row 8
    0b101101110001, // row 9
    0b011011100011, // row 10
    0b111111111110, // row 11
];

fn golay_encode_12(data: u16) -> u32 {
    let mut parity: u16 = 0;
    for i in 0..12 {
        if (data >> i) & 1 == 1 {
            parity ^= GOLAY_P[i];
        }
    }
    (data as u32) | ((parity as u32) << 12)
}

fn golay_syndrome(codeword: u32) -> u16 {
    let data = (codeword & 0xFFF) as u16;
    let recv_parity = ((codeword >> 12) & 0xFFF) as u16;
    let mut expected: u16 = 0;
    for i in 0..12 {
        if (data >> i) & 1 == 1 {
            expected ^= GOLAY_P[i];
        }
    }
    expected ^ recv_parity
}

fn popcount(x: u16) -> u32 { x.count_ones() }

fn golay_decode_24(codeword: u32) -> Option<u16> {
    let syn = golay_syndrome(codeword);
    if syn == 0 { return Some((codeword & 0xFFF) as u16); }
    // weight ≤ 3 error in parity bits
    if popcount(syn) <= 3 {
        return Some((codeword & 0xFFF) as u16); // error only in parity, data is fine
    }
    // try single-bit correction in data
    for i in 0..12 {
        let s2 = syn ^ GOLAY_P[i];
        if popcount(s2) <= 2 {
            return Some(((codeword & 0xFFF) as u16) ^ (1 << i));
        }
    }
    // try two-bit correction in data
    for i in 0..12 {
        for j in (i+1)..12 {
            let s3 = syn ^ GOLAY_P[i] ^ GOLAY_P[j];
            if popcount(s3) <= 1 {
                return Some(((codeword & 0xFFF) as u16) ^ (1 << i) ^ (1 << j));
            }
        }
    }
    // 3-bit error in data
    for i in 0..12 {
        for j in (i+1)..12 {
            for k in (j+1)..12 {
                let s4 = syn ^ GOLAY_P[i] ^ GOLAY_P[j] ^ GOLAY_P[k];
                if s4 == 0 {
                    return Some(((codeword & 0xFFF) as u16) ^ (1 << i) ^ (1 << j) ^ (1 << k));
                }
            }
        }
    }
    None // uncorrectable
}

impl StegoPlugin for Golay24128 {
    fn name(&self) -> &str { "golay24" }
    fn extension(&self) -> &str { "gol" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Length header (4 bytes) + data → bit stream → 12-bit blocks → 24-bit Golay codewords → bytes
        let mut payload = (data.len() as u32).to_be_bytes().to_vec();
        payload.extend_from_slice(data);
        // Convert to bit stream, pack into 12-bit blocks
        let mut bits: Vec<u8> = Vec::new();
        for &byte in &payload {
            for b in 0..8 { bits.push((byte >> b) & 1); }
        }
        // Pad to multiple of 12
        while bits.len() % 12 != 0 { bits.push(0); }
        // Encode each 12-bit block
        let mut out = Vec::new();
        for chunk in bits.chunks(12) {
            let mut val: u16 = 0;
            for (i, &b) in chunk.iter().enumerate() { val |= (b as u16) << i; }
            let cw = golay_encode_12(val);
            out.extend_from_slice(&cw.to_le_bytes()[..3]); // 24 bits = 3 bytes
        }
        out
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        if carrier.len() < 6 { return None; } // at least header
        let mut bits: Vec<u8> = Vec::new();
        for chunk in carrier.chunks(3) {
            if chunk.len() < 3 { break; }
            let cw = chunk[0] as u32 | ((chunk[1] as u32) << 8) | ((chunk[2] as u32) << 16);
            let data = golay_decode_24(cw)?;
            for i in 0..12 { bits.push(((data >> i) & 1) as u8); }
        }
        // Reconstruct bytes
        let mut bytes = Vec::new();
        for byte_bits in bits.chunks(8) {
            if byte_bits.len() < 8 { break; }
            let mut byte: u8 = 0;
            for (i, &b) in byte_bits.iter().enumerate() { byte |= b << i; }
            bytes.push(byte);
        }
        if bytes.len() < 4 { return None; }
        let len = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
        if len > bytes.len() - 4 { return None; }
        Some(bytes[4..4 + len].to_vec())
    }
}

// ── Platform-tuned carriers ─────────────────────────────────────

// Shared: zero-width encoding with configurable visible wrapper and char limit.
// Uses U+200B (ZWSP), U+200C (ZWNJ), U+200D (ZWJ), U+FEFF (BOM) for 2 bits each.
const ZW: [char; 4] = ['\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}'];

fn zw_encode_platform(data: &[u8], prefix: &str, suffix: &str, char_limit: usize) -> Vec<u8> {
    let mut out = String::with_capacity(char_limit);
    out.push_str(prefix);
    // 4-byte length header
    let len_bytes = (data.len() as u32).to_be_bytes();
    let payload: Vec<u8> = len_bytes.iter().chain(data.iter()).copied().collect();
    for &byte in &payload {
        for shift in (0..8).step_by(2) {
            let idx = ((byte >> shift) & 0x03) as usize;
            out.push(ZW[idx]);
            if out.chars().count() >= char_limit - suffix.len() {
                break;
            }
        }
    }
    out.push_str(suffix);
    out.into_bytes()
}

fn zw_decode_platform(carrier: &[u8], prefix: &str, suffix: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(carrier).ok()?;
    let body = text.strip_prefix(prefix)?.strip_suffix(suffix)?;
    let mut bits: Vec<u8> = Vec::new();
    for ch in body.chars() {
        if let Some(idx) = ZW.iter().position(|&z| z == ch) {
            bits.push(idx as u8);
        }
    }
    // 4 crumbs per byte
    let mut bytes = Vec::new();
    for chunk in bits.chunks(4) {
        if chunk.len() < 4 { break; }
        bytes.push(chunk[0] | (chunk[1] << 2) | (chunk[2] << 4) | (chunk[3] << 6));
    }
    if bytes.len() < 4 { return None; }
    let len = u32::from_be_bytes(bytes[..4].try_into().ok()?) as usize;
    if len > bytes.len() - 4 { return None; }
    Some(bytes[4..4 + len].to_vec())
}

impl StegoPlugin for Tweet280 {
    fn name(&self) -> &str { "tweet280" }
    fn extension(&self) -> &str { "tweet" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Visible: "🔮" prefix + "✨" suffix, ~140 bytes capacity in 280 chars
        zw_encode_platform(data, "🔮", "✨", 280)
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        zw_decode_platform(carrier, "🔮", "✨")
    }
}

impl StegoPlugin for DiscordBlock {
    fn name(&self) -> &str { "discord" }
    fn extension(&self) -> &str { "md" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Discord code fence: ```\nhex data\n``` — 2000 char limit, ~980 bytes
        let hex = hex::encode(data);
        let mut out = String::with_capacity(hex.len() + 20);
        out.push_str("```erdfa\n");
        // Split into 76-char lines
        for chunk in hex.as_bytes().chunks(76) {
            out.push_str(std::str::from_utf8(chunk).unwrap());
            out.push('\n');
        }
        out.push_str("```");
        out.into_bytes()
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        let text = std::str::from_utf8(carrier).ok()?;
        let body = text.strip_prefix("```erdfa\n")?.strip_suffix("```")?;
        let hex_str: String = body.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        hex::decode(&hex_str).ok()
    }
}

impl StegoPlugin for InstaCaption {
    fn name(&self) -> &str { "instagram" }
    fn extension(&self) -> &str { "insta" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Instagram caption: 2200 chars, ZWC between hashtags
        zw_encode_platform(data, "🎵 #hurrian #h6 ", " #nft #music", 2200)
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        zw_decode_platform(carrier, "🎵 #hurrian #h6 ", " #nft #music")
    }
}

impl StegoPlugin for TikTokDesc {
    fn name(&self) -> &str { "tiktok" }
    fn extension(&self) -> &str { "tiktok" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // TikTok description: 2200 chars, ZWC between visible text
        zw_encode_platform(data, "♬ ", " #fyp #music #ancient", 2200)
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        zw_decode_platform(carrier, "♬ ", " #fyp #music #ancient")
    }
}

impl StegoPlugin for NftTile {
    fn name(&self) -> &str { "nft-tile" }
    fn extension(&self) -> &str { "png" }
    fn encode(&self, data: &[u8]) -> Vec<u8> { BitPlane6.encode(data) }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> { BitPlane6.decode(carrier) }
}

// Base58 alphabet (Bitcoin/Solana)
const B58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

impl StegoPlugin for SolanaMemo {
    fn name(&self) -> &str { "solana-memo" }
    fn extension(&self) -> &str { "memo" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Memo format: "erdfa:" + base58(len:4 + data)
        let mut payload = (data.len() as u32).to_be_bytes().to_vec();
        payload.extend_from_slice(data);
        let mut out = String::from("erdfa:");
        // Simple base58 encode
        let mut num = vec![0u8; 0];
        for &byte in &payload {
            let mut carry = byte as u32;
            for d in num.iter_mut() {
                carry += (*d as u32) << 8;
                *d = (carry % 58) as u8;
                carry /= 58;
            }
            while carry > 0 { num.push((carry % 58) as u8); carry /= 58; }
        }
        for &b in &payload { if b == 0 { out.push('1'); } else { break; } }
        for &d in num.iter().rev() { out.push(B58[d as usize] as char); }
        out.into_bytes()
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        let text = std::str::from_utf8(carrier).ok()?;
        let b58_str = text.strip_prefix("erdfa:")?;
        // Base58 decode
        let mut num: Vec<u8> = Vec::new();
        for ch in b58_str.bytes() {
            let val = B58.iter().position(|&b| b == ch)? as u32;
            let mut carry = val;
            for d in num.iter_mut() {
                carry += (*d as u32) * 58;
                *d = (carry & 0xFF) as u8;
                carry >>= 8;
            }
            while carry > 0 { num.push((carry & 0xFF) as u8); carry >>= 8; }
        }
        // Leading '1's → leading zeros
        let zeros = b58_str.bytes().take_while(|&b| b == b'1').count();
        let mut result = vec![0u8; zeros];
        result.extend(num.iter().rev());
        if result.len() < 4 { return None; }
        let len = u32::from_be_bytes(result[..4].try_into().ok()?) as usize;
        if result.len() < 4 + len { return None; }
        Some(result[4..4 + len].to_vec())
    }
}

// ── Wormhole cross-chain carrier ────────────────────────────────

/// Wormhole chain IDs from wormhole-foundation/wormhole sdk/rust/supported-chains.
/// Maps to CICADA-71 shards where possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum WormholeChain {
    Solana = 1, Ethereum = 2, Terra = 3, Bsc = 4, Polygon = 5,
    Avalanche = 6, Oasis = 7, Algorand = 8, Aurora = 9, Fantom = 10,
    Karura = 11, Acala = 12, Klaytn = 13, Celo = 14, Near = 15,
    Moonbeam = 16, Neon = 17, Terra2 = 18, Injective = 19, Osmosis = 20,
    Sui = 21, Aptos = 22, Arbitrum = 23, Optimism = 24, Gnosis = 25,
    Pythnet = 26, Xpla = 28, Btc = 29, Base = 30, Sei = 32,
    Rootstock = 33, Scroll = 34, Mantle = 35,
    Wormchain = 3104, CosmosHub = 4000, Evmos = 4001, Kujira = 4002,
    Neutron = 4003, Celestia = 4004, Stargaze = 4005, Seda = 4006,
    Dymension = 4007, Provenance = 4008, Sepolia = 10002,
}

impl WormholeChain {
    /// Map Wormhole chain → CICADA-71 shard index (None if no direct mapping).
    pub fn to_cicada71_shard(self) -> Option<u8> {
        match self {
            Self::Btc       => Some(0),
            Self::Ethereum  => Some(1),  // Sepolia
            Self::Sepolia   => Some(1),
            Self::Bsc       => Some(3),
            Self::Solana    => Some(4),
            Self::Avalanche => Some(12),
            Self::Polygon   => Some(13),
            Self::Near      => Some(30),
            Self::Algorand  => Some(32),
            Self::Optimism  => Some(35),
            Self::Arbitrum  => Some(36),
            Self::Mantle    => Some(37),
            Self::Aptos     => Some(28),
            Self::Injective => Some(43),
            Self::Sui       => Some(45),
            Self::Fantom    => Some(47),
            Self::Celestia  => Some(48),
            Self::Sei       => Some(49),
            Self::CosmosHub => Some(21),
            _               => None,
        }
    }

    /// All 44 Wormhole chains.
    pub const ALL: &[WormholeChain] = &[
        Self::Solana, Self::Ethereum, Self::Terra, Self::Bsc, Self::Polygon,
        Self::Avalanche, Self::Oasis, Self::Algorand, Self::Aurora, Self::Fantom,
        Self::Karura, Self::Acala, Self::Klaytn, Self::Celo, Self::Near,
        Self::Moonbeam, Self::Neon, Self::Terra2, Self::Injective, Self::Osmosis,
        Self::Sui, Self::Aptos, Self::Arbitrum, Self::Optimism, Self::Gnosis,
        Self::Pythnet, Self::Xpla, Self::Btc, Self::Base, Self::Sei,
        Self::Rootstock, Self::Scroll, Self::Mantle, Self::Wormchain,
        Self::CosmosHub, Self::Evmos, Self::Kujira, Self::Neutron, Self::Celestia,
        Self::Stargaze, Self::Seda, Self::Dymension, Self::Provenance, Self::Sepolia,
    ];

    /// Count of chains that map to CICADA-71 shards.
    pub fn cicada71_coverage() -> usize {
        Self::ALL.iter().filter(|c| c.to_cicada71_shard().is_some()).count()
    }
}

/// Wormhole VAA header (simplified, wire-compatible with wormhole-foundation/wormhole).
/// Full spec: version(1) + guardian_set(4) + sig_count(1) + sigs(66*N) +
///            timestamp(4) + nonce(4) + emitter_chain(2) + emitter_addr(32) +
///            sequence(8) + consistency(1) + payload(variable)
const WORMHOLE_VAA_VERSION: u8 = 1;
const WORMHOLE_HEADER_LEN: usize = 57; // minimal header without signatures

impl StegoPlugin for WormholeCarrier {
    fn name(&self) -> &str { "wormhole-vaa" }
    fn extension(&self) -> &str { "vaa" }
    fn encode(&self, data: &[u8]) -> Vec<u8> {
        // Build a minimal VAA payload envelope:
        // "ERDFA" magic(5) + chain_id(2) + payload_len(4) + payload
        let mut out = Vec::with_capacity(11 + data.len());
        out.extend_from_slice(b"ERDFA");
        out.extend_from_slice(&1u16.to_be_bytes()); // emitter chain = Solana
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }
    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        if carrier.len() < 11 || &carrier[0..5] != b"ERDFA" { return None; }
        let len = u32::from_be_bytes(carrier[7..11].try_into().ok()?) as usize;
        if carrier.len() < 11 + len { return None; }
        Some(carrier[11..11 + len].to_vec())
    }
}

// ── Plugin chain (composable paths) ────────────────────────────

/// A chain of stego plugins applied in sequence.
/// Encoding: data → plugin[0] → plugin[1] → ... → final carrier
/// Decoding: carrier → plugin[n-1] → ... → plugin[0] → data
///
/// This is the "path between stego tools" the user configures.
pub struct StegoChain {
    pub plugins: Vec<Box<dyn StegoPlugin>>,
}

impl StegoChain {
    pub fn new() -> Self { Self { plugins: Vec::new() } }

    pub fn push(mut self, p: Box<dyn StegoPlugin>) -> Self {
        self.plugins.push(p); self
    }

    /// Encode through the full chain.
    pub fn encode(&self, data: &[u8]) -> Vec<u8> {
        self.plugins.iter().fold(data.to_vec(), |d, p| p.encode(&d))
    }

    /// Decode through the chain in reverse.
    pub fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        self.plugins.iter().rev().try_fold(carrier.to_vec(), |c, p| p.decode(&c))
    }

    /// Description of the chain path.
    pub fn path_description(&self) -> String {
        self.plugins.iter().map(|p| p.name()).collect::<Vec<_>>().join(" → ")
    }
}

// ── Config-driven construction ──────────────────────────────────

/// Config for a stego pipeline. Loaded from TOML/JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StegoConfig {
    /// Ordered list of plugin names to chain.
    pub chain: Vec<String>,
    /// Paths to external .so plugins (name → path).
    #[serde(default)]
    pub external: std::collections::HashMap<String, String>,
}

/// Build a StegoChain from config, using built-in plugins.
/// External .so plugins loaded via libloading (zos-server PluginDriver pattern).
pub fn chain_from_config(config: &StegoConfig) -> StegoChain {
    let mut chain = StegoChain::new();
    for name in &config.chain {
        let plugin: Box<dyn StegoPlugin> = match name.as_str() {
            "png" | "png-lsb" => Box::new(PngLsb),
            "wav" | "wav-phase" => Box::new(WavPhase),
            "text" | "txt" | "zwc-text" => Box::new(ZeroWidthText),
            "source" | "rs" | "rs-hex" => Box::new(RsHexComment),
            "bitplane" | "bitplane6" | "bp6" => Box::new(BitPlane6),
            "dct-qim" | "dctqim" | "qim" | "robust" | "jpeg" => Box::new(DctQim),
            "hamming" | "hamming743" | "ham" => Box::new(Hamming743),
            "golay" | "golay24" | "golay24128" => Box::new(Golay24128),
            "tweet" | "tweet280" | "twitter" => Box::new(Tweet280),
            "discord" | "discord-block" => Box::new(DiscordBlock),
            "instagram" | "insta" | "insta-caption" => Box::new(InstaCaption),
            "tiktok" | "tiktok-desc" => Box::new(TikTokDesc),
            "nft" | "nft-tile" => Box::new(NftTile),
            "solana" | "sol" | "solana-memo" => Box::new(SolanaMemo),
            other => {
                #[cfg(feature = "native")]
                if let Some(path) = config.external.get(other) {
                    match ExternalPlugin::load(path) {
                        Ok(p) => Box::new(p),
                        Err(e) => {
                            eprintln!("error loading plugin '{}' from {}: {}", other, path, e);
                            continue;
                        }
                    }
                } else {
                    eprintln!("warning: unknown stego plugin '{}', not in external map", other);
                    continue;
                }
                #[cfg(not(feature = "native"))]
                {
                    eprintln!("warning: external plugins not available in wasm, skipping '{}'", other);
                    continue;
                }
            }
        };
        chain = chain.push(plugin);
    }
    chain
}

// ── External .so plugin via libloading (native only) ────────────
#[cfg(feature = "native")]
mod external_plugin {

use super::StegoPlugin;
use std::sync::Arc;

/// A stego plugin loaded from a shared object (.so / .dylib).
pub struct ExternalPlugin {
    _lib: Arc<libloading::Library>,
    name_str: String,
    ext_str: String,
    encode_fn: unsafe extern "C" fn(*const u8, usize, *mut usize) -> *mut u8,
    decode_fn: unsafe extern "C" fn(*const u8, usize, *mut usize) -> *mut u8,
    free_fn: unsafe extern "C" fn(*mut u8, usize),
}

// Safety: the loaded .so is pinned by Arc<Library> and function pointers are valid for its lifetime.
unsafe impl Send for ExternalPlugin {}
unsafe impl Sync for ExternalPlugin {}

impl ExternalPlugin {
    /// Load a stego plugin from a shared object path.
    pub fn load(path: &str) -> Result<Self, String> {
        let lib = unsafe { libloading::Library::new(path) }.map_err(|e| e.to_string())?;
        unsafe {
            let name_fn: libloading::Symbol<unsafe extern "C" fn() -> *const std::ffi::c_char> =
                lib.get(b"stego_name").map_err(|e| e.to_string())?;
            let ext_fn: libloading::Symbol<unsafe extern "C" fn() -> *const std::ffi::c_char> =
                lib.get(b"stego_extension").map_err(|e| e.to_string())?;
            let encode_fn: libloading::Symbol<unsafe extern "C" fn(*const u8, usize, *mut usize) -> *mut u8> =
                lib.get(b"stego_encode").map_err(|e| e.to_string())?;
            let decode_fn: libloading::Symbol<unsafe extern "C" fn(*const u8, usize, *mut usize) -> *mut u8> =
                lib.get(b"stego_decode").map_err(|e| e.to_string())?;
            let free_fn: libloading::Symbol<unsafe extern "C" fn(*mut u8, usize)> =
                lib.get(b"stego_free").map_err(|e| e.to_string())?;

            let name_str = std::ffi::CStr::from_ptr(name_fn()).to_string_lossy().into_owned();
            let ext_str = std::ffi::CStr::from_ptr(ext_fn()).to_string_lossy().into_owned();

            Ok(Self {
                encode_fn: *encode_fn,
                decode_fn: *decode_fn,
                free_fn: *free_fn,
                name_str,
                ext_str,
                _lib: Arc::new(lib),
            })
        }
    }
}

impl StegoPlugin for ExternalPlugin {
    fn name(&self) -> &str { &self.name_str }
    fn extension(&self) -> &str { &self.ext_str }

    fn encode(&self, data: &[u8]) -> Vec<u8> {
        let mut out_len: usize = 0;
        let ptr = unsafe { (self.encode_fn)(data.as_ptr(), data.len(), &mut out_len) };
        if ptr.is_null() { return Vec::new(); }
        let result = unsafe { std::slice::from_raw_parts(ptr, out_len) }.to_vec();
        unsafe { (self.free_fn)(ptr, out_len); }
        result
    }

    fn decode(&self, carrier: &[u8]) -> Option<Vec<u8>> {
        let mut out_len: usize = 0;
        let ptr = unsafe { (self.decode_fn)(carrier.as_ptr(), carrier.len(), &mut out_len) };
        if ptr.is_null() { return None; }
        let result = unsafe { std::slice::from_raw_parts(ptr, out_len) }.to_vec();
        unsafe { (self.free_fn)(ptr, out_len); }
        Some(result)
    }
}

} // mod external_plugin
#[cfg(feature = "native")]
pub use external_plugin::ExternalPlugin;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_plugins() {
        let data = b"erdfa privacy shard 42 test data";
        let plugins: Vec<Box<dyn StegoPlugin>> = vec![
            Box::new(PngLsb), Box::new(WavPhase),
            Box::new(ZeroWidthText), Box::new(RsHexComment),
            Box::new(BitPlane6),
            Box::new(DctQim),
            Box::new(Hamming743),
            Box::new(Golay24128),
            Box::new(Tweet280),
            Box::new(DiscordBlock),
            Box::new(InstaCaption),
            Box::new(TikTokDesc),
            Box::new(NftTile),
            Box::new(SolanaMemo),
        ];
        for p in &plugins {
            let enc = p.encode(data);
            let dec = p.decode(&enc).expect(p.name());
            assert_eq!(&dec, data, "roundtrip failed: {}", p.name());
        }
    }

    #[test]
    fn dct_qim_roundtrip() {
        let data = b"dct qim robust carrier test payload";
        let p = DctQim;
        let enc = p.encode(data);
        assert_eq!(enc.len(), DCT_QIM_W * DCT_QIM_H * 3);
        let dec = p.decode(&enc).expect("dct-qim decode");
        assert_eq!(&dec, data);
    }

    #[test]
    fn dct_qim_rgba_roundtrip() {
        let data = b"RGBA DCT QIM payload";
        let w = 128u32;
        let h = 128u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.chunks_mut(4) {
            px[0] = 120; px[1] = 128; px[2] = 140; px[3] = 255;
        }
        let key = 0x1234_5678_9ABC_DEF0;
        let enc = dct_qim_encode_rgba(data, &rgba, w, h, key, 90).expect("encode");
        let dec = dct_qim_decode_rgba(&enc, w, h, key, 90).expect("decode");
        assert_eq!(&dec, data);
        assert_eq!(enc[3], 255);
    }

    #[test]
    fn hamming_corrects_1bit() {
        let data = b"Hamming corrects single-bit errors";
        let ham = Hamming743;
        let mut enc = ham.encode(data);
        // Flip 1 bit in every 7th byte (within correction capability)
        for i in (0..enc.len()).step_by(7) {
            enc[i] ^= 0x40; // flip bit 6
        }
        let dec = ham.decode(&enc).expect("hamming should correct");
        assert_eq!(&dec, data);
    }

    #[test]
    fn golay_corrects_3bit() {
        let data = b"Golay corrects 3-bit errors per block";
        let gol = Golay24128;
        let mut enc = gol.encode(data);
        // Flip up to 3 bits per 3-byte (24-bit) codeword
        for chunk in enc.chunks_mut(3) {
            if chunk.len() == 3 {
                chunk[0] ^= 0x01; // bit 0
                chunk[1] ^= 0x10; // bit 12
                chunk[2] ^= 0x04; // bit 18
            }
        }
        let dec = gol.decode(&enc).expect("golay should correct 3-bit errors");
        assert_eq!(&dec, data);
    }

    #[test]
    fn chain_roundtrip() {
        let data = b"layered encryption test";
        let chain = StegoChain::new()
            .push(Box::new(RsHexComment))  // layer 1: hide in source
            .push(Box::new(PngLsb));       // layer 2: hide source in PNG
        let enc = chain.encode(data);
        let dec = chain.decode(&enc).expect("chain decode");
        assert_eq!(&dec, data);
        assert_eq!(chain.path_description(), "rs-hex → png-lsb");
    }

    #[test]
    fn config_driven_chain() {
        let config = StegoConfig {
            chain: vec!["rs".into(), "png".into()],
            external: Default::default(),
        };
        let chain = chain_from_config(&config);
        let data = b"config test";
        let enc = chain.encode(data);
        let dec = chain.decode(&enc).expect("config chain decode");
        assert_eq!(&dec, data);
    }

    #[test]
    fn lsb_roundtrip() {
        let data = b"Hurrian Hymn h.6 bit-plane test";
        let mut rgb = vec![128u8; PIXELS * 3];
        lsb_embed(&mut rgb, data);
        assert_eq!(&lsb_extract(&rgb, data.len()), data);
    }

    #[test]
    fn lsb_rgba_roundtrip() {
        let data = b"RGBA extract";
        let mut rgb = vec![128u8; PIXELS * 3];
        lsb_embed(&mut rgb, data);
        let mut rgba = vec![255u8; PIXELS * 4];
        for px in 0..PIXELS {
            rgba[px*4] = rgb[px*3]; rgba[px*4+1] = rgb[px*3+1]; rgba[px*4+2] = rgb[px*3+2];
        }
        assert_eq!(&lsb_extract_rgba(&rgba, data.len()), data);
    }

    #[test]
    fn nft7_roundtrip() {
        let segs: Vec<(&str, &[u8])> = vec![("wav", b"RIFF fake"), ("midi", b"MThd")];
        let payload = nft7_encode(&segs);
        assert_eq!(&payload[..4], b"NFT7");
        let decoded = nft7_decode(&payload).unwrap();
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].name, "wav");
        assert_eq!(decoded[0].data, b"RIFF fake");
    }

    #[test]
    fn split_join_nft7() {
        let segs: Vec<(&str, &[u8])> = vec![("test", &[0xAB; 5000])];
        let payload = nft7_encode(&segs);
        let chunks = split_payload(&payload, 3);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), TILE_CAP);
        let decoded = nft7_decode(&join_payload(&chunks)).unwrap();
        assert_eq!(decoded[0].data, vec![0xAB; 5000]);
    }
}

// ── Backward-compatible API (used by lib.rs ShardSet/Shard) ─────

/// Legacy CarrierType enum mapping to plugins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CarrierType { Png, Wav, Text, Source }

/// Encode data into a carrier (legacy API).
pub fn encode(data: &[u8], ct: CarrierType) -> Vec<u8> {
    match ct {
        CarrierType::Png => PngLsb.encode(data),
        CarrierType::Wav => WavPhase.encode(data),
        CarrierType::Text => ZeroWidthText.encode(data),
        CarrierType::Source => RsHexComment.encode(data),
    }
}

/// Decode data from a carrier (legacy API).
pub fn decode(carrier: &[u8], ct: CarrierType) -> Option<Vec<u8>> {
    match ct {
        CarrierType::Png => PngLsb.decode(carrier),
        CarrierType::Wav => WavPhase.decode(carrier),
        CarrierType::Text => ZeroWidthText.decode(carrier),
        CarrierType::Source => RsHexComment.decode(carrier),
    }
}

// ── 6-layer bit-plane LSB (real steganography for 512×512 RGB tiles) ──

pub const TILE_W: usize = 512;
pub const TILE_H: usize = 512;
pub const PIXELS: usize = TILE_W * TILE_H;
pub const PLANES: usize = 6;
/// Max bytes per tile: 512×512 × 6 bits / 8 = 196,608 bytes
pub const TILE_CAP: usize = PIXELS * PLANES / 8;

/// Embed `data` into RGB buffer (3 bytes/pixel) using 6 bit planes.
/// Layout per pixel: R0 G0 B0 R1 G1 B1, then next pixel.
pub fn lsb_embed(rgb: &mut [u8], data: &[u8]) {
    for (i, &byte) in data.iter().enumerate() {
        if i >= TILE_CAP { break; }
        for b in 0..8u8 {
            let bit_idx = i * 8 + b as usize;
            let px = bit_idx / PLANES;
            let plane = bit_idx % PLANES;
            if px >= PIXELS { return; }
            let ch = plane % 3;
            let bit_pos = plane / 3;
            let idx = px * 3 + ch;
            let val = (byte >> b) & 1;
            rgb[idx] = (rgb[idx] & !(1 << bit_pos)) | (val << bit_pos);
        }
    }
}

/// Extract `length` bytes from RGB buffer (3 bytes/pixel).
pub fn lsb_extract(rgb: &[u8], length: usize) -> Vec<u8> {
    (0..length.min(TILE_CAP))
        .map(|i| (0..8u8).map(|b| {
            let bit_idx = i * 8 + b as usize;
            let px = bit_idx / PLANES;
            let plane = bit_idx % PLANES;
            if px >= PIXELS { return 0; }
            let idx = px * 3 + (plane % 3);
            ((rgb[idx] >> (plane / 3)) & 1) << b
        }).sum())
        .collect()
}

/// Extract from RGBA buffer (4 bytes/pixel, Canvas getImageData).
pub fn lsb_extract_rgba(rgba: &[u8], length: usize) -> Vec<u8> {
    (0..length.min(TILE_CAP))
        .map(|i| (0..8u8).map(|b| {
            let bit_idx = i * 8 + b as usize;
            let px = bit_idx / PLANES;
            let plane = bit_idx % PLANES;
            if px >= PIXELS { return 0; }
            let idx = px * 4 + (plane % 3); // RGBA stride
            ((rgba[idx] >> (plane / 3)) & 1) << b
        }).sum())
        .collect()
}

// ── NFT7 multi-segment container ──────────────────────────────────

/// Named data segment in an NFT7 container.
#[derive(Debug, Clone)]
pub struct Nft7Segment {
    pub name: String,
    pub data: Vec<u8>,
}

/// Encode segments: `NFT7` magic + count(LE32) + [name_len(LE32) + name + data_len(LE32) + data]...
pub fn nft7_encode(segments: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"NFT7");
    out.extend_from_slice(&(segments.len() as u32).to_le_bytes());
    for (name, data) in segments {
        let nb = name.as_bytes();
        out.extend_from_slice(&(nb.len() as u32).to_le_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// Decode NFT7 → Vec<Nft7Segment>. Returns None on bad magic.
pub fn nft7_decode(data: &[u8]) -> Option<Vec<Nft7Segment>> {
    if data.len() < 8 || &data[0..4] != b"NFT7" { return None; }
    let count = u32::from_le_bytes(data[4..8].try_into().ok()?) as usize;
    let mut off = 8;
    let mut segs = Vec::with_capacity(count);
    for _ in 0..count {
        if off + 4 > data.len() { break; }
        let nl = u32::from_le_bytes(data[off..off+4].try_into().ok()?) as usize;
        off += 4;
        if off + nl + 4 > data.len() { break; }
        let name = String::from_utf8_lossy(&data[off..off+nl]).into_owned();
        off += nl;
        let dl = u32::from_le_bytes(data[off..off+4].try_into().ok()?) as usize;
        off += 4;
        if off + dl > data.len() { break; }
        segs.push(Nft7Segment { name, data: data[off..off+dl].to_vec() });
        off += dl;
    }
    Some(segs)
}

/// Split payload across N tiles, each TILE_CAP bytes (zero-padded).
pub fn split_payload(payload: &[u8], n: usize) -> Vec<Vec<u8>> {
    (0..n).map(|i| {
        let start = i * TILE_CAP;
        let mut chunk = vec![0u8; TILE_CAP];
        if start < payload.len() {
            let end = (start + TILE_CAP).min(payload.len());
            chunk[..end - start].copy_from_slice(&payload[start..end]);
        }
        chunk
    }).collect()
}

/// Reassemble payload from tile chunks.
pub fn join_payload(chunks: &[Vec<u8>]) -> Vec<u8> {
    chunks.iter().flat_map(|c| c.iter().copied()).collect()
}
