//! Linux audio capture via runtime `dlopen` (zero link-time ALSA/Pulse dependencies):
//! tries `libpulse-simple.so.0` first (covers PulseAudio and PipeWire via
//! `pipewire-pulse`), then falls back to `libasound.so.2`.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pled_harness_types::VOICE_SAMPLE_RATE;
use tokio::sync::mpsc;

use super::VoiceError;
use super::audio::{AudioDevice, CaptureChunk, CaptureHandle, pcm16_rms_level};

/// 100 ms of mono 16 kHz signed 16-bit PCM = 1600 frames = 3200 bytes.
const CHUNK_FRAMES: usize = 1_600;
const CHUNK_BYTES: usize = CHUNK_FRAMES * 2;

const PA_SAMPLE_S16LE: c_int = 3;
const PA_STREAM_RECORD: c_int = 2;

const SND_PCM_STREAM_CAPTURE: c_int = 1;
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
const EPIPE: isize = -32;

#[repr(C)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

struct DynLib(*mut c_void);

// SAFETY: only used inside the single owning thread / dropped after join.
unsafe impl Send for DynLib {}

impl DynLib {
    fn open(name: &str) -> Option<Self> {
        let cname = CString::new(name).ok()?;
        // SAFETY: `cname` is a valid NUL-terminated library name.
        let handle = unsafe { libc::dlopen(cname.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        (!handle.is_null()).then_some(Self(handle))
    }

    unsafe fn sym<T: Copy>(&self, name: &str) -> Option<T> {
        let cname = CString::new(name).ok()?;
        // SAFETY: caller supplies the exact C function pointer signature matching `name`.
        let ptr = unsafe { libc::dlsym(self.0, cname.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: caller guarantees `T` is a function pointer type of the same size as `*mut c_void`.
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
    }
}

impl Drop for DynLib {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle came from `dlopen` and is dropped exactly once.
            unsafe { libc::dlclose(self.0) };
        }
    }
}

type PaSimpleNewFn = unsafe extern "C" fn(
    server: *const c_char,
    name: *const c_char,
    dir: c_int,
    dev: *const c_char,
    stream_name: *const c_char,
    ss: *const PaSampleSpec,
    map: *const c_void,
    attr: *const PaBufferAttr,
    error: *mut c_int,
) -> *mut c_void;
type PaSimpleReadFn = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
type PaSimpleFreeFn = unsafe extern "C" fn(*mut c_void);

type SndPcmOpenFn = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
type SndPcmSetParamsFn =
    unsafe extern "C" fn(*mut c_void, c_int, c_int, u32, u32, c_int, u32) -> c_int;
type SndPcmReadiFn = unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> isize;
type SndPcmPrepareFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type SndPcmCloseFn = unsafe extern "C" fn(*mut c_void) -> c_int;
type SndDeviceNameHintFn =
    unsafe extern "C" fn(c_int, *const c_char, *mut *mut *mut c_void) -> c_int;
type SndDeviceNameGetHintFn = unsafe extern "C" fn(*const c_void, *const c_char) -> *mut c_char;
type SndDeviceNameFreeHintFn = unsafe extern "C" fn(*mut *mut c_void) -> c_int;

pub(super) fn list_input_devices() -> Vec<AudioDevice> {
    if let Some(devices) = list_pulse_input_devices()
        && !devices.is_empty()
    {
        return devices;
    }
    list_alsa_input_devices()
}

/// Enumerates PulseAudio / PipeWire input sources via `pactl --format=json list sources`
/// with a bounded 400 ms timeout, skipping `.monitor` loopback sources.
fn list_pulse_input_devices() -> Option<Vec<AudioDevice>> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn run_pactl_bounded(args: &[&str], timeout: Duration) -> Option<String> {
        let mut child = Command::new("pactl")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return None;
                    }
                    let mut buf = Vec::new();
                    let _ = stdout.read_to_end(&mut buf);
                    return String::from_utf8(buf).ok();
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    let timeout = Duration::from_millis(400);
    let default_source = run_pactl_bounded(&["get-default-source"], timeout)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let json_raw = run_pactl_bounded(&["--format=json", "list", "sources"], timeout)?;
    parse_pactl_sources(&json_raw, &default_source)
}

fn parse_pactl_sources(json_raw: &str, default_source: &str) -> Option<Vec<AudioDevice>> {
    let entries: Vec<serde_json::Value> = serde_json::from_str(json_raw).ok()?;
    let mut devices = Vec::new();
    for entry in entries {
        let Some(name) = entry.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if name.is_empty() || name.ends_with(".monitor") {
            continue;
        }
        let desc = entry
            .get("description")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(name);
        if !devices.iter().any(|d: &AudioDevice| d.id == name) {
            devices.push(AudioDevice {
                id: name.to_string(),
                name: desc.to_string(),
                is_default: !default_source.is_empty() && name == default_source,
            });
        }
    }
    Some(devices)
}

fn list_alsa_input_devices() -> Vec<AudioDevice> {
    let mut devices = Vec::new();
    let Some(lib) = DynLib::open("libasound.so.2") else {
        return devices;
    };
    // SAFETY: ALSA symbol signatures match libasound's stable C ABI.
    let (Some(get_hints), Some(get_hint), Some(free_hints)) = (unsafe {
        (
            lib.sym::<SndDeviceNameHintFn>("snd_device_name_hint"),
            lib.sym::<SndDeviceNameGetHintFn>("snd_device_name_get_hint"),
            lib.sym::<SndDeviceNameFreeHintFn>("snd_device_name_free_hint"),
        )
    }) else {
        return devices;
    };

    let iface = c"pcm";
    let mut hints: *mut *mut c_void = ptr::null_mut();
    // SAFETY: `hints` is initialized by ALSA on return == 0 and freed before returning.
    if unsafe { get_hints(-1, iface.as_ptr(), &mut hints) } != 0 || hints.is_null() {
        return devices;
    }

    let mut cur = hints;
    // SAFETY: ALSA terminates the hint array with a NULL pointer.
    while unsafe { !(*cur).is_null() } {
        let hint = unsafe { *cur };
        let ioid = take_c_string(unsafe { get_hint(hint, c"IOID".as_ptr()) });
        let accepts_input = ioid
            .as_deref()
            .is_none_or(|dir| dir.eq_ignore_ascii_case("Input"));
        if accepts_input
            && let Some(id) = take_c_string(unsafe { get_hint(hint, c"NAME".as_ptr()) })
            && !id.is_empty()
            && id != "null"
        {
            let desc = take_c_string(unsafe { get_hint(hint, c"DESC".as_ptr()) })
                .map(|d| d.lines().next().unwrap_or(&d).trim().to_string())
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| id.clone());
            let is_default = id == "default";
            if !devices.iter().any(|d: &AudioDevice| d.id == id) {
                devices.push(AudioDevice {
                    id,
                    name: desc,
                    is_default,
                });
            }
        }
        cur = unsafe { cur.add(1) };
    }
    unsafe { free_hints(hints) };
    devices
}

