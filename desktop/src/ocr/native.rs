use super::{marks, pixels::Picture};
use serde_json::Value;
use std::error::Error;
use std::path::Path;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::Result as WinResult;
use windows::Foundation::{AsyncOperationCompletedHandler, AsyncStatus};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    THREAD_PRIORITY_NORMAL,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

struct Apartment {
    restore_priority: bool,
}

impl Apartment {
    fn enter() -> WinResult<Self> {
        // windows-rs caches agile WinRT activation factories for the life
        // of the process. Keep the MTA alive just as long, even when the
        // last OCR thread exits between two screenshots.
        static MTA: OnceLock<WinResult<()>> = OnceLock::new();
        MTA.get_or_init(|| unsafe { CoIncrementMTAUsage().map(|_| ()) })
            .clone()?;
        // SAFETY: Initialization and teardown are paired on this OCR worker
        // thread. GetCurrentThread returns a pseudo-handle owned by Windows.
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            let thread = GetCurrentThread();
            let restore_priority = GetThreadPriority(thread) == THREAD_PRIORITY_NORMAL.0
                && SetThreadPriority(thread, THREAD_PRIORITY_BELOW_NORMAL).is_ok();
            Ok(Self { restore_priority })
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: This guard pairs only the thread's own RoInitialize.
        unsafe {
            if self.restore_priority {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
            }
            RoUninitialize();
        }
    }
}

fn engine() -> WinResult<Option<OcrEngine>> {
    let languages = OcrEngine::AvailableRecognizerLanguages()?;
    let count = languages.Size()?;
    let mut english = None;
    for i in 0..count {
        let language = languages.GetAt(i)?;
        let tag = language
            .LanguageTag()?
            .to_string_lossy()
            .to_ascii_lowercase();
        if tag == "en-us" {
            english = Some(language);
            break;
        }
        if english.is_none() && tag.starts_with("en") {
            english = Some(language);
        }
    }
    if let Some(language) = english {
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&language) {
            return Ok(Some(engine));
        }
    }
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(Some(engine));
    }
    for i in 0..count {
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&languages.GetAt(i)?) {
            return Ok(Some(engine));
        }
    }
    Ok(None)
}

fn bitmap(picture: &Picture) -> WinResult<SoftwareBitmap> {
    let writer = DataWriter::new()?;
    // Stream small blocks into WinRT to avoid another full BGRA allocation.
    let mut bgra = Vec::with_capacity(64 * 1024);
    for block in picture.grey.chunks(16 * 1024) {
        bgra.clear();
        for &v in block {
            bgra.extend_from_slice(&[v, v, v, 255]);
        }
        writer.WriteBytes(&bgra)?;
    }
    let bytes = writer.DetachBuffer()?;
    writer.Close()?;
    SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &bytes,
        BitmapPixelFormat::Bgra8,
        picture.width as i32,
        picture.height as i32,
        BitmapAlphaMode::Ignore,
    )
}

fn lines(result: &OcrResult, picture: &Picture) -> WinResult<Value> {
    let mut lines = Vec::new();
    let recognized = result.Lines()?;
    for i in 0..recognized.Size()? {
        let line = recognized.GetAt(i)?;
        let parts = line.Words()?;
        let mut words = Vec::new();
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for j in 0..parts.Size()? {
            let word = parts.GetAt(j)?;
            let r = word.BoundingRect()?;
            let rect = [r.X, r.Y, r.X + r.Width, r.Y + r.Height];
            bounds[0] = bounds[0].min(rect[0]);
            bounds[1] = bounds[1].min(rect[1]);
            bounds[2] = bounds[2].max(rect[2]);
            bounds[3] = bounds[3].max(rect[3]);
            words.push(picture.boxed(word.Text()?.to_string_lossy(), rect));
        }
        if !words.is_empty() {
            let mut item = picture.boxed(line.Text()?.to_string_lossy(), bounds);
            item["words"] = Value::Array(words);
            lines.push(item);
        }
    }
    Ok(Value::Array(lines))
}

fn read(path: &Path) -> Result<Value, Box<dyn Error>> {
    if path.as_os_str().is_empty() {
        return Err("no picture named".into());
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let _worker = Apartment::enter()?;
    let engine = engine()?.ok_or("no-ocr-language: Windows has no text recognition language installed (Settings > Time & language > Language & region > add a language with 'Optical character recognition')")?;
    let picture = Picture::read(path, OcrEngine::MaxImageDimension()?)?;
    let bitmap = bitmap(&picture)?;
    let op = engine.RecognizeAsync(&bitmap)?;
    if op.Status()? == AsyncStatus::Started {
        let (send, receive) = mpsc::channel();
        op.SetCompleted(&AsyncOperationCompletedHandler::<OcrResult>::new(
            move |_, _| {
                let _ = send.send(());
                Ok(())
            },
        ))?;
        if receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_err()
        {
            let _ = op.Cancel();
            return Err("timeout".into());
        }
    }
    let result = op.GetResults()?;
    bitmap.Close()?;
    let mut lines = lines(&result, &picture)?;
    marks::add(&mut lines, &picture);
    Ok(lines)
}

/// Read an existing screenshot file on a background thread. Returns the
/// recognized lines, including original-pixel boxes for individual words.
pub fn read_panel(path: &Path) -> Result<Value, String> {
    read(path).map_err(|error| error.to_string())
}
