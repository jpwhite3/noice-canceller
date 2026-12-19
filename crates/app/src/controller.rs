//! Application state coordinator bridging profiles, devices, and `AudioSession`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use audio_engine::denoiser::{DeepFilterDenoiser, Denoiser, PassThroughDenoiser, RnnoiseDenoiser};
use audio_engine::devices::{
    self, enumerate_input_devices, enumerate_output_devices, AudioDeviceInfo,
};
use audio_engine::params::{
    DenoiseMode, DspParams, HumFrequency, MeterSnapshot, SharedMeters, SharedParams,
};
use audio_engine::pipeline::DspPipeline;
use audio_engine::session::{AudioSession, SessionConfig, SessionError, SessionState};
use audio_engine::INTERNAL_SAMPLE_RATE;

use crate::power::PowerMonitor;
use crate::profiles::{MicProfile, ProfileStore};

/// Debounce window before flushing slider/toggle changes to disk.
pub const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// Interval between background checks for OS default input device changes.
pub const DEFAULT_INPUT_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Duration of the one-tap headphone Mic Test preview.
pub const MIC_TEST_DURATION: Duration = Duration::from_secs(3);

/// User-facing Low Power Mode control setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LowPowerSetting {
    Auto,
    On,
    Off,
}

/// High-level application status displayed by the tray icon and control panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppStatus {
    Active,
    Bypassed,
    DriverMissing,
    Error(String),
}

/// Result of starting a live audio session via an [`AudioBackend`].
pub struct StartedSession {
    pub handle: Box<dyn AudioSessionHandle>,
    pub warning: Option<String>,
}

/// Abstract handle to a running audio session (real `cpal` or fake for tests).
pub trait AudioSessionHandle: Send {
    fn state(&self) -> SessionState;
    fn take_monitor_disconnected(&mut self) -> bool;
    fn set_monitor_device(&mut self, device_id: Option<String>) -> Result<(), SessionError>;
    fn stop(self: Box<Self>) -> Option<DspPipeline>;
}

/// Injectable device enumeration and session factory backend.
pub trait AudioBackend: Send {
    fn enumerate_inputs(&self) -> Vec<AudioDeviceInfo>;
    fn enumerate_outputs(&self) -> Vec<AudioDeviceInfo>;
    fn start_session(
        &self,
        config: SessionConfig,
        cached_pipeline: Option<DspPipeline>,
    ) -> Result<StartedSession, SessionError>;
}

struct CpalSessionHandle(Option<AudioSession>);

impl AudioSessionHandle for CpalSessionHandle {
    fn state(&self) -> SessionState {
        match &self.0 {
            Some(session) => session.state(),
            None => SessionState::Stopped,
        }
    }

    fn take_monitor_disconnected(&mut self) -> bool {
        match &mut self.0 {
            Some(session) => session.take_monitor_disconnected(),
            None => false,
        }
    }

    fn set_monitor_device(&mut self, device_id: Option<String>) -> Result<(), SessionError> {
        match &mut self.0 {
            Some(session) => session.set_monitor_device(device_id),
            None => Ok(()),
        }
    }

    fn stop(mut self: Box<Self>) -> Option<DspPipeline> {
        self.0.take().and_then(AudioSession::stop)
    }
}

struct CpalBackend;

impl AudioBackend for CpalBackend {
    fn enumerate_inputs(&self) -> Vec<AudioDeviceInfo> {
        enumerate_input_devices()
    }

    fn enumerate_outputs(&self) -> Vec<AudioDeviceInfo> {
        enumerate_output_devices()
    }

    fn start_session(
        &self,
        config: SessionConfig,
        cached_pipeline: Option<DspPipeline>,
    ) -> Result<StartedSession, SessionError> {
        let initial_mode = config.params.snapshot().mode;
        let (pipeline, warning) = match cached_pipeline {
            Some(mut pipeline) => {
                pipeline.reset();
                let warn = ensure_mode_loaded(&mut pipeline, initial_mode);
                (pipeline, warn)
            }
            None => build_pipeline_for_mode(initial_mode),
        };
        let session = AudioSession::start(config, pipeline)?;
        Ok(StartedSession {
            handle: Box::new(CpalSessionHandle(Some(session))),
            warning,
        })
    }
}

fn mode_display_name(mode: DenoiseMode) -> &'static str {
    match mode {
        DenoiseMode::LowLatency => "Low-Latency",
        DenoiseMode::Quality => "Quality",
    }
}

/// Loads only the requested `mode` model at startup so unused models consume zero RAM,
/// plus the ultra-lightweight RNNoise backend for automatic battery Low Power Mode.
fn build_pipeline_for_mode(mode: DenoiseMode) -> (DspPipeline, Option<String>) {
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
                mode_display_name(mode)
            )),
        ),
    };
    pipeline.set_low_power_denoiser(Some(Box::new(RnnoiseDenoiser::new())));
    (pipeline, warning)
}

/// Lazily loads `mode` into an existing pipeline if not already present.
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
            mode_display_name(mode)
        )),
    }
}

/// Coordinates per-microphone profiles, audio device selection, DSP parameters,
/// optional headphone monitoring, and live audio session lifecycle.
pub struct AppController {
    profile_path: PathBuf,
    profiles: ProfileStore,
    backend: Box<dyn AudioBackend>,
    inputs: Vec<AudioDeviceInfo>,
    outputs: Vec<AudioDeviceInfo>,
    follow_default_input: bool,
    selected_input_id: Option<String>,
    selected_output_id: Option<String>,
    last_default_poll: Instant,
    params: Arc<SharedParams>,
    meters: Arc<SharedMeters>,
    last_meters: MeterSnapshot,
    monitor_enabled: bool,
    monitor_device_id: Option<String>,
    monitor_warning: Option<String>,
    mic_test_until: Option<Instant>,
    mic_test_prev_monitor: bool,
    model_warning: Option<String>,
    cached_pipeline: Option<DspPipeline>,
    attempted_modes: [bool; 2],
    power_monitor: PowerMonitor,
    /// `None` = automatic (ON when on battery), `Some(bool)` = user override.
    low_power_override: Option<bool>,
    session: Option<Box<dyn AudioSessionHandle>>,
    last_error: Option<String>,
    save_dirty: bool,
    last_param_change: Option<Instant>,
    last_save_error: Option<String>,
}

