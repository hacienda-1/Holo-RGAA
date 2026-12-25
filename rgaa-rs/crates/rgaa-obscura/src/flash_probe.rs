//! Flash analysis of animated GIFs (issue #273, RGAA 13.7 — GIF part).
//!
//! WCAG general flash threshold: no more than three flashes in any one-second period,
//! where a flash is a pair of opposing changes in relative luminance on a sufficiently
//! large area (21 824 px, the figure the issue fixes). Per consecutive pair of frames we
//! count the pixels whose relative luminance moved by at least [`LUMINANCE_STEP`], sign
//! the transition by whether those pixels got brighter or darker, keep the transitions
//! covering at least [`MIN_FLASH_AREA_PX`], and count each **reversal of sign** between
//! successive kept transitions as one flash. The answer is the highest count inside any
//! one-second window of the animation's timeline.
//!
//! APNG is analysed the same way, from the composited frames of the `image` crate.
//!
//! In an audit, [`FLASH_HOOK`] collects the page's GIF/PNG images *inside* Obscura (so its
//! SSRF guard applies to every fetch) and [`flash_finding`] turns the observation into a
//! 13.7 verdict: `fail` with the evidence when a medium exceeds the threshold, `review`
//! ("animation détectée") when CSS or script animation is present, silence otherwise.
//!
//! Known limits, kept explicit: video is **not** analysed (it would need ffmpeg), CSS and
//! script animation are only detected, never measured; a clean report never proves
//! conformity (the mechanism stays `partial` and never emits `pass`).

use std::io::Cursor;

use base64::Engine;
use rgaa_rules::script_hooks::{PartialProbeStatus, RedirectFinding};

/// Minimum relative-luminance change (0..1) for a pixel to count as changed.
pub const LUMINANCE_STEP: f64 = 0.1;
/// Minimum changed area for a transition to count toward a flash.
pub const MIN_FLASH_AREA_PX: u32 = 21_824;
/// More flashes than this in any one second exceeds the threshold.
pub const MAX_FLASHES_PER_SECOND: u32 = 3;

const MAX_ENCODED_BYTES: usize = 16 * 1024 * 1024;
// Budget the dominant pixel buffers together: two RGBA canvases (including
// restore-previous), two f64 luminance buffers, and the decoder's RGBA output
// and indexed scratch. Round up from 29 bytes/pixel for scratch growth.
const MAX_PIXEL_BUFFER_BYTES: usize = 64 * 1024 * 1024;
const MAX_PIXELS: usize = MAX_PIXEL_BUFFER_BYTES / 32;
const MAX_PIXEL_WORK: usize = 100_000_000;
const MAX_FRAMES: usize = 10_000;

/// Result of analysing one GIF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashReport {
    pub frames: usize,
    /// Highest flash count inside any one-second window.
    pub max_flashes_per_second: u32,
    /// Largest changed area between two consecutive frames, in pixels.
    pub max_changed_area_px: u32,
    /// Pixels of the decoded canvas, to scale the changed area to the displayed size.
    pub canvas_px: u32,
}

impl FlashReport {
    #[must_use]
    pub fn exceeds_threshold(&self) -> bool {
        self.max_flashes_per_second > MAX_FLASHES_PER_SECOND
    }
}

