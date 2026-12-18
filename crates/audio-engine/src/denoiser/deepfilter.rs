//! DeepFilterNet3 neural denoiser backend powered by pure-Rust `tract` via `deep-filter-rt`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use deep_filter_rt::tract::{DfParams, DfTract, RuntimeParams};
use flate2::read::GzDecoder;
use ndarray::Array2;
use tar::Archive;

use crate::params::{DenoiseMode, DspParams};
use crate::{FRAME_SIZE, INTERNAL_SAMPLE_RATE};

use super::{
    cleanup_pct_to_atten_lim_db, sanitize_pct, sanitize_sample, validate_frame_sizes, Denoiser,
    DenoiserError,
};

const LL_MODEL_FILENAME: &str = "DeepFilterNet3_ll_onnx.tar.gz";
const QUALITY_MODEL_FILENAME: &str = "DeepFilterNet3_onnx.tar.gz";

/// DeepFilterNet3 denoiser using `deep_filter_rt::tract::DfTract` with pre-allocated buffers.
///
/// The wrapper pre-allocates its `Array2<f32>` input/output buffers so it performs no heap
/// allocations or locking in `process_frame`, and sanitizes/clamps all input and output samples
/// to finite values in `[-1.0, 1.0]`.
///
/// # Real-time caveats
///
/// - **Internal inference allocations:** While wrapper buffers are pre-allocated and
///   `deep-filter-rt` reuses its STFT/rolling spectrum buffers, internal allocations inside
///   `tract_core::TypedSimpleState::run` have not been eliminated or audited.
/// - **Logging:** `deep-filter-rt` internally invokes `log::warn!` (when peak > `0.9999` or
///   attenuation limit < `0.01 dB`), `log::debug!` (in `set_atten_lim`), and `log::trace!`
///   (in `process_raw`). Applications installing a global `log` subscriber must suppress or
///   filter out the `deep_filter_rt` target to prevent I/O/locking on the audio callback thread.
/// - **Reset trade-off:** `deep-filter-rt 0.2.0`'s `DfTract` does not expose a lightweight
///   state reset method. Rather than holding a full duplicate `DfTract` clone in memory, this
///   wrapper remembers its source path (or compressed archive bytes when loaded via
///   [`from_bytes`](Self::from_bytes)) and rebuilds `DfTract` on [`reset`](Denoiser::reset).
///   Callers should keep `reset()` off the real-time audio callback thread.
enum ResetSource {
    Path(PathBuf),
    Bytes(Arc<[u8]>),
}

pub struct DeepFilterDenoiser {
    tract: DfTract,
    reset_source: ResetSource,
    mode: DenoiseMode,
    input_buf: Array2<f32>,
    output_buf: Array2<f32>,
    cleanup_pct: f32,
    last_atten_lim_db: f32,
}

impl DeepFilterDenoiser {
    /// Loads a DeepFilterNet3 model from an in-memory `.tar.gz` archive containing
    /// `config.ini`, `enc.onnx`, `erb_dec.onnx`, and `df_dec.onnx`.
    pub fn from_bytes(model_tar_gz: &[u8], mode: DenoiseMode) -> Result<Self, DenoiserError> {
        let default_cleanup = DspParams::default().cleanup_pct;
        let initial_atten_db = cleanup_pct_to_atten_lim_db(default_cleanup);
        let tract = build_tract_from_bytes(model_tar_gz, initial_atten_db)?;

        Ok(Self {
            tract,
            reset_source: ResetSource::Bytes(Arc::from(model_tar_gz)),
            mode,
            input_buf: Array2::zeros((1, FRAME_SIZE)),
            output_buf: Array2::zeros((1, FRAME_SIZE)),
            cleanup_pct: default_cleanup,
            last_atten_lim_db: initial_atten_db,
        })
    }