impl AppController {
    /// Creates a controller backed by live `cpal` audio devices and sessions.
    pub fn new(profile_path: PathBuf) -> Self {
        Self::with_backend(profile_path, Box::new(CpalBackend))
    }

    /// Creates a controller using an injected [`AudioBackend`] (used for testing).
    pub fn with_backend(profile_path: PathBuf, backend: Box<dyn AudioBackend>) -> Self {
        let profiles = ProfileStore::load(&profile_path);
        let power_monitor = PowerMonitor::new();
        let initial_low_power = power_monitor.on_battery();
        let params = Arc::new(SharedParams::default());
        params.set_low_power(initial_low_power);
        let mut controller = Self {
            profile_path,
            profiles,
            backend,
            inputs: Vec::new(),
            outputs: Vec::new(),
            // Always follow the OS default input until the user picks a specific device.
            follow_default_input: true,
            selected_input_id: None,
            selected_output_id: None,
            last_default_poll: Instant::now(),
            params,
            meters: Arc::new(SharedMeters::new()),
            last_meters: MeterSnapshot::default(),
            // Monitor ALWAYS starts OFF and is never loaded from disk.
            monitor_enabled: false,
            monitor_device_id: None,
            monitor_warning: None,
            mic_test_until: None,
            mic_test_prev_monitor: false,
            model_warning: None,
            cached_pipeline: None,
            attempted_modes: [false; 2],
            power_monitor,
            low_power_override: None,
            session: None,
            last_error: None,
            save_dirty: false,
            last_param_change: None,
            last_save_error: None,
        };
        controller.refresh_devices();
        controller
    }

    /// Re-enumerates audio devices and reconciles selection and session state.
    pub fn refresh_devices(&mut self) {
        self.inputs = self.backend.enumerate_inputs();
        self.outputs = self.backend.enumerate_outputs();

        let mut need_restart = false;

        // Reconcile selected input device.
        let input_still_present = self
            .selected_input_id
            .as_deref()
            .is_some_and(|id| self.inputs.iter().any(|d| d.id == id));
        if self.follow_default_input {
            let next_input = Self::resolve_default_input(&self.inputs);
            let next_id = next_input.as_ref().map(|(id, _)| id.as_str());
            if next_id != self.selected_input_id.as_deref() {
                match next_input {
                    Some((id, name)) => {
                        self.selected_input_id = Some(id.clone());
                        self.apply_profile_for_input(&id, &name);
                    }
                    None => {
                        self.selected_input_id = None;
                        self.stop_session();
                    }
                }
                need_restart = true;
            }
        } else if !input_still_present {
            let next_input = Self::resolve_default_input(&self.inputs);
            match next_input {
                Some((id, name)) => {
                    self.selected_input_id = Some(id.clone());
                    self.apply_profile_for_input(&id, &name);
                }
                None => {
                    self.selected_input_id = None;
                    self.stop_session();
                }
            }
            need_restart = true;
        }

        // Reconcile selected output device (preferring NoiceCanceller Mic).
        let output_still_present = self
            .selected_output_id
            .as_deref()
            .is_some_and(|id| self.outputs.iter().any(|d| d.id == id));
        if !output_still_present {
            let next_output = devices::find_virtual_mic(&self.outputs).map(|d| d.id.clone());
            if next_output != self.selected_output_id {
                self.selected_output_id = next_output;
                if self.selected_output_id.is_none() {
                    self.stop_session();
                    let was_enabled = self.monitor_enabled;
                    self.monitor_enabled = false;
                    self.monitor_device_id = None;
                    if was_enabled {
                        self.monitor_warning =
                            Some("Monitor disabled: virtual output disconnected.".to_owned());
                    }
                }
                need_restart = true;
            }
        }

        // Disable monitor if its device disappeared or now collides with output.
        if let Some(mon_id) = self.monitor_device_id.clone() {
            let still_present = self.outputs.iter().any(|d| d.id == mon_id);
            let collides = self.selected_output_id.as_deref() == Some(mon_id.as_str());
            if !still_present || collides {
                let was_enabled = self.monitor_enabled;
                self.monitor_enabled = false;
                self.monitor_device_id = None;
                if was_enabled {
                    self.monitor_warning = Some(if collides {
                        "Monitor disabled: cannot match output device".to_owned()
                    } else {
                        "Monitor disabled: device disconnected".to_owned()
                    });
                }
                if let Some(session) = self.session.as_mut() {
                    let _ = session.set_monitor_device(None);
                }
            }
        }

        if need_restart {
            if self.selected_input_id.is_some() && self.selected_output_id.is_some() {
                self.start_or_restart_session();
            } else {
                self.stop_session();
            }
        } else if self.session.is_none()
            && self.last_error.is_none()
            && self.selected_input_id.is_some()
            && self.selected_output_id.is_some()
        {
            self.start_or_restart_session();
        }
    }

    /// Switches input selection back to following the OS default input device.
    pub fn select_default_input(&mut self) {
        self.follow_default_input = true;
        let next_input = Self::resolve_default_input(&self.inputs);
        let next_id = next_input.as_ref().map(|(id, _)| id.as_str());
        if next_id == self.selected_input_id.as_deref() {
            return;
        }

        match next_input {
            Some((id, name)) => {
                self.selected_input_id = Some(id.clone());
                self.apply_profile_for_input(&id, &name);
                if self.selected_output_id.is_some() {
                    self.start_or_restart_session();
                }
            }
            None => {
                self.selected_input_id = None;
                self.stop_session();
            }
        }
    }

    /// Pins a specific input microphone (disabling default-input tracking),
    /// restores its saved profile, and restarts the active session if configured.
    pub fn select_input(&mut self, device_id: String) {
        let Some(display_name) = self
            .inputs
            .iter()
            .find(|d| d.id == device_id)
            .map(|d| d.name.clone())
        else {
            return;
        };

        self.follow_default_input = false;
        if self.selected_input_id.as_deref() == Some(device_id.as_str()) {
            return;
        }

        self.selected_input_id = Some(device_id.clone());
        self.apply_profile_for_input(&device_id, &display_name);

        if self.selected_output_id.is_some() {
            self.start_or_restart_session();
        }
    }

