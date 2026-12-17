// UI-thread Image handles; worker threads return only bounded RGBA bytes.
use image::{DynamicImage, GenericImageView, RgbaImage, imageops};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::VecDeque;
use std::io::{Cursor, Read};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const BUDGET: usize = 5 * 1024 * 1024;
const MAX_RESPONSE: usize = 512 * 1024;
const MAX_EDGE: u32 = 512;
// Bucket pixel sizes to prevent tiny resize changes starting new requests.
pub(super) fn pixels(logical: f32, dpi: f32) -> u32 {
    let need = (logical * dpi).ceil() as u32;
    [48, 64, 80, 96, 128, 160, 192, 256, 320, 384, 448, MAX_EDGE]
        .into_iter()
        .find(|x| *x >= need)
        .unwrap_or(MAX_EDGE)
}
#[test]
fn thumbnails_follow_display_scale() {
    assert_eq!(pixels(40., 1.), 48);
    assert_eq!(pixels(40., 2.), 80);
    assert_eq!(pixels(304., 1.25), 384);
    assert_eq!(pixels(324., 2.), 512);
}
const MAX_WANTED: usize = 96;
const MAX_PENDING: usize = 2;
const MAX_CACHED: usize = 128;
const RETRY_DELAY: Duration = Duration::from_secs(30);
type Key = (String, u32);

struct Cached {
    key: Key,
    image: Option<Image>,
    retry_at: Option<Instant>,
}

struct Pending {
    key: Key,
    worker: JoinHandle<Option<Vec<u8>>>,
}

#[derive(Default)]
pub(super) struct Art {
    cached: VecDeque<Cached>,
    wanted: VecDeque<Key>,
    pending: Vec<Pending>,
    bytes: usize,
    // Highest resolution admitted per source in the current view, including
    // work in flight. Admission follows display priority, not worker timing.
    admitted: Vec<Key>,
    reserved: usize,
}

pub(super) fn valid_cover_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn import_cover(path: &std::path::Path, dir: &std::path::Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut data = Vec::new();
    const MAX_IMPORT: usize = 4 * 1024 * 1024;
    std::fs::File::open(path)
        .ok()?
        .take((MAX_IMPORT + 1) as u64)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > MAX_IMPORT {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let cover = thumbnail(reader.decode().ok()?, MAX_EDGE)?;
    let rgb = DynamicImage::ImageRgba8(cover).into_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode(&rgb, MAX_EDGE, MAX_EDGE, image::ExtendedColorType::Rgb8)
        .ok()?;
    let key = format!("{:x}", Sha256::digest(&jpeg));
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(dir.join(format!("{key}.jpg")), jpeg).ok()?;
    Some(key)
}

fn open_cover(root: &std::path::Path, id: &str) -> Option<std::fs::File> {
    if !valid_cover_key(id) {
        return None;
    }
    let open =
        |app: &str| std::fs::File::open(root.join(app).join("covers").join(format!("{id}.jpg")));
    if let Ok(file) = open("SondleAudioV2") {
        return Some(file);
    }
    match open("Sondle") {
        Ok(file) => Some(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => open("Veloce").ok(),
        Err(_) => None,
    }
}

fn fetch(key: &Key) -> Option<Vec<u8>> {
    if let Some(id) = key.0.strip_prefix("mix:") {
        let root = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let file = open_cover(&root, id)?;
        let mut data = Vec::new();
        file.take((MAX_RESPONSE + 1) as u64)
            .read_to_end(&mut data)
            .ok()?;
        return decode(data, key.1);
    }
    let url = if veloce::providers::catalog::valid_id(&key.0) {
        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", key.0)
    } else {
        let mut url = veloce::providers::catalog::artwork_url(&key.0)?;
        // Only resize unsigned, conventional Google thumbnail transforms.
        if let Some((base, opts)) = url.rsplit_once('=')
            && !base.contains(['?', '='])
            && base.starts_with("https://lh")
            && let Some((w, tail)) = opts.strip_prefix('w').and_then(|v| v.split_once("-h"))
            && let Some((h, suffix)) = tail.split_at_checked(tail.find('-').unwrap_or(tail.len()))
            && w == h
            && w.parse::<u32>().is_ok_and(|n| n > 0)
            && suffix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            let edge = key.1;
            url = format!("{base}=w{edge}-h{edge}{suffix}");
        }
        url
    };
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() >= 3
                        || veloce::providers::catalog::artwork_url(attempt.url().as_str()).is_none()
                    {
                        attempt.stop()
                    } else {
                        attempt.follow()
                    }
                }))
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(6))
                .build()
                .ok()
        })
        .as_ref()?;
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "image/jpeg,image/png,image/webp")
        .send()
        .ok()?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|n| n > MAX_RESPONSE as u64)
    {
        return None;
    }
    let mut data = Vec::new();
    response
        .take((MAX_RESPONSE + 1) as u64)
        .read_to_end(&mut data)
        .ok()?;
    decode(data, key.1)
}

