//! Capturing video through kessel-video: a camera opened as getUserMedia's would be (cameraConstraints: up to 640x360
//! and 30 fps), or a screen as getDisplayMedia's, its frames handed on as tight I420 from a thread of its own until the capture is dropped, which closes
//! the device (and turns its light off). `DUVET_FAKE_VIDEO` swaps the system for kessel-video's fake backend, whose
//! camera draws a moving bar: the tests and the screenshots' stand-in for Chrome's fake devices.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use kessel_video::{CaptureConstraints, FrameSource, PixelFormat, SourceEvent, VideoBackend, VideoError};

use crate::camera::OpenError;

/// The size box and rate a camera is opened at (cameraConstraints' ideal 640x360, at most 30 fps).
pub const CAMERA_WIDTH: u32 = 640;
pub const CAMERA_HEIGHT: u32 = 360;
pub const CAMERA_FPS: u32 = 30;

/// The process's video backend.
pub fn backend() -> Arc<dyn VideoBackend> {
    static B: OnceLock<Arc<dyn VideoBackend>> = OnceLock::new();
    B.get_or_init(|| {
        if std::env::var_os("DUVET_FAKE_VIDEO").is_some() {
            return kessel_video::fake::FakeBackend::new(kessel_video::fake::FakeConfig::default());
        }
        kessel_video::system(Default::default()).unwrap_or_else(|err| {
            log::warn!("[video] no video backend: {err}");
            kessel_video::null()
        })
    })
    .clone()
}

/// A frame as tight I420.
#[derive(Clone)]
pub struct Frame {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// What a capture hands on.
pub enum Event {
    Frame(Frame),
    /// The device went away (unplugged, taken by the system): nothing more comes.
    Lost,
}

/// A running capture; dropping it stops it.
pub struct Capture {
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let (lock, cvar) = &*self.wake;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cvar.notify_all();
    }
}

/// Why a device didn't open, as getUserMedia's errors read (video.ts's cameraErrorMessage).
pub fn open_error(err: &VideoError) -> OpenError {
    match err {
        VideoError::NoPermission => OpenError::NotAllowed,
        VideoError::DeviceBusy => OpenError::InUse,
        VideoError::NotFound => OpenError::NotFound,
        _ => OpenError::Failed,
    }
}

/// openCamera: the camera picked, or the default one when that one is gone. Blocks while the device opens: call it
/// off the UI thread.
pub fn open_camera(id: &str, on: impl FnMut(Event) + Send + 'static) -> Result<Capture, OpenError> {
    let (wake, waker) = waker();
    let backend = backend();
    let constraints = CaptureConstraints::new(CAMERA_WIDTH, CAMERA_HEIGHT, CAMERA_FPS);
    let source = match backend.open_camera((!id.is_empty()).then_some(id), constraints.clone(), waker.clone()) {
        Ok(s) => s,
        Err(VideoError::NotFound) if !id.is_empty() => backend.open_camera(None, constraints, waker).map_err(|e| open_error(&e))?,
        Err(e) => return Err(open_error(&e)),
    };
    start(source, backend, wake, "duvet-camera", on).ok_or(OpenError::Failed)
}

fn waker() -> (Arc<(Mutex<bool>, Condvar)>, kessel_video::Wake) {
    let wake = Arc::new((Mutex::new(false), Condvar::new()));
    let waker: kessel_video::Wake = {
        let wake = wake.clone();
        Arc::new(move || {
            let (lock, cvar) = &*wake;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cvar.notify_all();
        })
    };
    (wake, waker)
}

fn start(source: Box<dyn FrameSource>, backend: Arc<dyn VideoBackend>, wake: Arc<(Mutex<bool>, Condvar)>, name: &str, on: impl FnMut(Event) + Send + 'static) -> Option<Capture> {
    let stop = Arc::new(AtomicBool::new(false));
    let capture = Capture { stop: stop.clone(), wake: wake.clone() };
    std::thread::Builder::new().name(name.into()).spawn(move || run(source, backend, stop, wake, on)).ok()?;
    Some(capture)
}

/// The size box and rate a screen is captured at: getDisplayMedia's own (the screen as it is, up to 30 fps), within
/// 1920x1080.
pub const SCREEN_WIDTH: u32 = 1920;
pub const SCREEN_HEIGHT: u32 = 1080;
pub const SCREEN_FPS: u32 = 30;

