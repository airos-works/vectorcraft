//! The interface's platform services (`vectorcraft_ui_egui::Services`) the Haiku way: file panels
//! (`BFilePanel`, answered asynchronously as the desktop app's dialogs off the UI thread are),
//! files typed for Tracker after they are written, the clipboard with all its flavours
//! (`BClipboard`), Tracker for Show in Folder and Edit Original, the print kit for File › Print
//! (`print.rs`), the native screen colour picker and the pen tablet's stylus feed.

use crate::{host, print};
use std::path::Path;
use std::sync::Arc;
use vectorcraft_engine::cmd::fileio;
use vectorcraft_ui_egui::Services;
use vectorcraft_ui_egui::print::{PrintJob, PrintService, Printer, SharedPrintFn};

pub const SIGNATURE: &str = "application/x-vnd.storytold-VectorCraft";
pub const LOG: &str = "vectorcraft_haiku";

/// The document types VectorCraft claims when nothing else opens them (Tracker's preferred
/// application), as the post-install script does for the package.
const DOCUMENT_TYPES: &[&str] =
    &["application/x-vectorcraft", "application/x-vectorcraft-template", "application/illustrator", "image/x-eps", "application/x-affinity"];

pub fn claim_document_types() {
    let claimed = host::claim_types(SIGNATURE, DOCUMENT_TYPES);
    if claimed > 0 {
        log::info!(target: LOG, "preferred application of {claimed} document type(s)");
    }
}

/// air/OS slows down past about four threads doing heavy work at once (the scheduler and the
/// kernel's locks): the canvas rasterizer's workers and rayon's pool stay at four.
pub fn limit_threads() {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    // The renderer leaves a core free: five usable cores make four workers.
    vectorcraft_render::set_usable_cores(Some(cores.min(5)));
    let workers = cores.clamp(1, 4);
    if let Err(e) = rayon::ThreadPoolBuilder::new().num_threads(workers).thread_name(|i| format!("vectorcraft worker {i}")).build_global() {
        log::debug!(target: LOG, "worker pool: {e}");
    }
}

pub fn clipboard_text() -> Option<String> {
    host::clipboard_get("text/plain").map(|v| String::from_utf8_lossy(&v).trim_end_matches('\0').to_string()).filter(|t| !t.is_empty())
}

// ----------------------------------------------------------------------------- files

/// A file VectorCraft wrote gets its MIME type (`BEOS:TYPE`) from its name and contents, which
/// Tracker opens it by; files written with plain file calls have none.
fn typed(path: &str, result: Result<(), String>) -> Result<(), String> {
    if result.is_ok() && !host::type_file(Path::new(path)) {
        log::debug!(target: LOG, "couldn't set the type of {path}");
    }
    result
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{path}: not a file"));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn read_file_head(path: &str, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{path}: not a file"));
    }
    let mut out = vec![];
    std::fs::File::open(path).and_then(|f| f.take(max as u64).read_to_end(&mut out)).map_err(|e| e.to_string())?;
    Ok(out)
}

fn write_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    typed(path, fileio::write_atomic(Path::new(path), bytes).map_err(|e| e.to_string()))
}

