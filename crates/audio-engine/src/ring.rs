//! Lock-free SPSC ring buffer with bounded clock-drift handling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

const DRIFT_SEARCH_WINDOW: usize = 64;
const UNDERRUN_FADE_SAMPLES: usize = 64;

/// Plain snapshot of cumulative clock-drift / xrun counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriftStats {
    pub dropped_samples: u64,
    pub inserted_samples: u64,
    pub underruns: u64,
    pub overruns: u64,
}

/// Lock-free atomic drift statistics shared between audio callbacks and UI/telemetry.
#[derive(Debug, Default)]
pub struct AtomicDriftStats {
    dropped_samples: AtomicU64,
    inserted_samples: AtomicU64,
    underruns: AtomicU64,
    overruns: AtomicU64,
}

impl AtomicDriftStats {
    /// Creates zero-initialized drift counters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads an atomic snapshot of all drift counters.
    pub fn snapshot(&self) -> DriftStats {
        DriftStats {
            dropped_samples: self.dropped_samples.load(Ordering::Relaxed),
            inserted_samples: self.inserted_samples.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            overruns: self.overruns.load(Ordering::Relaxed),
        }
    }
}

/// Factory for creating a lock-free SPSC audio bridge with drift statistics.
pub struct SpscBridge;

impl SpscBridge {
    /// Allocates a ring buffer holding up to `capacity_samples` mono samples.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(capacity_samples: usize) -> (SpscProducer, SpscConsumer, Arc<AtomicDriftStats>) {
        let rb = HeapRb::<f32>::new(capacity_samples.max(1));
        let (prod, cons) = rb.split();
        let stats = Arc::new(AtomicDriftStats::new());
        (
            SpscProducer {
                inner: prod,
                stats: Arc::clone(&stats),
            },
            SpscConsumer {
                inner: cons,
                stats: Arc::clone(&stats),
                last_sample: 0.0,
            },
            stats,
        )
    }
}

/// Real-time-safe producer endpoint of [`SpscBridge`].
pub struct SpscProducer {
    inner: HeapProd<f32>,
    stats: Arc<AtomicDriftStats>,
}

impl SpscProducer {
    /// Pushes as many samples as fit without blocking; records overruns when full.
    pub fn push_lossy(&mut self, samples: &[f32]) -> usize {
        let written = self.inner.push_slice(samples);
        if written < samples.len() {
            let dropped = (samples.len() - written) as u64;
            self.stats
                .dropped_samples
                .fetch_add(dropped, Ordering::Relaxed);
            self.stats.overruns.fetch_add(1, Ordering::Relaxed);
        }
        written
    }

    /// Returns the approximate number of samples currently queued in the buffer.
    pub fn occupied_len(&self) -> usize {
        self.inner.occupied_len()
    }
}

/// Real-time-safe consumer endpoint of [`SpscBridge`].
pub struct SpscConsumer {
    inner: HeapCons<f32>,
    stats: Arc<AtomicDriftStats>,
    last_sample: f32,
}

impl SpscConsumer {
    /// Pops samples into `out` while bounding clock-drift latency.
    ///
    /// When buffer fill exceeds `max_fill`, drops excess samples gently at the
    /// sample closest to the last output sample to bring latency back toward
    /// `target_fill` with minimal splice click. On underrun, fills the
    /// remainder of `out` by fading smoothly from the last output sample to
    /// `0.0`.
    ///
    /// Returns the number of real samples popped from the ring buffer.
    pub fn pop_with_drift(
        &mut self,
        out: &mut [f32],
        target_fill: usize,
        max_fill: usize,
    ) -> usize {
        if out.is_empty() {
            return 0;
        }

        let fill_before = self.inner.occupied_len();
        if fill_before > max_fill {
            let target = if self.last_sample.is_finite() {
                self.last_sample
            } else {
                0.0
            };
            let drop_count =
                self.choose_drop_count(fill_before, out.len(), target_fill, max_fill, target);
            let dropped = self.inner.skip(drop_count);
            if dropped > 0 {
                self.stats
                    .dropped_samples
                    .fetch_add(dropped as u64, Ordering::Relaxed);
            }
        }

        let read = self.inner.pop_slice(out);
        if read < out.len() {
            let rem = out.len() - read;
            self.stats.underruns.fetch_add(1, Ordering::Relaxed);
            self.stats
                .inserted_samples
                .fetch_add(rem as u64, Ordering::Relaxed);

            let raw_start = if read > 0 {
                out[read - 1]
            } else {
                self.last_sample
            };
            let start = if raw_start.is_finite() {
                raw_start
            } else {
                0.0
            };

            let fade_len = rem.min(UNDERRUN_FADE_SAMPLES);
            let denom = fade_len as f32;
            for (i, slot) in out[read..read + fade_len].iter_mut().enumerate() {
                let gain = 1.0 - (i + 1) as f32 / denom;
                *slot = start * gain;
            }
            out[read + fade_len..].fill(0.0);
            self.last_sample = 0.0;
        } else {
            self.last_sample = out[read - 1];
        }

        read
    }

