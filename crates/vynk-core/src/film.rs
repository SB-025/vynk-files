//! Plays films and sound with what Windows itself has, and hands out the pictures one by one, so that any window can show
//! them.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerFailedEventArgs};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
use windows::core::{IInspectable, Interface, Result};

/// One picture of a film: blue, green, red and opacity for every point, the top row first.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Where a film is copied to on the graphics card, and from there to memory.
struct Canvas {
    context: ID3D11DeviceContext,
    texture: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    surface: IDirect3DSurface,
    width: u32,
    height: u32,
}
// used by one thread at a time, and the device is told to guard itself as well
unsafe impl Send for Canvas {}

fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
    }
    let (device, context) = (device.ok_or_else(windows::core::Error::empty)?, context.ok_or_else(windows::core::Error::empty)?);
    let _ = unsafe { device.cast::<ID3D10Multithread>()?.SetMultithreadProtected(true) };
    Ok((device, context))
}

impl Canvas {
    fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, width: u32, height: u32) -> Result<Self> {
        let mut what = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let (mut texture, mut staging) = (None, None);
        unsafe {
            device.CreateTexture2D(&what, None, Some(&mut texture))?;
            what.Usage = D3D11_USAGE_STAGING;
            what.BindFlags = 0;
            what.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            device.CreateTexture2D(&what, None, Some(&mut staging))?;
        }
        let (texture, staging) = (texture.ok_or_else(windows::core::Error::empty)?, staging.ok_or_else(windows::core::Error::empty)?);
        let surface = unsafe { CreateDirect3D11SurfaceFromDXGISurface(&texture.cast::<IDXGISurface>()?)? }.cast()?;
        Ok(Self { context: context.clone(), texture, staging, surface, width, height })
    }
    fn read(&self) -> Result<Frame> {
        let line = self.width as usize * 4;
        let mut pixels = vec![0; line * self.height as usize];
        unsafe {
            self.context.CopyResource(&self.staging, &self.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (y, to) in pixels.chunks_exact_mut(line).enumerate() {
                std::ptr::copy_nonoverlapping(map.pData.cast::<u8>().add(y * map.RowPitch as usize), to.as_mut_ptr(), line);
            }
            self.context.Unmap(&self.staging, 0);
        }
        Ok(Frame { width: self.width, height: self.height, pixels })
    }
}

/// What a player tells while it plays.
pub enum Told {
    /// The next picture; an older one that wasn't shown yet is no longer needed.
    Frame(Frame),
    Failed,
}

pub struct Film {
    player: MediaPlayer,
}

/// Films larger than this are shown smaller; nobody sees it in a preview, and it is far less work.
const WIDEST: u32 = 1280;

impl Film {
    /// Starts to play a file. `tell` is called from other threads.
    pub fn play(path: &Path, tell: impl Fn(Told) + Send + Sync + 'static) -> std::result::Result<Self, String> {
        Self::start(path, Arc::new(tell)).map_err(|e| e.message())
    }
    fn start(path: &Path, tell: Arc<dyn Fn(Told) + Send + Sync>) -> Result<Self> {
        let source = MediaSource::CreateFromStorageFile(&crate::extract::stored(path)?)?;
        let player = MediaPlayer::new()?;
        player.SetIsVideoFrameServerEnabled(true)?;
        // no entry in Windows' own controls for what is only looked at
        player.CommandManager()?.SetIsEnabled(false)?;
        let (device, context) = device()?;
        let canvas: Mutex<Option<Canvas>> = Mutex::new(None);
        let say = tell.clone();
        player.VideoFrameAvailable(&TypedEventHandler::<MediaPlayer, IInspectable>::new(move |p, _| {
            let Some(p) = p.as_ref() else { return Ok(()) };
            let s = p.PlaybackSession()?;
            let (w, h) = (s.NaturalVideoWidth()?, s.NaturalVideoHeight()?);
            if w == 0 || h == 0 {
                return Ok(());
            }
            let by = f64::from(w.min(WIDEST)) / f64::from(w);
            let (w, h) = ((f64::from(w) * by).round() as u32, ((f64::from(h) * by).round() as u32).max(1));
            let mut c = canvas.lock();
            if c.as_ref().is_none_or(|c| (c.width, c.height) != (w, h)) {
                *c = Some(Canvas::new(&device, &context, w, h)?);
            }
            if let Some(c) = c.as_ref() {
                p.CopyFrameToVideoSurface(&c.surface)?;
                say(Told::Frame(c.read()?));
            }
            Ok(())
        }))?;
        player.MediaFailed(&TypedEventHandler::<MediaPlayer, MediaPlayerFailedEventArgs>::new(move |_, _| {
            tell(Told::Failed);
            Ok(())
        }))?;
        player.SetSource(&source)?;
        player.Play()?;
        Ok(Self { player })
    }
    pub fn playing(&self) -> bool {
        self.player.PlaybackSession().and_then(|s| s.PlaybackState()).is_ok_and(|s| s == MediaPlaybackState::Playing || s == MediaPlaybackState::Opening || s == MediaPlaybackState::Buffering)
    }
    /// Pauses, or goes on; at the end it starts again.
    pub fn toggle(&self) {
        if self.playing() {
            let _ = self.player.Pause();
        } else {
            let (at, all) = self.at();
            if all > Duration::ZERO && at + Duration::from_millis(200) >= all {
                self.seek(Duration::ZERO);
            }
            let _ = self.player.Play();
        }
    }
    /// How far it is, and how long the whole is.
    pub fn at(&self) -> (Duration, Duration) {
        let of = |t: Result<TimeSpan>| Duration::from_nanos(t.map_or(0, |t| t.Duration.max(0)) as u64 * 100);
        match self.player.PlaybackSession() {
            Ok(s) => (of(s.Position()), of(s.NaturalDuration())),
            Err(_) => Default::default(),
        }
    }
    pub fn seek(&self, to: Duration) {
        if let Ok(s) = self.player.PlaybackSession() {
            let _ = s.SetPosition(TimeSpan { Duration: (to.as_nanos() / 100) as i64 });
        }
    }
}
impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        let _ = self.player.Close(); // the file is free again
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plays_sound() {
        // every Windows has this one
        let p = Path::new(r"C:\Windows\Media\Alarm01.wav");
        if !p.exists() {
            return;
        }
        let f = Film::play(p, |_| {}).unwrap();
        for _ in 0..100 {
            if f.at().1 > Duration::ZERO {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        f.toggle();
        assert!(f.at().1 > Duration::from_secs(1));
        f.seek(Duration::from_secs(1));
    }
}
