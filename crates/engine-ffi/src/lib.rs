//! C-ABI bridge exposing `audio-engine` to the native macOS 27 SwiftUI shell.
//!
//! All real-time DSP callbacks remain strictly lock-free, allocation-free, and log-free
//! inside `audio-engine`; this layer runs purely on Swift's control/main queue.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audio_engine::branding;
use audio_engine::denoiser::{DeepFilterDenoiser, Denoiser, PassThroughDenoiser, RnnoiseDenoiser};
use audio_engine::devices::{
    self, enumerate_input_devices, enumerate_output_devices, AudioDeviceInfo,
};
use audio_engine::params::{DenoiseMode, DspParams, HumFrequency, SharedMeters, SharedParams};
use audio_engine::pipeline::DspPipeline;
use audio_engine::session::{AudioSession, SessionConfig, SessionState};
use audio_engine::INTERNAL_SAMPLE_RATE;
use serde::{Deserialize, Serialize};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// Zero-allocation lock-free meter snapshot passed across the C ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NcMeters {
    pub input_rms: f32,
    pub input_peak: f32,
    pub output_rms: f32,
    pub output_peak: f32,
    pub input_rms_db: f32,
    pub output_rms_db: f32,
    pub output_peak_db: f32,
    pub suppression_db: f32,
    pub sample_rate_hz: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StoredProfile {
    #[serde(default)]
    display_name: String,
    #[serde(default = "default_cleanup_pct")]
    cleanup_pct: f32,
    #[serde(default = "default_hum_cut")]
    hum_cut: bool,
    #[serde(default)]
    hum_freq: String,
    #[serde(default = "default_voice_boost_pct")]
    voice_boost_pct: f32,
    #[serde(default)]
    mode: String,
}

fn default_cleanup_pct() -> f32 {
    DspParams::default().cleanup_pct
}

fn default_hum_cut() -> bool {
    DspParams::default().hum_cut
}

fn default_voice_boost_pct() -> f32 {
    DspParams::default().voice_boost_pct
}

impl StoredProfile {
    fn from_params(display_name: String, p: &DspParams) -> Self {
        Self {
            display_name,
            cleanup_pct: p.cleanup_pct.clamp(0.0, 100.0),
            hum_cut: p.hum_cut,
            hum_freq: match p.hum_freq {
                HumFrequency::Hz60 => "Hz60".to_owned(),
                HumFrequency::Hz50 => "Hz50".to_owned(),
            },
            voice_boost_pct: p.voice_boost_pct.clamp(0.0, 100.0),
            mode: match p.mode {
                DenoiseMode::LowLatency => "LowLatency".to_owned(),
                DenoiseMode::Quality => "Quality".to_owned(),
            },
        }
    }