    /// Loads a DeepFilterNet3 model from a `.tar.gz` file at `path`.
    ///
    /// Retains only `path` (not the archive bytes or a duplicate `DfTract`) for
    /// [`reset`](Denoiser::reset), minimizing idle RAM usage.
    pub fn from_path(path: &Path, mode: DenoiseMode) -> Result<Self, DenoiserError> {
        let bytes = std::fs::read(path).map_err(|err| {
            DenoiserError::ModelLoad(format!("could not read {}: {err}", path.display()))
        })?;
        let default_cleanup = DspParams::default().cleanup_pct;
        let initial_atten_db = cleanup_pct_to_atten_lim_db(default_cleanup);
        let tract = build_tract_from_bytes(&bytes, initial_atten_db)?;

        Ok(Self {
            tract,
            reset_source: ResetSource::Path(path.to_path_buf()),
            mode,
            input_buf: Array2::zeros((1, FRAME_SIZE)),
            output_buf: Array2::zeros((1, FRAME_SIZE)),
            cleanup_pct: default_cleanup,
            last_atten_lim_db: initial_atten_db,
        })
    }

    /// Loads the default DeepFilterNet3 model tarball for `mode` from the models directory.
    ///
    /// Searches, in order:
    /// 1. `$NOICE_CANCELLER_MODELS_DIR/<filename>` (if set)
    /// 2. `<exe_dir>/../Resources/<filename>` (standalone macOS `.app` bundle)
    /// 3. `./models/<filename>`
    /// 4. `<workspace>/models/<filename>` (compile-time crate manifest fallback for dev/tests)
    pub fn from_default_model(mode: DenoiseMode) -> Result<Self, DenoiserError> {
        let filename = model_filename_for_mode(mode);
        let candidates = candidate_model_paths(filename);
        for candidate in &candidates {
            if candidate.is_file() {
                return Self::from_path(candidate, mode);
            }
        }

        let searched = candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Err(DenoiserError::ModelLoad(format!(
            "missing DeepFilterNet3 model '{filename}' (searched: {searched}); \
             run scripts/fetch-models.sh to download the model tarballs"
        )))
    }

    /// Returns the latency/quality mode this denoiser was constructed with.
    pub fn mode(&self) -> DenoiseMode {
        self.mode
    }
}

impl Denoiser for DeepFilterDenoiser {
    fn frame_size(&self) -> usize {
        FRAME_SIZE
    }

    fn latency_samples(&self) -> usize {
        self.tract.delay()
    }

    fn set_cleanup_pct(&mut self, pct: f32) {
        let sanitized = sanitize_pct(pct);
        self.cleanup_pct = sanitized;
        let atten_db = cleanup_pct_to_atten_lim_db(sanitized);
        if (atten_db - self.last_atten_lim_db).abs() > 1e-3 {
            self.last_atten_lim_db = atten_db;
            self.tract.set_atten_lim(atten_db);
        }
    }

    fn process_frame(&mut self, input: &[f32], output: &mut [f32]) -> Result<f32, DenoiserError> {
        validate_frame_sizes(FRAME_SIZE, input, output)?;

        if let Some(in_slice) = self.input_buf.as_slice_mut() {
            for (dst, &src) in in_slice.iter_mut().zip(input.iter()) {
                *dst = sanitize_sample(src);
            }
        } else {
            return Err(DenoiserError::Process(
                "internal input buffer is not contiguous".to_string(),
            ));
        }

        let lsnr = self
            .tract
            .process(self.input_buf.view(), self.output_buf.view_mut())
            .map_err(|err| DenoiserError::Process(format!("{err:#}")))?;

        if let Some(out_slice) = self.output_buf.as_slice() {
            for (dst, &src) in output.iter_mut().zip(out_slice.iter()) {
                *dst = sanitize_sample(src);
            }
        } else {
            return Err(DenoiserError::Process(
                "internal output buffer is not contiguous".to_string(),
            ));
        }

        Ok(if lsnr.is_finite() { lsnr } else { 0.0 })
    }

    fn reset(&mut self) {
        let atten_db = cleanup_pct_to_atten_lim_db(self.cleanup_pct);
        let reloaded = match &self.reset_source {
            ResetSource::Path(path) => std::fs::read(path)
                .map_err(|err| {
                    DenoiserError::ModelLoad(format!("could not read {}: {err}", path.display()))
                })
                .and_then(|bytes| build_tract_from_bytes(&bytes, atten_db)),
            ResetSource::Bytes(bytes) => build_tract_from_bytes(bytes, atten_db),
        };
        if let Ok(fresh) = reloaded {
            self.tract = fresh;
            self.last_atten_lim_db = atten_db;
        }
        self.input_buf.fill(0.0);
        self.output_buf.fill(0.0);
    }
}