    /// Selects an output device and restarts the active session if configured.
    pub fn select_output(&mut self, device_id: String) {
        if self.selected_output_id.as_deref() == Some(device_id.as_str()) {
            return;
        }
        if !self.outputs.iter().any(|d| d.id == device_id) {
            return;
        }

        self.selected_output_id = Some(device_id.clone());
        if self.monitor_device_id.as_deref() == Some(device_id.as_str()) {
            let was_enabled = self.monitor_enabled;
            self.monitor_enabled = false;
            self.monitor_device_id = None;
            if was_enabled {
                self.monitor_warning =
                    Some("Monitor disabled: cannot match output device".to_owned());
            }
        }

        if self.selected_input_id.is_some() {
            self.start_or_restart_session();
        }
    }

    /// Retries starting the live audio session with the currently selected devices.
    pub fn retry_session(&mut self) {
        if self.selected_input_id.is_some() && self.selected_output_id.is_some() {
            self.start_or_restart_session();
        }
    }

    /// Toggles DSP bypass immediately without restarting the audio session.
    pub fn set_bypass(&mut self, bypass: bool) {
        self.params.set_bypass(bypass);
    }

    /// Updates the current microphone's profile parameters immediately in `SharedParams`
    /// without pausing audio, and marks the store dirty for debounced disk persistence.
    pub fn update_profile_params(
        &mut self,
        cleanup_pct: f32,
        hum_cut: bool,
        hum_freq: HumFrequency,
        voice_boost_pct: f32,
        mode: DenoiseMode,
    ) {
        let prev_snap = self.params.snapshot();
        let prev_mode = prev_snap.mode;
        let next = DspParams {
            bypass: prev_snap.bypass,
            cleanup_pct,
            hum_cut,
            hum_freq,
            voice_boost_pct,
            mode,
            low_power: prev_snap.low_power,
        };
        self.params.apply(&next);

        if let Some(input_id) = self.selected_input_id.clone() {
            let display_name = self
                .inputs
                .iter()
                .find(|d| d.id == input_id)
                .map(|d| d.name.clone())
                .unwrap_or_default();
            let sanitized = self.params.snapshot();
            self.profiles.upsert(
                &input_id,
                MicProfile::from_dsp_params(display_name, &sanitized),
            );
            self.mark_dirty();
        }

        // Lazily load the requested mode model on first switch to that mode,
        // unless Low Power Mode is active (deferring heavy model load off battery).
        if mode != prev_mode
            && !self.low_power_active()
            && !self.attempted_modes[Self::mode_index(mode)]
            && self.session.is_some()
        {
            self.start_or_restart_session();
        }
    }

    /// Enables, disables, or retargets the optional headphone monitor output.
    ///
    /// Never persists monitor state to disk and rejects devices matching the
    /// active output device to prevent audio feedback loops.
    pub fn set_monitor(&mut self, enabled: bool, device_id: Option<String>) -> Result<(), String> {
        if !enabled {
            self.monitor_enabled = false;
            self.monitor_device_id = device_id;
            self.monitor_warning = None;
            self.mic_test_until = None;
            if let Some(session) = self.session.as_mut() {
                if let Err(err) = session.set_monitor_device(None) {
                    let msg = err.to_string();
                    self.monitor_warning = Some(msg.clone());
                    return Err(msg);
                }
            }
            return Ok(());
        }

        let target = device_id.or_else(|| self.monitor_device_id.clone());
        let Some(mon_id) = target else {
            let msg = "Select a monitor output device first".to_owned();
            self.monitor_warning = Some(msg.clone());
            self.monitor_enabled = false;
            return Err(msg);
        };

        if self.selected_output_id.as_deref() == Some(mon_id.as_str()) {
            let msg = "Monitor device cannot match the virtual mic output".to_owned();
            self.monitor_warning = Some(msg.clone());
            self.monitor_enabled = false;
            return Err(msg);
        }

        if let Some(session) = self.session.as_mut() {
            if let Err(err) = session.set_monitor_device(Some(mon_id.clone())) {
                let msg = err.to_string();
                self.monitor_warning = Some(msg.clone());
                self.monitor_enabled = false;
                return Err(msg);
            }
        }

        self.monitor_enabled = true;
        self.monitor_device_id = Some(mon_id);
        self.monitor_warning = None;
        Ok(())
    }

    /// Returns whether Low Power Mode is currently active (auto on battery or forced).
    pub fn low_power_active(&self) -> bool {
        self.low_power_override
            .unwrap_or_else(|| self.power_monitor.on_battery())
    }

    /// Returns whether the Mac is currently running on battery power.
    pub fn on_battery(&self) -> bool {
        self.power_monitor.on_battery()
    }

    /// Returns `true` when Low Power Mode is automatically following battery power.
    pub fn low_power_is_auto(&self) -> bool {
        self.low_power_override.is_none()
    }

    /// Returns the explicit 3-way Low Power Mode setting (`Auto`, `On`, or `Off`).
    pub fn low_power_setting(&self) -> LowPowerSetting {
        match self.low_power_override {
            None => LowPowerSetting::Auto,
            Some(true) => LowPowerSetting::On,
            Some(false) => LowPowerSetting::Off,
        }
    }

    /// Sets Low Power Mode explicitly (`Auto` follows battery power, `On`/`Off` override it).
    pub fn set_low_power_mode(&mut self, setting: LowPowerSetting) {
        let was_active = self.low_power_active();
        self.low_power_override = match setting {
            LowPowerSetting::Auto => None,
            LowPowerSetting::On => Some(true),
            LowPowerSetting::Off => Some(false),
        };
        let is_active = self.low_power_active();
        self.params.set_low_power(is_active);
        if was_active && !is_active {
            self.ensure_selected_mode_loaded();
        }
    }

