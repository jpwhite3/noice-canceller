//! Offline WAV processor CLI for tuning `DspPipeline` on real recordings.
//!
//! Example:
//! ```sh
//! cargo run -p audio-engine --release --example process_wav -- \
//!     --input raw.wav --output clean.wav --cleanup 80 --hum-cut true --hum-hz 60 --voice-boost 30 --mode ll
//! ```

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use audio_engine::denoiser::{DeepFilterDenoiser, Denoiser, PassThroughDenoiser};
use audio_engine::pipeline::DspPipeline;
use audio_engine::{
    DenoiseMode, DspParams, HumFrequency, SharedMeters, FRAME_SIZE, INTERNAL_SAMPLE_RATE,
};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

struct CliArgs {
    input: PathBuf,
    output: PathBuf,
    params: DspParams,
    passthrough: bool,
}

fn print_usage() {
    eprintln!(
        "\
Usage: process_wav --input <in.wav> --output <out.wav> [OPTIONS]

Options:
  --input <path>        Input WAV path (mono/stereo, int/float, any sample rate)
  --output <path>       Output WAV path (48 kHz mono 32-bit float)
  --cleanup <0-100>     Noise cleanup strength percentage (default: 80)
  --hum-cut <bool>      Enable 50/60 Hz harmonic hum notch: true|false (default: true)
  --hum-hz <50|60>      Mains hum fundamental frequency in Hz (default: 60)
  --voice-boost <0-100> Voice leveler boost percentage (default: 30)
  --mode <ll|quality>   Denoiser mode: ll (low-latency) or quality (default: ll)
  --bypass              Bypass processing (crossfades to raw sanitized input)
  --passthrough         Use PassThroughDenoiser instead of DeepFilterNet3
  -h, --help            Print this help message"
    );
}

fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => Err(format!(
            "invalid boolean '{other}' for --hum-cut (expected true|false)"
        )),
    }
}

fn parse_pct(flag: &str, raw: &str) -> Result<f32, String> {
    let val: f32 = raw
        .parse()
        .map_err(|_| format!("invalid number '{raw}' for {flag}"))?;
    if !val.is_finite() || !(0.0..=100.0).contains(&val) {
        return Err(format!("{flag} must be between 0 and 100 (got {raw})"));
    }
    Ok(val)
}

