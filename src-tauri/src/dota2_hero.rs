//! Animated Dota 2 hero portraits: downloads Valve's hero render `.webm`
//! videos, encodes frames captured in the webview into a 128 × 128 looping GIF,
//! and caches the result under `<app_data_dir>/dota2-heroes/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::{engine::general_purpose, Engine as _};
use image::imageops::{resize, FilterType};
use tauri::{AppHandle, Manager};

use crate::gif_frames::{self, AnimationFrame, MAX_GIF_FRAMES};

const HERO_CACHE_DIR: &str = "dota2-heroes";
const CACHE_VERSION: &str = "v2";
const HERO_VIDEO_BASE: &str =
    "https://cdn.cloudflare.steamstatic.com/apps/dota2/videos/dota_react/heroes/renders";
const VIDEO_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_VIDEO_BYTES: usize = 35 * 1024 * 1024;
const LCD_SIZE: u32 = 128;
const MIN_DELAY_MS: u32 = 20;
const MAX_DELAY_MS: u32 = 1000;

fn cache_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join(HERO_CACHE_DIR))
}

/// Strips `npc_dota_hero_` and rejects anything that isn't a plain snake_case hero id.
pub fn sanitize_hero_name(hero: &str) -> Result<String, String> {
    let short = hero.trim().strip_prefix("npc_dota_hero_").unwrap_or(hero.trim());
    if short.is_empty()
        || short.len() > 64
        || !short
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(format!("Invalid hero name: {}", hero));
    }
    Ok(short.to_string())
}

fn cache_path(dir: &Path, short_name: &str) -> PathBuf {
    dir.join(format!("{}_{}.gif", short_name, CACHE_VERSION))
}

fn gif_data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/gif;base64,{}",
        general_purpose::STANDARD.encode(bytes)
    )
}

fn read_cached_gif_in(dir: &Path, hero: &str) -> Result<Option<String>, String> {
    let short = sanitize_hero_name(hero)?;
    let path = cache_path(dir, &short);
    let Ok(bytes) = fs::read(&path) else {
        return Ok(None);
    };
    if !gif_frames::is_gif(&bytes) {
        return Ok(None);
    }
    Ok(Some(gif_data_url(&bytes)))
}

fn encode_and_cache_in(
    dir: Option<&Path>,
    hero: &str,
    frames: Vec<String>,
    delay_ms: u32,
) -> Result<String, String> {
    let short = sanitize_hero_name(hero)?;
    if frames.is_empty() {
        return Err("Hero animation has no frames".to_string());
    }
    let delay_ms = delay_ms.clamp(MIN_DELAY_MS, MAX_DELAY_MS);
    let mut anim_frames = Vec::with_capacity(frames.len().min(MAX_GIF_FRAMES));

    for frame_data in frames.into_iter().take(MAX_GIF_FRAMES) {
        let bytes = gif_frames::decode_base64_bytes(&frame_data)?;
        let img = image::load_from_memory(&bytes)
            .map_err(|e| format!("Failed to decode hero frame: {}", e))?
            .to_rgba8();
        let rgba = if img.dimensions() == (LCD_SIZE, LCD_SIZE) {
            img
        } else {
            resize(&img, LCD_SIZE, LCD_SIZE, FilterType::Triangle)
        };
        anim_frames.push(AnimationFrame { rgba, delay_ms });
    }

    let gif_bytes = gif_frames::encode_animated_gif(&anim_frames)?;

    if let Some(dir) = dir {
        let target = cache_path(dir, &short);
        if fs::create_dir_all(dir).is_ok() {
            let partial = dir.join(format!("{}_{}.gif.part", short, CACHE_VERSION));
            if fs::write(&partial, &gif_bytes).is_ok() {
                let _ = fs::rename(&partial, &target);
            }
        }
    }

    Ok(gif_data_url(&gif_bytes))
}