    fn to_params(&self, bypass: bool, low_power: bool) -> DspParams {
        DspParams {
            bypass,
            cleanup_pct: if self.cleanup_pct.is_finite() {
                self.cleanup_pct.clamp(0.0, 100.0)
            } else {
                default_cleanup_pct()
            },
            hum_cut: self.hum_cut,
            hum_freq: if self.hum_freq == "Hz50" {
                HumFrequency::Hz50
            } else {
                HumFrequency::Hz60
            },
            voice_boost_pct: if self.voice_boost_pct.is_finite() {
                self.voice_boost_pct.clamp(0.0, 100.0)
            } else {
                default_voice_boost_pct()
            },
            mode: if self.mode == "Quality" {
                DenoiseMode::Quality
            } else {
                DenoiseMode::LowLatency
            },
            low_power,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ProfileFile {
    #[serde(default)]
    profiles: BTreeMap<String, StoredProfile>,
}

impl ProfileFile {
    fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| format!("serialize failed: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| format!("write tmp failed: {e}"))?;
        fs::rename(&tmp, path).map_err(|e| format!("rename failed: {e}"))?;
        Ok(())
    }
}

#[derive(Serialize)]
struct DeviceDto<'a> {
    id: &'a str,
    name: &'a str,
    is_default: bool,
    sample_rate: u32,
    channels: u16,
}

#[derive(Serialize)]
struct SnapshotDto<'a> {
    status: &'a str,
    error: Option<&'a str>,
    model_warning: Option<&'a str>,
    monitor_warning: Option<&'a str>,
    follow_default_input: bool,
    selected_input_id: Option<&'a str>,
    selected_output_id: Option<&'a str>,
    monitor_enabled: bool,
    monitor_device_id: Option<&'a str>,
    bypass: bool,
    low_power: bool,
    cleanup_pct: f32,
    hum_cut: bool,
    hum_freq_hz: u32,
    voice_boost_pct: f32,
    mode: &'a str,
    sample_rate_hz: u32,
    latency_ms: u32,
    inputs: Vec<DeviceDto<'a>>,
    outputs: Vec<DeviceDto<'a>>,
}

struct EngineState {
    profile_path: PathBuf,
    profiles: ProfileFile,
    inputs: Vec<AudioDeviceInfo>,
    outputs: Vec<AudioDeviceInfo>,
    follow_default_input: bool,
    selected_input_id: Option<String>,
    selected_output_id: Option<String>,
    monitor_enabled: bool,
    monitor_device_id: Option<String>,
    monitor_warning: Option<String>,
    model_warning: Option<String>,
    last_error: Option<String>,
    cached_pipeline: Option<DspPipeline>,
    attempted_modes: [bool; 2],
    session: Option<AudioSession>,
    save_dirty: bool,
    last_change: Option<Instant>,
}

/// Opaque engine handle held by the native SwiftUI shell.
pub struct NcEngine {
    params: Arc<SharedParams>,
    meters: Arc<SharedMeters>,
    state: Mutex<EngineState>,
}

fn default_profile_path() -> PathBuf {
    let base = directories::BaseDirs::new()
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(branding::CONFIG_DIR_NAME).join("profiles.json")
}

fn mode_index(mode: DenoiseMode) -> usize {
    match mode {
        DenoiseMode::LowLatency => 0,
        DenoiseMode::Quality => 1,
    }
}

fn mode_display(mode: DenoiseMode) -> &'static str {
    match mode {
        DenoiseMode::LowLatency => "Low-Latency",
        DenoiseMode::Quality => "Quality",
    }
}

fn build_pipeline(mode: DenoiseMode) -> (DspPipeline, Option<String>) {
    let (mut pipeline, warning) = match DeepFilterDenoiser::from_default_model(mode) {
        Ok(denoiser) => {
            let (ll, q) = match mode {
                DenoiseMode::LowLatency => (Some(Box::new(denoiser) as Box<dyn Denoiser>), None),
                DenoiseMode::Quality => (None, Some(Box::new(denoiser) as Box<dyn Denoiser>)),
            };
            (
                DspPipeline::with_optional_mode_denoisers(INTERNAL_SAMPLE_RATE as f32, ll, q),
                None,
            )
        }
        Err(err) => (
            DspPipeline::new(
                INTERNAL_SAMPLE_RATE as f32,
                Box::new(PassThroughDenoiser::new()),
            ),
            Some(format!(
                "{} model unavailable, running pass-through ({err})",
                mode_display(mode)
            )),
        ),
    };
    pipeline.set_low_power_denoiser(Some(Box::new(RnnoiseDenoiser::new())));
    (pipeline, warning)
}

fn ensure_mode_loaded(pipeline: &mut DspPipeline, mode: DenoiseMode) -> Option<String> {
    if pipeline.has_mode_denoiser(mode) {
        return None;
    }
    match DeepFilterDenoiser::from_default_model(mode) {
        Ok(denoiser) => {
            pipeline.set_mode_denoiser(mode, Box::new(denoiser));
            None
        }
        Err(err) => Some(format!(
            "{} model unavailable, keeping current model ({err})",
            mode_display(mode)
        )),
    }
}

impl NcEngine {
    pub fn new(profile_path: PathBuf) -> Self {
        let profiles = ProfileFile::load(&profile_path);
        let params = Arc::new(SharedParams::default());
        let meters = Arc::new(SharedMeters::new());
        Self {
            params,
            meters,
            state: Mutex::new(EngineState {
                profile_path,
                profiles,
                inputs: Vec::new(),
                outputs: Vec::new(),
                follow_default_input: true,
                selected_input_id: None,
                selected_output_id: None,
                monitor_enabled: false,
                monitor_device_id: None,
                monitor_warning: None,
                model_warning: None,
                last_error: None,
                cached_pipeline: None,
                attempted_modes: [false; 2],
                session: None,
                save_dirty: false,
                last_change: None,
            }),
        }
    }