    /// Toggles Low Power Mode manually (switching off auto if toggled against power state).
    pub fn toggle_low_power(&mut self) {
        let was_active = self.low_power_active();
        let next = !was_active;
        if next == self.power_monitor.on_battery() {
            self.low_power_override = None;
        } else {
            self.low_power_override = Some(next);
        }
        self.params.set_low_power(next);
        if was_active && !next {
            self.ensure_selected_mode_loaded();
        }
    }

    fn ensure_selected_mode_loaded(&mut self) {
        let mode = self.params.snapshot().mode;
        if !self.attempted_modes[Self::mode_index(mode)] && self.session.is_some() {
            self.start_or_restart_session();
        }
    }

    /// Starts a temporary 3-second headphone Mic Test preview.
    pub fn start_mic_test(&mut self, device_id: Option<String>) -> Result<(), String> {
        let prev_monitor = self.monitor_enabled;
        if !self.monitor_enabled {
            self.set_monitor(true, device_id)?;
        }
        self.mic_test_prev_monitor = prev_monitor;
        self.mic_test_until = Some(Instant::now() + MIC_TEST_DURATION);
        Ok(())
    }

    /// Stops an active Mic Test preview, restoring the prior monitor state.
    pub fn stop_mic_test(&mut self) {
        if self.mic_test_until.take().is_some() && !self.mic_test_prev_monitor {
            let keep_id = self.monitor_device_id.clone();
            let _ = self.set_monitor(false, keep_id);
        }
    }

    /// Returns remaining time on an active Mic Test preview, if running.
    pub fn mic_test_remaining(&self) -> Option<Duration> {
        let until = self.mic_test_until?;
        let now = Instant::now();
        if now >= until {
            None
        } else {
            Some(until - now)
        }
    }

    /// Polls session health, follows OS default input changes when enabled,
    /// tracks AC/battery power transitions, manages Mic Test expiry,
    /// refreshes the cached meter snapshot, and flushes debounced profile saves.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if self.power_monitor.poll_if_due(now) {
            let was_active = self.params.snapshot().low_power;
            let is_active = self.low_power_active();
            self.params.set_low_power(is_active);
            if was_active && !is_active {
                self.ensure_selected_mode_loaded();
            }
        }
        if self.mic_test_until.is_some_and(|until| now >= until) {
            self.stop_mic_test();
        }
        self.poll_default_input_if_due(now);
        self.poll_session_state();
        self.last_meters = self.meters.snapshot();
        self.flush_if_due(now);
    }

    /// Immediately persists pending profile changes to disk if dirty.
    pub fn flush_save(&mut self) {
        if !self.save_dirty {
            return;
        }
        match self.profiles.save(&self.profile_path) {
            Ok(()) => {
                self.save_dirty = false;
                self.last_param_change = None;
                self.last_save_error = None;
            }
            Err(err) => {
                self.last_save_error = Some(err.to_string());
                // Back off retries to avoid hammering a read-only or full disk every frame.
                self.last_param_change = Some(Instant::now());
            }
        }
    }

    /// Computes the current high-level [`AppStatus`] for tray and UI display.
    pub fn status(&self) -> AppStatus {
        if let Some(err) = &self.last_error {
            return AppStatus::Error(err.clone());
        }
        if self.selected_output_id.is_none() {
            return AppStatus::DriverMissing;
        }
        if self.selected_input_id.is_none() {
            return AppStatus::Error("No input microphone available".to_owned());
        }
        if self.params.snapshot().bypass {
            return AppStatus::Bypassed;
        }
        if self.session.is_some() {
            AppStatus::Active
        } else {
            AppStatus::DriverMissing
        }
    }

    pub fn inputs(&self) -> &[AudioDeviceInfo] {
        &self.inputs
    }

    pub fn outputs(&self) -> &[AudioDeviceInfo] {
        &self.outputs
    }

    pub fn follow_default_input(&self) -> bool {
        self.follow_default_input
    }

    pub fn selected_input_id(&self) -> Option<&str> {
        self.selected_input_id.as_deref()
    }

    pub fn selected_output_id(&self) -> Option<&str> {
        self.selected_output_id.as_deref()
    }

    pub fn current_params(&self) -> DspParams {
        self.params.snapshot()
    }

    pub fn current_profile(&self) -> MicProfile {
        let display_name = self
            .selected_input_id
            .as_deref()
            .and_then(|id| self.inputs.iter().find(|d| d.id == id))
            .map(|d| d.name.clone())
            .unwrap_or_default();
        MicProfile::from_dsp_params(display_name, &self.params.snapshot())
    }

    pub fn shared_params(&self) -> Arc<SharedParams> {
        Arc::clone(&self.params)
    }

    pub fn meters(&self) -> MeterSnapshot {
        self.last_meters
    }

    pub fn shared_meters(&self) -> Arc<SharedMeters> {
        Arc::clone(&self.meters)
    }

    pub fn monitor_enabled(&self) -> bool {
        self.monitor_enabled
    }

    pub fn monitor_device_id(&self) -> Option<&str> {
        self.monitor_device_id.as_deref()
    }

    pub fn monitor_warning(&self) -> Option<&str> {
        self.monitor_warning.as_deref()
    }

    pub fn model_warning(&self) -> Option<&str> {
        self.model_warning.as_deref()
    }

    pub fn last_save_error(&self) -> Option<&str> {
        self.last_save_error.as_deref()
    }

    pub fn profile_path(&self) -> &Path {
        &self.profile_path
    }

    fn resolve_default_input(inputs: &[AudioDeviceInfo]) -> Option<(String, String)> {
        inputs
            .iter()
            .find(|d| d.is_default)
            .or_else(|| inputs.first())
            .map(|d| (d.id.clone(), d.name.clone()))
    }

    fn poll_default_input_if_due(&mut self, now: Instant) {
        if !self.follow_default_input {
            return;
        }
        if now.saturating_duration_since(self.last_default_poll) < DEFAULT_INPUT_POLL_INTERVAL {
            return;
        }
        self.last_default_poll = now;

        let next_inputs = self.backend.enumerate_inputs();
        let next_input = Self::resolve_default_input(&next_inputs);
        let next_id = next_input.as_ref().map(|(id, _)| id.as_str());
        let changed = next_id != self.selected_input_id.as_deref();
        self.inputs = next_inputs;

        if changed {
            match next_input {
                Some((id, name)) => {
                    self.selected_input_id = Some(id.clone());
                    self.apply_profile_for_input(&id, &name);
                    if self.selected_output_id.is_some() {
                        self.start_or_restart_session();
                    }
                }
                None => {
                    self.selected_input_id = None;
                    self.stop_session();
                }
            }
        }
    }

    fn mode_index(mode: DenoiseMode) -> usize {
        match mode {
            DenoiseMode::LowLatency => 0,
            DenoiseMode::Quality => 1,
        }
    }

    fn apply_profile_for_input(&mut self, device_id: &str, display_name: &str) {
        let snap = self.params.snapshot();
        let (profile, migrated) = self
            .profiles
            .get_or_default_with_migrated(device_id, display_name);
        let mut dsp = profile.to_dsp_params(snap.bypass);
        dsp.low_power = snap.low_power;
        self.params.apply(&dsp);
        if migrated {
            self.mark_dirty();
        }
    }

    fn mark_dirty(&mut self) {
        self.save_dirty = true;
        self.last_param_change = Some(Instant::now());
    }

    fn flush_if_due(&mut self, now: Instant) {
        if !self.save_dirty {
            return;
        }
        let due = self
            .last_param_change
            .is_none_or(|changed| now.saturating_duration_since(changed) >= SAVE_DEBOUNCE);
        if due {
            self.flush_save();
        }
    }

    fn poll_session_state(&mut self) {
        let monitor_disconnected = self
            .session
            .as_mut()
            .is_some_and(|s| s.take_monitor_disconnected());
        if monitor_disconnected && self.monitor_enabled {
            self.monitor_enabled = false;
            self.monitor_warning = Some("Monitor disabled: device disconnected".to_owned());
        }

        let Some(state) = self.session.as_ref().map(|s| s.state()) else {
            return;
        };
        match state {
            SessionState::Running => {}
            SessionState::Stopped => {
                self.stop_session();
                self.monitor_enabled = false;
                self.last_error = Some("Audio session stopped unexpectedly.".to_owned());
            }
            SessionState::Error(msg) => {
                self.stop_session();
                self.monitor_enabled = false;
                self.last_error = Some(msg);
            }
        }
    }

    fn start_or_restart_session(&mut self) {
        self.stop_session();
        self.last_error = None;

        let (Some(input_id), Some(output_id)) = (
            self.selected_input_id.clone(),
            self.selected_output_id.clone(),
        ) else {
            return;
        };

        let monitor_device_id = if self.monitor_enabled {
            self.monitor_device_id
                .clone()
                .filter(|mon| mon != &output_id)
        } else {
            None
        };

        let config = SessionConfig {
            input_device_id: input_id,
            output_device_id: output_id,
            monitor_device_id,
            params: Arc::clone(&self.params),
            meters: Arc::clone(&self.meters),
        };

        let initial_mode = self.params.snapshot().mode;
        let cached_pipeline = self.cached_pipeline.take();
        let reused_pipeline = cached_pipeline.is_some();
        match self.backend.start_session(config, cached_pipeline) {
            Ok(started) => {
                self.session = Some(started.handle);
                self.attempted_modes[Self::mode_index(initial_mode)] = true;
                if started.warning.is_some() || !reused_pipeline {
                    self.model_warning = started.warning;
                }
            }
            Err(err) => {
                self.monitor_enabled = false;
                self.last_error = Some(err.to_string());
            }
        }
    }

    fn stop_session(&mut self) {
        if let Some(session) = self.session.take() {
            if let Some(pipeline) = session.stop() {
                self.cached_pipeline = Some(pipeline);
            }
        }
    }
}