async fn download_video_from(base_url: &str, short_name: &str) -> Result<Vec<u8>, String> {
    let url = format!("{}/{}.webm", base_url.trim_end_matches('/'), short_name);
    let client = reqwest::Client::builder()
        .timeout(VIDEO_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Failed to download hero video: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("Hero video unavailable: {}", response.status()));
    }

    if let Some(len) = response.content_length() {
        if len as usize > MAX_VIDEO_BYTES {
            return Err(format!("Hero video too large ({} bytes)", len));
        }
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Failed to read hero video bytes: {}", e))?;
    if bytes.len() > MAX_VIDEO_BYTES {
        return Err(format!("Hero video too large ({} bytes)", bytes.len()));
    }

    Ok(bytes.to_vec())
}

/// Returns the cached animated portrait GIF (`data:image/gif;base64,...`) for
/// `hero`, or `None` if it has not been built yet.
#[tauri::command]
pub async fn get_cached_hero_gif(app: AppHandle, hero: String) -> Result<Option<String>, String> {
    let Some(dir) = cache_dir(&app) else {
        return Ok(None);
    };
    tokio::task::spawn_blocking(move || read_cached_gif_in(&dir, &hero))
        .await
        .map_err(|e| format!("Failed to read hero cache: {}", e))?
}