/// The app's main window as Windows knows it (its HWND), for the screen picker to open over; 0 until it's noted.
static PARENT_WINDOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Notes the window the screen picker opens over: Windows' picker can't open without one.
pub fn note_window(window: &gpui::Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if PARENT_WINDOW.load(Ordering::Relaxed) != 0 {
            return;
        }
        // The trait's: gpui's Window has a window_handle() of its own (its AnyWindowHandle).
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(w) = handle.as_raw() {
                PARENT_WINDOW.store(w.hwnd.get() as u64, Ordering::SeqCst);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
}

/// getDisplayMedia: the system's own picker where there is one (the portal on Wayland, Windows' and macOS's), else
/// the first display X11 lists; then its capture. None when the picker was cancelled or nothing could be captured
/// (said in the log only, as the source's console does). Blocks while the picker is open: call it off the UI thread.
pub fn open_screen(on: impl FnMut(Event) + Send + 'static) -> Option<Capture> {
    let backend = backend();
    let caps = backend.capabilities().screen;
    if !caps.supported {
        log::warn!("[video] screens can't be captured here");
        return None;
    }
    let selection = if caps.system_picker {
        let (tx, rx) = std::sync::mpsc::channel();
        // Windows' picker opens over the app's window, which it needs (the main window's HWND, noted as it draws).
        let mut options = kessel_video::PickOptions::new();
        let parent = PARENT_WINDOW.load(Ordering::SeqCst);
        if parent != 0 {
            options = options.with_parent_window(parent);
        }
        backend.pick_screen(options, Box::new(move |picked| {
            let _ = tx.send(picked);
        }));
        match rx.recv() {
            Ok(Ok(selection)) => selection,
            // Cancelled: the person closed the picker. Anything else is a failure, said as one.
            Ok(Err(VideoError::NotFound)) => {
                log::info!("[video] no screen picked");
                return None;
            }
            Ok(Err(err)) => {
                log::warn!("[video] the screen picker failed: {err}");
                return None;
            }
            Err(_) => return None,
        }
    } else {
        let listed = backend.screen_sources().unwrap_or_default();
        let Some(first) = listed.iter().find(|s| s.kind == kessel_video::ScreenKind::Display).or(listed.first()) else {
            log::warn!("[video] no screen to capture");
            return None;
        };
        kessel_video::ScreenSelection::Listed(first.id.clone())
    };
    let (wake, waker) = waker();
    let source = match backend.open_screen(&selection, CaptureConstraints::new(SCREEN_WIDTH, SCREEN_HEIGHT, SCREEN_FPS), waker) {
        Ok(s) => s,
        Err(err) => {
            log::warn!("[video] the screen didn't open: {err}");
            return None;
        }
    };
    start(source, backend, wake, "duvet-screen", on)
}

fn run(mut source: Box<dyn FrameSource>, backend: Arc<dyn VideoBackend>, stop: Arc<AtomicBool>, wake: Arc<(Mutex<bool>, Condvar)>, mut on: impl FnMut(Event)) {
    while !stop.load(Ordering::SeqCst) {
        while let Some(event) = source.try_event() {
            if matches!(event, SourceEvent::Ended(_) | SourceEvent::Error(_)) {
                log::warn!("[video] the capture stopped: {event:?}");
                on(Event::Lost);
                return;
            }
        }
        if let Some(frame) = source.try_recv() {
            // Even sizes: VP8's chroma and the tiles' pictures take them whole.
            let (w, h) = (frame.width & !1, frame.height & !1);
            if w == 0 || h == 0 {
                continue;
            }
            match backend.convert(&frame, w, h, PixelFormat::I420) {
                Ok(i420) => {
                    if let Some(planes) = i420.planes() {
                        on(Event::Frame(Frame { data: planes.to_tight(w, h).data.to_vec(), width: w, height: h }));
                    }
                }
                Err(err) => log::debug!("[video] a frame didn't convert: {err}"),
            }
            continue;
        }
        let (lock, cvar) = &*wake;
        let mut woken = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !*woken {
            woken = cvar.wait_timeout(woken, Duration::from_millis(100)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        *woken = false;
    }
}
