/// IMA/DVI ADPCM step size table (89 entries).
const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// IMA/DVI ADPCM index adjustment table (16 entries for 4-bit nibbles).
const INDEX_TABLE: [i8; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// Stateful IMA/DVI ADPCM decoder following Google ATVV (high nibble first).
#[derive(Debug, Clone, Default)]
pub struct AdpcmDecoder {
    predictor: i32,
    step_index: i32,
}

impl AdpcmDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reset internal decoder state (per-frame in ATVV v0.4, on AUDIO_SYNC in ATVV v1.0).
    pub fn reset(&mut self, predictor: i16, step_index: u8) {
        self.predictor = i32::from(predictor);
        self.step_index = i32::from(step_index).clamp(0, 88);
    }

    /// Decode a single 4-bit ADPCM nibble into a 16-bit PCM sample.
    #[inline]
    pub fn decode_nibble(&mut self, nibble: u8) -> i16 {
        let code = nibble & 0x0F;
        let step = STEP_TABLE[self.step_index as usize];

        let mut diff = step >> 3;
        if (code & 1) != 0 {
            diff += step >> 2;
        }
        if (code & 2) != 0 {
            diff += step >> 1;
        }
        if (code & 4) != 0 {
            diff += step;
        }

        if (code & 8) != 0 {
            self.predictor -= diff;
        } else {
            self.predictor += diff;
        }
        self.predictor = self.predictor.clamp(i32::from(i16::MIN), i32::from(i16::MAX));

        self.step_index = (self.step_index + i32::from(INDEX_TABLE[code as usize])).clamp(0, 88);
        self.predictor as i16
    }

    /// Decode packed ADPCM bytes (high nibble first, then low nibble).
    pub fn decode_bytes(&mut self, bytes: &[u8]) -> Vec<i16> {
        let mut out = Vec::with_capacity(bytes.len() * 2);
        for &b in bytes {
            out.push(self.decode_nibble(b >> 4));
            out.push(self.decode_nibble(b & 0x0F));
        }
        out
    }

    #[cfg(test)]
    pub fn predictor(&self) -> i16 {
        self.predictor as i16
    }

    #[cfg(test)]
    pub fn step_index(&self) -> u8 {
        self.step_index as u8
    }
}

/// Lightweight audio post-processor (declipper, 1-pole low-pass filter, gain, 8k->16k upsampler).
#[derive(Debug, Clone)]
pub struct AudioPostProcessor {
    prev_sample: f32,
    lp_state: f32,
    upsample_prev: i16,
    has_upsample_prev: bool,
}

impl Default for AudioPostProcessor {
    fn default() -> Self {
        Self {
            prev_sample: 0.0,
            lp_state: 0.0,
            upsample_prev: 0,
            has_upsample_prev: false,
        }
    }
}

impl AudioPostProcessor {
    pub fn reset(&mut self) {
        self.prev_sample = 0.0;
        self.lp_state = 0.0;
        self.upsample_prev = 0;
        self.has_upsample_prev = false;
    }

    /// Process samples at `input_rate` (8000 or 16000 Hz) and produce 16 kHz mono s16 PCM.
    pub fn process_to_16k(
        &mut self,
        samples: &[i16],
        input_rate: u32,
        gain: f32,
        enable_filter: bool,
    ) -> Vec<i16> {
        let clamped_gain = gain.clamp(0.2, 8.0);
        let mut processed = Vec::with_capacity(samples.len());

        // Gentle 1-pole low-pass coefficient to tame ADPCM quantization hiss (~5.5 kHz @ 16kHz)
        let alpha = 0.78_f32;

        for &raw in samples {
            let mut x = f32::from(raw);
            if enable_filter {
                // Simple single-sample spike suppression (ADPCM packet glitch guard)
                if (x - self.prev_sample).abs() > 26000.0 {
                    x = self.prev_sample * 0.5 + x * 0.5;
                }
                self.prev_sample = x;
                self.lp_state = self.lp_state + alpha * (x - self.lp_state);
                x = self.lp_state;
            }
            let scaled = (x * clamped_gain).round().clamp(-32768.0, 32767.0) as i16;
            processed.push(scaled);
        }

        if input_rate == 8000 {
            let mut up = Vec::with_capacity(processed.len() * 2);
            for s in processed {
                let prev = if self.has_upsample_prev {
                    self.upsample_prev
                } else {
                    self.has_upsample_prev = true;
                    s
                };
                let mid = ((i32::from(prev) + i32::from(s)) / 2) as i16;
                up.push(mid);
                up.push(s);
                self.upsample_prev = s;
            }
            up
        } else {
            processed
        }
    }
}

/// Computes normalized RMS and peak audio level in `[0.0, 1.0]`.
pub fn compute_levels(samples: &[i16]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut sum_sq: f64 = 0.0;
    let mut peak: i32 = 0;
    for &s in samples {
        let v = i32::from(s);
        let abs = v.abs();
        if abs > peak {
            peak = abs;
        }
        sum_sq += (v as f64) * (v as f64);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() / 32768.0;
    let peak_norm = peak as f32 / 32768.0;
    (rms.clamp(0.0, 1.0) as f32, peak_norm.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adpcm_high_nibble_first_and_reset() {
        let mut dec = AdpcmDecoder::new();
        dec.reset(100, 10);
        assert_eq!(dec.predictor(), 100);
        assert_eq!(dec.step_index(), 10);

        let samples = dec.decode_bytes(&[0x70, 0x8F]);
        assert_eq!(samples.len(), 4);
        // Step at index 10 is 19. Nibble 0x7 adds 19 + 9 + 4 + 2 = 34 -> 134.
        assert_eq!(samples[0], 134);

        // Resetting restores deterministic state
        dec.reset(100, 10);
        let again = dec.decode_bytes(&[0x70, 0x8F]);
        assert_eq!(samples, again);
    }

    #[test]
    fn test_post_processor_upsamples_8k_to_16k() {
        let mut pp = AudioPostProcessor::default();
        let input = vec![0i16, 1000, 2000, 1000];
        let out = pp.process_to_16k(&input, 8000, 1.0, false);
        assert_eq!(out.len(), 8);
        assert_eq!(out[1], 0);
        assert_eq!(out[2], 500);
        assert_eq!(out[3], 1000);
    }

    #[test]
    fn test_compute_levels() {
        let (rms, peak) = compute_levels(&[0, 16384, -16384, 0]);
        assert!((peak - 0.5).abs() < 0.01);
        assert!(rms > 0.3 && rms < 0.4);
    }
}
