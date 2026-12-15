//! The system's sound while a screen is shared with its audio (getDisplayMedia's audio, as WebView2 gives it on
//! Windows): what the other apps play, through WASAPI's process loopback with this app's own process tree left out, so
//! the voices of the call it plays aren't sent back to the people speaking. Windows 10 2004 or later; elsewhere there's
//! none, and the share goes on without it, as the source's does when the browser gives no audio track.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// The rate the loopback is captured at.
pub const RATE: u32 = 48_000;

/// Captures the system's sound, mixed to mono at 48 kHz, each block to `on_block`, until `stop` is set: an error when
/// it can't start.
#[cfg(windows)]
pub fn open(on_block: impl FnMut(&[f32]) + Send + 'static, stop: Arc<AtomicBool>) -> Result<(), String> {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("screen-audio".into())
        .spawn(move || win::run(on_block, stop, ready_tx))
        .map_err(|e| e.to_string())?;
    ready_rx.recv().map_err(|e| e.to_string())?
}

#[cfg(not(windows))]
pub fn open(_on_block: impl FnMut(&[f32]) + Send + 'static, _stop: Arc<AtomicBool>) -> Result<(), String> {
    Err("the system's sound can't be captured here".into())
}

#[cfg(windows)]
mod win {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
        AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
        IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForSingleObject};
    use windows::Win32::System::Variant::VT_BLOB;
    use windows::core::{HRESULT, IUnknown, Interface, Ref, implement};

    use super::RATE;

    /// The activation's end, which ActivateAudioInterfaceAsync calls on a thread of its own.
    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Done(std::sync::mpsc::Sender<()>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _operation: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
            if self.0.send(()).is_err() {
                log::warn!("[audio] the system's sound activated after it was given up");
            }
            Ok(())
        }
    }

    /// The process loopback's client, this app's process tree left out.
    unsafe fn client() -> Result<IAudioClient, String> {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: unsafe { GetCurrentProcessId() }, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE } },
        };
        // Never dropped: PROPVARIANT's Drop is PropVariantClear, which frees a blob with CoTaskMemFree, and this blob is
        // `params`, on this frame (#163, #500).
        let mut prop = std::mem::ManuallyDrop::new(PROPVARIANT::default());
        // SAFETY: the variant's blob points at `params`, which outlives the activation (it's waited for below).
        unsafe {
            let inner = &mut *prop.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB { cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: &mut params as *mut _ as *mut u8 };
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let done: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
        let operation = unsafe { ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*prop), &done) }.map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| "the loopback didn't activate".to_string())?;
        let mut result = HRESULT(0);
        let mut unknown: Option<IUnknown> = None;
        unsafe { operation.GetActivateResult(&mut result, &mut unknown) }.map_err(|e| e.to_string())?;
        result.ok().map_err(|e| e.to_string())?;
        unknown.ok_or("no audio client")?.cast::<IAudioClient>().map_err(|e| e.to_string())
    }

    /// The client started, its capture service and the event it signals.
    unsafe fn start(format: &WAVEFORMATEX) -> Result<(IAudioClient, IAudioCaptureClient, HANDLE), String> {
        unsafe {
            if let Err(e) = CoInitializeEx(None, COINIT_MULTITHREADED).ok() {
                log::debug!("[audio] COM on the system's sound's thread: {e}");
            }
            let client = client()?;
            let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, format, None).map_err(|e| e.to_string())?;
            let event = CreateEventW(None, false, false, None).map_err(|e| e.to_string())?;
            client.SetEventHandle(event).map_err(|e| e.to_string())?;
            let capture: IAudioCaptureClient = client.GetService().map_err(|e| e.to_string())?;
            client.Start().map_err(|e| e.to_string())?;
            Ok((client, capture, event))
        }
    }

    pub(super) fn run(mut on_block: impl FnMut(&[f32]), stop: Arc<AtomicBool>, ready: std::sync::mpsc::Sender<Result<(), String>>) {
        // 16-bit stereo PCM at 48 kHz, which the process loopback converts to.
        let format = WAVEFORMATEX { wFormatTag: 1, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let (client, capture, event) = match unsafe { start(&format) } {
            Ok(s) => s,
            Err(e) => {
                if ready.send(Err(e)).is_err() {
                    log::warn!("[audio] the system's sound failed after it was given up");
                }
                return;
            }
        };
        if ready.send(Ok(())).is_err() {
            stop.store(true, Ordering::SeqCst);
        }
        let mut mono: Vec<f32> = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            if unsafe { WaitForSingleObject(event, 100) } != WAIT_OBJECT_0 {
                continue;
            }
            loop {
                let size = match unsafe { capture.GetNextPacketSize() } {
                    Ok(s) => s,
                    Err(e) => {
                        log::warn!("[audio] the system's sound: {e}");
                        break;
                    }
                };
                if size == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
                if let Err(e) = unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) } {
                    log::warn!("[audio] the system's sound: {e}");
                    break;
                }
                mono.clear();
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    mono.resize(frames as usize, 0.);
                } else {
                    // SAFETY: GetBuffer hands `frames` frames of the format asked for, two 16-bit samples each.
                    let samples = unsafe { std::slice::from_raw_parts(data as *const i16, frames as usize * 2) };
                    mono.extend(samples.chunks_exact(2).map(|lr| (lr[0] as f32 + lr[1] as f32) / 65536.));
                }
                if let Err(e) = unsafe { capture.ReleaseBuffer(frames) } {
                    log::warn!("[audio] the system's sound: {e}");
                    break;
                }
                on_block(&mono);
            }
        }
        unsafe {
            if let Err(e) = client.Stop() {
                log::debug!("[audio] the system's sound didn't stop: {e}");
            }
            if let Err(e) = CloseHandle(event) {
                log::debug!("[audio] the system's sound's event didn't close: {e}");
            }
        }
    }

    #[cfg(test)]
    mod tests {
        /// Activating the loopback, granted or not, frees nothing it didn't allocate: the variant's blob is on the
        /// stack, and freeing it as CoTaskMem ends the process with 0xc0000374 (heap corruption).
        #[test]
        fn activating_the_loopback_leaves_the_heap_alone() {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                let _ = super::client();
            }
        }
    }
}
