//! Windows audio capture via WASAPI shared-mode event-driven input (`windows` 0.62).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::mpsc;
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    DEVICE_STATE_ACTIVE, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eConsole,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::PCWSTR;

use super::VoiceError;
use super::audio::{
    AudioDevice, CaptureChunk, CaptureHandle, downsample_i16_to_16k_mono_s16le,
    downsample_to_16k_mono_s16le, pcm16_rms_level,
};

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: paired with `CoInitializeEx` on this thread.
        unsafe { CoUninitialize() };
    }
}

pub(super) fn list_input_devices() -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    // SAFETY: COM init/uninit balanced via `ComGuard`.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _guard = hr.is_ok().then_some(ComGuard);

    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return devices;
    };
    let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .ok()
        .and_then(|d| device_id(&d));
    let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) })
    else {
        return devices;
    };
    let count = unsafe { collection.GetCount() }.unwrap_or(0);
    for idx in 0..count {
        let Ok(dev) = (unsafe { collection.Item(idx) }) else {
            continue;
        };
        let Some(id) = device_id(&dev) else {
            continue;
        };
        let name = device_name(&dev).unwrap_or_else(|| id.clone());
        let is_default = default_id.as_deref() == Some(id.as_str());
        devices.push(AudioDevice {
            id,
            name,
            is_default,
        });
    }
    devices
}

fn device_id(dev: &IMMDevice) -> Option<String> {
    let pwstr = unsafe { dev.GetId() }.ok()?;
    let id = unsafe { pwstr.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
    id
}

fn device_name(dev: &IMMDevice) -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    let store: IPropertyStore = unsafe { dev.OpenPropertyStore(STGM_READ) }.ok()?;
    let prop = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok()?;
    let text = prop.to_string();
    (!text.is_empty()).then_some(text)
}

pub(super) fn start_capture(
    device: Option<String>,
    tx: mpsc::Sender<CaptureChunk>,
) -> Result<CaptureHandle, VoiceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), VoiceError>>(1);

    let thread = std::thread::Builder::new()
        .name("pled-voice-capture".to_string())
        .spawn(move || {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let _guard = hr.is_ok().then_some(ComGuard);

            let run = capture_loop(device.as_deref(), &thread_stop, &tx, &ready_tx);
            if let Err(err) = run {
                let _ = ready_tx.send(Err(err));
            }
        })
        .map_err(|err| VoiceError::OpenFailed(format!("failed to spawn capture thread: {err}")))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(CaptureHandle::new(stop, thread)),
        Ok(Err(err)) => {
            let _ = thread.join();
            Err(err)
        }
        Err(_) => {
            let _ = thread.join();
            Err(VoiceError::OpenFailed(
                "audio capture thread exited unexpectedly".to_string(),
            ))
        }
    }
}