fn parse_args() -> Result<Option<CliArgs>, String> {
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut params = DspParams::default();
    let mut passthrough = false;

    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;

    while i < args.len() {
        let arg = args[i].as_str();
        let (flag, inline_val) = match arg.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (arg, None),
        };

        let mut next_value = |name: &str| -> Result<String, String> {
            if let Some(v) = inline_val {
                return Ok(v.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };

        match flag {
            "-h" | "--help" => {
                print_usage();
                return Ok(None);
            }
            "--input" => input = Some(PathBuf::from(next_value("--input")?)),
            "--output" => output = Some(PathBuf::from(next_value("--output")?)),
            "--cleanup" => params.cleanup_pct = parse_pct("--cleanup", &next_value("--cleanup")?)?,
            "--hum-cut" => {
                if let Some(v) = inline_val {
                    params.hum_cut = parse_bool(v)?;
                } else if let Some(next) = args.get(i + 1) {
                    if next.starts_with("--") {
                        params.hum_cut = true;
                    } else {
                        i += 1;
                        params.hum_cut = parse_bool(next)?;
                    }
                } else {
                    params.hum_cut = true;
                }
            }
            "--hum-hz" => {
                let raw = next_value("--hum-hz")?;
                params.hum_freq = match raw.as_str() {
                    "50" => HumFrequency::Hz50,
                    "60" => HumFrequency::Hz60,
                    other => {
                        return Err(format!("invalid --hum-hz '{other}' (expected 50 or 60)"));
                    }
                };
            }
            "--voice-boost" => {
                params.voice_boost_pct = parse_pct("--voice-boost", &next_value("--voice-boost")?)?;
            }
            "--mode" => {
                let raw = next_value("--mode")?;
                params.mode = match raw.to_ascii_lowercase().as_str() {
                    "ll" | "low-latency" | "low_latency" => DenoiseMode::LowLatency,
                    "quality" | "q" => DenoiseMode::Quality,
                    other => {
                        return Err(format!("invalid --mode '{other}' (expected ll or quality)"));
                    }
                };
            }
            "--bypass" => params.bypass = true,
            "--passthrough" => passthrough = true,
            other => return Err(format!("unknown argument '{other}'")),
        }

        i += 1;
    }

    let input = input.ok_or_else(|| "missing required --input <path>".to_string())?;
    let output = output.ok_or_else(|| "missing required --output <path>".to_string())?;

    Ok(Some(CliArgs {
        input,
        output,
        params,
        passthrough,
    }))
}

fn read_wav_mono_f32(path: &PathBuf) -> Result<(Vec<f32>, WavSpec), String> {
    let mut reader =
        WavReader::open(path).map_err(|err| format!("failed to open {}: {err}", path.display()))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if channels == 0 {
        return Err("input WAV has 0 channels".to_string());
    }

    let interleaved: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader
            .samples::<f32>()
            .map(|res| res.map_err(|err| format!("WAV read error: {err}")))
            .collect::<Result<Vec<_>, _>>()?,
        SampleFormat::Int => {
            let bits = spec.bits_per_sample;
            if bits == 0 || bits > 32 {
                return Err(format!("unsupported integer WAV bit depth: {bits}"));
            }
            let scale = 1.0_f64 / (1_u64 << (bits - 1)) as f64;
            reader
                .samples::<i32>()
                .map(|res| {
                    res.map(|s| (s as f64 * scale) as f32)
                        .map_err(|err| format!("WAV read error: {err}"))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };

    let frames = interleaved.len() / channels;
    let mut mono = Vec::with_capacity(frames);
    let inv_ch = 1.0 / channels as f32;
    for chunk in interleaved.chunks_exact(channels) {
        let sum: f32 = chunk.iter().copied().sum();
        mono.push(sum * inv_ch);
    }

    Ok((mono, spec))
}

/// Self-contained linear resampler for offline WAV conversion to 48 kHz.
fn resample_linear(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || src_rate == 0 || dst_rate == 0 || src_rate == dst_rate {
        return input.to_vec();
    }
    let ratio = dst_rate as f64 / src_rate as f64;
    let out_len = ((input.len() as f64) * ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    let last_idx = input.len() - 1;

    for i in 0..out_len {
        let src_pos = (i as f64) / ratio;
        let idx0 = src_pos.floor() as usize;
        if idx0 >= last_idx {
            out.push(input[last_idx]);
        } else {
            let frac = (src_pos - idx0 as f64) as f32;
            let s0 = input[idx0];
            let s1 = input[idx0 + 1];
            out.push(s0 + (s1 - s0) * frac);
        }
    }

    out
}

fn measure_rms_peak(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut sum_sq = 0.0_f64;
    let mut peak = 0.0_f32;
    for &s in samples {
        let clean = if s.is_finite() { s } else { 0.0 };
        sum_sq += (clean as f64) * (clean as f64);
        let abs = clean.abs();
        if abs > peak {
            peak = abs;
        }
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    (rms, peak)
}

fn run() -> Result<(), String> {
    let Some(cli) = parse_args()? else {
        return Ok(());
    };

    let (raw_mono, in_spec) = read_wav_mono_f32(&cli.input)?;
    let input_48k = resample_linear(&raw_mono, in_spec.sample_rate, INTERNAL_SAMPLE_RATE);

    let (denoiser, backend_label): (Box<dyn Denoiser>, &str) = if cli.passthrough {
        (Box::new(PassThroughDenoiser::new()), "passthrough")
    } else {
        let df = DeepFilterDenoiser::from_default_model(cli.params.mode)
            .map_err(|err| format!("{err} (pass --passthrough to run without neural denoising)"))?;
        let label = match cli.params.mode {
            DenoiseMode::LowLatency => "deepfilter-ll",
            DenoiseMode::Quality => "deepfilter-quality",
        };
        (Box::new(df), label)
    };

    let mut pipeline = DspPipeline::new(INTERNAL_SAMPLE_RATE as f32, denoiser);
    let mut output_48k = Vec::with_capacity(input_48k.len() + FRAME_SIZE);
    let mut in_frame = [0.0_f32; FRAME_SIZE];
    let mut out_frame = [0.0_f32; FRAME_SIZE];

    for chunk in input_48k.chunks(FRAME_SIZE) {
        in_frame.fill(0.0);
        in_frame[..chunk.len()].copy_from_slice(chunk);
        let _ = pipeline.process_frame(&in_frame, &mut out_frame, &cli.params);
        output_48k.extend_from_slice(&out_frame[..chunk.len()]);
    }

    let out_spec = WavSpec {
        channels: 1,
        sample_rate: INTERNAL_SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut writer = WavWriter::create(&cli.output, out_spec)
        .map_err(|err| format!("failed to create {}: {err}", cli.output.display()))?;
    for &sample in &output_48k {
        writer
            .write_sample(sample)
            .map_err(|err| format!("WAV write error: {err}"))?;
    }
    writer
        .finalize()
        .map_err(|err| format!("failed to finalize {}: {err}", cli.output.display()))?;

    let (in_rms, in_peak) = measure_rms_peak(&input_48k);
    let (out_rms, out_peak) = measure_rms_peak(&output_48k);
    let duration_s = output_48k.len() as f64 / INTERNAL_SAMPLE_RATE as f64;
    let hum_hz = match cli.params.hum_freq {
        HumFrequency::Hz50 => 50,
        HumFrequency::Hz60 => 60,
    };

    println!(
        "Processed {} -> {} ({:.3}s, {} samples @ {} Hz mono)",
        cli.input.display(),
        cli.output.display(),
        duration_s,
        output_48k.len(),
        INTERNAL_SAMPLE_RATE
    );
    println!(
        "Source: {} Hz, {} ch, {:?} {}-bit",
        in_spec.sample_rate, in_spec.channels, in_spec.sample_format, in_spec.bits_per_sample
    );
    println!(
        "Settings: backend={}, cleanup={:.0}%, hum_cut={} ({} Hz), voice_boost={:.0}%, bypass={}",
        backend_label,
        cli.params.cleanup_pct,
        cli.params.hum_cut,
        hum_hz,
        cli.params.voice_boost_pct,
        cli.params.bypass
    );
    println!(
        "Input : RMS {:6.2} dBFS | Peak {:6.2} dBFS",
        SharedMeters::linear_to_db(in_rms),
        SharedMeters::linear_to_db(in_peak)
    );
    println!(
        "Output: RMS {:6.2} dBFS | Peak {:6.2} dBFS",
        SharedMeters::linear_to_db(out_rms),
        SharedMeters::linear_to_db(out_peak)
    );

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
