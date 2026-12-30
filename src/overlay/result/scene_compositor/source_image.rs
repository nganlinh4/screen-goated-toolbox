//! Copies the original capture with source-relative, settled translation pixels.
use super::protocol::{HostCommand, SceneRect};
use crate::overlay::utils::clipboard::PreparedImage;
use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Condvar, LazyLock, Mutex, MutexGuard,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Cell {
    pub id: isize,
    pub rect: SceneRect,
    pub segments: Vec<String>,
}

pub(super) struct Snapshot {
    pub image: Arc<image::RgbaImage>,
    pub cells: Vec<Cell>,
    pub opacity: u8,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RenderRequest {
    pub id: isize,
    pub token: u64,
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub cells: Vec<Cell>,
    pub opacity: u8,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct RenderResult {
    pub id: isize,
    pub token: u64,
    pub png: Option<String>,
    pub error: Option<String>,
}

// Keep a single owner from encoding through publication. The renderer may
// reply before the worker starts waiting, or while a replacement is arriving.
enum Reply {
    Waiting,
    Ready(RenderResult),
    Preparing,
}

struct Pending {
    id: isize,
    token: u64,
    reply: Reply,
}

impl Pending {
    fn matches(&self, id: isize, token: u64) -> bool {
        self.id == id && self.token == token
    }
}

#[derive(Default)]
struct Requests {
    active: Mutex<Option<Pending>>,
    changed: Condvar,
}

impl Requests {
    fn start(&self, id: isize, token: u64) -> Option<isize> {
        let old = self.active.lock().unwrap().replace(Pending {
            id,
            token,
            reply: Reply::Waiting,
        });
        if old.is_some() {
            self.changed.notify_all();
        }
        old.map(|previous| previous.id)
    }

    fn cancel(&self, id: isize) {
        let old = self.active.lock().unwrap().take_if(|p| p.id == id);
        if old.is_some() {
            self.changed.notify_all();
        }
    }

    fn current(&self, id: isize, token: u64) -> bool {
        self.active
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|p| p.matches(id, token))
    }

    fn complete(&self, result: RenderResult) {
        let mut active = self.active.lock().unwrap();
        if let Some(p) = active.as_mut()
            && p.matches(result.id, result.token)
            && matches!(p.reply, Reply::Waiting)
        {
            p.reply = Reply::Ready(result);
            self.changed.notify_all();
        }
    }

    fn wait(&self, id: isize, token: u64, deadline: Instant) -> Result<Option<RenderResult>> {
        let (mut active, _) = self
            .changed
            .wait_timeout_while(
                self.active.lock().unwrap(),
                deadline.saturating_duration_since(Instant::now()),
                |slot| {
                    slot.as_ref()
                        .is_some_and(|p| p.matches(id, token) && matches!(p.reply, Reply::Waiting))
                },
            )
            .unwrap();
        let Some(pending) = active.as_mut().filter(|p| p.matches(id, token)) else {
            return Ok(None);
        };
        match std::mem::replace(&mut pending.reply, Reply::Preparing) {
            Reply::Ready(result) if Instant::now() < deadline => Ok(Some(result)),
            _ => anyhow::bail!("image export timed out"),
        }
    }

    // Serialize only the final clipboard handoff against a newer request.
    fn claim(&self, id: isize, token: u64) -> Option<MutexGuard<'_, Option<Pending>>> {
        let mut active = self.active.lock().unwrap();
        active.take_if(|p| p.matches(id, token))?;
        Some(active)
    }
}

static REQUESTS: LazyLock<Requests> = LazyLock::new(Requests::default);
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
const MAX_PNG_BYTES: usize = 64 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn cancel(id: isize) {
    REQUESTS.cancel(id);
}

pub(super) fn complete(result: RenderResult) {
    REQUESTS.complete(result);
}

pub(super) fn request(id: isize) {
    let Some(snapshot) = super::scene_groups::image_snapshot(id) else {
        status(id, false);
        return;
    };
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let deadline = Instant::now() + TIMEOUT;
    if let Some(previous) = REQUESTS.start(id, token) {
        status(previous, false);
    }
    crate::bg_thread::spawn(move || {
        if let Err(error) = export(id, token, snapshot, deadline)
            && REQUESTS.claim(id, token).is_some()
        {
            status(id, false);
            report_error(&error.to_string());
        }
    });
}

fn export(id: isize, token: u64, snapshot: Snapshot, deadline: Instant) -> Result<()> {
    if !REQUESTS.current(id, token) {
        return Ok(());
    }
    let dimensions = snapshot.image.dimensions();
    let request = render_request(id, token, snapshot)?;
    if !REQUESTS.current(id, token) {
        return Ok(());
    }
    ensure!(Instant::now() < deadline, "image export timed out");
    super::delivery::send_command(HostCommand::SourceImage { request });
    let Some(result) = REQUESTS.wait(id, token, deadline)? else {
        return Ok(());
    };
    // Decode both formats without blocking cancellation or replacement.
    let prepared = prepare(result, dimensions)?;
    ensure!(Instant::now() < deadline, "image export timed out");
    let Some(claim) = REQUESTS.claim(id, token) else {
        return Ok(());
    };
    if !super::scene_groups::has_source_image(id) {
        return Ok(());
    }
    let copied = prepared.publish(windows::Win32::Foundation::HWND(id as _));
    drop(claim);
    status(id, copied.is_ok());
    match copied {
        Ok(_) => crate::overlay::auto_copy_badge::show_auto_copy_badge_image(),
        Err(error) => report_error(&error.to_string()),
    }
    Ok(())
}

