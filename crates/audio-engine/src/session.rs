//! Live real-time `cpal` audio session driving [`DspPipeline`] on a dedicated worker thread.
//!
//! Real-time safety contract:
//! - All `cpal` input, output, and monitor callbacks perform **zero** `Mutex::lock`,
//!   **zero** heap allocations, **zero** logging, **zero** disk I/O, and **zero** blocking.
//! - All `cpal` stream error callbacks only store atomic error code/flag values.
//! - Sample-rate conversion runs strictly on the DSP worker thread.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{ErrorKind, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::devices::find_device_by_id;
use crate::params::{SharedMeters, SharedParams};
use crate::pipeline::DspPipeline;
use crate::resample::{downmix_to_mono, upmix_mono_to_stereo, StreamingResampler};
use crate::ring::{SpscBridge, SpscConsumer, SpscProducer};
use crate::{FRAME_SIZE, INTERNAL_SAMPLE_RATE};

const STATE_STOPPED: u8 = 0;
const STATE_RUNNING: u8 = 1;
const STATE_ERROR: u8 = 2;

const ERR_NONE: u8 = 0;
const ERR_DEVICE_DISCONNECTED: u8 = 1;
const ERR_RESAMPLER: u8 = 2;

const DISCONNECTED_MESSAGE: &str = "Audio device disconnected";

/// Fixed chunk size used by pre-allocated scratch buffers inside RT callbacks.
const CALLBACK_CHUNK_FRAMES: usize = 1_024;
/// Maximum input samples pulled per DSP worker iteration (keeps `StreamingResampler` alloc-free).
const MAX_WORKER_IN_CHUNK: usize = 2_048;
/// Pre-allocated capacity for resampler output and frame accumulation buffers on the DSP worker.
const WORKER_SCRATCH_CAPACITY: usize = 4_096;
/// Number of slots in the lock-free monitor-swap command ring buffer.
const MONITOR_CMD_CAPACITY: usize = 8;
/// Minimum and maximum sleep durations for adaptive DSP worker wakeups.
const WORKER_MIN_SLEEP: Duration = Duration::from_micros(1_000);
const WORKER_MAX_SLEEP: Duration = Duration::from_micros(9_000);

/// Estimates how long the DSP worker can sleep before `in_chunk_size` samples accumulate,
/// cutting idle timer wakeups from ~500 Hz (2 ms polling) down to ~100–120 Hz.
fn compute_worker_sleep(occupied: usize, needed: usize, sample_rate: u32) -> Duration {
    if occupied >= needed || sample_rate == 0 {
        return WORKER_MIN_SLEEP;
    }
    let missing = (needed - occupied) as f64;
    let secs = (missing / sample_rate as f64) * 0.9;
    Duration::from_secs_f64(secs.clamp(
        WORKER_MIN_SLEEP.as_secs_f64(),
        WORKER_MAX_SLEEP.as_secs_f64(),
    ))
}

/// Current lifecycle state of an [`AudioSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    Stopped,
    Running,
    Error(String),
}

/// Errors returned when starting or updating an [`AudioSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionError {
    /// No audio device matched the requested ID.
    DeviceNotFound(String),
    /// The monitor device matched the active output device (feedback loop hazard).
    MonitorMatchesOutput(String),
    /// The device default sample format is not supported (`f32`, `i16`, `i32`, `u16`).
    UnsupportedSampleFormat(String),
    /// Failed to construct the resampler for a device sample rate.
    Resampler(String),
    /// Failed to build a `cpal` stream.
    StreamBuild(String),
    /// Failed to start a `cpal` stream.
    StreamStart(String),
    /// Invalid stream configuration (e.g., zero sample rate or zero channels).
    InvalidConfig(String),
    /// Failed to deliver a monitor attach/detach command to the DSP worker thread.
    MonitorCommandFailed(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeviceNotFound(id) => write!(f, "audio device not found: {id}"),
            Self::MonitorMatchesOutput(id) => {
                write!(f, "monitor device must differ from output device: {id}")
            }
            Self::UnsupportedSampleFormat(fmt_name) => {
                write!(f, "unsupported sample format: {fmt_name}")
            }
            Self::Resampler(msg) => write!(f, "resampler error: {msg}"),
            Self::StreamBuild(msg) => write!(f, "failed to build audio stream: {msg}"),
            Self::StreamStart(msg) => write!(f, "failed to start audio stream: {msg}"),
            Self::InvalidConfig(msg) => write!(f, "invalid audio configuration: {msg}"),
            Self::MonitorCommandFailed(msg) => {
                write!(f, "failed to update monitor stream: {msg}")
            }
        }
    }
}

impl std::error::Error for SessionError {}

/// Configuration required to start an [`AudioSession`].
pub struct SessionConfig {
    pub input_device_id: String,
    pub output_device_id: String,
    pub monitor_device_id: Option<String>,
    pub params: Arc<SharedParams>,
    pub meters: Arc<SharedMeters>,
}

struct SessionFlags {
    stop_flag: AtomicBool,
    error_flag: AtomicBool,
    error_code: AtomicU8,
    state_tag: AtomicU8,
    error_message: Mutex<Option<String>>,
}

impl SessionFlags {
    fn new_running() -> Arc<Self> {
        Arc::new(Self {
            stop_flag: AtomicBool::new(false),
            error_flag: AtomicBool::new(false),
            error_code: AtomicU8::new(ERR_NONE),
            state_tag: AtomicU8::new(STATE_RUNNING),
            error_message: Mutex::new(None),
        })
    }

    fn set_error_message(&self, msg: String) {
        let mut guard = self.error_message.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(msg);
    }