/// The file panels in view, by id: where their answer goes.
fn find_photocraft() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map_or_else(|| std::path::PathBuf::from("/boot/home"), std::path::PathBuf::from);
    [
        std::path::PathBuf::from("/boot/system/apps/PhotoCraft"),
        std::path::PathBuf::from("/boot/system/non-packaged/apps/PhotoCraft"),
        home.join("config/apps/PhotoCraft"),
        home.join("config/non-packaged/apps/PhotoCraft"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn open_in_photocraft(path: &str) -> Result<bool, String> {
    let Some(app) = find_photocraft() else { return Ok(false) };
    // One PhotoCraft runs (B_SINGLE_LAUNCH): a running one takes the file and this launch ends.
    std::process::Command::new(&app).arg(path).spawn().map(|_| true).map_err(|e| format!("can't open {path} in {}: {e}", app.display()))
}

// ----------------------------------------------------------------------------- printing

/// File › Print through the Be print kit: the engine's print-ready PDF (every page and copy in
/// it) rasterised by hayro at the printer's resolution and spooled with `BPrintJob` (`print.rs`).
struct PrintKit;

fn print_job(printer: Option<&str>, title: &str, pdf: &[u8]) -> Result<String, String> {
    let options = print::Options {
        title: title.to_string(),
        // The copies are in the PDF already.
        copies: 1,
        // Artwork prints in colour: libprint's drivers start in monochrome, and their job setup's
        // choice (Shift+Print) stays once made.
        color: true,
        landscape: None,
        setup: print::shift_down() || std::env::var_os("VECTORCRAFT_PRINT_SETUP").is_some_and(|v| v != "0"),
        ..print::Options::default()
    };
    let store = print::Store::new(crate::prefs_dir::prefs_dir().map(|p| p.join("printers")));
    let printer = printer.map(str::to_string).or_else(|| print::printers().into_iter().find(|p| p.default).map(|p| p.name));
    let started = std::time::Instant::now();
    let result = print::print_pdf(printer.as_deref(), pdf.to_vec(), &options, &store).map_err(|e| e.to_string());
    match &result {
        Ok(receipt) => log::info!(target: LOG, "printed on {printer:?} in {:.1} s: {receipt}", started.elapsed().as_secs_f32()),
        Err(e) => log::warn!(target: LOG, "printing on {printer:?}: {e}"),
    }
    let to = printer.unwrap_or_else(|| "the default printer".into());
    result.map(|receipt| format!("Sent “{title}” to {to} ({receipt})"))
}

impl PrintService for PrintKit {
    fn printers(&mut self) -> Vec<Printer> {
        print::printers()
            .into_iter()
            .map(|p| {
                let mut printer = Printer::new(p.name);
                printer.default = p.default;
                printer
            })
            .collect()
    }

    fn print(&mut self, job: &PrintJob) -> Result<String, String> {
        print_job(job.printer, job.title, job.pdf)
    }

    fn shared_print(&self) -> Option<SharedPrintFn> {
        Some(Arc::new(|job: &PrintJob<'_>| print_job(job.printer, job.title, job.pdf)))
    }

    fn has_setup(&self) -> bool {
        true
    }

    /// The Printers preferences, where printers are added and set up.
    fn setup(&mut self, _printer: Option<&str>) -> Result<(), String> {
        std::process::Command::new("/boot/system/preferences/Printers")
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("can't open the Printers preferences: {e}"))
    }
}

// ----------------------------------------------------------------------------- screen colour

/// The screen colour pick in progress: its id and where its answer goes.
pub fn native() -> Services {
    Services {
        capture: Some(screen_sampler),
        read: Some(Box::new(read_file)),
        read_head: Some(Box::new(read_file_head)),
        write: Some(Box::new(write_file)),
        exists: Some(Arc::new(|p: &str| Path::new(p).exists())),
        write_shared: Some(Arc::new(write_file)),
        stream_shared: Some(Arc::new(|p: &str, fill: &mut dyn FnMut(&mut dyn std::io::Write) -> std::io::Result<()>| {
            typed(p, fileio::write_file_with(p, fill).map_err(|e| e.to_string()))
        })),
        clipboard: Some(Box::new(NativeClipboard)),
        clipboard_probe: Some(Box::new(|| Box::new(NativeClipboard))),
        clipboard_changes: Some(Box::new(|| Some(host::clipboard_count()))),
        reveal: Some(Box::new(|path: &str| host::reveal(path).then_some(()).ok_or_else(|| format!("can't show {path} in Tracker")))),
        open_file: Some(Box::new(|path: &str| host::open_file(path).then_some(()).ok_or_else(|| format!("can't open {path}")))),
        open_in_photocraft: Some(Box::new(open_in_photocraft)),
        print: Some(Box::new(PrintKit)),
        ..Default::default()
    }
}

use craft::platform::clipboard::{BITMAP, ClipboardBackend, ClipboardError, ClipboardImage, Flavor};
pub struct NativeClipboard;

impl ClipboardBackend for NativeClipboard {
    fn write(&mut self, flavors: &[Flavor]) -> Result<usize, ClipboardError> {
        let mut encoded = Vec::new();
        for flavor in flavors {
            if let Some(image) = flavor.rgba8_image() {
                use image::ImageEncoder;
                let mut png = Vec::new();
                image::codecs::png::PngEncoder::new(&mut png)
                    .write_image(&image.rgba, image.width, image.height, image::ExtendedColorType::Rgba8)
                    .map_err(|_| ClipboardError::Unavailable)?;
                encoded.push(Flavor::new("image/png", png));
            } else {
                encoded.push(flavor.clone());
            }
        }
        let data: Vec<_> = encoded.iter().map(|f| (f.mime.as_ref(), f.data.as_slice())).collect();
        host::clipboard_set_many(&data).then_some(0).ok_or(ClipboardError::Unavailable)
    }

    fn read(&mut self, mimes: &[&str], limit: u64) -> Result<Option<Flavor>, ClipboardError> {
        for &mime in mimes {
            if mime == BITMAP {
                if let Some(image) = self.read_image(limit)? {
                    return Ok(Some(Flavor::rgba8(&image)));
                }
            } else if let Some(bytes) = host::clipboard_get(mime) {
                if bytes.len() as u64 > limit {
                    return Err(ClipboardError::TooLarge { limit });
                }
                return Ok(Some(Flavor::new(mime.to_owned(), bytes)));
            }
        }
        Ok(None)
    }

    fn read_image(&mut self, limit: u64) -> Result<Option<ClipboardImage>, ClipboardError> {
        for mime in ["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp"] {
            if let Some(bytes) = host::clipboard_get(mime) {
                if bytes.len() as u64 > limit {
                    return Err(ClipboardError::TooLarge { limit });
                }
                let mut reader =
                    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|_| ClipboardError::Unavailable)?;
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(limit);
                reader.limits(limits);
                if let Ok(img) = reader.decode() {
                    if u64::from(img.width()) * u64::from(img.height()) > limit / 4 {
                        return Err(ClipboardError::TooLarge { limit });
                    }
                    return Ok(Some(ClipboardImage { width: img.width(), height: img.height(), rgba: img.into_rgba8().into_raw() }));
                }
            }
        }
        Ok(None)
    }

    fn read_files(&mut self, limit: usize) -> Result<Option<Vec<std::path::PathBuf>>, ClipboardError> {
        let Some(bytes) = host::clipboard_get("text/uri-list") else { return Ok(None) };
        let paths: Vec<_> = String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|line| line.strip_prefix("file://"))
            .filter(|p| p.starts_with('/'))
            .map(std::path::PathBuf::from)
            .collect();
        if paths.len() > limit {
            return Err(ClipboardError::TooLarge { limit: limit as u64 });
        }
        Ok(Some(paths))
    }

    fn has(&mut self, mimes: &[&str]) -> bool {
        let formats = host::clipboard_formats();
        mimes.iter().any(|&m| formats.iter().any(|f| f == m || (m == BITMAP && f.starts_with("image/"))))
    }
}

use craft::color_ui::ui::{CaptureResult, CaptureSource, StillCapture};
use craft::platform::screen::{Capture, ScreenError};
use std::sync::{
    Mutex,
    atomic::{AtomicI32, Ordering},
    mpsc::{Receiver, Sender, channel},
};
struct NativeCapture(Receiver<CaptureResult>);
impl CaptureSource for NativeCapture {
    fn poll(&self) -> Option<CaptureResult> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(ScreenError::Cancelled)),
        }
    }
}
static PICK: Mutex<Option<(i32, Sender<CaptureResult>, egui::Context)>> = Mutex::new(None);
fn screen_sampler(ctx: &egui::Context) -> Box<dyn CaptureSource> {
    static NEXT: AtomicI32 = AtomicI32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = channel();
    let t = vectorcraft_ui_egui::i18n::t;
    if let Ok(mut pick) = PICK.lock()
        && host::screen_pick(id, t("Click to pick · Esc to cancel"), t("Scroll to zoom"))
    {
        *pick = Some((id, tx, ctx.clone()));
        return Box::new(NativeCapture(rx));
    }
    Box::new(StillCapture::new(Err(ScreenError::Failed("Could not read the screen".into()))))
}
pub fn pick_answer(id: i32, picked: bool, rgb: u32) {
    let Some((_, tx, ctx)) = PICK.lock().ok().and_then(|mut p| p.take_if(|p| p.0 == id)) else { return };
    let [_, r, g, b] = rgb.to_be_bytes();
    let _ = tx.send(if picked { Ok(Capture::Color([r, g, b].map(|c| f32::from(c) / 255.0))) } else { Err(ScreenError::Cancelled) });
    ctx.request_repaint();
}
