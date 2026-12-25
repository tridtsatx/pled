//! macOS audio capture via AudioToolbox `AudioQueueNewInput` (zero extra crates).

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pled_harness_types::VOICE_SAMPLE_RATE;
use tokio::sync::mpsc;

use super::VoiceError;
use super::audio::{AudioDevice, CaptureChunk, CaptureHandle, pcm16_rms_level};

const NUM_BUFFERS: usize = 3;
const CHUNK_BYTES: u32 = 3_200; // 100 ms @ 16 kHz mono s16le
const AUDIO_FORMAT_LINEAR_PCM: u32 = 0x6C70_636D; // 'lpcm'
const LINEAR_PCM_FLAG_SIGNED_INT: u32 = 1 << 2;
const LINEAR_PCM_FLAG_PACKED: u32 = 1 << 3;

#[repr(C)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioQueueBuffer {
    audio_data_bytes_capacity: u32,
    audio_data: *mut c_void,
    audio_data_byte_size: u32,
    user_data: *mut c_void,
    packet_description_capacity: u32,
    packet_descriptions: *mut c_void,
    packet_description_count: u32,
}

type AudioQueueRef = *mut c_void;
type AudioQueueBufferRef = *mut AudioQueueBuffer;
type AudioQueueInputCallback = unsafe extern "C" fn(
    user_data: *mut c_void,
    aq: AudioQueueRef,
    buffer: AudioQueueBufferRef,
    start_time: *const c_void,
    num_packet_descs: u32,
    packet_descs: *const c_void,
);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewInput(
        format: *const AudioStreamBasicDescription,
        callback: AudioQueueInputCallback,
        user_data: *mut c_void,
        callback_run_loop: *mut c_void,
        callback_run_loop_mode: *const c_void,
        flags: u32,
        out_aq: *mut AudioQueueRef,
    ) -> i32;
    fn AudioQueueAllocateBuffer(
        aq: AudioQueueRef,
        byte_size: u32,
        out_buffer: *mut AudioQueueBufferRef,
    ) -> i32;
    fn AudioQueueEnqueueBuffer(
        aq: AudioQueueRef,
        buffer: AudioQueueBufferRef,
        num_packet_descs: u32,
        packet_descs: *const c_void,
    ) -> i32;
    fn AudioQueueStart(aq: AudioQueueRef, start_time: *const c_void) -> i32;
    fn AudioQueueStop(aq: AudioQueueRef, immediate: u8) -> i32;
    fn AudioQueueDispose(aq: AudioQueueRef, immediate: u8) -> i32;
}

struct QueueState {
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<CaptureChunk>,
}

unsafe extern "C" fn input_callback(
    user_data: *mut c_void,
    aq: AudioQueueRef,
    buffer: AudioQueueBufferRef,
    _start_time: *const c_void,
    _num_packet_descs: u32,
    _packet_descs: *const c_void,
) {
    if user_data.is_null() || buffer.is_null() {
        return;
    }
    // SAFETY: `user_data` stays alive until `AudioQueueDispose(aq, 1)` finishes.
    let state = unsafe { &*(user_data as *const QueueState) };
    if state.stop.load(Ordering::Acquire) {
        return;
    }
    let buf = unsafe { &*buffer };
    if !buf.audio_data.is_null() && buf.audio_data_byte_size > 0 {
        let slice = unsafe {
            std::slice::from_raw_parts(
                buf.audio_data as *const u8,
                buf.audio_data_byte_size as usize,
            )
        };
        let pcm16 = slice.to_vec();
        let level = pcm16_rms_level(&pcm16);
        let _ = state.tx.try_send(CaptureChunk { pcm16, level });
    }
    if !state.stop.load(Ordering::Acquire) {
        unsafe { AudioQueueEnqueueBuffer(aq, buffer, 0, ptr::null()) };
    }
}

pub(super) fn list_input_devices() -> Vec<AudioDevice> {
    Vec::new()
}

pub(super) fn start_capture(
    _device: Option<String>,
    tx: mpsc::Sender<CaptureChunk>,
) -> Result<CaptureHandle, VoiceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), VoiceError>>(1);

    let thread = std::thread::Builder::new()
        .name("pled-voice-capture".to_string())
        .spawn(move || {
            let state = Box::new(QueueState {
                stop: Arc::clone(&thread_stop),
                tx,
            });
            let state_ptr = Box::into_raw(state);
            let format = AudioStreamBasicDescription {
                sample_rate: f64::from(VOICE_SAMPLE_RATE),
                format_id: AUDIO_FORMAT_LINEAR_PCM,
                format_flags: LINEAR_PCM_FLAG_SIGNED_INT | LINEAR_PCM_FLAG_PACKED,
                bytes_per_packet: 2,
                frames_per_packet: 1,
                bytes_per_frame: 2,
                channels_per_frame: 1,
                bits_per_channel: 16,
                reserved: 0,
            };
            let mut aq: AudioQueueRef = ptr::null_mut();
            let status = unsafe {
                AudioQueueNewInput(
                    &format,
                    input_callback,
                    state_ptr.cast(),
                    ptr::null_mut(),
                    ptr::null(),
                    0,
                    &mut aq,
                )
            };
            if status != 0 || aq.is_null() {
                unsafe { drop(Box::from_raw(state_ptr)) };
                let _ = ready_tx.send(Err(VoiceError::OpenFailed(format!(
                    "AudioQueueNewInput failed (status {status})"
                ))));
                return;
            }
            for _ in 0..NUM_BUFFERS {
                let mut buf: AudioQueueBufferRef = ptr::null_mut();
                if unsafe { AudioQueueAllocateBuffer(aq, CHUNK_BYTES, &mut buf) } != 0
                    || buf.is_null()
                {
                    unsafe {
                        AudioQueueDispose(aq, 1);
                        drop(Box::from_raw(state_ptr));
                    }
                    let _ = ready_tx.send(Err(VoiceError::OpenFailed(
                        "AudioQueueAllocateBuffer failed".to_string(),
                    )));
                    return;
                }
                unsafe { AudioQueueEnqueueBuffer(aq, buf, 0, ptr::null()) };
            }
            let start_status = unsafe { AudioQueueStart(aq, ptr::null()) };
            if start_status != 0 {
                unsafe {
                    AudioQueueDispose(aq, 1);
                    drop(Box::from_raw(state_ptr));
                }
                let _ = ready_tx.send(Err(VoiceError::OpenFailed(format!(
                    "AudioQueueStart failed (status {start_status})"
                ))));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            while !thread_stop.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            unsafe {
                AudioQueueStop(aq, 1);
                AudioQueueDispose(aq, 1);
                drop(Box::from_raw(state_ptr));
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