    /// Returns the approximate number of samples currently queued in the buffer.
    pub fn occupied_len(&self) -> usize {
        self.inner.occupied_len()
    }

    /// Selects a drop count around the goal fill that lands at the sample
    /// closest to `target` within a small search window, keeping the splice
    /// click minimal relative to the previous output sample.
    fn choose_drop_count(
        &self,
        fill_before: usize,
        out_len: usize,
        target_fill: usize,
        max_fill: usize,
        target: f32,
    ) -> usize {
        let min_drop = fill_before.saturating_sub(max_fill);
        let keep_goal = target_fill.min(max_fill).max(out_len.min(max_fill));
        let goal_drop = fill_before.saturating_sub(keep_goal).max(min_drop);

        let (left, right) = self.inner.as_slices();
        let available = left.len() + right.len();
        if available == 0 {
            return 0;
        }

        let max_valid_idx = available - 1;
        let search_start = goal_drop.saturating_sub(DRIFT_SEARCH_WINDOW).max(min_drop);
        let search_end = (goal_drop + DRIFT_SEARCH_WINDOW)
            .min(available.saturating_sub(out_len).max(min_drop))
            .min(max_valid_idx);

        if search_start > search_end {
            return goal_drop.min(available);
        }

        let sample_at = |idx: usize| -> f32 {
            if idx < left.len() {
                left[idx]
            } else {
                right[idx - left.len()]
            }
        };

        let mut best_idx = search_start;
        let mut best_delta = f32::INFINITY;
        let mut best_dist = usize::MAX;

        for idx in search_start..=search_end {
            let s = sample_at(idx);
            let delta = if s.is_finite() {
                (s - target).abs()
            } else {
                f32::INFINITY
            };
            let dist = idx.abs_diff(goal_drop);
            if delta < best_delta || (delta == best_delta && dist < best_dist) {
                best_delta = delta;
                best_dist = dist;
                best_idx = idx;
            }
        }

        best_idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FRAME_SIZE;
    use std::f32::consts::PI;

    #[test]
    fn ring_handles_simulated_clock_drift_without_unbounded_latency() {
        let capacity = 16 * FRAME_SIZE;
        let target_fill = 3 * FRAME_SIZE;
        let max_fill = 6 * FRAME_SIZE;

        let (mut prod, mut cons, stats) = SpscBridge::new(capacity);

        // Pre-fill to target_fill.
        let prefill = vec![0.0f32; target_fill];
        assert_eq!(prod.push_lossy(&prefill), target_fill);

        let mut push_buf = vec![0.0f32; FRAME_SIZE + 1];
        let mut pop_buf = vec![0.0f32; FRAME_SIZE];

        let mut phase = 0.0f32;
        let step = 2.0 * PI * 440.0 / 48_000.0;
        for _ in 0..2_000 {
            for s in &mut push_buf {
                *s = phase.sin() * 0.5;
                phase = (phase + step).rem_euclid(2.0 * PI);
            }
            let pushed = prod.push_lossy(&push_buf);
            assert_eq!(pushed, push_buf.len());

            let popped = cons.pop_with_drift(&mut pop_buf, target_fill, max_fill);
            assert_eq!(popped, FRAME_SIZE);
            assert!(pop_buf.iter().all(|s| s.is_finite()));

            assert!(
                cons.occupied_len() <= max_fill,
                "ring fill {} exceeded max_fill {}",
                cons.occupied_len(),
                max_fill
            );
        }

        let snap = stats.snapshot();
        assert!(
            snap.dropped_samples > 0,
            "expected dropped_samples > 0 under +2083 ppm fast clock, got {snap:?}"
        );
        assert_eq!(snap.underruns, 0);
        assert_eq!(snap.overruns, 0);
    }

    #[test]
    fn ring_handles_slow_clock_underrun_cleanly() {
        let capacity = 16 * FRAME_SIZE;
        let target_fill = 3 * FRAME_SIZE;
        let max_fill = 6 * FRAME_SIZE;

        let (mut prod, mut cons, stats) = SpscBridge::new(capacity);

        // Start with only half a frame so underruns occur immediately.
        let initial: Vec<f32> = (0..FRAME_SIZE / 2)
            .map(|i| (i as f32 * 0.05).sin())
            .collect();
        prod.push_lossy(&initial);

        let mut push_buf = vec![0.25f32; FRAME_SIZE - 1];
        let mut pop_buf = vec![0.0f32; FRAME_SIZE];

        let mut expected_underruns = 0u64;
        for iter in 0..500 {
            if iter > 0 {
                prod.push_lossy(&push_buf);
            }
            let available_before = cons.occupied_len();
            if available_before < FRAME_SIZE {
                expected_underruns += 1;
            }
            let popped = cons.pop_with_drift(&mut pop_buf, target_fill, max_fill);
            assert_eq!(popped, available_before.min(FRAME_SIZE));
            assert!(pop_buf.iter().all(|s| s.is_finite()));
            if available_before < FRAME_SIZE {
                // Fades down to silence at the end of the underrun buffer.
                assert_eq!(pop_buf[FRAME_SIZE - 1], 0.0);
            }
            for s in &mut push_buf {
                *s = -*s;
            }
        }

        let snap = stats.snapshot();
        assert_eq!(snap.underruns, expected_underruns);
        assert!(snap.inserted_samples > 0);
        assert!(snap.underruns > 0);
    }

    #[test]
    fn ring_records_overruns_when_full() {
        let (mut prod, mut cons, stats) = SpscBridge::new(8);
        let input = [1.0f32; 12];
        let pushed = prod.push_lossy(&input);
        assert_eq!(pushed, 8);
        let snap = stats.snapshot();
        assert_eq!(snap.overruns, 1);
        assert_eq!(snap.dropped_samples, 4);

        let mut out = [0.0f32; 8];
        assert_eq!(cons.pop_with_drift(&mut out, 4, 6), 6);
    }

    #[test]
    fn drift_drop_prefers_continuity_with_last_sample() {
        let (mut prod, mut cons, stats) = SpscBridge::new(64);
        let target_fill = 16;
        let max_fill = 20;
        let mut out = [0.0f32; 8];

        // Prime last_sample to 0.5.
        prod.push_lossy(&[0.5f32; 8]);
        assert_eq!(cons.pop_with_drift(&mut out, target_fill, max_fill), 8);
        assert_eq!(out[7], 0.5);

        // Push 24 samples so fill_before (24) > max_fill (20), with goal_drop = 8.
        // Place a zero crossing at index 7 and a sample matching last_sample (0.52) at index 9.
        let mut burst = vec![-0.8f32; 24];
        burst[7] = 0.0;
        burst[9] = 0.52;
        assert_eq!(prod.push_lossy(&burst), 24);

        assert_eq!(cons.pop_with_drift(&mut out, target_fill, max_fill), 8);
        assert!(
            (out[0] - 0.52).abs() < 1e-6,
            "expected drift splice to keep 0.52 (continuous with 0.5), got {}",
            out[0]
        );
        assert_eq!(stats.snapshot().dropped_samples, 9);
    }
}