    pub fn meters_snapshot(&self) -> NcMeters {
        let m = self.meters.snapshot();
        let in_db = SharedMeters::linear_to_db(m.input_rms);
        let out_db = SharedMeters::linear_to_db(m.output_rms);
        let out_peak_db = SharedMeters::linear_to_db(m.output_peak);
        let suppression_db = if in_db.is_finite()
            && out_db.is_finite()
            && in_db > -55.0
            && (in_db - out_db) >= 2.0
            && !self.params.snapshot().bypass
        {
            (in_db - out_db).min(48.0)
        } else {
            0.0
        };
        NcMeters {
            input_rms: m.input_rms,
            input_peak: m.input_peak,
            output_rms: m.output_rms,
            output_peak: m.output_peak,
            input_rms_db: in_db,
            output_rms_db: out_db,
            output_peak_db: out_peak_db,
            suppression_db,
            sample_rate_hz: INTERNAL_SAMPLE_RATE as f32,
        }
    }

    pub fn snapshot_json(&self) -> String {
        let Ok(st) = self.state.lock() else {
            return "{\"status\":\"error\",\"error\":\"state lock poisoned\"}".to_owned();
        };
        let p = self.params.snapshot();
        let status = if st.last_error.is_some() {
            "error"
        } else if st.selected_output_id.is_none() {
            "driver_missing"
        } else if st.selected_input_id.is_none() {
            "error"
        } else if p.bypass {
            "bypassed"
        } else if st.session.is_some() {
            "active"
        } else {
            "driver_missing"
        };
        let latency_ms = if p.low_power {
            10
        } else {
            match p.mode {
                DenoiseMode::LowLatency => 10,
                DenoiseMode::Quality => 30,
            }
        };
        let dto = SnapshotDto {
            status,
            error: st.last_error.as_deref(),
            model_warning: st.model_warning.as_deref(),
            monitor_warning: st.monitor_warning.as_deref(),
            follow_default_input: st.follow_default_input,
            selected_input_id: st.selected_input_id.as_deref(),
            selected_output_id: st.selected_output_id.as_deref(),
            monitor_enabled: st.monitor_enabled,
            monitor_device_id: st.monitor_device_id.as_deref(),
            bypass: p.bypass,
            low_power: p.low_power,
            cleanup_pct: p.cleanup_pct,
            hum_cut: p.hum_cut,
            hum_freq_hz: match p.hum_freq {
                HumFrequency::Hz60 => 60,
                HumFrequency::Hz50 => 50,
            },
            voice_boost_pct: p.voice_boost_pct,
            mode: match p.mode {
                DenoiseMode::LowLatency => "low_latency",
                DenoiseMode::Quality => "quality",
            },
            sample_rate_hz: INTERNAL_SAMPLE_RATE,
            latency_ms,
            inputs: st
                .inputs
                .iter()
                .map(|d| DeviceDto {
                    id: &d.id,
                    name: &d.name,
                    is_default: d.is_default,
                    sample_rate: d.sample_rate,
                    channels: d.channels,
                })
                .collect(),
            outputs: st
                .outputs
                .iter()
                .map(|d| DeviceDto {
                    id: &d.id,
                    name: &d.name,
                    is_default: d.is_default,
                    sample_rate: d.sample_rate,
                    channels: d.channels,
                })
                .collect(),
        };
        serde_json::to_string(&dto).unwrap_or_else(|_| "{}".to_owned())
    }

    fn apply_profile_for_input(st: &EngineState, params: &SharedParams, input_id: &str) {
        let cur = params.snapshot();
        if let Some(saved) = st.profiles.profiles.get(input_id) {
            params.apply(&saved.to_params(cur.bypass, cur.low_power));
        }
    }

