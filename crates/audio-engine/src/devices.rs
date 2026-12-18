//! Cross-platform audio device enumeration and virtual microphone lookup.

use std::str::FromStr;

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Device, DeviceId, Host};

use crate::branding::VIRTUAL_MIC_NAME;

/// Metadata describing an available audio input or output device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// Stable host-scoped device identifier (serialized `cpal::DeviceId`).
    pub id: String,
    /// Human-readable device name.
    pub name: String,
    /// Whether this device is the system default for its direction.
    pub is_default: bool,
    /// Default sample rate reported by the device in Hz.
    pub sample_rate: u32,
    /// Default channel count reported by the device.
    pub channels: u16,
}

/// Enumerates all available audio input devices on the default host.
pub fn enumerate_input_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());

    let Ok(devices) = host.input_devices() else {
        return Vec::new();
    };

    devices
        .filter_map(|device| {
            let id = device.id().ok()?.to_string();
            let config = device.default_input_config().ok()?;
            let name = device_name(&device);
            Some(AudioDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
                sample_rate: config.sample_rate(),
                channels: config.channels(),
            })
        })
        .collect()
}

/// Enumerates all available audio output devices on the default host.
pub fn enumerate_output_devices() -> Vec<AudioDeviceInfo> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());

    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };

    devices
        .filter_map(|device| {
            let id = device.id().ok()?.to_string();
            let config = device.default_output_config().ok()?;
            let name = device_name(&device);
            Some(AudioDeviceInfo {
                is_default: default_id.as_deref() == Some(id.as_str()),
                id,
                name,
                sample_rate: config.sample_rate(),
                channels: config.channels(),
            })
        })
        .collect()
}

/// Finds the NoiceCanceller virtual microphone among enumerated output devices.
pub fn find_virtual_mic(outputs: &[AudioDeviceInfo]) -> Option<&AudioDeviceInfo> {
    outputs.iter().find(|d| d.name == VIRTUAL_MIC_NAME)
}

/// Looks up a `cpal::Device` by its serialized [`AudioDeviceInfo::id`].
pub(crate) fn find_device_by_id(host: &Host, id: &str) -> Option<Device> {
    let device_id = DeviceId::from_str(id).ok()?;
    host.device_by_id(&device_id)
}

fn device_name(device: &Device) -> String {
    device
        .description()
        .map(|desc| desc.name().to_owned())
        .unwrap_or_else(|_| device.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> AudioDeviceInfo {
        AudioDeviceInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            is_default: false,
            sample_rate: 48_000,
            channels: 2,
        }
    }

    #[test]
    fn find_virtual_mic_matches_exact_branding_name() {
        let outputs = vec![
            device("coreaudio:speakers", "MacBook Pro Speakers"),
            device("coreaudio:blackhole", "BlackHole 2ch"),
            device("coreaudio:nc-prefix", "NoiceCanceller Mic (Aggregate)"),
            device("coreaudio:nc", VIRTUAL_MIC_NAME),
        ];

        let found = find_virtual_mic(&outputs);
        assert_eq!(found.map(|d| d.id.as_str()), Some("coreaudio:nc"));

        let without_virtual = vec![
            device("coreaudio:speakers", "MacBook Pro Speakers"),
            device("coreaudio:blackhole", "BlackHole 2ch"),
        ];
        assert!(find_virtual_mic(&without_virtual).is_none());
    }

    #[test]
    fn enumerate_devices_does_not_panic() {
        let inputs = enumerate_input_devices();
        let outputs = enumerate_output_devices();

        for dev in inputs.iter().chain(outputs.iter()) {
            assert!(!dev.id.is_empty());
            assert!(dev.sample_rate > 0);
            assert!(dev.channels > 0);
        }
    }
}
