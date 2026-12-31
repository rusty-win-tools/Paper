use anyhow::{Context, Result, ensure};
use image::{Rgb, RgbImage};
use pulse_ui::egui::{Vec2, vec2};
use std::marker::PhantomData;
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::Streams::{
        Buffer, DataReader, DataWriter, InMemoryRandomAccessStream, InputStreamOptions,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

pub struct Apartment(PhantomData<*const ()>);

impl Apartment {
    pub fn start() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub struct Renderer {
    pdf: PdfDocument,
    _source: InMemoryRandomAccessStream,
}

impl Renderer {
    // Preview, OCR and export use the same snapshot even if the file changes on disk.
    pub fn open(bytes: &[u8]) -> Result<Self> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(bytes)?;
        ensure!(
            writer.StoreAsync()?.get()? as usize == bytes.len(),
            "Incomplete PDF input"
        );
        writer.DetachStream()?;
        stream.Seek(0)?;
        let pdf = PdfDocument::LoadFromStreamAsync(&stream)?
            .get()
            .context("Windows cannot render this PDF")?;
        Ok(Self {
            pdf,
            _source: stream,
        })
    }

    pub fn count(&self) -> Result<usize> {
        Ok(self.pdf.PageCount()? as usize)
    }

    pub fn points(&self, index: usize) -> Result<Vec2> {
        let page = self.pdf.GetPage(index.try_into()?)?;
        let size = page.Size()?;
        page.Close()?;
        let points = vec2(size.Width, size.Height) * (72. / 96.);
        ensure!(
            (0.1..=10.).contains(&(points.x / points.y))
                && points.min_elem() >= 12.
                && points.max_elem() <= 14_400.,
            "Unsupported dimensions on page {}",
            index + 1
        );
        Ok(points)
    }

    pub fn base(&self, index: Option<usize>, size: Vec2, edge: u32) -> Result<RgbImage> {
        if let Some(index) = index {
            return self.page(index, edge);
        }
        let pixels = size * (edge as f32 / size.max_elem());
        Ok(RgbImage::from_pixel(
            pixels.x.round() as u32,
            pixels.y.round() as u32,
            Rgb([255; 3]),
        ))
    }

    pub fn page(&self, index: usize, edge: u32) -> Result<RgbImage> {
        let page = self.pdf.GetPage(index.try_into()?)?;
        let size = page.Size()?;
        let ratio = size.Width / size.Height;
        ensure!(
            (0.1..=10.).contains(&ratio) && size.Width > 0.,
            "Unsupported page dimensions"
        );
        let scale = edge as f32 / size.Width.max(size.Height);
        let options = PdfPageRenderOptions::new()?;
        options.SetIsIgnoringHighContrast(true)?;
        options.SetDestinationWidth((scale * size.Width).round() as u32)?;
        options.SetDestinationHeight((scale * size.Height).round() as u32)?;
        let stream = InMemoryRandomAccessStream::new()?;
        let result = page
            .RenderWithOptionsToStreamAsync(&stream, &options)?
            .get();
        page.Close()?;
        result?;
        let size = u32::try_from(stream.Size()?)?;
        ensure!(
            (1..=80 << 20).contains(&size),
            "Page exceeds the render limit"
        );
        let data = stream
            .GetInputStreamAt(0)?
            .ReadAsync(&Buffer::Create(size)?, size, InputStreamOptions::None)?
            .get()?;
        let mut bytes = vec![0; size as usize];
        DataReader::FromBuffer(&data)?.ReadBytes(&mut bytes)?;
        Ok(image::load_from_memory(&bytes)?.into_rgb8())
    }
}
