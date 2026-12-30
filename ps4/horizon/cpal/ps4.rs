//! cpal on the PS4: one stereo output, the console's main audio port (libSceAudioOut), fed by a
//! thread that asks the game for one buffer at a time. There is no input.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::traits::{DeviceTrait, HostTrait, StreamTrait};
use crate::{
    BackendSpecificError, BuildStreamError, Data, DefaultStreamConfigError, DeviceNameError,
    DevicesError, InputCallbackInfo, OutputCallbackInfo, OutputStreamTimestamp, PauseStreamError,
    PlayStreamError, SampleFormat, SampleRate, StreamConfig, StreamError, StreamInstant,
    SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange,
    SupportedStreamConfigsError,
};

#[link(name = "SceAudioOut")]
extern "C" {
    fn sceAudioOutInit() -> i32;
    fn sceAudioOutOpen(user: i32, kind: i32, index: i32, frames: u32, rate: u32, format: u32)
        -> i32;
    /// Blocks until the port has taken the buffer; null waits for what it holds to be played.
    fn sceAudioOutOutput(handle: i32, samples: *const f32) -> i32;
    fn sceAudioOutClose(handle: i32) -> i32;
}

#[link(name = "kernel")]
extern "C" {
    fn sceKernelGetProcessTime() -> u64;
    fn scePthreadSelf() -> usize;
    fn scePthreadSetprio(thread: usize, priority: i32) -> i32;
}

const USER_SYSTEM: i32 = 255;
const PORT_MAIN: i32 = 0;
const FORMAT_FLOAT_STEREO: u32 = 4;
const RATE: u32 = 48000;
const CHANNELS: u16 = 2;
/// A port takes buffers of a multiple of 256 frames, up to 2048.
const STEP: u32 = 256;
const MOST: u32 = 2048;
const DEFAULT: u32 = 512;
/// Above the game's other threads (700; a lower number runs first), so that loading a world does
/// not starve the sound.
const PRIORITY: i32 = 400;

#[derive(Default)]
pub struct Devices(bool);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device;

pub struct Host;

pub type SupportedInputConfigs = std::vec::IntoIter<SupportedStreamConfigRange>;
pub type SupportedOutputConfigs = std::vec::IntoIter<SupportedStreamConfigRange>;

pub struct Stream {
    playing: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    pub fn new() -> Result<Self, crate::HostUnavailable> {
        Ok(Host)
    }
}

impl HostTrait for Host {
    type Devices = Devices;
    type Device = Device;

    fn is_available() -> bool {
        true
    }

    fn devices(&self) -> Result<Devices, DevicesError> {
        Ok(Devices(false))
    }

    fn default_input_device(&self) -> Option<Device> {
        None
    }

    fn default_output_device(&self) -> Option<Device> {
        Some(Device)
    }
}

impl Iterator for Devices {
    type Item = Device;

    fn next(&mut self) -> Option<Device> {
        (!std::mem::replace(&mut self.0, true)).then_some(Device)
    }
}

fn buffer_sizes() -> SupportedBufferSize {
    SupportedBufferSize::Range {
        min: STEP,
        max: MOST,
    }
}

fn config() -> SupportedStreamConfig {
    SupportedStreamConfig::new(CHANNELS, SampleRate(RATE), buffer_sizes(), SampleFormat::F32)
}

fn failed(call: &str, code: i32) -> BuildStreamError {
    BuildStreamError::BackendSpecific {
        err: BackendSpecificError {
            description: format!("{call} failed: {code:#x}"),
        },
    }
}

impl DeviceTrait for Device {
    type SupportedInputConfigs = SupportedInputConfigs;
    type SupportedOutputConfigs = SupportedOutputConfigs;
    type Stream = Stream;

    fn name(&self) -> Result<String, DeviceNameError> {
        Ok("PS4".to_owned())
    }

    fn supported_input_configs(
        &self,
    ) -> Result<SupportedInputConfigs, SupportedStreamConfigsError> {
        Ok(Vec::new().into_iter())
    }

    fn supported_output_configs(
        &self,
    ) -> Result<SupportedOutputConfigs, SupportedStreamConfigsError> {
        Ok(vec![SupportedStreamConfigRange::new(
            CHANNELS,
            SampleRate(RATE),
            SampleRate(RATE),
            buffer_sizes(),
            SampleFormat::F32,
        )]
        .into_iter())
    }

