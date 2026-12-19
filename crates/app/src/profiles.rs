//! Per-microphone profile persistence using atomic JSON writes.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use audio_engine::{branding, DenoiseMode, DspParams, HumFrequency};
use serde::{Deserialize, Serialize};

const PROFILES_FILENAME: &str = "profiles.json";
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Saved DSP settings for a single microphone.
///
/// Intentionally excludes `monitor` (headphone monitoring is never persisted
/// across launches) and `bypass`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MicProfile {
    #[serde(default)]
    pub display_name: String,
    #[serde(default = "default_cleanup_pct")]
    pub cleanup_pct: f32,
    #[serde(default = "default_hum_cut")]
    pub hum_cut: bool,
    #[serde(default, with = "hum_freq_serde")]
    pub hum_freq: HumFrequency,
    #[serde(default = "default_voice_boost_pct")]
    pub voice_boost_pct: f32,
    #[serde(default, with = "denoise_mode_serde")]
    pub mode: DenoiseMode,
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

fn sanitize_pct(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

mod hum_freq_serde {
    use audio_engine::HumFrequency;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    enum Repr {
        Hz60,
        Hz50,
    }

    pub fn serialize<S: Serializer>(value: &HumFrequency, ser: S) -> Result<S::Ok, S::Error> {
        let repr = match value {
            HumFrequency::Hz60 => Repr::Hz60,
            HumFrequency::Hz50 => Repr::Hz50,
        };
        repr.serialize(ser)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<HumFrequency, D::Error> {
        match Repr::deserialize(de)? {
            Repr::Hz60 => Ok(HumFrequency::Hz60),
            Repr::Hz50 => Ok(HumFrequency::Hz50),
        }
    }
}

mod denoise_mode_serde {
    use audio_engine::DenoiseMode;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    enum Repr {
        LowLatency,
        Quality,
    }

    pub fn serialize<S: Serializer>(value: &DenoiseMode, ser: S) -> Result<S::Ok, S::Error> {
        let repr = match value {
            DenoiseMode::LowLatency => Repr::LowLatency,
            DenoiseMode::Quality => Repr::Quality,
        };
        repr.serialize(ser)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<DenoiseMode, D::Error> {
        match Repr::deserialize(de)? {
            Repr::LowLatency => Ok(DenoiseMode::LowLatency),
            Repr::Quality => Ok(DenoiseMode::Quality),
        }
    }
}

impl MicProfile {
    /// Creates a profile initialized with default DSP settings for `display_name`.
    pub fn default_for_name(display_name: impl Into<String>) -> Self {
        Self::from_dsp_params(display_name.into(), &DspParams::default())
    }

    /// Converts this profile into a runtime [`DspParams`] snapshot with the given `bypass` flag.
    pub fn to_dsp_params(&self, bypass: bool) -> DspParams {
        DspParams {
            bypass,
            cleanup_pct: sanitize_pct(self.cleanup_pct),
            hum_cut: self.hum_cut,
            hum_freq: self.hum_freq,
            voice_boost_pct: sanitize_pct(self.voice_boost_pct),
            mode: self.mode,
            low_power: false,
        }
    }

    /// Builds a persistable profile from a runtime [`DspParams`] snapshot.
    ///
    /// Percentage fields are sanitized and clamped to `[0.0, 100.0]`, and `bypass`
    /// is intentionally omitted.
    pub fn from_dsp_params(display_name: String, p: &DspParams) -> Self {
        Self {
            display_name,
            cleanup_pct: sanitize_pct(p.cleanup_pct),
            hum_cut: p.hum_cut,
            hum_freq: p.hum_freq,
            voice_boost_pct: sanitize_pct(p.voice_boost_pct),
            mode: p.mode,
        }
    }
}

/// Collection of per-microphone profiles keyed by device UID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileStore {
    #[serde(default)]
    profiles: BTreeMap<String, MicProfile>,
}

impl ProfileStore {
    /// Returns the platform-standard path for `profiles.json`.
    ///
    /// On macOS this resolves to `~/Library/Application Support/NoiceCanceller/profiles.json`.
    pub fn default_path() -> PathBuf {
        let base = directories::BaseDirs::new()
            .map(|dirs| dirs.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        base.join(branding::CONFIG_DIR_NAME).join(PROFILES_FILENAME)
    }

    /// Loads profiles from `path`, returning an empty store on missing, empty,
    /// truncated, or corrupt JSON. Never panics.
    pub fn load(path: &Path) -> Self {
        let Ok(contents) = fs::read_to_string(path) else {
            return Self::default();
        };
        if contents.trim().is_empty() {
            return Self::default();
        }
        serde_json::from_str::<Self>(&contents).unwrap_or_default()
    }

    /// Atomically writes profiles to `path` via a sibling temp file and rename,
    /// creating parent directories as needed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_atomic(path, &bytes)
    }

    /// Returns a saved profile by exact `device_id`, if present.
    pub fn get(&self, device_id: &str) -> Option<&MicProfile> {
        self.profiles.get(device_id)
    }

    /// Returns `true` if a profile is stored under exact `device_id`.
    pub fn contains_key(&self, device_id: &str) -> bool {
        self.profiles.contains_key(device_id)
    }

    /// Returns the profile for `device_id`, migrating an entry with a matching
    /// non-empty `display_name` if the device UID changed, or inserting defaults.
    pub fn get_or_default(&mut self, device_id: &str, display_name: &str) -> &MicProfile {
        let (profile, _) = self.get_or_default_with_migrated(device_id, display_name);
        profile
    }

    /// Same as [`Self::get_or_default`], also reporting whether an existing entry
    /// was migrated from a previous UID by display name.
    pub(crate) fn get_or_default_with_migrated(
        &mut self,
        device_id: &str,
        display_name: &str,
    ) -> (&MicProfile, bool) {
        let old_key = if !self.profiles.contains_key(device_id) && !display_name.is_empty() {
            self.profiles
                .iter()
                .find(|(_, profile)| profile.display_name == display_name)
                .map(|(k, _)| k.clone())
        } else {
            None
        };

        let migrated = old_key.and_then(|k| self.profiles.remove(&k));
        let did_migrate = migrated.is_some();

        let profile = self
            .profiles
            .entry(device_id.to_owned())
            .or_insert_with(|| {
                migrated.unwrap_or_else(|| MicProfile::default_for_name(display_name))
            });
        (profile, did_migrate)
    }

    /// Inserts or replaces the profile for `device_id`, sanitizing percentages.
    pub fn upsert(&mut self, device_id: &str, mut profile: MicProfile) {
        profile.cleanup_pct = sanitize_pct(profile.cleanup_pct);
        profile.voice_boost_pct = sanitize_pct(profile.voice_boost_pct);
        self.profiles.insert(device_id.to_owned(), profile);
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(PROFILES_FILENAME);
    let pid = std::process::id();

    let (tmp_path, mut file) = {
        let mut attempt = 0_u32;
        loop {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => break (candidate, file),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists && attempt < 16 => {
                    attempt += 1;
                }
                Err(err) => return Err(err),
            }
        }
    };

    let write_res = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_store_round_trip_and_auto_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("profiles.json");

        let studio = MicProfile {
            display_name: "Studio Mic".to_owned(),
            cleanup_pct: 60.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz60,
            voice_boost_pct: 15.0,
            mode: DenoiseMode::Quality,
        };
        let macbook = MicProfile {
            display_name: "MacBook Mic".to_owned(),
            cleanup_pct: 75.0,
            hum_cut: false,
            hum_freq: HumFrequency::Hz50,
            voice_boost_pct: 65.0,
            mode: DenoiseMode::LowLatency,
        };

        let mut store = ProfileStore::default();
        store.upsert("uid-studio", studio.clone());
        store.upsert("uid-macbook", macbook.clone());
        store.save(&path).expect("save succeeds");

        // Ensure atomic write left no sibling temp files behind.
        let entries: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read_dir")
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1);

        let mut reloaded = ProfileStore::load(&path);
        assert_eq!(reloaded.get_or_default("uid-studio", "Studio Mic"), &studio);
        assert_eq!(
            reloaded.get_or_default("uid-macbook", "MacBook Mic"),
            &macbook
        );

        let dsp = studio.to_dsp_params(true);
        assert!(dsp.bypass);
        assert_eq!(dsp.cleanup_pct, 60.0);
        assert!(dsp.hum_cut);
        assert_eq!(dsp.hum_freq, HumFrequency::Hz60);
        assert_eq!(dsp.voice_boost_pct, 15.0);
        assert_eq!(dsp.mode, DenoiseMode::Quality);
    }

    #[test]
    fn profile_store_handles_corrupt_empty_and_missing_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing.json");
        assert_eq!(ProfileStore::load(&missing), ProfileStore::default());

        let path = dir.path().join("profiles.json");
        for bad in ["", "   \n", "{not valid", "null", "[]", "42"] {
            fs::write(&path, bad).expect("write bad json");
            let mut loaded = ProfileStore::load(&path);
            assert_eq!(loaded, ProfileStore::default(), "input was {bad:?}");

            let p = MicProfile::default_for_name("Recovered Mic");
            loaded.upsert("uid-1", p.clone());
            loaded.save(&path).expect("save succeeds after bad load");

            let mut after = ProfileStore::load(&path);
            assert_eq!(after.get_or_default("uid-1", "Recovered Mic"), &p);
        }
    }

    #[test]
    fn profile_json_never_contains_monitor_field() {
        let profile = MicProfile::default_for_name("Studio Mic");
        let value = serde_json::to_value(&profile).expect("serialize profile");
        let obj = value.as_object().expect("profile serializes as object");
        assert!(
            !obj.contains_key("monitor"),
            "profile JSON must never contain 'monitor': {value}"
        );
        let raw = serde_json::to_string(&profile).expect("serialize string");
        assert!(!raw.contains("monitor"));

        let mut store = ProfileStore::default();
        store.upsert("uid-studio", profile);
        let store_raw = serde_json::to_string(&store).expect("serialize store");
        assert!(!store_raw.contains("monitor"));
    }

    #[test]
    fn profile_store_name_fallback_when_uid_changes() {
        let mut store = ProfileStore::default();
        let saved = MicProfile {
            display_name: "Studio Mic".to_owned(),
            cleanup_pct: 55.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz50,
            voice_boost_pct: 25.0,
            mode: DenoiseMode::Quality,
        };
        store.upsert("uid-old", saved.clone());

        let resolved = store.get_or_default("uid-new", "Studio Mic").clone();
        assert_eq!(resolved, saved);
        assert!(store.contains_key("uid-new"));
        assert!(!store.contains_key("uid-old"));
    }

    #[test]
    fn default_path_uses_branding_config_dir() {
        let path = ProfileStore::default_path();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some(PROFILES_FILENAME)
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some(branding::CONFIG_DIR_NAME)
        );
    }

    #[test]
    fn profile_sanitizes_percentages() {
        let raw = DspParams {
            bypass: false,
            cleanup_pct: 140.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz60,
            voice_boost_pct: f32::NAN,
            mode: DenoiseMode::LowLatency,
            low_power: false,
        };
        let profile = MicProfile::from_dsp_params("Mic".to_owned(), &raw);
        assert_eq!(profile.cleanup_pct, 100.0);
        assert_eq!(profile.voice_boost_pct, 0.0);

        let negative = MicProfile {
            display_name: "Mic".to_owned(),
            cleanup_pct: -20.0,
            hum_cut: true,
            hum_freq: HumFrequency::Hz60,
            voice_boost_pct: f32::INFINITY,
            mode: DenoiseMode::LowLatency,
        };
        let dsp = negative.to_dsp_params(false);
        assert_eq!(dsp.cleanup_pct, 0.0);
        assert_eq!(dsp.voice_boost_pct, 0.0);
    }
}