fn relative_luminance(r: u8, g: u8, b: u8) -> f64 {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn checked_pixels(width: usize, height: usize, kind: &str) -> Result<usize, String> {
    width
        .checked_mul(height)
        .filter(|&pixels| (1..=MAX_PIXELS).contains(&pixels))
        .ok_or_else(|| format!("GIF {kind} dimensions exceed analysis limits"))
}

fn reserve<T>(buffer: &mut Vec<T>, additional: usize) -> Result<(), String> {
    buffer
        .try_reserve(additional)
        .map_err(|_| "could not allocate GIF analysis buffer".to_owned())
}

/// Analyses an animated GIF.
///
/// # Errors
/// Fails on decode or allocation errors, invalid dimensions, or when the GIF
/// exceeds the encoded size, pixel buffer, frame count, or cumulative work limits.
pub fn analyze_gif(bytes: &[u8]) -> Result<FlashReport, String> {
    analyze_with_work_budget(bytes, MAX_PIXEL_WORK)
}

fn analyze_with_work_budget(
    bytes: &[u8],
    mut remaining_work: usize,
) -> Result<FlashReport, String> {
    if bytes.len() > MAX_ENCODED_BYTES {
        return Err("GIF encoded size exceeds analysis limit".to_owned());
    }

    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(Cursor::new(bytes))
        .map_err(|e| format!("not a decodable GIF: {e}"))?;
    let (w, h) = (usize::from(decoder.width()), usize::from(decoder.height()));
    let canvas_pixels = checked_pixels(w, h, "logical screen")?;
    let mut canvas = Vec::new();
    reserve(&mut canvas, canvas_pixels)?;
    canvas.resize(canvas_pixels, [0u8; 4]);
    let mut rgba = Vec::new();
    let mut counter = FlashCounter::default();

    while let Some(frame) = decoder
        .next_frame_info()
        .map_err(|e| format!("GIF frame error: {e}"))?
    {
        if counter.frames == MAX_FRAMES {
            return Err("GIF frame count exceeds analysis limit".to_owned());
        }
        let (fl, ft) = (usize::from(frame.left), usize::from(frame.top));
        let (fw, fh) = (usize::from(frame.width), usize::from(frame.height));
        let (delay, dispose) = (frame.delay, frame.dispose);
        let frame_pixels = checked_pixels(fw, fh, "frame")?;
        // Even a tiny frame requires scanning the whole logical canvas.
        remaining_work = remaining_work
            .checked_sub(canvas_pixels + frame_pixels)
            .ok_or_else(|| "GIF cumulative pixel work exceeds analysis limit".to_owned())?;

        let rgba_len = frame_pixels * 4;
        rgba.clear();
        if rgba.capacity() < rgba_len {
            // Keep the reusable frame buffer within the checked pixel budget.
            rgba.try_reserve_exact(rgba_len)
                .map_err(|_| "could not allocate GIF frame buffer".to_owned())?;
        }
        rgba.resize(rgba_len, 0);
        decoder
            .read_into_buffer(&mut rgba)
            .map_err(|e| format!("GIF frame error: {e}"))?;

        let restore = if dispose == gif::DisposalMethod::Previous {
            let mut before = Vec::new();
            reserve(&mut before, canvas_pixels)?;
            before.extend_from_slice(&canvas);
            Some(before)
        } else {
            None
        };
        for y in 0..fh {
            for x in 0..fw {
                let src = &rgba[(y * fw + x) * 4..(y * fw + x) * 4 + 4];
                if src[3] != 0 && ft + y < h && fl + x < w {
                    canvas[(ft + y) * w + fl + x] = [src[0], src[1], src[2], 255];
                }
            }
        }
        let mut lum = Vec::new();
        reserve(&mut lum, canvas_pixels)?;
        lum.extend(canvas.iter().map(|p| relative_luminance(p[0], p[1], p[2])));
        counter.push(lum, u64::from(delay.max(1)) * 10)?;
        if let Some(before) = restore {
            canvas = before;
        } else if dispose == gif::DisposalMethod::Background {
            for y in 0..fh {
                for x in 0..fw {
                    if ft + y < h && fl + x < w {
                        canvas[(ft + y) * w + fl + x] = [0, 0, 0, 0];
                    }
                }
            }
        }
    }
    counter.finish()
}

/// Per-frame flash bookkeeping shared by the GIF and APNG decoders.
#[derive(Default)]
struct FlashCounter {
    previous: Option<Vec<f64>>,
    time_ms: u64,
    frames: usize,
    max_area: u32,
    canvas_px: u32,
    // (timestamp in ms, sign) of each kept transition.
    kept: Vec<(u64, i8)>,
}

impl FlashCounter {
    /// Records one displayed frame (relative luminance per canvas pixel) shown for `delay_ms`.
    fn push(&mut self, lum: Vec<f64>, delay_ms: u64) -> Result<(), String> {
        self.frames += 1;
        self.canvas_px = u32::try_from(lum.len()).unwrap_or(u32::MAX);
        if let Some(prev) = &self.previous {
            let (mut up, mut down) = (0u32, 0u32);
            for (a, b) in prev.iter().zip(&lum) {
                let d = b - a;
                if d >= LUMINANCE_STEP {
                    up += 1;
                } else if d <= -LUMINANCE_STEP {
                    down += 1;
                }
            }
            let area = up + down;
            self.max_area = self.max_area.max(area);
            if area >= MIN_FLASH_AREA_PX {
                reserve(&mut self.kept, 1)?;
                self.kept
                    .push((self.time_ms, if up >= down { 1 } else { -1 }));
            }
        }
        self.previous = Some(lum);
        self.time_ms += delay_ms;
        Ok(())
    }

    fn finish(self) -> Result<FlashReport, String> {
        // One flash per sign reversal between successive kept transitions.
        let mut reversals = Vec::new();
        reserve(&mut reversals, self.kept.len())?;
        reversals.extend(
            self.kept
                .windows(2)
                .filter(|pair| pair[0].1 != pair[1].1)
                .map(|pair| pair[1].0),
        );
        let max_flashes_per_second = reversals
            .iter()
            .enumerate()
            .map(|(i, start)| {
                reversals[i..]
                    .iter()
                    .take_while(|t| **t < start + 1000)
                    .count() as u32
            })
            .max()
            .unwrap_or(0);
        Ok(FlashReport {
            frames: self.frames,
            max_flashes_per_second,
            max_changed_area_px: self.max_area,
            canvas_px: self.canvas_px,
        })
    }
}

/// Analyses a PNG: an APNG frame by frame, a still PNG as one frame (never a flash).
///
/// # Errors
/// Fails on decode errors or when the image exceeds the size, frame or work limits.
pub fn analyze_apng(bytes: &[u8]) -> Result<FlashReport, String> {
    use image::{AnimationDecoder, ImageDecoder};

    if bytes.len() > MAX_ENCODED_BYTES {
        return Err("PNG encoded size exceeds analysis limit".to_owned());
    }
    let decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("not a decodable PNG: {e}"))?;
    let (w, h) = decoder.dimensions();
    let canvas_pixels = checked_pixels(w as usize, h as usize, "canvas")?;
    if !decoder.is_apng().map_err(|e| format!("PNG error: {e}"))? {
        return FlashCounter {
            frames: 1,
            ..FlashCounter::default()
        }
        .finish();
    }
    let mut remaining_work = MAX_PIXEL_WORK;
    let mut counter = FlashCounter::default();
    let frames = decoder
        .apng()
        .map_err(|e| format!("APNG error: {e}"))?
        .into_frames();
    for frame in frames {
        if counter.frames == MAX_FRAMES {
            return Err("APNG frame count exceeds analysis limit".to_owned());
        }
        remaining_work = remaining_work
            .checked_sub(canvas_pixels)
            .ok_or_else(|| "APNG cumulative pixel work exceeds analysis limit".to_owned())?;
        let frame = frame.map_err(|e| format!("APNG frame error: {e}"))?;
        let (numer, denom) = frame.delay().numer_denom_ms();
        let delay_ms = u64::from((numer / denom.max(1)).max(10));
        let mut lum = Vec::new();
        reserve(&mut lum, canvas_pixels)?;
        // Frames come composited on the full canvas; transparent pixels show the page (black here).
        lum.extend(frame.buffer().pixels().map(|p| {
            if p[3] == 0 {
                0.0
            } else {
                relative_luminance(p[0], p[1], p[2])
            }
        }));
        counter.push(lum, delay_ms)?;
    }
    counter.finish()
}

