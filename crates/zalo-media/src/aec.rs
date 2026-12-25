//! Pure-Rust Acoustic Echo Canceller (AEC) for macOS CoreAudio & Windows WASAPI speakerphone calls.
//!
//! Combines:
//! 1. 320 ms far-end reference ring buffer (`FarEndRef`) covering cpal 40 ms playback cushion +
//!    OS audio latency + room acoustic tail.
//! 2. Delay-aligned NLMS adaptive filter (128 taps @ 16 kHz) to subtract linear speaker echo.
//! 3. Double-Talk Detector (DTD) + smooth per-sample Residual Echo Suppressor (RES, -32 dB)
//!    so the remote peer never hears their own voice echoed back on laptop speakers, while
//!    preserving natural near-end speech and double-talk.

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::audio::FRAME_SAMPLES;

/// Number of 20 ms frames retained in `FarEndRef` (16 frames = 320 ms @ 16 kHz).
const FAR_REF_FRAMES: usize = 16;

/// Shared far-end playback reference buffer written by the playback thread and read by the capture thread.
pub(crate) struct FarEndRef {
    frames: Mutex<VecDeque<[f32; FRAME_SAMPLES]>>,
}

impl FarEndRef {
    pub(crate) fn new() -> Self {
        Self {
            frames: Mutex::new(VecDeque::with_capacity(FAR_REF_FRAMES + 1)),
        }
    }

    pub(crate) fn push_frame(&self, pcm: &[i16]) {
        let mut frame = [0.0f32; FRAME_SAMPLES];
        for (dst, &s) in frame.iter_mut().zip(pcm.iter()) {
            *dst = (s as f32) / 32768.0;
        }
        let mut q = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= FAR_REF_FRAMES {
            q.pop_front();
        }
        q.push_back(frame);
    }

    fn snapshot(&self) -> Vec<f32> {
        let q = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(q.len() * FRAME_SAMPLES);
        for f in q.iter() {
            out.extend_from_slice(f);
        }
        out
    }
}

/// Delay-aligned NLMS + Residual Echo Suppressor with per-sample gain ramping (zero clicks).
pub(crate) struct AcousticEchoCanceller {
    hpf_prev_in: f32,
    hpf_prev_out: f32,
    nlms_weights: [f32; 128],
    echo_gain: f32,
    /// Holdover ticks (20 ms each) after far-end stops speaking to cover room reverb tail.
    reverb_hold: u8,
}

impl AcousticEchoCanceller {
    pub(crate) fn new() -> Self {
        Self {
            hpf_prev_in: 0.0,
            hpf_prev_out: 0.0,
            nlms_weights: [0.0; 128],
            echo_gain: 1.0,
            reverb_hold: 0,
        }
    }

    pub(crate) fn process(&mut self, pcm: &mut [i16], far_ref: &FarEndRef) {
        if pcm.is_empty() {
            return;
        }
        let n = pcm.len().min(FRAME_SAMPLES);
        let mut x = [0.0f32; FRAME_SAMPLES];

        // 1. Gentle 80 Hz HPF to remove DC offset and speaker cabinet rumble.
        const HPF_ALPHA: f32 = 0.968;
        for i in 0..n {
            let s = (pcm[i] as f32) / 32768.0;
            let y = HPF_ALPHA * (self.hpf_prev_out + s - self.hpf_prev_in);
            self.hpf_prev_in = s;
            self.hpf_prev_out = y;
            x[i] = y;
        }

        let mic_rms = Self::rms(&x[..n]);
        let far = far_ref.snapshot();

        let mut target_gain = 1.0f32;
        let taps = self.nlms_weights.len();
        if far.len() >= n + taps {
            // Compute peak far-end RMS over the last 240 ms (12 frames) to cover cpal 40 ms cushion +
            // OS audio buffer + room echo tail.
            let tail_start = far.len().saturating_sub(FRAME_SAMPLES * 12);
            let mut far_tail_rms = 0.0f32;
            for chunk in far[tail_start..].chunks(FRAME_SAMPLES) {
                far_tail_rms = far_tail_rms.max(Self::rms(chunk));
            }

            if far_tail_rms > 0.0045 {
                self.reverb_hold = 6; // 120 ms holdover after remote speech ends
            } else if self.reverb_hold > 0 {
                self.reverb_hold -= 1;
            }

            if far_tail_rms > 0.0045 || self.reverb_hold > 0 {
                // 2. Coarse delay search across the entire reference window (40..280 ms) via
                //    decimated normalized cross-correlation.
                let search_end = far.len() - n;
                let mut best_offset = search_end;
                let mut best_corr = 0.0f32;
                let mic_energy = x[..n].iter().map(|v| v * v).sum::<f32>().max(1e-8);

                let mut off = taps;
                while off <= search_end {
                    let mut dot = 0.0f32;
                    let mut fe = 0.0f32;
                    for i in (0..n).step_by(2) {
                        let fv = far[off + i];
                        dot += x[i] * fv;
                        fe += fv * fv;
                    }
                    let corr = dot.abs() / ((mic_energy * 0.5) * fe + 1e-8).sqrt();
                    if corr > best_corr {
                        best_corr = corr;
                        best_offset = off;
                    }
                    off += 16;
                }

                // Double-Talk Detector: near-end voice is clearly louder than far-end echo AND uncorrelated.
                let double_talk = mic_rms > far_tail_rms * 1.45 && best_corr < 0.35;

                // 3. Delay-aligned NLMS adaptive echo subtraction.
                if best_corr > 0.16 {
                    let mu = if double_talk { 0.02 } else { 0.25 };
                    for i in 0..n {
                        let ref_end = best_offset + i;
                        if ref_end >= taps {
                            let mut pred = 0.0f32;
                            let mut norm = 1e-4f32;
                            let ref_slice = &far[ref_end - taps..ref_end];
                            for (w, &r) in self.nlms_weights.iter().zip(ref_slice.iter()) {
                                pred += w * r;
                                norm += r * r;
                            }
                            let err = x[i] - pred;
                            let step = mu * err / norm;
                            for (w, &r) in self.nlms_weights.iter_mut().zip(ref_slice.iter()) {
                                *w = (*w + step * r).clamp(-1.5, 1.5);
                            }
                            x[i] = err;
                        }
                    }
                }

                // 4. Residual Echo Suppressor (RES) for nonlinear laptop speakerphone echo.
                let post_rms = Self::rms(&x[..n]);
                if !double_talk {
                    if best_corr > 0.20 || (far_tail_rms > 0.0045 && post_rms < far_tail_rms * 1.25)
                    {
                        target_gain = 0.025; // -32 dB residual echo suppression
                    } else if self.reverb_hold > 0 && post_rms < 0.02 {
                        target_gain = 0.08;
                    }
                } else if best_corr > 0.22 {
                    // During double-talk with residual correlation, apply gentle attenuation only.
                    target_gain = 0.70;
                }
            }
        }

        // Smooth per-sample gain ramping (fast attack to clamp echo immediately, gentle release to avoid pumping).
        let prev_gain = self.echo_gain;
        let alpha = if target_gain < self.echo_gain {
            0.75
        } else {
            0.16
        };
        self.echo_gain += alpha * (target_gain - self.echo_gain);

        let inv_n = 1.0 / (n.max(1) as f32);
        for i in 0..n {
            let t = (i as f32) * inv_n;
            let g = prev_gain + (self.echo_gain - prev_gain) * t;
            let out = (x[i] * g).clamp(-1.0, 1.0);
            pcm[i] = (out * 32767.0).round() as i16;
        }
    }