impl Drop for AppController {
    fn drop(&mut self) {
        self.flush_save();
        self.stop_session();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_engine::branding::VIRTUAL_MIC_NAME;
    use std::sync::Mutex;

    fn dev(id: &str, name: &str, is_default: bool) -> AudioDeviceInfo {
        AudioDeviceInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default,
            sample_rate: 48_000,
            channels: 2,
        }
    }

    struct FakeSession {
        state: Arc<Mutex<SessionState>>,
        monitor_disconnected: Arc<Mutex<bool>>,
        monitor: Arc<Mutex<Option<String>>>,
        stopped: Arc<Mutex<bool>>,
    }

    impl AudioSessionHandle for FakeSession {
        fn state(&self) -> SessionState {
            self.state.lock().unwrap().clone()
        }

        fn take_monitor_disconnected(&mut self) -> bool {
            let mut flag = self.monitor_disconnected.lock().unwrap();
            let was = *flag;
            *flag = false;
            was
        }

        fn set_monitor_device(&mut self, device_id: Option<String>) -> Result<(), SessionError> {
            *self.monitor.lock().unwrap() = device_id;
            Ok(())
        }

        fn stop(self: Box<Self>) -> Option<DspPipeline> {
            *self.stopped.lock().unwrap() = true;
            Some(DspPipeline::new(
                INTERNAL_SAMPLE_RATE as f32,
                Box::new(PassThroughDenoiser::new()),
            ))
        }
    }

    struct FakeBackend {
        inputs: Arc<Mutex<Vec<AudioDeviceInfo>>>,
        outputs: Arc<Mutex<Vec<AudioDeviceInfo>>>,
        starts: Arc<Mutex<u32>>,
        reused_pipelines: Arc<Mutex<u32>>,
        last_session_state: Arc<Mutex<SessionState>>,
        last_monitor_disconnected: Arc<Mutex<bool>>,
        last_monitor: Arc<Mutex<Option<String>>>,
        last_stopped: Arc<Mutex<bool>>,
        start_warning: Arc<Mutex<Option<String>>>,
    }