fn render_request(id: isize, token: u64, snapshot: Snapshot) -> Result<RenderRequest> {
    use image::ImageEncoder;
    ensure!(
        !snapshot.cells.is_empty(),
        "no translated cells are available"
    );
    let (width, height) = snapshot.image.dimensions();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(
        snapshot.image.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )?;
    ensure!(
        png.len() <= MAX_PNG_BYTES,
        "source image exceeds clipboard export limit"
    );
    Ok(RenderRequest {
        id,
        token,
        source: crate::overlay::utils::media::data_url("image/png", &png),
        width,
        height,
        cells: snapshot.cells,
        opacity: snapshot.opacity,
    })
}

fn decode_bounded(encoded: String, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        encoded.len() <= limit.div_ceil(3) * 4,
        "export image is too large"
    );
    // Consume the string before decoding pixels. Base64 padding can round the
    // encoded limit up by two bytes, so check the exact length as well.
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    ensure!(bytes.len() <= limit, "export image is too large");
    Ok(bytes)
}

fn prepare(result: RenderResult, expected: (u32, u32)) -> Result<PreparedImage> {
    if let Some(error) = result.error {
        anyhow::bail!("{error}");
    }
    let png = result.png.context("renderer returned no image")?;
    let bytes = decode_bounded(png, MAX_PNG_BYTES)?;
    let dimensions =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
            .into_dimensions()?;
    ensure!(dimensions == expected, "image export dimensions changed");
    PreparedImage::new(&bytes)
}

fn status(id: isize, success: bool) {
    super::delivery::send_command(HostCommand::SourceImageStatus { id, success });
}

fn report_error(error: &str) {
    crate::log_info!("[SourceImage] copy failed: {error}");
    let language = crate::APP.lock().unwrap().config.ui_language.clone();
    crate::overlay::auto_copy_badge::show_error_notification(
        crate::gui::locale::LocaleText::get(&language)
            .overlay
            .overlay_copy_image_failed,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: isize, token: u64) -> RenderResult {
        RenderResult {
            id,
            token,
            png: Some("AA==".into()),
            error: None,
        }
    }

    #[test]
    fn early_reply_is_consumed_once_and_a_replacement_owns_publication() {
        let requests = Requests::default();
        let deadline = Instant::now() + TIMEOUT;
        assert_eq!(requests.start(9, 1), None);
        requests.complete(reply(9, 1));
        requests.complete(RenderResult {
            error: Some("duplicate".into()),
            ..reply(9, 1)
        });
        assert_eq!(requests.wait(9, 1, deadline).unwrap(), Some(reply(9, 1)));
        assert_eq!(requests.start(9, 2), Some(9));
        assert!(requests.claim(9, 1).is_none());
        requests.complete(reply(9, 1));
        requests.complete(reply(8, 2));
        requests.cancel(8);
        requests.complete(reply(9, 2));
        assert_eq!(requests.wait(9, 2, deadline).unwrap(), Some(reply(9, 2)));
        assert!(requests.claim(9, 2).is_some());
        assert!(requests.claim(9, 2).is_none());
    }

    #[test]
    fn waiting_export_wakes_on_reply_cancel_or_replacement() {
        let requests = Requests::default();
        for id in 1..=3 {
            requests.start(id, 1);
            std::thread::scope(|scope| {
                let worker = scope.spawn(|| {
                    requests
                        .wait(id, 1, Instant::now() + Duration::from_secs(2))
                        .unwrap()
                });
                match id {
                    1 => requests.complete(reply(id, 1)),
                    2 => requests.cancel(id),
                    _ => {
                        requests.start(id, 2);
                    }
                }
                assert_eq!(worker.join().unwrap(), (id == 1).then(|| reply(id, 1)));
            });
            requests.cancel(id);
            assert!(requests.claim(id, 1).is_none());
        }
        requests.start(1, 3);
        assert!(requests.wait(1, 3, Instant::now()).is_err());
        assert!(requests.claim(1, 3).is_some());
    }

    #[test]
    fn padded_exports_respect_the_decoded_size_limit() {
        let base64 = base64::engine::general_purpose::STANDARD;
        for size in 0..=12 {
            let encoded = base64.encode(vec![17; size]);
            for limit in 0..=12 {
                assert_eq!(
                    decode_bounded(encoded.clone(), limit).is_ok(),
                    size <= limit
                );
            }
        }
        assert!(decode_bounded("####".into(), 4).is_err());
    }

    #[test]
    fn export_encodes_owned_source_and_original_cell_coordinates() {
        let image = Arc::new(image::RgbaImage::from_pixel(
            32,
            24,
            image::Rgba([12, 34, 56, 255]),
        ));
        let cell = Cell {
            id: -1,
            rect: SceneRect {
                x: 3,
                y: 5,
                width: 20,
                height: 10,
            },
            segments: vec!["Translated text".into()],
        };
        let request = render_request(
            42,
            7,
            Snapshot {
                image: image.clone(),
                cells: vec![cell.clone()],
                opacity: 65,
            },
        )
        .unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(
                request
                    .source
                    .strip_prefix("data:image/png;base64,")
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(image::load_from_memory(&bytes).unwrap().to_rgba8(), *image);
        let result = RenderResult {
            id: request.id,
            token: request.token,
            png: Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
            error: None,
        };
        assert!(prepare(result.clone(), (24, 32)).is_err());
        assert!(prepare(result, image.dimensions()).is_ok());
        assert_eq!(request.cells, vec![cell]);
        assert_eq!(
            (
                request.id,
                request.token,
                request.width,
                request.height,
                request.opacity
            ),
            (42, 7, 32, 24, 65)
        );
    }
}