    fn default_input_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError> {
        Err(DefaultStreamConfigError::StreamTypeNotSupported)
    }

    fn default_output_config(&self) -> Result<SupportedStreamConfig, DefaultStreamConfigError> {
        Ok(config())
    }

    fn build_input_stream_raw<D, E>(
        &self,
        _config: &StreamConfig,
        _sample_format: SampleFormat,
        _data_callback: D,
        _error_callback: E,
        _timeout: Option<Duration>,
    ) -> Result<Stream, BuildStreamError>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
        E: FnMut(StreamError) + Send + 'static,
    {
        Err(BuildStreamError::StreamConfigNotSupported)
    }

    fn build_output_stream_raw<D, E>(
        &self,
        config: &StreamConfig,
        sample_format: SampleFormat,
        mut data_callback: D,
        mut error_callback: E,
        _timeout: Option<Duration>,
    ) -> Result<Stream, BuildStreamError>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
        E: FnMut(StreamError) + Send + 'static,
    {
        if config.channels != CHANNELS
            || config.sample_rate.0 != RATE
            || sample_format != SampleFormat::F32
        {
            return Err(BuildStreamError::StreamConfigNotSupported);
        }
        let frames = match config.buffer_size {
            crate::BufferSize::Default => DEFAULT,
            crate::BufferSize::Fixed(frames) => frames.clamp(STEP, MOST).next_multiple_of(STEP),
        };
        // Fails harmlessly when something already initialized the library.
        unsafe { sceAudioOutInit() };
        let handle = unsafe {
            sceAudioOutOpen(USER_SYSTEM, PORT_MAIN, 0, frames, RATE, FORMAT_FLOAT_STEREO)
        };
        if handle < 0 {
            return Err(failed("sceAudioOutOpen", handle));
        }
        let playing = Arc::new(AtomicBool::new(false));
        let closing = Arc::new(AtomicBool::new(false));
        let (plays, closes) = (playing.clone(), closing.clone());
        let thread = std::thread::Builder::new()
            .name("ps4 audio".into())
            .spawn(move || {
                unsafe { scePthreadSetprio(scePthreadSelf(), PRIORITY) };
                let mut samples = vec![0.0f32; frames as usize * CHANNELS as usize];
                let latency = u64::from(frames) * 2_000_000 / u64::from(RATE);
                let instant = |micros: u64| {
                    StreamInstant::new(
                        (micros / 1_000_000) as i64,
                        (micros % 1_000_000) as u32 * 1000,
                    )
                };
                while !closes.load(Ordering::Acquire) {
                    if !plays.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    samples.fill(0.0);
                    let now = unsafe { sceKernelGetProcessTime() };
                    let mut data = unsafe {
                        Data::from_parts(
                            samples.as_mut_ptr().cast(),
                            samples.len(),
                            SampleFormat::F32,
                        )
                    };
                    let info = OutputCallbackInfo::new(OutputStreamTimestamp {
                        callback: instant(now),
                        playback: instant(now + latency),
                    });
                    data_callback(&mut data, &info);
                    let result = unsafe { sceAudioOutOutput(handle, samples.as_ptr()) };
                    if result < 0 {
                        error_callback(StreamError::BackendSpecific {
                            err: BackendSpecificError {
                                description: format!("sceAudioOutOutput failed: {result:#x}"),
                            },
                        });
                        break;
                    }
                }
                unsafe {
                    sceAudioOutOutput(handle, std::ptr::null());
                    sceAudioOutClose(handle);
                }
            });
        match thread {
            Ok(thread) => Ok(Stream {
                playing,
                closing,
                thread: Some(thread),
            }),
            Err(_) => {
                unsafe { sceAudioOutClose(handle) };
                Err(BuildStreamError::DeviceNotAvailable)
            }
        }
    }
}

impl StreamTrait for Stream {
    fn play(&self) -> Result<(), PlayStreamError> {
        self.playing.store(true, Ordering::Release);
        Ok(())
    }

    fn pause(&self) -> Result<(), PauseStreamError> {
        self.playing.store(false, Ordering::Release);
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