fn thumbnail(source: DynamicImage, edge: u32) -> Option<RgbaImage> {
    let size = source.width().min(source.height());
    if size == 0 || !(1..=MAX_EDGE).contains(&edge) {
        return None;
    }
    // A view avoids copying a second full-resolution square during import.
    let x = (source.width() - size) / 2;
    let y = (source.height() - size) / 2;
    let square = source.view(x, y, size, size);
    Some(imageops::resize(
        &*square,
        edge,
        edge,
        imageops::FilterType::Triangle,
    ))
}

pub(super) fn decode(data: Vec<u8>, edge: u32) -> Option<Vec<u8>> {
    if data.len() > MAX_RESPONSE || !(1..=MAX_EDGE).contains(&edge) {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    // Multiple downloads can overlap, but keep only one full-size decode in flight.
    static DECODE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let mut pixels = {
        let _guard = DECODE.lock().ok()?;
        thumbnail(reader.decode().ok()?, edge)?
    };
    // Only visit the corners. Multiply the source alpha so transparent PNG
    // and WebP pixels stay transparent under the software renderer.
    let radius = (edge as f32 * 0.055).clamp(2.0, 8.0);
    let corner = (radius.ceil() as u32).min(edge / 2);
    for y in 0..corner {
        for x in 0..corner {
            let dx = (radius - x as f32 - 0.5).max(0.0);
            let dy = (radius - y as f32 - 0.5).max(0.0);
            let mask = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            for col in [x, edge - 1 - x] {
                for row in [y, edge - 1 - y] {
                    let alpha = &mut pixels.get_pixel_mut(col, row).0[3];
                    *alpha = (f32::from(*alpha) * mask) as u8;
                }
            }
        }
    }
    Some(pixels.into_raw())
}

impl Art {
    pub(super) fn begin(&mut self) {
        self.wanted.clear();
        self.admitted.clear();
        self.reserved = 0;
    }

    fn reserve(&mut self, id: &str, edge: u32) -> bool {
        let slot = self.admitted.iter_mut().find(|key| key.0 == id);
        let previous = slot.as_ref().map_or(0, |key| key.1);
        if previous >= edge {
            return true;
        }
        let extra = ((edge * edge - previous * previous) * 4) as usize;
        if self.reserved + extra > BUDGET {
            return false;
        }
        if let Some(key) = slot {
            key.1 = edge;
        } else if self.admitted.len() < MAX_WANTED {
            self.admitted.push((id.to_owned(), edge));
        } else {
            return false;
        }
        self.reserved += extra;
        true
    }

    pub(super) fn get(&mut self, key: Option<String>, edge: u32) -> Option<Image> {
        let id = key?;
        if !(1..=MAX_EDGE).contains(&edge) {
            return None;
        }
        // A full view must settle. Otherwise loading the last cover can evict
        // the first one and trigger another render and download indefinitely.
        let cached = self.cached.iter().position(|c| c.key.0 == id);
        let resident = cached.map_or(0, |i| self.cached[i].key.1);
        let pending = self
            .pending
            .iter()
            .find(|job| job.key.0 == id)
            .map_or(0, |job| job.key.1);
        if !self.reserve(&id, edge.max(resident).max(pending)) {
            return cached
                .filter(|_| self.admitted.iter().any(|k| k.0 == id))
                .and_then(|i| self.cached[i].image.clone());
        }
        let mut image = None;
        if let Some(index) = cached {
            let found = self.cached.remove(index)?;
            let large_enough = found.image.is_some() && found.key.1 >= edge;
            let cooling_down = found.retry_at.is_some_and(|t| t > Instant::now());
            image = found.image.clone();
            self.cached.push_back(found);
            if large_enough || cooling_down {
                return image;
            }
        }

        // The player, hero and track list can ask for the same URL at three
        // resolutions in one render. Keep its original priority and fetch once.
        if pending != 0 {
            return image;
        }
        if let Some(request) = self.wanted.iter_mut().find(|k| k.0 == id) {
            request.1 = request.1.max(edge);
        } else if self.wanted.len() < MAX_WANTED {
            self.wanted.push_back((id, edge));
        }
        image
    }

    fn store(&mut self, key: Key, data: Option<Vec<u8>>) {
        let edge = key.1;
        let bytes = data.as_ref().map_or(0, Vec::len);
        // A successful upgrade replaces its smaller version. A failed upgrade
        // keeps that image visible and backs off for the entire source.
        if let Some(index) = self.cached.iter().position(|c| c.key.0 == key.0) {
            if data.is_none() {
                self.cached[index].retry_at = Some(Instant::now() + RETRY_DELAY);
                return;
            }
            if let Some(old) = self.cached.remove(index)
                && old.image.is_some()
            {
                self.bytes -= (old.key.1 * old.key.1 * 4) as usize;
            }
        }
        while self.bytes + bytes > BUDGET || self.cached.len() >= MAX_CACHED {
            let Some(old) = self.cached.pop_front() else {
                break;
            };
            if old.image.is_some() {
                self.bytes -= (old.key.1 * old.key.1 * 4) as usize;
            }
        }
        let image = data.map(|data| {
            Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &data, edge, edge,
            ))
        });
        self.bytes += bytes;
        self.cached.push_back(Cached {
            key,
            retry_at: image.is_none().then(|| Instant::now() + RETRY_DELAY),
            image,
        });
    }

    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].worker.is_finished() {
                let Pending { key, worker } = self.pending.swap_remove(i);
                let data = worker.join().ok().flatten();
                if self.admitted.iter().any(|k| k.0 == key.0) {
                    changed |= data.is_some();
                    self.store(key, data);
                }
            } else {
                i += 1;
            }
        }
        while self.pending.len() < MAX_PENDING {
            let Some(key) = self.wanted.pop_front() else {
                break;
            };
            let worker_key = key.clone();
            match thread::Builder::new().spawn(move || fetch(&worker_key)) {
                Ok(worker) => self.pending.push(Pending { key, worker }),
                Err(_) => {
                    self.store(key, None);
                    break;
                }
            }
        }
        changed
    }
}