fn build_tract_from_bytes(
    model_tar_gz: &[u8],
    atten_lim_db: f32,
) -> Result<DfTract, DenoiserError> {
    let df_params = parse_model_tar_gz(model_tar_gz)?;
    let runtime_params = RuntimeParams::default_with_ch(1).with_atten_lim(atten_lim_db);
    let tract = DfTract::new(df_params, &runtime_params)
        .map_err(|err| DenoiserError::ModelLoad(format!("{err:#}")))?;

    if tract.sr != INTERNAL_SAMPLE_RATE as usize {
        return Err(DenoiserError::ModelLoad(format!(
            "unsupported model sample rate {} Hz (expected {} Hz)",
            tract.sr, INTERNAL_SAMPLE_RATE
        )));
    }
    if tract.hop_size != FRAME_SIZE {
        return Err(DenoiserError::ModelLoad(format!(
            "unsupported model hop size {} (expected {})",
            tract.hop_size, FRAME_SIZE
        )));
    }

    Ok(tract)
}

fn model_filename_for_mode(mode: DenoiseMode) -> &'static str {
    match mode {
        DenoiseMode::LowLatency => LL_MODEL_FILENAME,
        DenoiseMode::Quality => QUALITY_MODEL_FILENAME,
    }
}

fn candidate_model_paths(filename: &str) -> Vec<PathBuf> {
    let mut paths = Vec::with_capacity(4);
    if let Some(dir) = std::env::var_os("NOICE_CANCELLER_MODELS_DIR") {
        paths.push(PathBuf::from(dir).join(filename));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            paths.push(parent.join("../Resources").join(filename));
        }
    }
    paths.push(PathBuf::from("models").join(filename));
    paths.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../models")
            .join(filename),
    );
    paths
}