/// Downloads Valve's `.webm` hero render for the webview so `<video>` can draw
/// frames onto a canvas without CORS tainting. Returns raw bytes (`ArrayBuffer`).
#[tauri::command]
pub async fn fetch_dota2_hero_video(hero: String) -> Result<tauri::ipc::Response, String> {
    let short = sanitize_hero_name(&hero)?;
    let bytes = download_video_from(HERO_VIDEO_BASE, &short).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Encodes canvas-rendered 128 × 128 PNG frames into a looping animated GIF,
/// caches it on disk per hero, and returns it as a `data:image/gif;base64,...` URL.
#[tauri::command]
pub async fn encode_dota2_hero_gif(
    app: AppHandle,
    hero: String,
    frames: Vec<String>,
    delay_ms: u32,
) -> Result<String, String> {
    let dir = cache_dir(&app);
    tokio::task::spawn_blocking(move || encode_and_cache_in(dir.as_deref(), &hero, frames, delay_ms))
        .await
        .map_err(|e| format!("Failed to encode hero GIF: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageOutputFormat, Rgba, RgbaImage};
    use std::io::Cursor;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn png_data_url(w: u32, h: u32, color: [u8; 4]) -> String {
        let img = RgbaImage::from_pixel(w, h, Rgba(color));
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(img)
            .write_to(&mut Cursor::new(&mut buf), ImageOutputFormat::Png)
            .unwrap();
        format!(
            "data:image/png;base64,{}",
            general_purpose::STANDARD.encode(buf)
        )
    }

    #[test]
    fn sanitizes_hero_names() {
        assert_eq!(sanitize_hero_name("npc_dota_hero_nevermore").unwrap(), "nevermore");
        assert_eq!(sanitize_hero_name("antimage").unwrap(), "antimage");
        assert_eq!(sanitize_hero_name("npc_dota_hero_queen_of_pain").unwrap(), "queen_of_pain");
        assert!(sanitize_hero_name("").is_err());
        assert!(sanitize_hero_name("../etc/passwd").is_err());
        assert!(sanitize_hero_name("npc_dota_hero_AntiMage").is_err());
        assert!(sanitize_hero_name("hero name").is_err());
    }

    #[test]
    fn encodes_and_caches_hero_gif() {
        let dir = std::env::temp_dir().join(format!(
            "divoom-monitor-hero-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        assert_eq!(read_cached_gif_in(&dir, "npc_dota_hero_pudge").unwrap(), None);

        let frames = vec![
            png_data_url(128, 128, [255, 0, 0, 255]),
            png_data_url(128, 128, [0, 255, 0, 255]),
            png_data_url(128, 128, [0, 0, 255, 255]),
        ];
        let encoded = encode_and_cache_in(Some(&dir), "npc_dota_hero_pudge", frames, 90).unwrap();
        assert!(encoded.starts_with("data:image/gif;base64,"));

        let cached = read_cached_gif_in(&dir, "npc_dota_hero_pudge").unwrap().unwrap();
        assert_eq!(cached, encoded);

        let bytes = gif_frames::decode_base64_bytes(&cached).unwrap();
        let decoded = gif_frames::decode_gif_frames(&bytes, None, 128).unwrap();
        assert_eq!(decoded.frames.len(), 3);
        assert_eq!(decoded.average_delay_ms(), 90);

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn downloads_hero_video_and_handles_404() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/nevermore.webm"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"webm-bytes".to_vec()))
            .mount(&server)
            .await;

        let ok = download_video_from(&server.uri(), "nevermore").await.unwrap();
        assert_eq!(ok, b"webm-bytes");

        let missing = download_video_from(&server.uri(), "unknown_hero").await;
        assert!(missing.is_err());
    }

    /// Manual check on a real Times Gate: encodes PNG frames from `DIVOOM_HERO_FRAMES_DIR`
    /// with `encode_and_cache_in`, sends the resulting animated GIF via `send_live_screen`
    /// with Dota 2 hero live texts, and serves it for `DIVOOM_TEST_SECONDS` (default 15).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn hero_animation_on_device() {
        dotenvy::dotenv().ok();
        let ip = std::env::var("DIVOOM_TEST_IP").expect("set DIVOOM_TEST_IP");
        let screen: u32 = std::env::var("DIVOOM_TEST_SCREEN")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let frames_dir = std::env::var("DIVOOM_HERO_FRAMES_DIR").expect("set DIVOOM_HERO_FRAMES_DIR");
        let delay_ms: u32 = std::env::var("DIVOOM_HERO_DELAY_MS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(100);
        let seconds: u64 = std::env::var("DIVOOM_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(15);

        let mut entries: Vec<PathBuf> = fs::read_dir(&frames_dir)
            .expect("read frames dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("png"))
            .collect();
        entries.sort();
        assert!(!entries.is_empty(), "no PNG frames in {}", frames_dir);

        let frames: Vec<String> = entries
            .iter()
            .map(|p| {
                let bytes = fs::read(p).unwrap();
                format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(bytes))
            })
            .collect();

        let gif_url = encode_and_cache_in(None, "npc_dota_hero_nevermore", frames, delay_ms).unwrap();
        let gif_bytes = gif_frames::decode_base64_bytes(&gif_url).unwrap();
        println!(
            "Encoded hero GIF: {} frames, {} ms delay, {} bytes ({:.1} KB)",
            entries.len(),
            delay_ms,
            gif_bytes.len(),
            gif_bytes.len() as f64 / 1024.0
        );

        let hp_bar = "|".repeat(46);
        let mp_bar = "|".repeat(39);
        let texts = vec![
            crate::live_screen::LiveText {
                id: 1,
                template: "Level 14".into(),
                x: 6,
                y: 80,
                width: 122,
                font: 4,
                color: "#FFD34D".into(),
                align: 1,
            },
            crate::live_screen::LiveText {
                id: 2,
                template: hp_bar,
                x: 6,
                y: 95,
                width: 122,
                font: 4,
                color: "#228B36".into(),
                align: 1,
            },
            crate::live_screen::LiveText {
                id: 3,
                template: "1320/1650".into(),
                x: 30,
                y: 95,
                width: 98,
                font: 4,
                color: "#FFFFFF".into(),
                align: 1,
            },
            crate::live_screen::LiveText {
                id: 4,
                template: mp_bar,
                x: 6,
                y: 112,
                width: 122,
                font: 4,
                color: "#1E66C8".into(),
                align: 1,
            },
            crate::live_screen::LiveText {
                id: 5,
                template: "610/900".into(),
                x: 36,
                y: 112,
                width: 92,
                font: 4,
                color: "#FFFFFF".into(),
                align: 1,
            },
        ];

        crate::live_screen::send_live_screen(ip.clone(), screen, gif_url, texts, None)
            .await
            .unwrap();
        println!("Sent animated hero screen to {} screen {}, serving for {}s", ip, screen, seconds);
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        println!("Idle status: {:?}", crate::live_screen::get_live_screen_idle(ip));
    }
}
