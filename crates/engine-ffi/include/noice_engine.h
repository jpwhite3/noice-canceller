#ifndef NOICE_ENGINE_H
#define NOICE_ENGINE_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque handle to a running NoiceCanceller audio engine instance. */
typedef struct NcEngine NcEngine;

/** Zero-allocation lock-free meter snapshot safe to read at 60 Hz from SwiftUI. */
typedef struct NcMeters {
    float input_rms;
    float input_peak;
    float output_rms;
    float output_peak;
    float input_rms_db;
    float output_rms_db;
    float output_peak_db;
    float suppression_db;
    float sample_rate_hz;
} NcMeters;

/** Creates a new engine instance using the default profile store path.
 *  Pass `profile_path_utf8 = NULL` for `~/Library/Application Support/NoiceCanceller/profiles.json`.
 *  Returns NULL on failure. Caller must free with `nc_engine_destroy`. */
NcEngine *nc_engine_create(const char *profile_path_utf8);

/** Stops any active audio session, flushes pending profile saves, and frees `engine`. */
void nc_engine_destroy(NcEngine *engine);

/** Re-enumerates audio devices and reconciles/starts the live session. */
void nc_engine_refresh_devices(NcEngine *engine);

/** Periodic non-blocking maintenance tick (session health check & debounced profile flush). */
void nc_engine_tick(NcEngine *engine);

/** Reads the latest lock-free audio meters without allocating. */
NcMeters nc_engine_meters(const NcEngine *engine);

/** Returns a heap-allocated UTF-8 JSON snapshot of status, devices, params, and warnings.
 *  Caller must free the returned pointer with `nc_string_free`. */
char *nc_engine_snapshot_json(const NcEngine *engine);

/** Frees a UTF-8 string returned by any `nc_engine_*` function. */
void nc_string_free(char *ptr);

/** Toggles DSP bypass immediately without restarting the audio stream. */
void nc_engine_set_bypass(NcEngine *engine, bool bypass);

/** Updates DSP tuning parameters immediately and schedules a debounced profile save.
 *  `hum_freq`: 0 = 60 Hz, 1 = 50 Hz.
 *  `mode`: 0 = Low-Latency, 1 = Quality. */
void nc_engine_set_params(
    NcEngine *engine,
    float cleanup_pct,
    bool hum_cut,
    uint8_t hum_freq,
    float voice_boost_pct,
    uint8_t mode
);

/** Sets the effective Low Power Mode state (`true` = RNNoise Battery Saver).
 *  Driven by native macOS power listeners or user override in Swift. */
void nc_engine_set_low_power(NcEngine *engine, bool low_power);

/** Switches back to following the OS default input device. */
void nc_engine_select_default_input(NcEngine *engine);

/** Pins a specific input device by its serialized device ID. */
bool nc_engine_select_input(NcEngine *engine, const char *device_id_utf8);

/** Selects the virtual microphone output device by its serialized device ID. */
bool nc_engine_select_output(NcEngine *engine, const char *device_id_utf8);

/** Enables, disables, or retargets optional headphone monitoring.
 *  Returns NULL on success, or a heap-allocated UTF-8 error string (free with `nc_string_free`). */
char *nc_engine_set_monitor(NcEngine *engine, bool enabled, const char *device_id_utf8);

/** Flushes pending profile changes to disk immediately. */
void nc_engine_flush_save(NcEngine *engine);

#ifdef __cplusplus
}
#endif

#endif /* NOICE_ENGINE_H */
