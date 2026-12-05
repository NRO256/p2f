use std::sync::OnceLock;

use super::super::ffi::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use super::super::state::with_state;

const SAMPLE_RATE: u32 = 22_050;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const TONE_FREQ_HZ: f64 = 660.0;
const DURATION_MS: u32 = 55;
const ATTACK_MS: u32 = 6;
const RELEASE_MS: u32 = 6;
const DECAY_TAU_SECS: f64 = 0.018;
const MAX_AMPLITUDE_RATIO: f64 = 0.08;

fn envelope_gain(index: usize, total: usize, attack_samples: usize, release_samples: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let attack = attack_samples.min(total / 2);
    let release = release_samples.min(total / 2);

    let attack_gain = if attack > 0 && index < attack {
        0.5 * (1.0 - (std::f64::consts::PI * index as f64 / attack as f64).cos())
    } else {
        1.0
    };

    let decay_time = if index >= attack {
        (index - attack) as f64 / f64::from(SAMPLE_RATE)
    } else {
        0.0
    };
    let decay_gain = (-decay_time / DECAY_TAU_SECS).exp();

    let release_gain = if release > 0 && index >= total - release {
        let rem = total - 1 - index;
        0.5 * (1.0 - (std::f64::consts::PI * rem as f64 / release as f64).cos())
    } else {
        1.0
    };

    attack_gain * decay_gain * release_gain
}

fn encode_pcm16_wav(samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);
    let riff_size = 36_u32.saturating_add(data_bytes);

    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes());
    buf.extend_from_slice(&CHANNELS.to_le_bytes());
    buf.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    buf
}

fn synthesize_soft_completion_wav() -> Vec<u8> {
    let total_samples = ((SAMPLE_RATE as u64 * u64::from(DURATION_MS)) / 1000) as usize;
    let attack_samples = ((SAMPLE_RATE as u64 * u64::from(ATTACK_MS)) / 1000) as usize;
    let release_samples = ((SAMPLE_RATE as u64 * u64::from(RELEASE_MS)) / 1000) as usize;
    let max_amp = f64::from(i16::MAX) * MAX_AMPLITUDE_RATIO;
    let mut samples = Vec::with_capacity(total_samples);

    for i in 0..total_samples {
        let t = i as f64 / f64::from(SAMPLE_RATE);
        let env = envelope_gain(i, total_samples, attack_samples, release_samples);
        let val = (2.0 * std::f64::consts::PI * TONE_FREQ_HZ * t).sin() * max_amp * env;
        samples.push(val.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16);
    }

    encode_pcm16_wav(&samples)
}

fn soft_completion_wav() -> &'static [u8] {
    static SOFT_COMPLETION_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    SOFT_COMPLETION_WAV.get_or_init(synthesize_soft_completion_wav)
}

pub(crate) fn play_soft_tone_now() {
    let wav = soft_completion_wav();
    unsafe {
        PlaySoundW(
            wav.as_ptr().cast::<u16>(),
            0,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

pub(crate) fn play_completion_sound() {
    let enabled = with_state(|state| state.completion_sound).unwrap_or(false);
    if enabled {
        play_soft_tone_now();
    }
}

pub(crate) fn stop_completion_sound() {
    unsafe {
        PlaySoundW(std::ptr::null(), 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::synthesize_soft_completion_wav;

    #[test]
    fn test_soft_completion_wav_header_and_amplitude() {
        let wav = synthesize_soft_completion_wav();
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");

        let riff_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
        let data_size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(riff_size + 8, wav.len());
        assert_eq!(data_size + 44, wav.len());
        assert_eq!(data_size % 2, 0);

        let (chunks, rem) = wav[44..].as_chunks::<2>();
        assert!(rem.is_empty());
        let samples: Vec<i16> = chunks.iter().map(|&c| i16::from_le_bytes(c)).collect();
        let max_abs = samples.iter().map(|&s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(max_abs > 0);
        assert!(max_abs <= (i16::MAX as u16) / 10);

        assert!(samples.first().copied().unwrap_or(i16::MAX).unsigned_abs() <= 8);
        assert!(samples.last().copied().unwrap_or(i16::MAX).unsigned_abs() <= 8);
    }
}