fn parse_model_tar_gz(model_tar_gz: &[u8]) -> Result<DfParams, DenoiserError> {
    let decoder = GzDecoder::new(model_tar_gz);
    let mut archive = Archive::new(decoder);

    let mut config = Vec::new();
    let mut enc = Vec::new();
    let mut erb_dec = Vec::new();
    let mut df_dec = Vec::new();

    let entries = archive
        .entries()
        .map_err(|err| DenoiserError::ModelLoad(format!("invalid model tar.gz archive: {err}")))?;

    for entry in entries {
        let mut file = entry
            .map_err(|err| DenoiserError::ModelLoad(format!("corrupt model tar entry: {err}")))?;
        let path = file
            .path()
            .map_err(|err| DenoiserError::ModelLoad(format!("invalid model entry path: {err}")))?;

        let target = if path.ends_with("config.ini") {
            Some(&mut config)
        } else if path.ends_with("enc.onnx") {
            Some(&mut enc)
        } else if path.ends_with("erb_dec.onnx") {
            Some(&mut erb_dec)
        } else if path.ends_with("df_dec.onnx") {
            Some(&mut df_dec)
        } else {
            None
        };

        if let Some(buf) = target {
            buf.clear();
            file.read_to_end(buf).map_err(|err| {
                DenoiserError::ModelLoad(format!("failed reading model entry: {err}"))
            })?;
        }
    }

    if config.is_empty() || enc.is_empty() || erb_dec.is_empty() || df_dec.is_empty() {
        return Err(DenoiserError::ModelLoad(
            "model archive is missing one or more required files \
             (config.ini, enc.onnx, erb_dec.onnx, df_dec.onnx)"
                .to_string(),
        ));
    }

    DfParams::from_bytes(&config, enc, erb_dec, df_dec)
        .map_err(|err| DenoiserError::ModelLoad(format!("failed to parse model files: {err:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg_white_noise(seed: &mut u64, amplitude: f32, out: &mut [f32]) {
        for s in out.iter_mut() {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let unit = ((*seed >> 40) as f32) / ((1u32 << 24) as f32) * 2.0 - 1.0;
            *s = unit * amplitude;
        }
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum_sq: f32 = samples.iter().map(|x| x * x).sum();
        (sum_sq / samples.len() as f32).sqrt()
    }

    #[test]
    fn deepfilter_missing_path_returns_model_load_error() {
        let res = DeepFilterDenoiser::from_path(
            Path::new("/nonexistent/path/to/model.tar.gz"),
            DenoiseMode::LowLatency,
        );
        assert!(matches!(res, Err(DenoiserError::ModelLoad(_))));
    }

    #[test]
    fn candidate_model_paths_includes_app_bundle_resources() {
        let paths = candidate_model_paths(LL_MODEL_FILENAME);
        let expected_bundle = std::env::current_exe()
            .expect("current_exe")
            .parent()
            .expect("exe parent")
            .join("../Resources")
            .join(LL_MODEL_FILENAME);
        assert!(
            paths.contains(&expected_bundle),
            "expected bundle resource path {} in {paths:?}",
            expected_bundle.display()
        );
        assert!(paths.contains(&PathBuf::from("models").join(LL_MODEL_FILENAME)));
    }

    #[test]
    fn deepfilter_invalid_bytes_returns_model_load_error() {
        let res = DeepFilterDenoiser::from_bytes(b"not a valid tarball", DenoiseMode::Quality);
        assert!(matches!(res, Err(DenoiserError::ModelLoad(_))));
    }

    #[test]
    #[ignore = "requires DeepFilterNet3 tarballs in models/ (run scripts/fetch-models.sh)"]
    fn deepfilter_ll_and_quality_reduce_white_noise() {
        for mode in [DenoiseMode::LowLatency, DenoiseMode::Quality] {
            let mut d = DeepFilterDenoiser::from_default_model(mode)
                .expect("default model should load after scripts/fetch-models.sh");
            d.set_cleanup_pct(100.0);
            assert_eq!(d.frame_size(), FRAME_SIZE);

            let expected_latency = match mode {
                DenoiseMode::LowLatency => 480,
                DenoiseMode::Quality => 1440,
            };
            assert_eq!(d.latency_samples(), expected_latency);

            let mut seed = 0xDEAD_BEEF_1234_5678_u64;
            let mut in_buf = vec![0.0_f32; FRAME_SIZE];
            let mut out_buf = vec![0.0_f32; FRAME_SIZE];

            let mut in_tail = Vec::new();
            let mut out_tail = Vec::new();

            for frame_idx in 0..100 {
                lcg_white_noise(&mut seed, 0.2, &mut in_buf);
                let lsnr = d.process_frame(&in_buf, &mut out_buf).expect("process ok");
                assert!(lsnr.is_finite(), "non-finite lsnr for {mode:?}: {lsnr}");
                assert!(
                    out_buf
                        .iter()
                        .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)),
                    "out-of-range or non-finite output sample for {mode:?} at frame {frame_idx}"
                );
                if frame_idx >= 50 {
                    in_tail.extend_from_slice(&in_buf);
                    out_tail.extend_from_slice(&out_buf);
                }
            }

            let in_rms = rms(&in_tail);
            let out_rms = rms(&out_tail);
            let reduction_db = 20.0 * (in_rms / out_rms.max(1e-12)).log10();
            assert!(
                reduction_db >= 10.0,
                "mode {mode:?}: expected >= 10 dB noise reduction, got {reduction_db:.2} dB (in_rms={in_rms:.5}, out_rms={out_rms:.5})"
            );

            // Verify reset clears state cleanly and non-finite inputs sanitize safely.
            d.reset();
            in_buf.fill(f32::NAN);
            in_buf[0] = f32::INFINITY;
            in_buf[1] = f32::NEG_INFINITY;
            let lsnr_nan = d.process_frame(&in_buf, &mut out_buf).expect("nan safe");
            assert!(lsnr_nan.is_finite());
            assert!(out_buf.iter().all(|s| s.is_finite()));
        }
    }
}
