//! Reads the text in pictures and PDFs with the text recognition built into Windows. Nothing is sent anywhere.
//! Limits follow Tinycast's `Helpers/ClipboardTextHelper/ClipboardTextExtractor.swift` (AGPL-3.0).

use windows::core::Result;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

const MAX_TEXT_BYTES: usize = 32_000;
const MAX_PAGES: u32 = 64;
const MAX_PIXELS: f64 = 16_000_000.0;
const PAGE_LONG_SIDE: f32 = 2200.0;

/// The text in a picture or PDF, empty if there is none. Blocks, for seconds with a long PDF.
pub fn read(data: &[u8], pdf: bool) -> std::result::Result<String, String> {
    // A thread of its own, because waiting for these calls needs a multithreaded COM apartment.
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: paired with CoUninitialize on this thread, after everything made in between is dropped.
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(|e| e.message())?;
                let text = extract(data, pdf);
                CoUninitialize();
                text
            }
        })
        .join()
        .unwrap_or_else(|_| Err("text recognition stopped unexpectedly".into()))
    })
}

fn extract(data: &[u8], pdf: bool) -> std::result::Result<String, String> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "Windows has no text recognition for your languages. Add one in Settings, under Language")?;
    let read = || {
        let stream = stream_of(data)?;
        if pdf {
            read_pdf(&engine, &stream)
        } else {
            read_picture(&engine, &stream)
        }
    };
    let mut text = read().map_err(|e| format!("couldn't read the text: {}", e.message()))?;
    cut(&mut text);
    Ok(text)
}

fn cut(text: &mut String) {
    if text.len() > MAX_TEXT_BYTES {
        let end = (0..=MAX_TEXT_BYTES).rev().find(|&n| text.is_char_boundary(n)).unwrap_or(0);
        text.truncate(end);
    }
}

fn stream_of(data: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(data)?;
    writer.StoreAsync()?.join()?;
    // Without this the writer closes the stream when it goes.
    writer.DetachStream()?;
    stream.Seek(0)?;
    Ok(stream)
}

fn read_picture(engine: &OcrEngine, stream: &InMemoryRandomAccessStream) -> Result<String> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (width, height) = (f64::from(decoder.PixelWidth()?), f64::from(decoder.PixelHeight()?));
    let longest = f64::from(OcrEngine::MaxImageDimension()?);
    let scale = (longest / width.max(height)).min((MAX_PIXELS / (width * height)).sqrt()).min(1.0);
    let transform = BitmapTransform::new()?;
    if scale < 1.0 {
        transform.SetScaledWidth((width * scale).max(1.0) as u32)?;
        transform.SetScaledHeight((height * scale).max(1.0) as u32)?;
    }
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut lines = vec![];
    for line in result.Lines()? {
        lines.push(line.Text()?.to_string_lossy());
    }
    Ok(lines.join("\n"))
}

/// Windows can draw PDF pages but not hand over their text, so every page is drawn and read.
fn read_pdf(engine: &OcrEngine, stream: &InMemoryRandomAccessStream) -> Result<String> {
    let document = PdfDocument::LoadFromStreamAsync(stream)?.join()?;
    let mut text = String::new();
    for n in 0..document.PageCount()?.min(MAX_PAGES) {
        let page = document.GetPage(n)?;
        let size = page.Size()?;
        let scale = PAGE_LONG_SIDE / size.Width.max(size.Height).max(1.0);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((size.Width * scale).max(1.0) as u32)?;
        options.SetDestinationHeight((size.Height * scale).max(1.0) as u32)?;
        let drawn = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&drawn, &options)?.join()?;
        drawn.Seek(0)?;
        let found = read_picture(engine, &drawn)?;
        if !text.is_empty() && !found.is_empty() {
            text.push('\n');
        }
        text.push_str(&found);
        if text.len() >= MAX_TEXT_BYTES {
            break;
        }
    }
    Ok(text)
}