    fn restart_session(&self, st: &mut EngineState) {
        if let Some(old) = st.session.take() {
            st.cached_pipeline = old.stop();
        }
        let (Some(in_id), Some(out_id)) =
            (st.selected_input_id.clone(), st.selected_output_id.clone())
        else {
            return;
        };

        let mode = self.params.snapshot().mode;
        let cached = st.cached_pipeline.take();
        let (pipeline, warning) = match cached {
            Some(mut p) => {
                p.reset();
                let w = ensure_mode_loaded(&mut p, mode);
                (p, w)
            }
            None => build_pipeline(mode),
        };
        st.attempted_modes[mode_index(mode)] = true;
        st.model_warning = warning;

        let config = SessionConfig {
            input_device_id: in_id,
            output_device_id: out_id,
            monitor_device_id: if st.monitor_enabled {
                st.monitor_device_id.clone()
            } else {
                None
            },
            params: self.params.clone(),
            meters: self.meters.clone(),
        };

        match AudioSession::start(config, pipeline) {
            Ok(session) => {
                st.session = Some(session);
                st.last_error = None;
            }
            Err(err) => {
                st.last_error = Some(err.to_string());
                st.session = None;
            }
        }
    }

    pub fn refresh_devices(&self) {
        let Ok(mut st) = self.state.lock() else {
            return;
        };
        st.inputs = enumerate_input_devices();
        st.outputs = enumerate_output_devices();

        let prev_in = st.selected_input_id.clone();
        let prev_out = st.selected_output_id.clone();

        if st.follow_default_input || st.selected_input_id.is_none() {
            st.selected_input_id = st
                .inputs
                .iter()
                .find(|d| d.is_default)
                .or_else(|| st.inputs.first())
                .map(|d| d.id.clone());
        } else if let Some(ref cur) = st.selected_input_id {
            if !st.inputs.iter().any(|d| &d.id == cur) {
                st.follow_default_input = true;
                st.selected_input_id = st
                    .inputs
                    .iter()
                    .find(|d| d.is_default)
                    .or_else(|| st.inputs.first())
                    .map(|d| d.id.clone());
            }
        }

        if let Some(ref cur) = st.selected_output_id {
            if !st.outputs.iter().any(|d| &d.id == cur) {
                st.selected_output_id =
                    devices::find_virtual_mic(&st.outputs).map(|d| d.id.clone());
            }
        } else {
            st.selected_output_id = devices::find_virtual_mic(&st.outputs).map(|d| d.id.clone());
        }

        if st.selected_input_id != prev_in {
            if let Some(ref id) = st.selected_input_id {
                Self::apply_profile_for_input(&st, &self.params, id);
            }
        }

        if st.selected_input_id != prev_in
            || st.selected_output_id != prev_out
            || st.session.is_none()
        {
            self.restart_session(&mut st);
        }
    }

    pub fn set_bypass(&self, bypass: bool) {
        self.params.set_bypass(bypass);
    }

    pub fn set_params(
        &self,
        cleanup_pct: f32,
        hum_cut: bool,
        hum_freq: HumFrequency,
        voice_boost_pct: f32,
        mode: DenoiseMode,
    ) {
        let prev = self.params.snapshot();
        let next = DspParams {
            bypass: prev.bypass,
            cleanup_pct,
            hum_cut,
            hum_freq,
            voice_boost_pct,
            mode,
            low_power: prev.low_power,
        };
        self.params.apply(&next);

        if let Ok(mut st) = self.state.lock() {
            if let Some(in_id) = st.selected_input_id.clone() {
                let name = st
                    .inputs
                    .iter()
                    .find(|d| d.id == in_id)
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                let sanitized = self.params.snapshot();
                st.profiles
                    .profiles
                    .insert(in_id, StoredProfile::from_params(name, &sanitized));
                st.save_dirty = true;
                st.last_change = Some(Instant::now());
            }
            if mode != prev.mode
                && !prev.low_power
                && !st.attempted_modes[mode_index(mode)]
                && st.session.is_some()
            {
                self.restart_session(&mut st);
            }
        }
    }

    pub fn set_low_power(&self, low_power: bool) {
        let was = self.params.snapshot().low_power;
        self.params.set_low_power(low_power);
        if was && !low_power {
            if let Ok(mut st) = self.state.lock() {
                let mode = self.params.snapshot().mode;
                if !st.attempted_modes[mode_index(mode)] && st.session.is_some() {
                    self.restart_session(&mut st);
                }
            }
        }
    }