pub(super) fn format_smoke() -> crate::Result<()> {
    use image::ImageEncoder;
    let pixels = vec![120; 128 * 128 * 3];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &pixels,
        128,
        128,
        image::ExtendedColorType::Rgb8,
    )?;
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp).write_image(
        &pixels,
        128,
        128,
        image::ExtendedColorType::Rgb8,
    )?;
    for bytes in [png, webp] {
        let rgba = decode(bytes, 96).ok_or("album cover decode failed")?;
        assert_eq!(rgba.len(), 96 * 96 * 4);
        assert_eq!(rgba[(48 * 96 + 48) * 4 + 3], 255);
    }
    assert!(decode(b"not an image".to_vec(), 96).is_none());
    let mut art = Art::default();
    for edge in [96, 256, 160] {
        assert!(art.get(Some("cover".into()), edge).is_none());
    }
    assert_eq!(art.wanted.len(), 1);
    assert_eq!(art.wanted[0].1, 256);
    println!("sidecar_album_png_webp_decode=PASS");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_cover_is_read_only_and_new_cover_wins() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("sondle-art-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let id = "a".repeat(64);
        for app in ["Veloce", "Sondle"] {
            let dir = root.join(app).join("covers");
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("{id}.jpg")), app)?;
            let mut contents = String::new();
            open_cover(&root, &id)
                .unwrap()
                .read_to_string(&mut contents)?;
            assert_eq!(contents, app);
        }
        assert!(open_cover(&root, "../a").is_none());
        let legacy = root.join("Veloce").join("covers").join(format!("{id}.jpg"));
        assert_eq!(std::fs::read_to_string(legacy)?, "Veloce");
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn requests_are_bounded_and_navigation_discards_stale_work() {
        let mut art = Art::default();
        for edge in [0, MAX_EDGE + 1, u32::MAX] {
            assert!(art.get(Some("invalid".into()), edge).is_none());
        }
        assert!(art.wanted.is_empty());
        for id in 0..MAX_WANTED + 1 {
            assert!(art.get(Some(id.to_string()), 64).is_none());
        }
        assert!(art.get(Some("0".into()), MAX_EDGE).is_none());
        assert_eq!(art.wanted.len(), MAX_WANTED);
        assert_eq!(art.wanted[0].1, MAX_EDGE);
        art.begin();
        assert!(art.wanted.is_empty());
    }

    #[test]
    fn oversized_view_settles_and_releases_capacity_on_navigation() {
        let mut art = Art::default();
        let bytes = (MAX_EDGE * MAX_EDGE * 4) as usize;
        let capacity = BUDGET / bytes;
        for frame in 0..capacity + 4 {
            art.begin();
            for i in 0..capacity * 2 {
                let cover = art.get(Some(i.to_string()), MAX_EDGE);
                assert_eq!(cover.is_some(), i < frame.min(capacity));
            }
            assert_eq!(art.reserved, BUDGET);
            assert_eq!(art.wanted.len(), capacity.saturating_sub(frame));
            if let Some(request) = art.wanted.pop_front() {
                art.store(request, Some(vec![255; bytes]));
            }
            assert!(art.bytes <= BUDGET);
        }
        art.begin();
        assert!(art.get(Some("other page".into()), MAX_EDGE).is_none());
        assert_eq!(art.wanted.len(), 1);
    }

    #[test]
    fn failed_upgrades_keep_the_thumbnail_and_share_backoff() {
        let mut art = Art::default();
        art.store(("item".into(), 96), Some(vec![255; 96 * 96 * 4]));
        art.store(("item".into(), 256), None);
        assert!(art.get(Some("item".into()), 160).is_some());
        assert!(art.wanted.is_empty());
        assert_eq!(art.bytes, 96 * 96 * 4);
        art.cached[0].retry_at = Some(Instant::now());
        assert!(art.get(Some("item".into()), 256).is_some());
        let key = art.wanted.pop_front().unwrap();
        art.store(key, Some(vec![255; 256 * 256 * 4]));
        assert_eq!(art.bytes, 256 * 256 * 4);
        assert_eq!(art.cached.len(), 1);
    }

    #[test]
    fn cache_evicts_the_least_recently_used_image_within_budget() {
        let mut art = Art::default();
        let bytes = (MAX_EDGE * MAX_EDGE * 4) as usize;
        let capacity = BUDGET / bytes;
        for id in 0..capacity {
            art.store((id.to_string(), MAX_EDGE), Some(vec![255; bytes]));
        }
        assert!(art.get(Some("0".into()), 96).is_some());
        art.store(("new".into(), MAX_EDGE), Some(vec![255; bytes]));
        assert_eq!(art.bytes, bytes * capacity);
        assert!(art.get(Some("0".into()), 96).is_some());
        assert!(art.get(Some("1".into()), 96).is_none());
    }

    #[test]
    fn transparent_artwork_preserves_alpha_and_masks_all_corners() {
        use image::ImageEncoder;
        let mut png = Vec::new();
        let pixels = vec![120; 96 * 96 * 4];
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, 96, 96, image::ExtendedColorType::Rgba8)
            .unwrap();
        let rgba = decode(png, 96).unwrap();
        assert_eq!(rgba[(48 * 96 + 48) * 4 + 3], 120);
        for index in [0, 95, 95 * 96, 96 * 96 - 1] {
            assert_eq!(rgba[index * 4 + 3], 0);
        }
    }

    #[test]
    fn decode_bounds_and_rounds() {
        let mut jpeg = Vec::new();
        let pixels = vec![120; 480 * 360 * 3];
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&pixels, 480, 360, image::ExtendedColorType::Rgb8)
            .unwrap();
        let rgba = decode(jpeg, 96).unwrap();
        assert_eq!(rgba.len(), 96 * 96 * 4);
        assert_eq!(rgba[3], 0);
        assert_eq!(rgba[(48 * 96 + 48) * 4 + 3], 255);
        assert!(decode(vec![0; MAX_RESPONSE + 1], 96).is_none());
    }
}