    impl FakeBackend {
        fn new(inputs: Vec<AudioDeviceInfo>, outputs: Vec<AudioDeviceInfo>) -> Self {
            Self {
                inputs: Arc::new(Mutex::new(inputs)),
                outputs: Arc::new(Mutex::new(outputs)),
                starts: Arc::new(Mutex::new(0)),
                reused_pipelines: Arc::new(Mutex::new(0)),
                last_session_state: Arc::new(Mutex::new(SessionState::Running)),
                last_monitor_disconnected: Arc::new(Mutex::new(false)),
                last_monitor: Arc::new(Mutex::new(None)),
                last_stopped: Arc::new(Mutex::new(false)),
                start_warning: Arc::new(Mutex::new(None)),
            }
        }
    }

    impl AudioBackend for FakeBackend {
        fn enumerate_inputs(&self) -> Vec<AudioDeviceInfo> {
            self.inputs.lock().unwrap().clone()
        }

        fn enumerate_outputs(&self) -> Vec<AudioDeviceInfo> {
            self.outputs.lock().unwrap().clone()
        }

        fn start_session(
            &self,
            config: SessionConfig,
            cached_pipeline: Option<DspPipeline>,
        ) -> Result<StartedSession, SessionError> {
            *self.starts.lock().unwrap() += 1;
            if cached_pipeline.is_some() {
                *self.reused_pipelines.lock().unwrap() += 1;
            }
            *self.last_monitor.lock().unwrap() = config.monitor_device_id.clone();
            *self.last_session_state.lock().unwrap() = SessionState::Running;
            *self.last_monitor_disconnected.lock().unwrap() = false;
            *self.last_stopped.lock().unwrap() = false;
            Ok(StartedSession {
                handle: Box::new(FakeSession {
                    state: Arc::clone(&self.last_session_state),
                    monitor_disconnected: Arc::clone(&self.last_monitor_disconnected),
                    monitor: Arc::clone(&self.last_monitor),
                    stopped: Arc::clone(&self.last_stopped),
                }),
                warning: self.start_warning.lock().unwrap().clone(),
            })
        }
    }