    pub fn tick(&self) {
        let Ok(mut st) = self.state.lock() else {
            return;
        };
        let mut mon_disconnected = false;
        let mut stop_error: Option<String> = None;
        if let Some(session) = st.session.as_mut() {
            mon_disconnected = session.take_monitor_disconnected();
            match session.state() {
                SessionState::Running => {}
                SessionState::Error(msg) => stop_error = Some(msg),
                SessionState::Stopped => {
                    stop_error = Some("Audio session stopped unexpectedly".to_owned())
                }
            }
        }
        if mon_disconnected {
            st.monitor_enabled = false;
            st.monitor_warning = Some("Monitor device disconnected".to_owned());
        }
        if let Some(msg) = stop_error {
            st.last_error = Some(msg);
            if let Some(old) = st.session.take() {
                st.cached_pipeline = old.stop();
            }
        }
        if st.save_dirty
            && st.last_change.is_some_and(|t| t.elapsed() >= SAVE_DEBOUNCE)
            && st.profiles.save(&st.profile_path).is_ok()
        {
            st.save_dirty = false;
            st.last_change = None;
        }
    }

    pub fn flush_save(&self) {
        if let Ok(mut st) = self.state.lock() {
            if st.save_dirty && st.profiles.save(&st.profile_path).is_ok() {
                st.save_dirty = false;
                st.last_change = None;
            }
        }
    }

    pub fn select_default_input(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.follow_default_input = true;
            let next_id = st
                .inputs
                .iter()
                .find(|d| d.is_default)
                .or_else(|| st.inputs.first())
                .map(|d| d.id.clone());
            if next_id != st.selected_input_id {
                st.selected_input_id = next_id;
                if let Some(ref id) = st.selected_input_id {
                    Self::apply_profile_for_input(&st, &self.params, id);
                }
                self.restart_session(&mut st);
            }
        }
    }

    pub fn select_input(&self, id: &str) -> bool {
        let Ok(mut st) = self.state.lock() else {
            return false;
        };
        if !st.inputs.iter().any(|d| d.id == id) {
            return false;
        }
        st.follow_default_input = false;
        if st.selected_input_id.as_deref() != Some(id) {
            st.selected_input_id = Some(id.to_owned());
            Self::apply_profile_for_input(&st, &self.params, id);
            self.restart_session(&mut st);
        }
        true
    }

    pub fn select_output(&self, id: &str) -> bool {
        let Ok(mut st) = self.state.lock() else {
            return false;
        };
        if !st.outputs.iter().any(|d| d.id == id) {
            return false;
        }
        if st.selected_output_id.as_deref() != Some(id) {
            st.selected_output_id = Some(id.to_owned());
            if st.monitor_device_id.as_deref() == Some(id) {
                st.monitor_enabled = false;
                st.monitor_warning =
                    Some("Monitor disabled: cannot match output device".to_owned());
            }
            self.restart_session(&mut st);
        }
        true
    }

    pub fn set_monitor(&self, enabled: bool, device_id: Option<&str>) -> Result<(), String> {
        let Ok(mut st) = self.state.lock() else {
            return Err("state lock poisoned".to_owned());
        };
        if !enabled {
            st.monitor_enabled = false;
            st.monitor_warning = None;
            if let Some(id) = device_id {
                st.monitor_device_id = Some(id.to_owned());
            }
            if let Some(session) = st.session.as_mut() {
                session
                    .set_monitor_device(None)
                    .map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let target = device_id
            .map(str::to_owned)
            .or_else(|| st.monitor_device_id.clone())
            .ok_or_else(|| "Select a monitor output device first".to_owned())?;
        if st.selected_output_id.as_deref() == Some(target.as_str()) {
            return Err("Monitor device cannot match virtual mic output".to_owned());
        }
        if let Some(session) = st.session.as_mut() {
            session
                .set_monitor_device(Some(target.clone()))
                .map_err(|e| e.to_string())?;
        }
        st.monitor_enabled = true;
        st.monitor_device_id = Some(target);
        st.monitor_warning = None;
        Ok(())
    }
}

fn cstr_to_opt_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }.to_str().ok()
}

fn to_c_string(s: String) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