/// Analyses an animated image, picking the decoder from its signature (GIF or PNG/APNG).
///
/// # Errors
/// Fails on an unknown format or any error of [`analyze_gif`] / [`analyze_apng`].
pub fn analyze_media(bytes: &[u8]) -> Result<FlashReport, String> {
    if bytes.starts_with(b"GIF8") {
        analyze_gif(bytes)
    } else if bytes.starts_with(b"\x89PNG") {
        analyze_apng(bytes)
    } else {
        Err("neither a GIF nor a PNG".to_owned())
    }
}

/// How long the page is left alone after load for the media fetches to finish.
pub const FLASH_OBSERVATION_MS: u64 = 3_000;
/// Upper bound of one read: at most [`MAX_MEDIA`] images of 2 MiB, base64-encoded.
pub const MAX_FLASH_SNAPSHOT_BYTES: usize = 24 * 1024 * 1024;
const MAX_MEDIA: usize = 8;

/// Init script: once the DOM exists, fetches every GIF/PNG `<img>` (at most 8, 2 MiB
/// each) into `window.__rgaaFlash`, and records script animations (`Element.animate`).
/// `data:` URLs are passed through as is: Obscura 0.2.4's `fetch` refuses them.
pub const FLASH_HOOK: &str = r#"
(() => {
  const st = { media: [], seen: new Set(), imgs: new Map(), script_animation: false };
  window.__rgaaFlash = st;
  try {
    const animate = Element.prototype.animate;
    if (animate) Element.prototype.animate = function (...a) { st.script_animation = true; return animate.apply(this, a); };
  } catch (e) {}
  const MAX = 8, MAX_BYTES = 2 * 1024 * 1024;
  const grab = () => {
    for (const img of document.querySelectorAll('img')) {
      const url = img.currentSrc || img.src || '';
      if (!url || st.seen.has(url) || st.seen.size >= MAX) continue;
      const data = /^data:image\/(gif|png|apng)[;,]/i.test(url);
      if (!data && !/\.(gif|a?png)(?:[?#]|$)/i.test(url)) continue;
      st.seen.add(url);
      st.imgs.set(url, img);
      if (data) { st.media.push(url.length > MAX_BYTES * 2 ? { url: url.slice(0, 80), error: 'too large' } : { url }); continue; }
      const entry = { url, pending: true };
      st.media.push(entry);
      fetch(url).then(r => r.arrayBuffer()).then(buf => {
        if (buf.byteLength > MAX_BYTES) throw new Error('too large');
        const bytes = new Uint8Array(buf);
        let bin = '';
        for (let i = 0; i < bytes.length; i += 32768) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 32768));
        entry.b64 = btoa(bin);
      }).catch(e => { entry.error = String(e); }).finally(() => { delete entry.pending; });
    }
  };
  document.addEventListener('DOMContentLoaded', grab);
  window.addEventListener('load', grab);
})();
"#;

/// Read script: the collected media with their displayed size, plus whether a stylesheet or a `style` attribute
/// declares a CSS animation (`@keyframes`, `animation-*`).
pub const FLASH_READ: &str = r#"
(() => {
  const st = window.__rgaaFlash || { media: [], script_animation: false };
  let css = !!document.querySelector('[style*="animation"]');
  for (const sheet of document.styleSheets) {
    if (css) break;
    try { css = [...sheet.cssRules].some(r => /@keyframes|animation(-name)?\s*:/i.test(r.cssText)); } catch (e) {}
  }
  // Displayed size of each medium (0 when hidden): the flash area is judged as shown.
  const media = st.media.map(m => {
    const img = st.imgs && st.imgs.get(m.url);
    let w = 0, h = 0;
    try {
      const r = img.getBoundingClientRect(), s = getComputedStyle(img);
      if (s.display !== 'none' && s.visibility !== 'hidden') { w = r.width; h = r.height; }
    } catch (e) {}
    return Object.assign({}, m, { w, h });
  });
  return JSON.stringify({ media, css_animation: css, script_animation: !!st.script_animation });
})()
"#;

fn media_bytes(entry: &serde_json::Value) -> Option<Vec<u8>> {
    let b64 = match entry.get("b64").and_then(serde_json::Value::as_str) {
        Some(b64) => b64,
        None => {
            let url = entry.get("url")?.as_str()?;
            let (head, payload) = url.strip_prefix("data:")?.split_once(',')?;
            if !head.ends_with(";base64") {
                return None;
            }
            payload
        }
    };
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

fn short(url: &str) -> &str {
    if url.starts_with("data:") {
        return "image data:";
    }
    let end = url
        .char_indices()
        .nth(200)
        .map_or(url.len(), |(index, _)| index);
    &url[..end]
}

/// The largest changed area scaled to the size the page displays the medium at; `None`
/// without a displayed size (a hidden image never fails).
fn displayed_area(report: &FlashReport, entry: &serde_json::Value) -> Option<f64> {
    let size = |key| entry.get(key).and_then(serde_json::Value::as_f64);
    let displayed = size("w")? * size("h")?;
    (report.canvas_px > 0)
        .then(|| f64::from(report.max_changed_area_px) * displayed / f64::from(report.canvas_px))
}

/// Turns the bridge's `{"at_load": .., "after": ..}` into a 13.7 finding (spec §7.2):
/// `Fail` naming each medium over the threshold, `NeedsReview` ("animation détectée")
/// when only CSS or script animation is seen, `None` otherwise so that 13.7 keeps the
/// pipeline's fallback. Never a pass: a quiet page proves nothing about video or canvas.
#[must_use]
pub fn flash_finding(observation: &serde_json::Value) -> Option<RedirectFinding> {
    let after = observation.get("after")?;
    let over: Vec<String> = after
        .get("media")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_MEDIA)
        .filter_map(|entry| {
            let report = analyze_media(&media_bytes(entry)?).ok()?;
            let area = displayed_area(&report, entry)?;
            (report.exceeds_threshold() && area >= f64::from(MIN_FLASH_AREA_PX)).then(|| {
                format!(
                    "{} : {} flashs par seconde, surface affichée {} px",
                    short(
                        entry
                            .get("url")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                    ),
                    report.max_flashes_per_second,
                    area.round()
                )
            })
        })
        .collect();
    if !over.is_empty() {
        return Some(RedirectFinding {
            status: PartialProbeStatus::Fail,
            details: format!(
                "Flashs au-delà du seuil général (plus de {MAX_FLASHES_PER_SECOND} par seconde sur au moins {MIN_FLASH_AREA_PX} px) : {}",
                over.join(" ; ")
            ),
        });
    }
    let flag = |key: &str| after.get(key).and_then(serde_json::Value::as_bool) == Some(true);
    let kinds: Vec<&str> = [("css_animation", "CSS"), ("script_animation", "script")]
        .into_iter()
        .filter(|(key, _)| flag(key))
        .map(|(_, kind)| kind)
        .collect();
    (!kinds.is_empty()).then(|| RedirectFinding {
        status: PartialProbeStatus::NeedsReview,
        details: format!(
            "animation détectée ({}) : fréquence et surface des flashs à vérifier manuellement",
            kinds.join(", ")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a `side`×`side` GIF alternating black/white every `delay_cs` centiseconds.
    fn alternating(side: u16, frames: usize, delay_cs: u16) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let palette = [0, 0, 0, 255, 255, 255];
            let mut enc = gif::Encoder::new(&mut out, side, side, &palette).unwrap();
            for i in 0..frames {
                let mut frame = gif::Frame {
                    width: side,
                    height: side,
                    delay: delay_cs,
                    buffer: std::borrow::Cow::Owned(vec![
                        (i % 2) as u8;
                        usize::from(side) * usize::from(side)
                    ]),
                    ..gif::Frame::default()
                };
                frame.dispose = gif::DisposalMethod::Keep;
                enc.write_frame(&frame).unwrap();
            }
        }
        out
    }

    #[test]
    fn pixel_budget_includes_full_hd_and_rejects_larger_buffers() {
        assert_eq!(checked_pixels(1920, 1080, "logical screen"), Ok(2_073_600));
        assert!(checked_pixels(2048, 1080, "logical screen").is_err());
        assert!(checked_pixels(usize::MAX, 2, "frame").is_err());
    }

    #[test]
    fn work_budget_counts_the_canvas_for_each_partial_frame() {
        let mut out = Vec::new();
        {
            let mut enc = gif::Encoder::new(&mut out, 20, 10, &[0, 0, 0, 255, 255, 255]).unwrap();
            let frame = gif::Frame {
                width: 1,
                height: 1,
                buffer: std::borrow::Cow::Borrowed(&[0]),
                ..gif::Frame::default()
            };
            enc.write_frame(&frame).unwrap();
            enc.write_frame(&frame).unwrap();
        }

        assert_eq!(analyze_with_work_budget(&out, 402).unwrap().frames, 2);
        assert_eq!(
            analyze_with_work_budget(&out, 401).unwrap_err(),
            "GIF cumulative pixel work exceeds analysis limit"
        );
    }

    #[test]
    fn restore_previous_disposal_reverts_the_canvas() {
        // Black base, then white frames disposed "restore previous" interleaved with
        // fully transparent frames: the visible image alternates white/black.
        let side = 200u16;
        let n = usize::from(side) * usize::from(side);
        let mut out = Vec::new();
        {
            let palette = [0, 0, 0, 255, 255, 255];
            let mut enc = gif::Encoder::new(&mut out, side, side, &palette).unwrap();
            let frame = |index: u8, dispose, transparent| gif::Frame {
                width: side,
                height: side,
                delay: 10,
                dispose,
                transparent,
                buffer: std::borrow::Cow::Owned(vec![index; n]),
                ..gif::Frame::default()
            };
            enc.write_frame(&frame(0, gif::DisposalMethod::Keep, None))
                .unwrap();
            for _ in 0..15 {
                enc.write_frame(&frame(1, gif::DisposalMethod::Previous, None))
                    .unwrap();
                enc.write_frame(&frame(0, gif::DisposalMethod::Keep, Some(0)))
                    .unwrap();
            }
        }
        let report = analyze_gif(&out).unwrap();
        assert!(report.max_flashes_per_second > 3, "{report:?}");
    }

    #[test]
    fn fast_alternation_on_a_large_area_exceeds_the_threshold() {
        // 200×200 = 40 000 px, 10 fps alternation: far above 3 flashes/s.
        let report = analyze_gif(&alternating(200, 30, 10)).unwrap();
        assert!(report.exceeds_threshold(), "{report:?}");
        assert!(report.max_changed_area_px >= MIN_FLASH_AREA_PX);
    }

    #[test]
    fn slow_alternation_does_not_exceed() {
        // One change every 1.2 s: at most one reversal per second.
        let report = analyze_gif(&alternating(200, 10, 120)).unwrap();
        assert!(!report.exceeds_threshold(), "{report:?}");
    }

    #[test]
    fn fast_alternation_on_a_small_area_is_not_a_flash() {
        // 50×50 = 2 500 px, well under the area threshold.
        let report = analyze_gif(&alternating(50, 30, 10)).unwrap();
        assert!(!report.exceeds_threshold(), "{report:?}");
    }

    #[test]
    fn a_static_gif_has_no_flash() {
        let report = analyze_gif(&alternating(200, 1, 10)).unwrap();
        assert_eq!(report.frames, 1);
        assert_eq!(report.max_flashes_per_second, 0);
    }

    #[test]
    fn non_gif_bytes_are_an_error() {
        assert!(analyze_gif(b"not a gif").is_err());
    }

    /// The `data:` URL of the first `<img>` of a corpus fixture.
    fn fixture_image(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rgaa-test-corpus/criteria")
            .join(format!("{name}.html"));
        let html = std::fs::read_to_string(path).unwrap();
        let start = html.find("src=\"data:").unwrap() + 5;
        let end = start + html[start..].find('"').unwrap();
        html[start..end].to_owned()
    }

    fn observation(media: serde_json::Value, css: bool) -> serde_json::Value {
        serde_json::json!({"at_load": {}, "after": {
            "media": media, "css_animation": css, "script_animation": false
        }})
    }

    #[test]
    fn a_fast_apng_exceeds_and_a_still_png_is_one_frame() {
        let url = fixture_image("13.7-media-flash-apng-fail");
        let bytes = media_bytes(&serde_json::json!({ "url": url })).unwrap();
        let report = analyze_media(&bytes).unwrap();
        assert!(report.exceeds_threshold(), "{report:?}");

        let mut still = Vec::new();
        image::RgbImage::new(200, 200)
            .write_to(&mut Cursor::new(&mut still), image::ImageFormat::Png)
            .unwrap();
        let report = analyze_media(&still).unwrap();
        assert_eq!((report.frames, report.max_flashes_per_second), (1, 0));
    }

    #[test]
    fn a_flashing_medium_fails_with_its_evidence_even_beside_css_animation() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(alternating(200, 30, 10));
        let finding = flash_finding(&observation(
            serde_json::json!([{ "url": "https://example.test/flash.gif", "b64": b64, "w": 200, "h": 200 }]),
            true,
        ))
        .unwrap();
        assert_eq!(finding.status, PartialProbeStatus::Fail);
        assert!(finding.details.contains("https://example.test/flash.gif"));
        assert!(finding.details.contains("flashs par seconde"));
        assert!(
            finding.details.contains("surface affichée 40000 px"),
            "{}",
            finding.details
        );
    }

    #[test]
    fn a_flashing_data_url_fails_and_a_slow_one_stays_silent() {
        let fast = fixture_image("13.7-media-flash-fail");
        let finding = flash_finding(&observation(
            serde_json::json!([{ "url": fast, "w": 160, "h": 160 }]),
            false,
        ));
        assert_eq!(finding.map(|f| f.status), Some(PartialProbeStatus::Fail));
        for name in ["13.7-media-flash-pass", "13.7-media-flash-static-pass"] {
            let url = fixture_image(name);
            assert_eq!(
                flash_finding(&observation(
                    serde_json::json!([{ "url": url, "w": 160, "h": 160 }]),
                    false
                )),
                None,
                "{name}"
            );
        }
    }

    #[test]
    fn a_flashing_gif_shown_small_or_hidden_does_not_fail() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(alternating(200, 30, 10));
        // 200×200 decoded, shown at 100×100: 10 000 px displayed, under 21 824 px.
        for (w, h) in [(100, 100), (0, 0)] {
            let media =
                serde_json::json!([{ "url": "https://x.test/f.gif", "b64": b64, "w": w, "h": h }]);
            assert_eq!(flash_finding(&observation(media, false)), None, "{w}×{h}");
        }
        let no_size = serde_json::json!([{ "url": "https://x.test/f.gif", "b64": b64 }]);
        assert_eq!(flash_finding(&observation(no_size, false)), None);
    }

    #[test]
    fn css_animation_alone_is_review_never_fail() {
        let finding = flash_finding(&observation(serde_json::json!([]), true)).unwrap();
        assert_eq!(finding.status, PartialProbeStatus::NeedsReview);
        assert!(finding.details.starts_with("animation détectée (CSS)"));
    }

    #[test]
    fn unreadable_media_and_a_quiet_page_stay_silent() {
        let media = serde_json::json!([{ "url": "https://x.test/a.gif", "error": "TypeError" },
            { "url": "https://x.test/b.gif", "b64": "%%%" }]);
        assert_eq!(flash_finding(&observation(media, false)), None);
    }
}