fn take_c_string(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: ALSA allocates hint strings with `malloc` and transfers ownership to the caller.
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    unsafe { libc::free(ptr.cast()) };
    Some(s)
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
            if let Ok(stream) = open_pulse(device.as_deref()) {
                let _ = ready_tx.send(Ok(()));
                stream.run(thread_stop, tx);
                return;
            }
            match open_alsa(device.as_deref()) {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    stream.run(thread_stop, tx);
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err));
                }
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

struct PulseStream {
    _lib: DynLib,
    handle: *mut c_void,
    read: PaSimpleReadFn,
    free: PaSimpleFreeFn,
}

fn open_pulse(device: Option<&str>) -> Result<PulseStream, VoiceError> {
    let lib = DynLib::open("libpulse-simple.so.0")
        .ok_or_else(|| VoiceError::Unavailable("libpulse-simple.so.0 not found".to_string()))?;
    // SAFETY: PulseAudio simple API signatures match libpulse-simple.so.0.
    let (Some(new_fn), Some(read_fn), Some(free_fn)) = (unsafe {
        (
            lib.sym::<PaSimpleNewFn>("pa_simple_new"),
            lib.sym::<PaSimpleReadFn>("pa_simple_read"),
            lib.sym::<PaSimpleFreeFn>("pa_simple_free"),
        )
    }) else {
        return Err(VoiceError::Unavailable(
            "libpulse-simple symbols missing".to_string(),
        ));
    };

    let dev_c = device
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "default")
        .and_then(|s| CString::new(s).ok());
    let ss = PaSampleSpec {
        format: PA_SAMPLE_S16LE,
        rate: VOICE_SAMPLE_RATE,
        channels: 1,
    };
    let attr = PaBufferAttr {
        maxlength: u32::MAX,
        tlength: u32::MAX,
        prebuf: u32::MAX,
        minreq: u32::MAX,
        fragsize: CHUNK_BYTES as u32,
    };
    let mut err: c_int = 0;
    // SAFETY: all pointers outlive the call; `attr` and `ss` are initialized.
    let handle = unsafe {
        new_fn(
            ptr::null(),
            c"pled-harness".as_ptr(),
            PA_STREAM_RECORD,
            dev_c.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
            c"voice-input".as_ptr(),
            &ss,
            ptr::null(),
            &attr,
            &mut err,
        )
    };
    if handle.is_null() {
        return Err(VoiceError::OpenFailed(format!(
            "PulseAudio open failed (code {err})"
        )));
    }
    Ok(PulseStream {
        _lib: lib,
        handle,
        read: read_fn,
        free: free_fn,
    })
}