#[no_mangle]
/// Creates a new engine instance using `profile_path_utf8` (or the default path when NULL).
///
/// # Safety
/// `profile_path_utf8`, if non-null, must point to a valid NUL-terminated UTF-8 C string.
pub unsafe extern "C" fn nc_engine_create(profile_path_utf8: *const c_char) -> *mut NcEngine {
    catch_unwind(AssertUnwindSafe(|| {
        let path = cstr_to_opt_str(profile_path_utf8)
            .map(PathBuf::from)
            .unwrap_or_else(default_profile_path);
        Box::into_raw(Box::new(NcEngine::new(path)))
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
/// Stops any active audio session, flushes pending profile saves, and frees `engine`.
///
/// # Safety
/// `engine` must be null or a pointer returned by `nc_engine_create` that has not yet been freed.
pub unsafe extern "C" fn nc_engine_destroy(engine: *mut NcEngine) {
    if engine.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let engine = Box::from_raw(engine);
        engine.flush_save();
        if let Ok(mut st) = engine.state.lock() {
            if let Some(session) = st.session.take() {
                let _ = session.stop();
            }
        };
    }));
}

#[no_mangle]
/// Re-enumerates audio devices and reconciles/starts the live session.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_refresh_devices(engine: *mut NcEngine) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.refresh_devices()));
    }
}

#[no_mangle]
/// Runs periodic non-blocking health checks and debounced profile flushes.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_tick(engine: *mut NcEngine) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.tick()));
    }
}

#[no_mangle]
/// Reads the latest lock-free audio meters without allocating.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_meters(engine: *const NcEngine) -> NcMeters {
    let Some(eng) = engine.as_ref() else {
        return NcMeters::default();
    };
    catch_unwind(AssertUnwindSafe(|| eng.meters_snapshot())).unwrap_or_default()
}

#[no_mangle]
/// Returns a heap-allocated UTF-8 JSON snapshot (free with `nc_string_free`).
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_snapshot_json(engine: *const NcEngine) -> *mut c_char {
    let Some(eng) = engine.as_ref() else {
        return std::ptr::null_mut();
    };
    catch_unwind(AssertUnwindSafe(|| to_c_string(eng.snapshot_json())))
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
/// Frees a UTF-8 string returned by any `nc_engine_*` function.
///
/// # Safety
/// `ptr` must be null or a pointer returned by this library that has not yet been freed.
pub unsafe extern "C" fn nc_string_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = CString::from_raw(ptr);
    }
}

#[no_mangle]
/// Toggles DSP bypass immediately without restarting the audio stream.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_set_bypass(engine: *mut NcEngine, bypass: bool) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.set_bypass(bypass)));
    }
}

#[no_mangle]
/// Updates DSP tuning parameters immediately and schedules a debounced profile save.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_set_params(
    engine: *mut NcEngine,
    cleanup_pct: f32,
    hum_cut: bool,
    hum_freq: u8,
    voice_boost_pct: f32,
    mode: u8,
) {
    if let Some(eng) = engine.as_ref() {
        let freq = if hum_freq == 1 {
            HumFrequency::Hz50
        } else {
            HumFrequency::Hz60
        };
        let dmode = if mode == 1 {
            DenoiseMode::Quality
        } else {
            DenoiseMode::LowLatency
        };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            eng.set_params(cleanup_pct, hum_cut, freq, voice_boost_pct, dmode)
        }));
    }
}

#[no_mangle]
/// Sets the effective Low Power Mode state (`true` = RNNoise Battery Saver).
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_set_low_power(engine: *mut NcEngine, low_power: bool) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.set_low_power(low_power)));
    }
}

#[no_mangle]
/// Switches back to following the OS default input device.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_select_default_input(engine: *mut NcEngine) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.select_default_input()));
    }
}

#[no_mangle]
/// Pins a specific input device by its serialized device ID.
///
/// # Safety
/// `engine` must be null or valid; `device_id_utf8` must be null or a valid C string.
pub unsafe extern "C" fn nc_engine_select_input(
    engine: *mut NcEngine,
    device_id_utf8: *const c_char,
) -> bool {
    let (Some(eng), Some(id)) = (engine.as_ref(), cstr_to_opt_str(device_id_utf8)) else {
        return false;
    };
    catch_unwind(AssertUnwindSafe(|| eng.select_input(id))).unwrap_or(false)
}

#[no_mangle]
/// Selects the virtual microphone output device by its serialized device ID.
///
/// # Safety
/// `engine` must be null or valid; `device_id_utf8` must be null or a valid C string.
pub unsafe extern "C" fn nc_engine_select_output(
    engine: *mut NcEngine,
    device_id_utf8: *const c_char,
) -> bool {
    let (Some(eng), Some(id)) = (engine.as_ref(), cstr_to_opt_str(device_id_utf8)) else {
        return false;
    };
    catch_unwind(AssertUnwindSafe(|| eng.select_output(id))).unwrap_or(false)
}