    #[test]
    fn controller_defaults_monitor_off_and_flags_missing_driver() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "MacBook Mic", true)],
            vec![dev("out-1", "MacBook Speakers", true)],
        );

        let ctrl = AppController::with_backend(path, Box::new(backend));
        assert_eq!(ctrl.status(), AppStatus::DriverMissing);
        assert!(!ctrl.monitor_enabled());
        assert_eq!(ctrl.monitor_device_id(), None);
        assert_eq!(ctrl.selected_output_id(), None);
    }

    #[test]
    fn controller_switches_profiles_and_debounces_saves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");

        let mut store = ProfileStore::default();
        store.upsert(
            "in-studio",
            MicProfile {
                display_name: "Studio Mic".to_owned(),
                cleanup_pct: 60.0,
                hum_cut: true,
                hum_freq: HumFrequency::Hz60,
                voice_boost_pct: 15.0,
                mode: DenoiseMode::Quality,
            },
        );
        store.upsert(
            "in-mac",
            MicProfile {
                display_name: "MacBook Mic".to_owned(),
                cleanup_pct: 75.0,
                hum_cut: false,
                hum_freq: HumFrequency::Hz50,
                voice_boost_pct: 65.0,
                mode: DenoiseMode::LowLatency,
            },
        );
        store.save(&path).expect("seed save");

        let backend = FakeBackend::new(
            vec![
                dev("in-studio", "Studio Mic", true),
                dev("in-mac", "MacBook Mic", false),
            ],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-phones", "Headphones", true),
            ],
        );
        let starts = Arc::clone(&backend.starts);
        let mut ctrl = AppController::with_backend(path.clone(), Box::new(backend));

        assert_eq!(ctrl.status(), AppStatus::Active);
        assert!(!ctrl.monitor_enabled());
        assert_eq!(ctrl.current_params().voice_boost_pct, 15.0);
        assert_eq!(ctrl.current_params().mode, DenoiseMode::Quality);
        let initial_starts = *starts.lock().unwrap();

        // Bypass toggles without restarting session.
        ctrl.set_bypass(true);
        assert_eq!(ctrl.status(), AppStatus::Bypassed);
        assert_eq!(*starts.lock().unwrap(), initial_starts);
        ctrl.set_bypass(false);
        assert_eq!(ctrl.status(), AppStatus::Active);

        // Updating non-mode params applies immediately without restarting session.
        ctrl.update_profile_params(90.0, false, HumFrequency::Hz50, 40.0, DenoiseMode::Quality);
        assert_eq!(ctrl.current_params().cleanup_pct, 90.0);
        assert_eq!(*starts.lock().unwrap(), initial_starts);

        // First switch to a mode not yet loaded restarts once to lazily load it;
        // subsequent switches between loaded modes do not restart.
        ctrl.update_profile_params(
            90.0,
            false,
            HumFrequency::Hz50,
            40.0,
            DenoiseMode::LowLatency,
        );
        assert_eq!(*starts.lock().unwrap(), initial_starts + 1);
        ctrl.update_profile_params(90.0, false, HumFrequency::Hz50, 40.0, DenoiseMode::Quality);
        assert_eq!(*starts.lock().unwrap(), initial_starts + 1);
        let after_lazy_starts = *starts.lock().unwrap();

        // Immediate tick before debounce window should not flush yet.
        ctrl.tick();
        let reloaded_early = ProfileStore::load(&path);
        assert_eq!(
            reloaded_early.get("in-studio").expect("seeded").cleanup_pct,
            60.0
        );

        // Once debounce window elapses, tick flushes automatically.
        ctrl.flush_if_due(Instant::now() + SAVE_DEBOUNCE);
        let reloaded_debounced = ProfileStore::load(&path);
        assert_eq!(
            reloaded_debounced
                .get("in-studio")
                .expect("studio")
                .cleanup_pct,
            90.0
        );

        // Switching input restores the other mic's profile.
        ctrl.select_input("in-mac".to_owned());
        assert_eq!(ctrl.current_params().cleanup_pct, 75.0);
        assert_eq!(ctrl.current_params().voice_boost_pct, 65.0);
        assert_eq!(*starts.lock().unwrap(), after_lazy_starts + 1);
    }

    #[test]
    fn controller_rejects_monitor_matching_output_and_handles_session_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-phones", "Headphones", true),
            ],
        );
        let session_state = Arc::clone(&backend.last_session_state);
        *backend.start_warning.lock().unwrap() = Some("pass-through fallback".to_owned());
        let mut ctrl = AppController::with_backend(path, Box::new(backend));
        assert_eq!(ctrl.model_warning(), Some("pass-through fallback"));

        // Reject feedback loop: monitor == selected output.
        let err = ctrl.set_monitor(true, Some("out-vmic".to_owned()));
        assert!(err.is_err());
        assert!(!ctrl.monitor_enabled());
        assert!(ctrl.monitor_warning().is_some());

        // Valid monitor device succeeds.
        ctrl.set_monitor(true, Some("out-phones".to_owned()))
            .expect("valid monitor");
        assert!(ctrl.monitor_enabled());
        assert_eq!(ctrl.monitor_device_id(), Some("out-phones"));
        assert!(ctrl.monitor_warning().is_none());

        // Hot-unplug error propagates through tick().
        *session_state.lock().unwrap() =
            SessionState::Error("Audio device disconnected".to_owned());
        ctrl.tick();
        assert_eq!(
            ctrl.status(),
            AppStatus::Error("Audio device disconnected".to_owned())
        );
        assert!(!ctrl.monitor_enabled());
    }

    #[test]
    fn controller_recovers_on_refresh_and_disables_monitor_on_collision() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![dev("out-phones", "Headphones", true)],
        );
        let outputs = Arc::clone(&backend.outputs);
        let mut ctrl = AppController::with_backend(path, Box::new(backend));
        assert_eq!(ctrl.status(), AppStatus::DriverMissing);

        // Driver appears on refresh -> auto-selects and becomes Active.
        outputs
            .lock()
            .unwrap()
            .push(dev("out-vmic", VIRTUAL_MIC_NAME, false));
        ctrl.refresh_devices();
        assert_eq!(ctrl.status(), AppStatus::Active);
        assert_eq!(ctrl.selected_output_id(), Some("out-vmic"));

        // Enable monitor, then switch output to match it -> monitor disabled with warning.
        ctrl.set_monitor(true, Some("out-phones".to_owned()))
            .expect("valid monitor");
        ctrl.select_output("out-phones".to_owned());
        assert!(!ctrl.monitor_enabled());
        assert_eq!(ctrl.monitor_device_id(), None);
        assert!(ctrl.monitor_warning().is_some());
    }

    #[test]
    fn controller_flushes_pending_save_on_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![dev("out-vmic", VIRTUAL_MIC_NAME, false)],
        );
        {
            let mut ctrl = AppController::with_backend(path.clone(), Box::new(backend));
            ctrl.update_profile_params(42.0, false, HumFrequency::Hz50, 88.0, DenoiseMode::Quality);
        }
        let reloaded = ProfileStore::load(&path);
        let saved = reloaded.get("in-1").expect("saved on drop");
        assert_eq!(saved.cleanup_pct, 42.0);
        assert_eq!(saved.voice_boost_pct, 88.0);
        assert_eq!(saved.mode, DenoiseMode::Quality);
    }

    #[test]
    fn controller_monitor_disconnect_keeps_main_session_active() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-phones", "Headphones", true),
            ],
        );
        let mon_disconnected = Arc::clone(&backend.last_monitor_disconnected);
        let mut ctrl = AppController::with_backend(path, Box::new(backend));

        ctrl.set_monitor(true, Some("out-phones".to_owned()))
            .expect("enable monitor");
        assert!(ctrl.monitor_enabled());
        assert_eq!(ctrl.status(), AppStatus::Active);

        *mon_disconnected.lock().unwrap() = true;
        ctrl.tick();

        assert_eq!(ctrl.status(), AppStatus::Active);
        assert!(!ctrl.monitor_enabled());
        assert_eq!(ctrl.monitor_device_id(), Some("out-phones"));
        assert_eq!(
            ctrl.monitor_warning(),
            Some("Monitor disabled: device disconnected")
        );
    }

    #[test]
    fn controller_reuses_pipeline_and_reports_unexpected_stop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic 1", true), dev("in-2", "Mic 2", false)],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-phones", "Headphones", true),
            ],
        );
        let reused = Arc::clone(&backend.reused_pipelines);
        let session_state = Arc::clone(&backend.last_session_state);
        *backend.start_warning.lock().unwrap() = Some("model warning".to_owned());
        let mut ctrl = AppController::with_backend(path, Box::new(backend));

        assert_eq!(*reused.lock().unwrap(), 0);
        // Clearing start_warning simulates CpalBackend returning None on reuse.
        ctrl.select_input("in-2".to_owned());
        assert_eq!(*reused.lock().unwrap(), 1);
        assert_eq!(ctrl.model_warning(), Some("model warning"));

        // Unexpected SessionState::Stopped yields AppStatus::Error, not DriverMissing.
        *session_state.lock().unwrap() = SessionState::Stopped;
        ctrl.tick();
        assert_eq!(
            ctrl.status(),
            AppStatus::Error("Audio session stopped unexpectedly.".to_owned())
        );
        assert!(!ctrl.monitor_enabled());
    }

    #[test]
    fn controller_emits_monitor_warning_when_virtual_output_disappears() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-phones", "Headphones", true),
            ],
        );
        let outputs = Arc::clone(&backend.outputs);
        let mut ctrl = AppController::with_backend(path, Box::new(backend));

        ctrl.set_monitor(true, Some("out-phones".to_owned()))
            .expect("enable monitor");
        outputs.lock().unwrap().retain(|d| d.id != "out-vmic");
        ctrl.refresh_devices();

        assert_eq!(ctrl.status(), AppStatus::DriverMissing);
        assert!(!ctrl.monitor_enabled());
        assert_eq!(
            ctrl.monitor_warning(),
            Some("Monitor disabled: virtual output disconnected.")
        );
    }

    #[test]
    fn controller_follows_default_input_until_specific_device_selected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");

        let mut store = ProfileStore::default();
        store.upsert(
            "in-mac",
            MicProfile {
                display_name: "MacBook Mic".to_owned(),
                cleanup_pct: 70.0,
                hum_cut: false,
                hum_freq: HumFrequency::Hz60,
                voice_boost_pct: 60.0,
                mode: DenoiseMode::LowLatency,
            },
        );
        store.upsert(
            "in-studio",
            MicProfile {
                display_name: "Studio Mic".to_owned(),
                cleanup_pct: 85.0,
                hum_cut: true,
                hum_freq: HumFrequency::Hz60,
                voice_boost_pct: 15.0,
                mode: DenoiseMode::Quality,
            },
        );
        store.save(&path).expect("seed save");

        let backend = FakeBackend::new(
            vec![
                dev("in-mac", "MacBook Mic", true),
                dev("in-studio", "Studio Mic", false),
            ],
            vec![dev("out-vmic", VIRTUAL_MIC_NAME, false)],
        );
        let inputs = Arc::clone(&backend.inputs);
        let starts = Arc::clone(&backend.starts);
        let mut ctrl = AppController::with_backend(path, Box::new(backend));

        assert!(ctrl.follow_default_input());
        assert_eq!(ctrl.selected_input_id(), Some("in-mac"));
        assert_eq!(ctrl.current_params().voice_boost_pct, 60.0);
        let initial_starts = *starts.lock().unwrap();

        // OS default changes to Studio Mic -> controller follows automatically on poll.
        *inputs.lock().unwrap() = vec![
            dev("in-mac", "MacBook Mic", false),
            dev("in-studio", "Studio Mic", true),
        ];
        ctrl.poll_default_input_if_due(Instant::now() + DEFAULT_INPUT_POLL_INTERVAL);
        assert!(ctrl.follow_default_input());
        assert_eq!(ctrl.selected_input_id(), Some("in-studio"));
        assert_eq!(ctrl.current_params().voice_boost_pct, 15.0);
        assert_eq!(ctrl.current_params().mode, DenoiseMode::Quality);
        assert_eq!(*starts.lock().unwrap(), initial_starts + 1);

        // User pins MacBook Mic explicitly -> OS default change no longer overrides it.
        ctrl.select_input("in-mac".to_owned());
        assert!(!ctrl.follow_default_input());
        assert_eq!(ctrl.selected_input_id(), Some("in-mac"));
        let pinned_starts = *starts.lock().unwrap();

        *inputs.lock().unwrap() = vec![
            dev("in-mac", "MacBook Mic", false),
            dev("in-studio", "Studio Mic", true),
        ];
        ctrl.refresh_devices();
        assert_eq!(ctrl.selected_input_id(), Some("in-mac"));
        assert_eq!(*starts.lock().unwrap(), pinned_starts);

        // Switching back to System Default moves to current OS default (Studio Mic).
        ctrl.select_default_input();
        assert!(ctrl.follow_default_input());
        assert_eq!(ctrl.selected_input_id(), Some("in-studio"));
        assert_eq!(ctrl.current_params().voice_boost_pct, 15.0);
        assert_eq!(*starts.lock().unwrap(), pinned_starts + 1);

        // Pinning the device that is currently default still disables follow mode.
        ctrl.select_input("in-studio".to_owned());
        assert!(!ctrl.follow_default_input());
        assert_eq!(ctrl.selected_input_id(), Some("in-studio"));
        assert_eq!(*starts.lock().unwrap(), pinned_starts + 1);
    }

    #[test]
    fn controller_low_power_toggle_updates_shared_params() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![dev("out-vmic", VIRTUAL_MIC_NAME, false)],
        );
        let mut ctrl = AppController::with_backend(path, Box::new(backend));
        ctrl.power_monitor = PowerMonitor::fixed(false);
        ctrl.low_power_override = None;
        ctrl.params.set_low_power(ctrl.low_power_active());
        assert!(!ctrl.low_power_active());
        assert!(!ctrl.current_params().low_power);

        ctrl.toggle_low_power();
        assert!(ctrl.low_power_active());
        assert!(ctrl.current_params().low_power);

        // Switching back returns to automatic mode (matches AC power state = false).
        ctrl.toggle_low_power();
        assert!(!ctrl.low_power_active());
        assert!(!ctrl.current_params().low_power);
        assert_eq!(ctrl.low_power_override, None);
    }

    #[test]
    fn low_power_defers_mode_lazy_load_until_disabled() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![dev("out-vmic", VIRTUAL_MIC_NAME, false)],
        );
        let starts = backend.starts.clone();
        let mut ctrl = AppController::with_backend(path, Box::new(backend));
        let initial_starts = *starts.lock().unwrap();

        ctrl.set_low_power_mode(LowPowerSetting::On);
        assert_eq!(ctrl.low_power_setting(), LowPowerSetting::On);
        assert!(ctrl.low_power_active());

        // Switching to Quality while in Low Power must NOT restart session to load model yet.
        ctrl.update_profile_params(65.0, false, HumFrequency::Hz60, 20.0, DenoiseMode::Quality);
        assert_eq!(*starts.lock().unwrap(), initial_starts);

        // Returning to Full Quality triggers the deferred lazy load once.
        ctrl.set_low_power_mode(LowPowerSetting::Off);
        assert_eq!(ctrl.low_power_setting(), LowPowerSetting::Off);
        assert!(!ctrl.low_power_active());
        assert_eq!(*starts.lock().unwrap(), initial_starts + 1);
    }

    #[test]
    fn mic_test_enables_and_auto_restores_monitor() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("profiles.json");
        let backend = FakeBackend::new(
            vec![dev("in-1", "Mic", true)],
            vec![
                dev("out-vmic", VIRTUAL_MIC_NAME, false),
                dev("out-hp", "Headphones", true),
            ],
        );
        let mut ctrl = AppController::with_backend(path, Box::new(backend));
        assert!(!ctrl.monitor_enabled());

        ctrl.start_mic_test(Some("out-hp".to_owned()))
            .expect("mic test starts");
        assert!(ctrl.monitor_enabled());
        assert!(ctrl.mic_test_remaining().is_some());

        ctrl.stop_mic_test();
        assert!(!ctrl.monitor_enabled());
        assert!(ctrl.mic_test_remaining().is_none());
    }
}