impl PulseStream {
    fn run(self, stop: Arc<AtomicBool>, tx: mpsc::Sender<CaptureChunk>) {
        let mut buf = vec![0u8; CHUNK_BYTES];
        let mut err: c_int = 0;
        while !stop.load(Ordering::Acquire) {
            // SAFETY: `buf` holds exactly `CHUNK_BYTES` writable bytes.
            let rc =
                unsafe { (self.read)(self.handle, buf.as_mut_ptr().cast(), buf.len(), &mut err) };
            if rc < 0 {
                log::warn!("PulseAudio read stopped (code {err})");
                break;
            }
            let level = pcm16_rms_level(&buf);
            if tx
                .blocking_send(CaptureChunk {
                    pcm16: buf.clone(),
                    level,
                })
                .is_err()
            {
                break;
            }
        }
    }
}

impl Drop for PulseStream {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: handle came from `pa_simple_new` and is freed before `_lib` unloads.
            unsafe { (self.free)(self.handle) };
        }
    }
}

struct AlsaStream {
    _lib: DynLib,
    pcm: *mut c_void,
    readi: SndPcmReadiFn,
    prepare: SndPcmPrepareFn,
    close: SndPcmCloseFn,
}

fn open_alsa(device: Option<&str>) -> Result<AlsaStream, VoiceError> {
    let lib = DynLib::open("libasound.so.2").ok_or_else(|| {
        VoiceError::Unavailable("no audio library found (PulseAudio or ALSA)".into())
    })?;
    // SAFETY: ALSA PCM API signatures match libasound.so.2.
    let (Some(open_fn), Some(params_fn), Some(readi_fn), Some(prepare_fn), Some(close_fn)) = (unsafe {
        (
            lib.sym::<SndPcmOpenFn>("snd_pcm_open"),
            lib.sym::<SndPcmSetParamsFn>("snd_pcm_set_params"),
            lib.sym::<SndPcmReadiFn>("snd_pcm_readi"),
            lib.sym::<SndPcmPrepareFn>("snd_pcm_prepare"),
            lib.sym::<SndPcmCloseFn>("snd_pcm_close"),
        )
    }) else {
        return Err(VoiceError::Unavailable("libasound symbols missing".into()));
    };

    let dev = device
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("default");
    let dev_c = CString::new(dev)
        .map_err(|_| VoiceError::OpenFailed(format!("invalid ALSA device '{dev}'")))?;
    let mut pcm: *mut c_void = ptr::null_mut();
    // SAFETY: `pcm` receives the opened handle on rc == 0.
    let rc = unsafe { open_fn(&mut pcm, dev_c.as_ptr(), SND_PCM_STREAM_CAPTURE, 0) };
    if rc < 0 || pcm.is_null() {
        return Err(VoiceError::OpenFailed(format!(
            "ALSA open failed for '{dev}' (code {rc})"
        )));
    }
    let prc = unsafe {
        params_fn(
            pcm,
            SND_PCM_FORMAT_S16_LE,
            SND_PCM_ACCESS_RW_INTERLEAVED,
            1,
            VOICE_SAMPLE_RATE,
            1,
            100_000,
        )
    };
    if prc < 0 {
        unsafe { close_fn(pcm) };
        return Err(VoiceError::OpenFailed(format!(
            "ALSA set_params failed (code {prc})"
        )));
    }
    Ok(AlsaStream {
        _lib: lib,
        pcm,
        readi: readi_fn,
        prepare: prepare_fn,
        close: close_fn,
    })
}

impl AlsaStream {
    fn run(self, stop: Arc<AtomicBool>, tx: mpsc::Sender<CaptureChunk>) {
        let mut buf = vec![0u8; CHUNK_BYTES];
        while !stop.load(Ordering::Acquire) {
            // SAFETY: `buf` has space for `CHUNK_FRAMES` mono 16-bit samples.
            let frames = unsafe { (self.readi)(self.pcm, buf.as_mut_ptr().cast(), CHUNK_FRAMES) };
            if frames == EPIPE {
                unsafe { (self.prepare)(self.pcm) };
                continue;
            }
            if frames < 0 {
                log::warn!("ALSA capture read stopped (code {frames})");
                break;
            }
            let bytes = (frames as usize).saturating_mul(2).min(buf.len());
            if bytes == 0 {
                continue;
            }
            let pcm16 = buf[..bytes].to_vec();
            let level = pcm16_rms_level(&pcm16);
            if tx.blocking_send(CaptureChunk { pcm16, level }).is_err() {
                break;
            }
        }
    }
}

impl Drop for AlsaStream {
    fn drop(&mut self) {
        if !self.pcm.is_null() {
            // SAFETY: handle came from `snd_pcm_open` and is closed before `_lib` unloads.
            unsafe { (self.close)(self.pcm) };
        }
    }
}