#[no_mangle]
/// Enables, disables, or retargets optional headphone monitoring.
///
/// # Safety
/// `engine` must be null or valid; `device_id_utf8` must be null or a valid C string.
pub unsafe extern "C" fn nc_engine_set_monitor(
    engine: *mut NcEngine,
    enabled: bool,
    device_id_utf8: *const c_char,
) -> *mut c_char {
    let Some(eng) = engine.as_ref() else {
        return to_c_string("null engine handle".to_owned());
    };
    let dev_id = cstr_to_opt_str(device_id_utf8);
    match catch_unwind(AssertUnwindSafe(|| eng.set_monitor(enabled, dev_id))) {
        Ok(Ok(())) => std::ptr::null_mut(),
        Ok(Err(err)) => to_c_string(err),
        Err(_) => to_c_string("internal panic in set_monitor".to_owned()),
    }
}

#[no_mangle]
/// Flushes pending profile changes to disk immediately.
///
/// # Safety
/// `engine` must be null or a valid live `NcEngine` pointer.
pub unsafe extern "C" fn nc_engine_flush_save(engine: *mut NcEngine) {
    if let Some(eng) = engine.as_ref() {
        let _ = catch_unwind(AssertUnwindSafe(|| eng.flush_save()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_abi_round_trip_params_bypass_low_power_and_json_snapshot() {
        let dir = tempfile::tempdir().expect("tempdir");
        let profile_path =
            CString::new(dir.path().join("profiles.json").to_str().unwrap()).unwrap();
        unsafe {
            let eng = nc_engine_create(profile_path.as_ptr());
            assert!(!eng.is_null());

            nc_engine_set_bypass(eng, true);
            nc_engine_set_low_power(eng, true);
            nc_engine_set_params(eng, 42.0, false, 1, 15.0, 1);

            let ptr = nc_engine_snapshot_json(eng);
            assert!(!ptr.is_null());
            let json_str = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
            nc_string_free(ptr);

            let val: serde_json::Value = serde_json::from_str(&json_str).expect("valid json");
            assert_eq!(val["bypass"], true);
            assert_eq!(val["low_power"], true);
            assert_eq!(val["cleanup_pct"], 42.0);
            assert_eq!(val["hum_cut"], false);
            assert_eq!(val["hum_freq_hz"], 50);
            assert_eq!(val["voice_boost_pct"], 15.0);
            assert_eq!(val["mode"], "quality");
            assert_eq!(val["latency_ms"], 10);

            let m = nc_engine_meters(eng);
            assert_eq!(m.sample_rate_hz, INTERNAL_SAMPLE_RATE as f32);

            nc_engine_destroy(eng);
        }
    }

    #[test]
    fn null_handles_are_handled_safely() {
        unsafe {
            assert!(nc_engine_snapshot_json(std::ptr::null()).is_null());
            assert_eq!(nc_engine_meters(std::ptr::null()).sample_rate_hz, 0.0);
            assert!(!nc_engine_select_input(
                std::ptr::null_mut(),
                std::ptr::null()
            ));
            assert!(!nc_engine_select_output(
                std::ptr::null_mut(),
                std::ptr::null()
            ));
            nc_engine_destroy(std::ptr::null_mut());
            nc_string_free(std::ptr::null_mut());
        }
    }

    #[test]
    fn profile_round_trip_matches_desktop_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let mut pf = ProfileFile::default();
        let params = DspParams {
            bypass: false,
            cleanup_pct: 77.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz50,
            voice_boost_pct: 33.0,
            mode: DenoiseMode::Quality,
            low_power: true,
        };
        pf.profiles.insert(
            "mic-1".to_owned(),
            StoredProfile::from_params("Studio Mic".into(), &params),
        );
        pf.save(&path).expect("save");

        let loaded = ProfileFile::load(&path);
        let p = loaded
            .profiles
            .get("mic-1")
            .unwrap()
            .to_params(false, false);
        assert_eq!(p.cleanup_pct, 77.0);
        assert_eq!(p.hum_freq, HumFrequency::Hz50);
        assert_eq!(p.voice_boost_pct, 33.0);
        assert_eq!(p.mode, DenoiseMode::Quality);
        assert!(!p.low_power);
    }
}