    fn current_state(&self) -> SessionState {
        if self.error_flag.load(Ordering::Acquire) {
            return SessionState::Error(self.resolve_error_message());
        }
        match self.state_tag.load(Ordering::Acquire) {
            STATE_RUNNING => SessionState::Running,
            STATE_ERROR => SessionState::Error(self.resolve_error_message()),
            _ => SessionState::Stopped,
        }
    }

    fn resolve_error_message(&self) -> String {
        match self.error_code.load(Ordering::Acquire) {
            ERR_DEVICE_DISCONNECTED => DISCONNECTED_MESSAGE.to_owned(),
            _ => {
                let guard = self.error_message.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .clone()
                    .unwrap_or_else(|| DISCONNECTED_MESSAGE.to_owned())
            }
        }
    }
}

struct MonitorOutput {
    prod: SpscProducer,
    resampler: StreamingResampler,
    scratch: Vec<f32>,
    disconnected: Arc<AtomicBool>,
}

struct WorkerArgs {
    pipeline: DspPipeline,
    params: Arc<SharedParams>,
    meters: Arc<SharedMeters>,
    flags: Arc<SessionFlags>,
    in_cons: SpscConsumer,
    in_resampler: StreamingResampler,
    in_rate: u32,
    in_chunk_size: usize,
    in_target_fill: usize,
    in_max_fill: usize,
    out_prod: SpscProducer,
    out_resampler: StreamingResampler,
    monitor_out: Option<MonitorOutput>,
    monitor_cmd_cons: HeapCons<Option<MonitorOutput>>,
}

/// Active live audio session owning `cpal` streams and a DSP worker thread.
pub struct AudioSession {
    output_device_id: String,
    input_stream: Option<Stream>,
    output_stream: Option<Stream>,
    monitor_stream: Option<Stream>,
    monitor_disconnected: Option<Arc<AtomicBool>>,
    monitor_cmd_prod: HeapProd<Option<MonitorOutput>>,
    worker: Option<JoinHandle<DspPipeline>>,
    flags: Arc<SessionFlags>,
}

impl AudioSession {
    /// Starts live capture, DSP processing, output playback, and optional monitoring.
    pub fn start(config: SessionConfig, pipeline: DspPipeline) -> Result<Self, SessionError> {
        validate_monitor_device(
            &config.output_device_id,
            config.monitor_device_id.as_deref(),
        )?;

        let host = cpal::default_host();

        let input_device = find_device_by_id(&host, &config.input_device_id)
            .ok_or_else(|| SessionError::DeviceNotFound(config.input_device_id.clone()))?;
        let output_device = find_device_by_id(&host, &config.output_device_id)
            .ok_or_else(|| SessionError::DeviceNotFound(config.output_device_id.clone()))?;

        let input_supported = input_device
            .default_input_config()
            .map_err(|e| SessionError::StreamBuild(e.to_string()))?;
        let output_supported = output_device
            .default_output_config()
            .map_err(|e| SessionError::StreamBuild(e.to_string()))?;

        validate_supported_config(&input_supported)?;
        validate_supported_config(&output_supported)?;

        let in_rate = input_supported.sample_rate();
        let out_rate = output_supported.sample_rate();

        let in_resampler = StreamingResampler::new(in_rate, INTERNAL_SAMPLE_RATE)
            .map_err(|e| SessionError::Resampler(e.to_string()))?;
        let out_resampler = StreamingResampler::new(INTERNAL_SAMPLE_RATE, out_rate)
            .map_err(|e| SessionError::Resampler(e.to_string()))?;

        let (in_capacity, in_target_fill, in_max_fill) = ring_sizing(in_rate);
        let in_chunk_size = frames_10ms(in_rate).min(MAX_WORKER_IN_CHUNK);
        let (in_prod, in_cons, _) = SpscBridge::new(in_capacity);

        let (out_capacity, out_target_fill, out_max_fill) = ring_sizing(out_rate);
        let (mut out_prod, out_cons, _) = SpscBridge::new(out_capacity);
        prefill_silence(&mut out_prod, out_target_fill);

        let flags = SessionFlags::new_running();

        let input_stream =
            build_input_stream(&input_device, &input_supported, in_prod, Arc::clone(&flags))?;
        let output_stream = build_output_stream(
            &output_device,
            &output_supported,
            out_cons,
            out_target_fill,
            out_max_fill,
            Arc::clone(&flags),
        )?;

        // Monitor defaults OFF when monitor_device_id is None.
        let (monitor_stream, initial_monitor_out, monitor_disconnected) =
            match config.monitor_device_id.as_deref() {
                Some(mon_id) => {
                    let (stream, mon_out, disconnected) = open_monitor(&host, mon_id)?;
                    (Some(stream), Some(mon_out), Some(disconnected))
                }
                None => (None, None, None),
            };

        input_stream
            .play()
            .map_err(|e| SessionError::StreamStart(e.to_string()))?;
        output_stream
            .play()
            .map_err(|e| SessionError::StreamStart(e.to_string()))?;
        if let Some(ref mon_stream) = monitor_stream {
            mon_stream
                .play()
                .map_err(|e| SessionError::StreamStart(e.to_string()))?;
        }

        let cmd_rb = HeapRb::<Option<MonitorOutput>>::new(MONITOR_CMD_CAPACITY);
        let (monitor_cmd_prod, monitor_cmd_cons) = cmd_rb.split();

        let worker_args = WorkerArgs {
            pipeline,
            params: config.params,
            meters: config.meters,
            flags: Arc::clone(&flags),
            in_cons,
            in_resampler,
            in_rate,
            in_chunk_size,
            in_target_fill,
            in_max_fill,
            out_prod,
            out_resampler,
            monitor_out: initial_monitor_out,
            monitor_cmd_cons,
        };

        let worker = thread::Builder::new()
            .name("noice-canceller-dsp".to_owned())
            .spawn(move || run_dsp_worker(worker_args))
            .map_err(|e| SessionError::StreamStart(format!("failed to spawn DSP thread: {e}")))?;

        Ok(Self {
            output_device_id: config.output_device_id,
            input_stream: Some(input_stream),
            output_stream: Some(output_stream),
            monitor_stream,
            monitor_disconnected,
            monitor_cmd_prod,
            worker: Some(worker),
            flags,
        })
    }