    #[inline]
    fn rms(slice: &[f32]) -> f32 {
        if slice.is_empty() {
            return 0.0;
        }
        let sum_sq: f32 = slice.iter().map(|&v| v * v).sum();
        (sum_sq / slice.len() as f32).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::frame_rms;

    #[test]
    fn aec_suppresses_speakerphone_echo_and_preserves_near_end_voice() {
        let far_ref = FarEndRef::new();
        let mut aec = AcousticEchoCanceller::new();

        // Feed 15 frames (300 ms) of simulated far-end speech into the speaker reference.
        let mut history: Vec<[i16; FRAME_SAMPLES]> = Vec::new();
        for f in 0..15 {
            let mut frame = [0i16; FRAME_SAMPLES];
            for (i, s) in frame.iter_mut().enumerate() {
                let t = (f * FRAME_SAMPLES + i) as f32 / 16_000.0;
                let sig = 0.35 * (2.0 * std::f32::consts::PI * 340.0 * t).sin()
                    + 0.20 * (2.0 * std::f32::consts::PI * 710.0 * t).sin();
                *s = (sig * 32767.0) as i16;
            }
            far_ref.push_frame(&frame);
            history.push(frame);
        }

        // Simulate speakerphone echo arriving 100 ms (5 frames) later at 50% amplitude.
        let mut echoed = history[10].to_vec();
        for s in &mut echoed {
            *s = (*s as f32 * 0.5) as i16;
        }
        let before_rms = frame_rms(&echoed);
        for _ in 0..6 {
            let mut probe = echoed.clone();
            aec.process(&mut probe, &far_ref);
            echoed = probe;
        }
        let after_rms = frame_rms(&echoed);
        assert!(
            after_rms < before_rms / 8,
            "expected >18 dB speakerphone echo suppression, before={before_rms}, after={after_rms}"
        );

        // Now stop far-end speech and verify near-end local voice passes through cleanly.
        for _ in 0..25 {
            far_ref.push_frame(&[0i16; FRAME_SAMPLES]);
        }
        let mut local_voice = [0i16; FRAME_SAMPLES];
        for (i, s) in local_voice.iter_mut().enumerate() {
            let t = i as f32 / 16_000.0;
            *s = (0.35 * (2.0 * std::f32::consts::PI * 420.0 * t).sin() * 32767.0) as i16;
        }
        let voice_in_rms = frame_rms(&local_voice);
        let mut voice_out = local_voice.to_vec();
        for _ in 0..25 {
            let mut probe = local_voice.to_vec();
            aec.process(&mut probe, &far_ref);
            voice_out = probe;
        }
        let voice_out_rms = frame_rms(&voice_out);
        assert!(
            voice_out_rms > (voice_in_rms * 7) / 10,
            "near-end voice should pass through cleanly: in={voice_in_rms}, out={voice_out_rms}"
        );
    }
}
