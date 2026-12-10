//! Backup file of the app's settings (#41): a zip with `settings.json`, which the
//! webview builds from its localStorage (`src/utils/backup.ts`), and
//! `images/<name>`, the stored screen pictures (`image_store.rs`) the screens use.
//!
//! Entries are stored without compression: the pictures are compressed already
//! and the settings are small. Reading accepts only `settings.json` and
//! `images/<stored name>`, so a crafted file can't write anywhere else.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;
use tauri::AppHandle;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::image_store::{images_dir, is_stored_name, store_bytes};

const SETTINGS_ENTRY: &str = "settings.json";
const IMAGES_PREFIX: &str = "images/";
const MAX_SETTINGS_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

/// What a backup file holds, read before anything is changed.
#[derive(Debug, Serialize, PartialEq)]
pub struct BackupContents {
    /// `settings.json` as written by the webview.
    pub settings: String,
    /// Stored pictures in the file.
    pub images: Vec<String>,
}

/// Writes the backup to `dest`; returns how many pictures went in. Pictures named
/// in `images` that are missing from `images_dir` are skipped.
pub fn write_backup(dest: &Path, images_dir: &Path, settings: &str, images: &[String]) -> Result<usize, String> {
    // Written next to the target and renamed, so a failure never leaves half a file
    // in place of an older backup.
    let partial = dest.with_extension("part");
    let result = (|| {
        let file = File::create(&partial).map_err(|e| format!("Can't write {}: {}", partial.display(), e))?;
        let mut zip = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let zip_err = |e: zip::result::ZipError| format!("Can't write the backup: {}", e);
        let io_err = |e: std::io::Error| format!("Can't write the backup: {}", e);

        zip.start_file(SETTINGS_ENTRY, options).map_err(zip_err)?;
        zip.write_all(settings.as_bytes()).map_err(io_err)?;

        let mut written = 0;
        let mut seen = std::collections::HashSet::new();
        for name in images.iter().filter(|n| is_stored_name(n) && seen.insert(n.as_str())) {
            let Ok(bytes) = fs::read(images_dir.join(name)) else { continue };
            zip.start_file(format!("{}{}", IMAGES_PREFIX, name), options).map_err(zip_err)?;
            zip.write_all(&bytes).map_err(io_err)?;
            written += 1;
        }
        zip.finish().map_err(zip_err)?;
        Ok(written)
    })();

    match result {
        Ok(written) => {
            fs::rename(&partial, dest).map_err(|e| format!("Can't write {}: {}", dest.display(), e))?;
            Ok(written)
        }
        Err(e) => {
            let _ = fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn open(src: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(src).map_err(|e| format!("Can't open {}: {}", src.display(), e))?;
    ZipArchive::new(file).map_err(|_| "NOT_A_BACKUP: the file is not a PixelHub backup".to_string())
}

/// The picture name of an `images/<name>` entry, if it is one this app makes.
fn image_entry(entry: &str) -> Option<&str> {
    entry.strip_prefix(IMAGES_PREFIX).filter(|name| is_stored_name(name))
}

/// Reads a backup without changing anything.
pub fn read_backup(src: &Path) -> Result<BackupContents, String> {
    let mut zip = open(src)?;
    let settings = {
        let entry = zip
            .by_name(SETTINGS_ENTRY)
            .map_err(|_| "NOT_A_BACKUP: the file has no settings.json".to_string())?;
        if entry.size() > MAX_SETTINGS_BYTES {
            return Err("NOT_A_BACKUP: settings.json is too large".to_string());
        }
        let mut text = String::new();
        entry
            .take(MAX_SETTINGS_BYTES)
            .read_to_string(&mut text)
            .map_err(|e| format!("NOT_A_BACKUP: can't read settings.json: {}", e))?;
        text
    };
    let images = zip.file_names().filter_map(image_entry).map(str::to_string).collect();
    Ok(BackupContents { settings, images })
}

/// Copies the backup's pictures into `images_dir`; returns how many were restored.
/// A picture whose content doesn't match its name is skipped.
pub fn restore_images(src: &Path, images_dir: &Path) -> Result<usize, String> {
    let mut zip = open(src)?;
    let mut restored = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("Can't read the backup: {}", e))?;
        let Some(name) = image_entry(entry.name()).map(str::to_string) else { continue };
        if entry.size() > MAX_IMAGE_BYTES {
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        if (&mut entry).take(MAX_IMAGE_BYTES).read_to_end(&mut bytes).is_err() {
            continue;
        }
        if store_bytes(images_dir, &bytes).ok().as_deref() == Some(name.as_str()) {
            restored += 1;
        }
    }
    Ok(restored)
}

/// Saves a backup to `path`: `settings` is the webview's JSON, `images` the
/// stored pictures to include. Returns how many pictures went in.
#[tauri::command]
pub async fn export_backup(app: AppHandle, path: String, settings: String, images: Vec<String>) -> Result<usize, String> {
    let dir = images_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || write_backup(Path::new(&path), &dir, &settings, &images))
        .await
        .map_err(|e| e.to_string())?
}

/// Reads a backup file for the import preview; changes nothing.
#[tauri::command]
pub async fn read_backup_file(path: String) -> Result<BackupContents, String> {
    tauri::async_runtime::spawn_blocking(move || read_backup(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

/// Copies a backup's pictures into the app; the webview then writes its settings.
#[tauri::command]
pub async fn restore_backup_images(app: AppHandle, path: String) -> Result<usize, String> {
    let dir = images_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || restore_images(Path::new(&path), &dir))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_store::store_in;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pixelhub-backup-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(2, 2, image::Rgb(rgb));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageOutputFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn round_trip_settings_and_pictures() {
        let root = temp_dir("roundtrip");
        let images = root.join("images");
        fs::write(root.join("a.png"), png([200, 0, 0])).unwrap();
        let a = store_in(&images, &root.join("a.png")).unwrap();
        let settings = r#"{"format":"pixelhub-backup","version":1}"#;
        let dest = root.join("backup.zip");

        // A missing picture, a duplicate and a path are left out.
        let names = vec![a.clone(), a.clone(), "0123456789abcdef.png".into(), "../x.png".into()];
        assert_eq!(write_backup(&dest, &images, settings, &names).unwrap(), 1);
        assert!(!root.join("backup.part").exists());

        let contents = read_backup(&dest).unwrap();
        assert_eq!(contents, BackupContents { settings: settings.into(), images: vec![a.clone()] });

        let other = root.join("other-images");
        assert_eq!(restore_images(&dest, &other).unwrap(), 1);
        assert_eq!(fs::read(other.join(&a)).unwrap(), png([200, 0, 0]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_other_files() {
        let root = temp_dir("refuse");
        fs::write(root.join("notes.zip"), b"not a zip").unwrap();
        let err = read_backup(&root.join("notes.zip")).unwrap_err();
        assert!(err.starts_with("NOT_A_BACKUP"), "{}", err);

        // A zip without settings.json.
        let mut zip = ZipWriter::new(File::create(root.join("other.zip")).unwrap());
        zip.start_file("readme.txt", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"hi").unwrap();
        zip.finish().unwrap();
        let err = read_backup(&root.join("other.zip")).unwrap_err();
        assert!(err.starts_with("NOT_A_BACKUP"), "{}", err);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restores_only_matching_pictures() {
        let root = temp_dir("restore");
        let good = png([0, 0, 200]);
        let good_name = store_bytes(&root.join("scratch"), &good).unwrap();
        let dest = root.join("crafted.zip");
        let mut zip = ZipWriter::new(File::create(&dest).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file(SETTINGS_ENTRY, options).unwrap();
        zip.write_all(b"{}").unwrap();
        for (entry, bytes) in [
            (format!("images/{}", good_name), good.clone()),
            ("images/0123456789abcdef.png".to_string(), png([1, 1, 1])), // content doesn't match
            ("images/../../evil.png".to_string(), good.clone()),
            ("../evil.png".to_string(), good.clone()),
        ] {
            zip.start_file(entry, options).unwrap();
            zip.write_all(&bytes).unwrap();
        }
        zip.finish().unwrap();

        assert_eq!(read_backup(&dest).unwrap().images, vec![good_name.clone(), "0123456789abcdef.png".to_string()]);
        let target = root.join("images");
        assert_eq!(restore_images(&dest, &target).unwrap(), 1);
        assert!(target.join(&good_name).exists());
        assert!(!root.join("evil.png").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