fn capture_loop(
    device_id: Option<&str>,
    stop: &Arc<AtomicBool>,
    tx: &mpsc::Sender<CaptureChunk>,
    ready_tx: &std::sync::mpsc::SyncSender<Result<(), VoiceError>>,
) -> Result<(), VoiceError> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| VoiceError::OpenFailed(format!("MMDeviceEnumerator failed: {e}")))?;

    let device: IMMDevice = match device_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => {
            let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
                .map_err(|e| VoiceError::OpenFailed(format!("device '{id}' unavailable: {e}")))?
        }
        None => unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
            .map_err(|e| VoiceError::OpenFailed(format!("no default microphone: {e}")))?,
    };

    let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
        .map_err(|e| VoiceError::OpenFailed(format!("IAudioClient activate failed: {e}")))?;
    let format_ptr = unsafe { audio_client.GetMixFormat() }
        .map_err(|e| VoiceError::OpenFailed(format!("GetMixFormat failed: {e}")))?;
    let format = unsafe { *format_ptr };
    let is_float = is_ieee_float(format_ptr, &format);
    let src_rate = format.nSamplesPerSec;
    let channels = format.nChannels;
    let bits = format.wBitsPerSample;

    // 100 ms buffer duration in 100-ns units.
    let init_res = unsafe {
        audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            1_000_000,
            0,
            format_ptr,
            None,
        )
    };
    unsafe { CoTaskMemFree(Some(format_ptr.cast())) };
    init_res.map_err(|e| VoiceError::OpenFailed(format!("WASAPI Initialize failed: {e}")))?;

    let event = unsafe { CreateEventW(None, false, false, None) }
        .map_err(|e| VoiceError::OpenFailed(format!("CreateEventW failed: {e}")))?;
    if let Err(e) = unsafe { audio_client.SetEventHandle(event) } {
        unsafe {
            let _ = CloseHandle(event);
        }
        return Err(VoiceError::OpenFailed(format!(
            "SetEventHandle failed: {e}"
        )));
    }
    let capture: IAudioCaptureClient = match unsafe { audio_client.GetService() } {
        Ok(c) => c,
        Err(e) => {
            unsafe {
                let _ = CloseHandle(event);
            }
            return Err(VoiceError::OpenFailed(format!(
                "IAudioCaptureClient failed: {e}"
            )));
        }
    };
    if let Err(e) = unsafe { audio_client.Start() } {
        unsafe {
            let _ = CloseHandle(event);
        }
        return Err(VoiceError::OpenFailed(format!("WASAPI Start failed: {e}")));
    }

    let _ = ready_tx.send(Ok(()));
    let mut pending = Vec::<u8>::with_capacity(6400);

    while !stop.load(Ordering::Acquire) {
        let wait = unsafe { WaitForSingleObject(event, 100) };
        if wait != WAIT_OBJECT_0 {
            continue;
        }
        loop {
            let packet_frames = unsafe { capture.GetNextPacketSize() }.unwrap_or(0);
            if packet_frames == 0 {
                break;
            }
            let mut data_ptr = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            if unsafe { capture.GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None) }
                .is_err()
            {
                break;
            }
            let sample_count = (frames as usize) * usize::from(channels);
            let pcm = if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                vec![0u8; ((frames as usize) * 16_000 / src_rate.max(1) as usize).max(1) * 2]
            } else if is_float && bits == 32 {
                let slice =
                    unsafe { std::slice::from_raw_parts(data_ptr as *const f32, sample_count) };
                downsample_to_16k_mono_s16le(slice, src_rate, channels)
            } else if bits == 16 {
                let slice =
                    unsafe { std::slice::from_raw_parts(data_ptr as *const i16, sample_count) };
                downsample_i16_to_16k_mono_s16le(slice, src_rate, channels)
            } else {
                Vec::new()
            };
            let _ = unsafe { capture.ReleaseBuffer(frames) };
            pending.extend_from_slice(&pcm);
            while pending.len() >= 3_200 {
                let chunk: Vec<u8> = pending.drain(..3_200).collect();
                let level = pcm16_rms_level(&chunk);
                if tx
                    .blocking_send(CaptureChunk {
                        pcm16: chunk,
                        level,
                    })
                    .is_err()
                {
                    unsafe {
                        let _ = audio_client.Stop();
                        let _ = CloseHandle(event);
                    }
                    return Ok(());
                }
            }
        }
    }

    unsafe {
        let _ = audio_client.Stop();
        let _ = CloseHandle(event);
    }
    Ok(())
}

fn is_ieee_float(ptr: *const WAVEFORMATEX, format: &WAVEFORMATEX) -> bool {
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    if format.wFormatTag == WAVE_FORMAT_IEEE_FLOAT {
        return true;
    }
    if format.wFormatTag == WAVE_FORMAT_EXTENSIBLE as u16 {
        let ext = unsafe { &*(ptr as *const WAVEFORMATEXTENSIBLE) };
        let sub = unsafe { std::ptr::addr_of!(ext.SubFormat).read_unaligned() };
        return sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    }
    false
}