    /// Returns the current session state without blocking real-time audio callbacks.
    pub fn state(&self) -> SessionState {
        self.flags.current_state()
    }

    /// Returns whether an active headphone monitor stream is currently attached.
    pub fn has_monitor_stream(&self) -> bool {
        self.monitor_stream.is_some()
    }

    /// Consumes a pending monitor-stream disconnect notification, dropping the dead
    /// monitor stream while leaving the main capture/output session running.
    pub fn take_monitor_disconnected(&mut self) -> bool {
        let disconnected = self
            .monitor_disconnected
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire));
        if disconnected {
            self.monitor_stream.take();
            self.monitor_disconnected = None;
            true
        } else {
            false
        }
    }

    /// Enables, changes, or disables the optional headphone monitor output stream.
    ///
    /// Rejects `Some(id)` when `id` matches the active output device to prevent feedback loops.
    pub fn set_monitor_device(&mut self, device_id: Option<String>) -> Result<(), SessionError> {
        validate_monitor_device(&self.output_device_id, device_id.as_deref())?;

        match device_id {
            None => {
                if let Err(err) = self.send_monitor_command(None) {
                    if self.flags.stop_flag.load(Ordering::Acquire)
                        || self.flags.error_flag.load(Ordering::Acquire)
                    {
                        self.monitor_stream.take();
                        self.monitor_disconnected = None;
                    }
                    return Err(err);
                }
                self.monitor_stream.take();
                self.monitor_disconnected = None;
                Ok(())
            }
            Some(mon_id) => {
                let host = cpal::default_host();
                let (new_stream, new_out, new_disconnected) = open_monitor(&host, &mon_id)?;
                new_stream
                    .play()
                    .map_err(|e| SessionError::StreamStart(e.to_string()))?;

                if let Err(err) = self.send_monitor_command(Some(new_out)) {
                    drop(new_stream);
                    return Err(err);
                }

                self.monitor_stream = Some(new_stream);
                self.monitor_disconnected = Some(new_disconnected);
                Ok(())
            }
        }
    }

    /// Signals the DSP worker to stop, drops all `cpal` streams, joins the worker thread,
    /// and returns the [`DspPipeline`] for reuse across device switches.
    pub fn stop(mut self) -> Option<DspPipeline> {
        self.shutdown()
    }

    fn send_monitor_command(&mut self, mut cmd: Option<MonitorOutput>) -> Result<(), SessionError> {
        // Control-plane path only; wait briefly if the small command ring is momentarily full.
        for _ in 0..50 {
            match self.monitor_cmd_prod.try_push(cmd) {
                Ok(()) => return Ok(()),
                Err(returned) => {
                    if self.flags.stop_flag.load(Ordering::Acquire)
                        || self.flags.error_flag.load(Ordering::Acquire)
                    {
                        return Err(SessionError::MonitorCommandFailed(
                            "audio session is stopping".to_owned(),
                        ));
                    }
                    cmd = returned;
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
        Err(SessionError::MonitorCommandFailed(
            "monitor command queue full".to_owned(),
        ))
    }

    fn shutdown(&mut self) -> Option<DspPipeline> {
        self.flags.stop_flag.store(true, Ordering::Release);
        // Drop streams before joining worker so callbacks cease promptly.
        self.monitor_stream.take();
        self.monitor_disconnected = None;
        self.output_stream.take();
        self.input_stream.take();
        let pipeline = self.worker.take().and_then(|worker| worker.join().ok());
        if !self.flags.error_flag.load(Ordering::Acquire) {
            self.flags.state_tag.store(STATE_STOPPED, Ordering::Release);
        }
        pipeline
    }
}

impl Drop for AudioSession {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn validate_monitor_device(
    output_device_id: &str,
    monitor_device_id: Option<&str>,
) -> Result<(), SessionError> {
    if let Some(mon_id) = monitor_device_id {
        if mon_id == output_device_id {
            return Err(SessionError::MonitorMatchesOutput(mon_id.to_owned()));
        }
    }
    Ok(())
}

fn validate_supported_config(config: &SupportedStreamConfig) -> Result<(), SessionError> {
    if config.sample_rate() == 0 {
        return Err(SessionError::InvalidConfig(
            "device reported 0 Hz sample rate".to_owned(),
        ));
    }
    if config.channels() == 0 {
        return Err(SessionError::InvalidConfig(
            "device reported 0 channels".to_owned(),
        ));
    }
    Ok(())
}

fn open_monitor(
    host: &cpal::Host,
    monitor_id: &str,
) -> Result<(Stream, MonitorOutput, Arc<AtomicBool>), SessionError> {
    let device = find_device_by_id(host, monitor_id)
        .ok_or_else(|| SessionError::DeviceNotFound(monitor_id.to_owned()))?;
    let supported = device
        .default_output_config()
        .map_err(|e| SessionError::StreamBuild(e.to_string()))?;
    validate_supported_config(&supported)?;

    let mon_rate = supported.sample_rate();
    let resampler = StreamingResampler::new(INTERNAL_SAMPLE_RATE, mon_rate)
        .map_err(|e| SessionError::Resampler(e.to_string()))?;

    let (capacity, target_fill, max_fill) = ring_sizing(mon_rate);
    let (mut prod, cons, _) = SpscBridge::new(capacity);
    prefill_silence(&mut prod, target_fill);

    let disconnected = Arc::new(AtomicBool::new(false));
    let stream = build_output_stream_with_err(
        &device,
        &supported,
        cons,
        target_fill,
        max_fill,
        make_monitor_error_callback(Arc::clone(&disconnected)),
    )?;
    let monitor_out = MonitorOutput {
        prod,
        resampler,
        scratch: Vec::with_capacity(WORKER_SCRATCH_CAPACITY),
        disconnected: Arc::clone(&disconnected),
    };
    Ok((stream, monitor_out, disconnected))
}

fn frames_10ms(sample_rate: u32) -> usize {
    ((sample_rate as usize) / 100).max(64)
}

fn ring_sizing(sample_rate: u32) -> (usize, usize, usize) {
    let block = frames_10ms(sample_rate);
    // Target ~20 ms per side (~40 ms total buffering, down from ~80 ms) while
    // keeping generous drift headroom.
    let target_fill = (2 * block).max(CALLBACK_CHUNK_FRAMES);
    let max_fill = (4 * block).max(2 * CALLBACK_CHUNK_FRAMES);
    let capacity = (16 * block).max(4 * CALLBACK_CHUNK_FRAMES);
    (capacity, target_fill, max_fill)
}

fn prefill_silence(prod: &mut SpscProducer, count: usize) {
    let zeros = [0.0_f32; 512];
    let mut remaining = count;
    while remaining > 0 {
        let n = remaining.min(zeros.len());
        let pushed = prod.push_lossy(&zeros[..n]);
        if pushed == 0 {
            break;
        }
        remaining -= pushed;
    }
}

fn make_error_callback(flags: Arc<SessionFlags>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err| {
        // Real-time-safe: no locks, no allocations, no formatting, no logging.
        match err.kind() {
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
            _ => {
                let _ = flags.error_code.compare_exchange(
                    ERR_NONE,
                    ERR_DEVICE_DISCONNECTED,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
                flags.error_flag.store(true, Ordering::Release);
            }
        }
    }
}

fn make_monitor_error_callback(
    disconnected: Arc<AtomicBool>,
) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err| {
        // Real-time-safe: isolate monitor failures from the primary capture/virtual-mic session.
        match err.kind() {
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => {}
            _ => {
                disconnected.store(true, Ordering::Release);
            }
        }
    }
}

fn build_input_stream(
    device: &cpal::Device,
    supported: &SupportedStreamConfig,
    prod: SpscProducer,
    flags: Arc<SessionFlags>,
) -> Result<Stream, SessionError> {
    let channels = supported.channels() as usize;
    let stream_config: StreamConfig = supported.config();
    let format = supported.sample_format();
    let err_fn = make_error_callback(flags);

    let result = match format {
        SampleFormat::F32 => build_typed_input_f32(device, stream_config, channels, prod, err_fn),
        SampleFormat::I16 => {
            build_typed_input_int::<i16>(device, stream_config, channels, prod, err_fn)
        }
        SampleFormat::I32 => {
            build_typed_input_int::<i32>(device, stream_config, channels, prod, err_fn)
        }
        SampleFormat::U16 => {
            build_typed_input_int::<u16>(device, stream_config, channels, prod, err_fn)
        }
        other => {
            return Err(SessionError::UnsupportedSampleFormat(other.to_string()));
        }
    };

    result.map_err(|e| SessionError::StreamBuild(e.to_string()))
}

fn build_typed_input_f32<E>(
    device: &cpal::Device,
    config: StreamConfig,
    channels: usize,
    mut prod: SpscProducer,
    err_fn: E,
) -> Result<Stream, cpal::Error>
where
    E: FnMut(cpal::Error) + Send + 'static,
{
    let mut mono_buf = Vec::<f32>::with_capacity(CALLBACK_CHUNK_FRAMES);
    device.build_input_stream(
        config,
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            push_input_f32(data, channels, &mut mono_buf, &mut prod);
        },
        err_fn,
        None,
    )
}

fn build_typed_input_int<T>(
    device: &cpal::Device,
    config: StreamConfig,
    channels: usize,
    mut prod: SpscProducer,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + SampleConv + 'static,
{
    let mut mono_buf = vec![0.0_f32; CALLBACK_CHUNK_FRAMES].into_boxed_slice();
    device.build_input_stream(
        config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            push_input_int(data, channels, &mut mono_buf, &mut prod);
        },
        err_fn,
        None,
    )
}

fn build_output_stream(
    device: &cpal::Device,
    supported: &SupportedStreamConfig,
    cons: SpscConsumer,
    target_fill: usize,
    max_fill: usize,
    flags: Arc<SessionFlags>,
) -> Result<Stream, SessionError> {
    build_output_stream_with_err(
        device,
        supported,
        cons,
        target_fill,
        max_fill,
        make_error_callback(flags),
    )
}

fn build_output_stream_with_err(
    device: &cpal::Device,
    supported: &SupportedStreamConfig,
    cons: SpscConsumer,
    target_fill: usize,
    max_fill: usize,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, SessionError> {
    let channels = supported.channels() as usize;
    let stream_config: StreamConfig = supported.config();
    let format = supported.sample_format();

    let result = match format {
        SampleFormat::F32 => build_typed_output::<f32>(
            device,
            stream_config,
            channels,
            cons,
            target_fill,
            max_fill,
            err_fn,
        ),
        SampleFormat::I16 => build_typed_output::<i16>(
            device,
            stream_config,
            channels,
            cons,
            target_fill,
            max_fill,
            err_fn,
        ),
        SampleFormat::I32 => build_typed_output::<i32>(
            device,
            stream_config,
            channels,
            cons,
            target_fill,
            max_fill,
            err_fn,
        ),
        SampleFormat::U16 => build_typed_output::<u16>(
            device,
            stream_config,
            channels,
            cons,
            target_fill,
            max_fill,
            err_fn,
        ),
        other => {
            return Err(SessionError::UnsupportedSampleFormat(other.to_string()));
        }
    };

    result.map_err(|e| SessionError::StreamBuild(e.to_string()))
}

fn build_typed_output<T>(
    device: &cpal::Device,
    config: StreamConfig,
    channels: usize,
    mut cons: SpscConsumer,
    target_fill: usize,
    max_fill: usize,
    err_fn: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, cpal::Error>
where
    T: SizedSample + SampleConv + 'static,
{
    let mut mono_buf = vec![0.0_f32; CALLBACK_CHUNK_FRAMES].into_boxed_slice();
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            pull_output_samples(
                data,
                channels,
                &mut mono_buf,
                &mut cons,
                target_fill,
                max_fill,
            );
        },
        err_fn,
        None,
    )
}

fn drain_monitor_commands(
    cons: &mut HeapCons<Option<MonitorOutput>>,
    monitor_out: &mut Option<MonitorOutput>,
) {
    while let Some(new_monitor) = cons.try_pop() {
        *monitor_out = new_monitor;
    }
    if monitor_out
        .as_ref()
        .is_some_and(|mon| mon.disconnected.load(Ordering::Acquire))
    {
        *monitor_out = None;
    }
}

fn run_dsp_worker(mut args: WorkerArgs) -> DspPipeline {
    let mut in_raw_buf = vec![0.0_f32; args.in_chunk_size];
    let mut in_48k_buf = Vec::<f32>::with_capacity(WORKER_SCRATCH_CAPACITY);
    let mut frame_accum = Vec::<f32>::with_capacity(WORKER_SCRATCH_CAPACITY);
    let mut out_dev_buf = Vec::<f32>::with_capacity(WORKER_SCRATCH_CAPACITY);
    let mut in_frame = [0.0_f32; FRAME_SIZE];
    let mut out_frame = [0.0_f32; FRAME_SIZE];

    loop {
        if args.flags.stop_flag.load(Ordering::Acquire)
            || args.flags.error_flag.load(Ordering::Acquire)
        {
            break;
        }

        drain_monitor_commands(&mut args.monitor_cmd_cons, &mut args.monitor_out);

        let occupied = args.in_cons.occupied_len();
        if occupied < args.in_chunk_size {
            thread::sleep(compute_worker_sleep(
                occupied,
                args.in_chunk_size,
                args.in_rate,
            ));
            continue;
        }

        let mut processed_any = false;
        while args.in_cons.occupied_len() >= args.in_chunk_size {
            if args.flags.stop_flag.load(Ordering::Acquire)
                || args.flags.error_flag.load(Ordering::Acquire)
            {
                break;
            }

            // Drain monitor updates inside heavy processing bursts to avoid starving commands.
            drain_monitor_commands(&mut args.monitor_cmd_cons, &mut args.monitor_out);

            let read = args.in_cons.pop_with_drift(
                &mut in_raw_buf[..args.in_chunk_size],
                args.in_target_fill,
                args.in_max_fill,
            );
            if read == 0 {
                break;
            }
            processed_any = true;

            if let Err(err) = args
                .in_resampler
                .process_into(&in_raw_buf[..read], &mut in_48k_buf)
            {
                record_resampler_error(&args.flags, err.to_string());
                break;
            }

            frame_accum.extend_from_slice(&in_48k_buf);
            while frame_accum.len() >= FRAME_SIZE {
                in_frame.copy_from_slice(&frame_accum[..FRAME_SIZE]);
                let remaining = frame_accum.len() - FRAME_SIZE;
                frame_accum.copy_within(FRAME_SIZE.., 0);
                frame_accum.truncate(remaining);

                let params_snap = args.params.snapshot();
                let meters = args
                    .pipeline
                    .process_frame(&in_frame, &mut out_frame, &params_snap);
                args.meters
                    .update_input(meters.input_rms, meters.input_peak);
                args.meters
                    .update_output(meters.output_rms, meters.output_peak);

                if let Err(err) = args
                    .out_resampler
                    .process_into(&out_frame, &mut out_dev_buf)
                {
                    record_resampler_error(&args.flags, err.to_string());
                    break;
                }
                args.out_prod.push_lossy(&out_dev_buf);

                let mut drop_monitor = false;
                if let Some(ref mut mon) = args.monitor_out {
                    if mon.disconnected.load(Ordering::Acquire) {
                        drop_monitor = true;
                    } else if mon
                        .resampler
                        .process_into(&out_frame, &mut mon.scratch)
                        .is_err()
                    {
                        mon.disconnected.store(true, Ordering::Release);
                        drop_monitor = true;
                    } else {
                        mon.prod.push_lossy(&mon.scratch);
                    }
                }
                if drop_monitor {
                    args.monitor_out = None;
                }
            }
        }

        if !processed_any {
            let occupied = args.in_cons.occupied_len();
            thread::sleep(compute_worker_sleep(
                occupied,
                args.in_chunk_size,
                args.in_rate,
            ));
        }
    }

    if args.flags.error_flag.load(Ordering::Acquire) {
        if args.flags.error_code.load(Ordering::Acquire) == ERR_DEVICE_DISCONNECTED {
            args.flags
                .set_error_message(DISCONNECTED_MESSAGE.to_owned());
        }
        args.flags.state_tag.store(STATE_ERROR, Ordering::Release);
    } else {
        args.flags.state_tag.store(STATE_STOPPED, Ordering::Release);
    }

    args.pipeline
}

fn record_resampler_error(flags: &SessionFlags, msg: String) {
    flags.set_error_message(msg);
    flags.error_code.store(ERR_RESAMPLER, Ordering::Relaxed);
    flags.error_flag.store(true, Ordering::Release);
}

/// Real-time-safe f32 input downmix & push in bounded chunks (zero heap allocation).
fn push_input_f32(data: &[f32], channels: usize, mono_buf: &mut Vec<f32>, prod: &mut SpscProducer) {
    if channels == 0 || mono_buf.capacity() == 0 {
        return;
    }
    let total_frames = data.len() / channels;
    let max_chunk = mono_buf.capacity();
    let mut frame_offset = 0;

    while frame_offset < total_frames {
        let chunk_frames = (total_frames - frame_offset).min(max_chunk);
        let sample_start = frame_offset * channels;
        let sample_end = sample_start + chunk_frames * channels;

        downmix_to_mono(&data[sample_start..sample_end], channels, mono_buf);
        for s in mono_buf.iter_mut() {
            *s = sanitize_f32(*s);
        }
        prod.push_lossy(mono_buf);
        frame_offset += chunk_frames;
    }
}

/// Real-time-safe integer input conversion, downmix, & push in bounded chunks (zero allocation).
fn push_input_int<T: SampleConv>(
    data: &[T],
    channels: usize,
    mono_buf: &mut [f32],
    prod: &mut SpscProducer,
) {
    if channels == 0 || mono_buf.is_empty() {
        return;
    }
    let total_frames = data.len() / channels;
    let max_chunk = mono_buf.len();
    let mut frame_offset = 0;

    while frame_offset < total_frames {
        let chunk_frames = (total_frames - frame_offset).min(max_chunk);
        let sample_start = frame_offset * channels;
        let inv_ch = 1.0 / channels as f32;

        for (i, dst) in mono_buf[..chunk_frames].iter_mut().enumerate() {
            let base = sample_start + i * channels;
            let mut sum = 0.0_f32;
            for ch in 0..channels {
                sum += data[base + ch].to_f32_clamped();
            }
            *dst = (sum * inv_ch).clamp(-1.0, 1.0);
        }
        prod.push_lossy(&mono_buf[..chunk_frames]);
        frame_offset += chunk_frames;
    }
}

/// Real-time-safe output pop, channel upmix, and sample format conversion (zero allocation).
fn pull_output_samples<T: SampleConv>(
    data: &mut [T],
    channels: usize,
    mono_buf: &mut [f32],
    cons: &mut SpscConsumer,
    target_fill: usize,
    max_fill: usize,
) {
    if channels == 0 || mono_buf.is_empty() {
        return;
    }
    let total_frames = data.len() / channels;
    let max_chunk = mono_buf.len();
    let mut frame_offset = 0;

    while frame_offset < total_frames {
        let chunk_frames = (total_frames - frame_offset).min(max_chunk);
        cons.pop_with_drift(&mut mono_buf[..chunk_frames], target_fill, max_fill);

        let sample_start = frame_offset * channels;
        let sample_end = sample_start + chunk_frames * channels;
        T::write_mono_interleaved(
            &mono_buf[..chunk_frames],
            channels,
            &mut data[sample_start..sample_end],
        );
        frame_offset += chunk_frames;
    }
}

#[inline]
fn sanitize_f32(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

trait SampleConv: Copy {
    fn to_f32_clamped(self) -> f32;
    fn from_f32_clamped(sample: f32) -> Self;

    fn write_mono_interleaved(mono: &[f32], channels: usize, out: &mut [Self]) {
        for (frame, &m) in out.chunks_exact_mut(channels).zip(mono.iter()) {
            let v = Self::from_f32_clamped(m);
            frame.fill(v);
        }
    }
}

impl SampleConv for f32 {
    #[inline]
    fn to_f32_clamped(self) -> f32 {
        sanitize_f32(self)
    }

    #[inline]
    fn from_f32_clamped(sample: f32) -> Self {
        sanitize_f32(sample)
    }

    #[inline]
    fn write_mono_interleaved(mono: &[f32], channels: usize, out: &mut [Self]) {
        if channels == 2 {
            upmix_mono_to_stereo(mono, out);
            return;
        }
        for (frame, &m) in out.chunks_exact_mut(channels).zip(mono.iter()) {
            frame.fill(sanitize_f32(m));
        }
    }
}

impl SampleConv for i16 {
    #[inline]
    fn to_f32_clamped(self) -> f32 {
        (self as f32 / 32_768.0).clamp(-1.0, 1.0)
    }

    #[inline]
    fn from_f32_clamped(sample: f32) -> Self {
        (sanitize_f32(sample) * 32_767.0).round() as i16
    }
}

impl SampleConv for i32 {
    #[inline]
    fn to_f32_clamped(self) -> f32 {
        ((self as f64) / 2_147_483_648.0).clamp(-1.0, 1.0) as f32
    }

    #[inline]
    fn from_f32_clamped(sample: f32) -> Self {
        ((sanitize_f32(sample) as f64) * 2_147_483_647.0).round() as i32
    }
}

impl SampleConv for u16 {
    #[inline]
    fn to_f32_clamped(self) -> f32 {
        ((self as f32 - 32_768.0) / 32_768.0).clamp(-1.0, 1.0)
    }

    #[inline]
    fn from_f32_clamped(sample: f32) -> Self {
        (sanitize_f32(sample) * 32_767.0 + 32_768.0)
            .round()
            .clamp(0.0, 65_535.0) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::denoiser::PassThroughDenoiser;
    use crate::devices::{enumerate_input_devices, enumerate_output_devices};

    fn test_pipeline() -> DspPipeline {
        DspPipeline::new(
            INTERNAL_SAMPLE_RATE as f32,
            Box::new(PassThroughDenoiser::new()),
        )
    }

    #[test]
    fn session_error_state_on_missing_device() {
        let config = SessionConfig {
            input_device_id: "nonexistent-device-id".to_owned(),
            output_device_id: "nonexistent-output-id".to_owned(),
            monitor_device_id: None,
            params: Arc::new(SharedParams::default()),
            meters: Arc::new(SharedMeters::new()),
        };

        let result = AudioSession::start(config, test_pipeline());
        assert!(
            matches!(result, Err(SessionError::DeviceNotFound(ref id)) if id == "nonexistent-device-id")
        );
    }

    #[test]
    fn session_monitor_defaults_off_and_rejects_same_as_virtual_mic() {
        // Starting with monitor == output must always be rejected even without hardware.
        let bad_config = SessionConfig {
            input_device_id: "coreaudio:fake-in".to_owned(),
            output_device_id: "coreaudio:virtual-mic".to_owned(),
            monitor_device_id: Some("coreaudio:virtual-mic".to_owned()),
            params: Arc::new(SharedParams::default()),
            meters: Arc::new(SharedMeters::new()),
        };
        let bad_result = AudioSession::start(bad_config, test_pipeline());
        assert!(
            matches!(bad_result, Err(SessionError::MonitorMatchesOutput(ref id)) if id == "coreaudio:virtual-mic")
        );

        // On hosts with real audio devices, verify monitor defaults OFF and rejects matching output ID.
        let inputs = enumerate_input_devices();
        let outputs = enumerate_output_devices();
        if let (Some(input), Some(output)) = (inputs.first(), outputs.first()) {
            let config = SessionConfig {
                input_device_id: input.id.clone(),
                output_device_id: output.id.clone(),
                monitor_device_id: None,
                params: Arc::new(SharedParams::default()),
                meters: Arc::new(SharedMeters::new()),
            };
            let mut session = AudioSession::start(config, test_pipeline())
                .expect("session should start on available host devices");
            assert_eq!(session.state(), SessionState::Running);
            assert!(!session.has_monitor_stream());

            let reject = session.set_monitor_device(Some(output.id.clone()));
            assert!(
                matches!(reject, Err(SessionError::MonitorMatchesOutput(ref id)) if id == &output.id)
            );
            assert!(!session.has_monitor_stream());

            session.stop();
        }
    }

    #[test]
    fn sample_conversions_clamp_and_round_trip() {
        assert_eq!(f32::to_f32_clamped(f32::NAN), 0.0);
        assert_eq!(f32::to_f32_clamped(f32::INFINITY), 0.0);
        assert_eq!(f32::to_f32_clamped(1.7), 1.0);
        assert_eq!(f32::to_f32_clamped(-2.3), -1.0);
        assert_eq!(f32::from_f32_clamped(f32::NEG_INFINITY), 0.0);

        assert!((i16::MIN.to_f32_clamped() - (-1.0)).abs() < 1e-6);
        assert!((i16::MAX.to_f32_clamped() - 1.0).abs() < 1e-4);
        assert_eq!(i16::from_f32_clamped(0.0), 0);
        assert_eq!(i16::from_f32_clamped(2.0), i16::MAX);
        assert_eq!(i16::from_f32_clamped(-2.0), -i16::MAX);

        assert!((i32::MIN.to_f32_clamped() - (-1.0)).abs() < 1e-6);
        assert!((i32::MAX.to_f32_clamped() - 1.0).abs() < 1e-6);
        assert_eq!(i32::from_f32_clamped(0.0), 0);
        assert_eq!(i32::from_f32_clamped(1.5), i32::MAX);
        assert_eq!(i32::from_f32_clamped(-1.5), -i32::MAX);

        assert_eq!(u16::from_f32_clamped(0.0), 32_768);
        assert!((32_768_u16.to_f32_clamped()).abs() < 1e-6);
        assert!((0_u16.to_f32_clamped() - (-1.0)).abs() < 1e-6);
        assert!((u16::MAX.to_f32_clamped() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn input_and_output_rt_helpers_handle_chunking_without_allocating() {
        let (mut in_prod, mut in_cons, _) = SpscBridge::new(64);
        let mut mono_f32 = Vec::with_capacity(4);
        let stereo_f32 = [0.5_f32, -0.5, 2.0, 2.0, f32::NAN, 0.0, 0.25, 0.75, 0.1, 0.1];
        push_input_f32(&stereo_f32, 2, &mut mono_f32, &mut in_prod);
        assert_eq!(mono_f32.capacity(), 4);

        let mut read = [0.0_f32; 5];
        assert_eq!(in_cons.pop_with_drift(&mut read, 10, 20), 5);
        assert!((read[0] - 0.0).abs() < 1e-6);
        assert!((read[1] - 1.0).abs() < 1e-6);
        assert!((read[2] - 0.0).abs() < 1e-6);
        assert!((read[3] - 0.5).abs() < 1e-6);
        assert!((read[4] - 0.1).abs() < 1e-6);

        let (mut out_prod, mut out_cons, _) = SpscBridge::new(16);
        out_prod.push_lossy(&[0.25_f32, -0.5, 0.75]);
        let mut mono_out = [0.0_f32; 2];
        let mut out_stereo = [0.0_f32; 6];
        pull_output_samples(&mut out_stereo, 2, &mut mono_out, &mut out_cons, 10, 20);
        assert_eq!(out_stereo, [0.25, 0.25, -0.5, -0.5, 0.75, 0.75]);

        // Integer format input/output smoke check.
        let mut mono_i16 = [0.0_f32; 2];
        let input_i16 = [16_384_i16, 16_384, -16_384, -16_384, 0, 0];
        push_input_int(&input_i16, 2, &mut mono_i16, &mut in_prod);
        let mut out_i16 = [0_i16; 6];
        pull_output_samples(&mut out_i16, 2, &mut mono_i16, &mut in_cons, 10, 20);
        assert!((out_i16[0] - 16_383).abs() <= 2);
        assert!((out_i16[2] - (-16_383)).abs() <= 2);
        assert_eq!(out_i16[4], 0);
    }

    #[test]
    fn error_callback_sets_atomic_disconnect_state() {
        let flags = SessionFlags::new_running();
        assert_eq!(flags.current_state(), SessionState::Running);

        let mut err_cb = make_error_callback(Arc::clone(&flags));
        // Recoverable errors must not terminate the session.
        err_cb(cpal::Error::new(ErrorKind::Xrun));
        err_cb(cpal::Error::new(ErrorKind::DeviceChanged));
        err_cb(cpal::Error::new(ErrorKind::RealtimeDenied));
        assert_eq!(flags.current_state(), SessionState::Running);

        // Device disconnect sets error flag and yields the expected message.
        err_cb(cpal::Error::new(ErrorKind::DeviceNotAvailable));
        assert_eq!(
            flags.current_state(),
            SessionState::Error(DISCONNECTED_MESSAGE.to_owned())
        );
    }

    #[test]
    fn monitor_error_callback_does_not_fail_primary_session() {
        let flags = SessionFlags::new_running();
        let mon_disconnected = Arc::new(AtomicBool::new(false));
        let mut mon_err_cb = make_monitor_error_callback(Arc::clone(&mon_disconnected));

        // Recoverable errors do not mark monitor disconnected.
        mon_err_cb(cpal::Error::new(ErrorKind::Xrun));
        mon_err_cb(cpal::Error::new(ErrorKind::DeviceChanged));
        mon_err_cb(cpal::Error::new(ErrorKind::RealtimeDenied));
        assert!(!mon_disconnected.load(Ordering::Acquire));
        assert_eq!(flags.current_state(), SessionState::Running);

        // Fatal monitor disconnect sets only the monitor flag, never the primary session flags.
        mon_err_cb(cpal::Error::new(ErrorKind::DeviceNotAvailable));
        assert!(mon_disconnected.load(Ordering::Acquire));
        assert_eq!(flags.current_state(), SessionState::Running);
    }

    #[test]
    fn drain_monitor_commands_applies_updates_and_drops_disconnected() {
        let cmd_rb = HeapRb::<Option<MonitorOutput>>::new(MONITOR_CMD_CAPACITY);
        let (mut cmd_prod, mut cmd_cons) = cmd_rb.split();

        let (prod, _cons, _) = SpscBridge::new(256);
        let disconnected = Arc::new(AtomicBool::new(false));
        let mon = MonitorOutput {
            prod,
            resampler: StreamingResampler::new(INTERNAL_SAMPLE_RATE, INTERNAL_SAMPLE_RATE)
                .expect("resampler"),
            scratch: Vec::new(),
            disconnected: Arc::clone(&disconnected),
        };
        cmd_prod.try_push(Some(mon)).ok().expect("push monitor");

        let mut active: Option<MonitorOutput> = None;
        drain_monitor_commands(&mut cmd_cons, &mut active);
        assert!(active.is_some());

        // Setting disconnected drops the monitor output cleanly.
        disconnected.store(true, Ordering::Release);
        drain_monitor_commands(&mut cmd_cons, &mut active);
        assert!(active.is_none());
    }

    #[test]
    fn send_monitor_command_errors_when_queue_full_or_stopping() {
        let cmd_rb = HeapRb::<Option<MonitorOutput>>::new(1);
        let (cmd_prod, mut cmd_cons) = cmd_rb.split();
        let flags = SessionFlags::new_running();
        let worker = thread::spawn(test_pipeline);

        let mut session = AudioSession {
            output_device_id: "fake-out".to_owned(),
            input_stream: None,
            output_stream: None,
            monitor_stream: None,
            monitor_disconnected: None,
            monitor_cmd_prod: cmd_prod,
            worker: Some(worker),
            flags: Arc::clone(&flags),
        };

        // First push succeeds; queue is now full (capacity 1).
        session
            .send_monitor_command(None)
            .expect("first command should fit");
        // Second push fails instead of silently dropping.
        let err = session.send_monitor_command(None);
        assert!(matches!(err, Err(SessionError::MonitorCommandFailed(_))));

        // Mark session as stopping while queue is still full -> Err returned promptly.
        flags.stop_flag.store(true, Ordering::Release);
        let err_stopping = session.send_monitor_command(None);
        assert!(matches!(
            err_stopping,
            Err(SessionError::MonitorCommandFailed(_))
        ));
        assert!(cmd_cons.try_pop().is_some());

        // stop() recovers the DspPipeline from the worker thread.
        assert!(session.stop().is_some());
    }

    #[test]
    fn session_stop_returns_pipeline_when_started_on_host() {
        let inputs = enumerate_input_devices();
        let outputs = enumerate_output_devices();
        if let (Some(input), Some(output)) = (inputs.first(), outputs.first()) {
            let config = SessionConfig {
                input_device_id: input.id.clone(),
                output_device_id: output.id.clone(),
                monitor_device_id: None,
                params: Arc::new(SharedParams::default()),
                meters: Arc::new(SharedMeters::new()),
            };
            let session = AudioSession::start(config, test_pipeline())
                .expect("session should start on available host devices");
            let recovered = session.stop();
            assert!(recovered.is_some());
        }
    }

    #[test]
    fn compute_worker_sleep_scales_with_missing_samples() {
        assert_eq!(compute_worker_sleep(0, 480, 48_000), WORKER_MAX_SLEEP);
        let half = compute_worker_sleep(240, 480, 48_000);
        assert!(half >= Duration::from_millis(4) && half <= Duration::from_millis(5));
        assert_eq!(compute_worker_sleep(480, 480, 48_000), WORKER_MIN_SLEEP);
    }
}
