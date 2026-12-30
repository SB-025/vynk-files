//! Pictures, sound and films in another form, with what Windows brings along. The original always stays; the result is a new file beside it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use windows_future::{AsyncActionProgressHandler, AsyncStatus};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode};
use windows::Media::MediaProperties::{AudioEncodingQuality, MediaEncodingProfile, VideoEncodingQuality};
use windows::Media::Transcoding::MediaTranscoder;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::HSTRING;

use crate::archive::{Progress, ZipError, create_new, save_new, unique};
use crate::paths::verbatim;

type Res<T> = Result<T, ZipError>;

fn cant(path: &Path, e: impl std::fmt::Display) -> ZipError {
    ZipError::Refused(format!("\"{}\" couldn't be converted: {e}", path.file_name().unwrap_or_default().to_string_lossy()))
}

/// Converts a file to `to`: jpg, png, tiff, mp3, m4a, wav or mp4. Returns the new file.
pub fn convert(path: &Path, to: &str, progress: Progress) -> Res<PathBuf> {
    match to {
        "jpg" | "png" | "tiff" => picture(path, to),
        "mp3" | "m4a" | "wav" | "mp4" => media(path, to, progress),
        _ => Err(ZipError::Refused("VynK Files can't make this kind of file.".into())),
    }
}

fn picture(path: &Path, to: &str) -> Res<PathBuf> {
    let make = || -> windows::core::Result<Vec<u8>> {
        let stream = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?.OpenAsync(FileAccessMode::Read)?.join()?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
        // turned the way the camera was held
        let (w, h) = (decoder.OrientedPixelWidth()?, decoder.OrientedPixelHeight()?);
        let data = decoder
            .GetPixelDataTransformedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Straight, &BitmapTransform::new()?, ExifOrientationMode::RespectExifOrientation, ColorManagementMode::ColorManageToSRgb)?
            .join()?
            .DetachPixelData()?;
        let mut px = data.to_vec();
        let id = match to {
            "png" => BitmapEncoder::PngEncoderId()?,
            "tiff" => BitmapEncoder::TiffEncoderId()?,
            _ => BitmapEncoder::JpegEncoderId()?,
        };
        if to == "jpg" {
            // it knows no see-through: white shows instead, as on paper
            for p in px.chunks_exact_mut(4) {
                let a = u32::from(p[3]);
                p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8);
                p[3] = 255;
            }
        }
        let out = InMemoryRandomAccessStream::new()?;
        let encoder = BitmapEncoder::CreateAsync(id, &out)?.join()?;
        let alpha = if to == "jpg" { BitmapAlphaMode::Ignore } else { BitmapAlphaMode::Straight };
        encoder.SetPixelData(BitmapPixelFormat::Bgra8, alpha, w, h, decoder.DpiX()?, decoder.DpiY()?, &px)?;
        encoder.FlushAsync()?.join()?;
        let size = out.Size()? as u32;
        let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = make().map_err(|e| cant(path, e.message()))?;
    save_new(path.parent().unwrap_or(Path::new("")), &path.file_stem().unwrap_or_default().to_string_lossy(), &format!(".{to}"), &bytes)
}

fn media(path: &Path, to: &str, progress: Progress) -> Res<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let (made, file) = unique(dir, &path.file_stem().unwrap_or_default().to_string_lossy(), &format!(".{to}"), create_new)?;
    drop(file);
    let mut run = || -> windows::core::Result<bool> {
        let open = |p: &Path| StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join();
        let profile = match to {
            "mp3" => MediaEncodingProfile::CreateMp3(AudioEncodingQuality::High)?,
            "m4a" => MediaEncodingProfile::CreateM4a(AudioEncodingQuality::High)?,
            "wav" => MediaEncodingProfile::CreateWav(AudioEncodingQuality::High)?,
            _ => MediaEncodingProfile::CreateMp4(VideoEncodingQuality::Auto)?,
        };
        let ready = MediaTranscoder::new()?.PrepareFileTranscodeAsync(&open(path)?, &open(&made)?, &profile)?.join()?;
        if !ready.CanTranscode()? {
            return Err(windows::core::Error::new(windows::core::HRESULT(0x8000_4005_u32 as i32), "Windows can't read this kind of sound or film."));
        }
        let (tell, hear) = std::sync::mpsc::channel();
        let work = ready.TranscodeAsync()?;
        work.SetProgress(&AsyncActionProgressHandler::new(move |_, p| {
            let _ = tell.send(*p);
            Ok(())
        }))?;
        let mut at = 0.0;
        while work.Status()? == AsyncStatus::Started {
            at = hear.try_iter().last().unwrap_or(at);
            if !progress(at as u64, 100) {
                work.Cancel()?;
                // the file is let go of only when it has really stopped
                while work.Status()? == AsyncStatus::Started {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        work.GetResults()?;
        Ok(true)
    };
    let done = run();
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(verbatim(&made)); // our own, half made
    }
    match done {
        Ok(true) => Ok(made),
        Ok(false) => Err(ZipError::Cancelled),
        Err(e) => Err(cant(path, e.message())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_and_sound() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        let mut e = png::Encoder::new(std::fs::File::create(p("a.png")).unwrap(), 8, 4);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&[0; 128]).unwrap(); // all see-through
        let jpg = convert(&p("a.png"), "jpg", &mut |_, _| true).unwrap();
        assert_eq!(jpg, p("a.jpg"));
        assert!(std::fs::read(&jpg).unwrap().starts_with(&[0xFF, 0xD8]));
        let back = convert(&jpg, "png", &mut |_, _| true).unwrap();
        assert_eq!(back, p("a (2).png"), "the first one stays");
        let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(back).unwrap())).read_info().unwrap();
        let mut px = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut px).unwrap();
        assert_eq!((info.width, info.height), (8, 4));
        assert!(px[..3].iter().all(|c| *c > 250), "white, not black: {:?}", &px[..4]);

        // one second of a tone
        let sound: Vec<u8> = (0..44100).flat_map(|i| (((f64::from(i) * 0.06).sin() * 9000.0) as i16).to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + sound.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        for v in [1u16, 1] {
            wav.extend(v.to_le_bytes());
        }
        wav.extend(44100u32.to_le_bytes());
        wav.extend(88200u32.to_le_bytes());
        for v in [2u16, 16] {
            wav.extend(v.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend((sound.len() as u32).to_le_bytes());
        wav.extend(sound);
        std::fs::write(p("s.wav"), wav).unwrap();
        let mp3 = convert(&p("s.wav"), "mp3", &mut |_, _| true).unwrap();
        assert!(std::fs::metadata(mp3).unwrap().len() > 5000);
        assert!(matches!(convert(&p("s.wav"), "m4a", &mut |_, _| false), Err(ZipError::Cancelled)) && !p("s.m4a").exists());
        std::fs::write(p("no.wav"), "nonsense").unwrap();
        assert!(convert(&p("no.wav"), "mp3", &mut |_, _| true).is_err() && !p("no.mp3").exists());
        assert!(convert(&p("no.wav"), "jpg", &mut |_, _| true).is_err() && !p("no.jpg").exists());
    }
}
