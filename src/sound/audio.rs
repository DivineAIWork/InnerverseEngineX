//! One voice: read from a file, and brought to a loudness.

const PEAK_CEILING_DB: f64 = -1.5;

/// Mono samples in -1..1 at `rate` Hz.
#[derive(Clone, Debug)]
pub struct Pcm {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn seconds(&self) -> f64 {
        if self.rate == 0 { 0.0 } else { self.samples.len() as f64 / self.rate as f64 }
    }
}

/// A voice in one channel. A 16-bit WAV is read exactly as it is; anything else goes through the decoder of mix.rs.
pub fn decode(bytes: Vec<u8>) -> Result<Pcm, String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        if let Ok(p) = decode_wav(&bytes) {
            return Ok(p);
        }
    }
    super::mix::decode_mono(bytes, 7200.0)
}

fn s16_to_f32(data: &[u8], channels: usize) -> Vec<f32> {
    let channels = channels.max(1);
    let frames = data.len() / 2 / channels;
    (0..frames)
        .map(|f| {
            let sum: f32 = (0..channels)
                .map(|c| {
                    let i = (f * channels + c) * 2;
                    i16::from_le_bytes([data[i], data[i + 1]]) as f32 / 32768.0
                })
                .sum();
            sum / channels as f32
        })
        .collect()
}

fn decode_wav(bytes: &[u8]) -> Result<Pcm, String> {
    let mut pos = 12;
    let (mut rate, mut channels, mut bits) = (0u32, 1usize, 16u16);
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        let body = pos + 8;
        let end = (body + size).min(bytes.len());
        if id == b"fmt " && end >= body + 16 {
            channels = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]) as usize;
            rate = u32::from_le_bytes([bytes[body + 4], bytes[body + 5], bytes[body + 6], bytes[body + 7]]);
            bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
        } else if id == b"data" {
            if bits != 16 || rate == 0 {
                return Err("only 16-bit PCM WAV is supported".into());
            }
            return Ok(Pcm { rate, samples: s16_to_f32(&bytes[body..end], channels) });
        }
        pos = body + size + (size & 1);
    }
    Err("the WAV has no data".into())
}

fn db_to_amp(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Integrated loudness in LUFS, or None for silence / too short.
pub fn loudness(pcm: &Pcm) -> Option<f64> {
    let mut meter = ebur128::EbuR128::new(1, pcm.rate, ebur128::Mode::I).ok()?;
    meter.add_frames_f32(&pcm.samples).ok()?;
    meter.loudness_global().ok().filter(|l| l.is_finite() && *l > -70.0)
}

/// Gain to `target` LUFS, then a soft limiter so no sample passes the -1.5 dBFS ceiling.
pub fn normalize(pcm: &Pcm, target: f64) -> Pcm {
    let Some(measured) = loudness(pcm) else { return pcm.clone() };
    let gain = db_to_amp(target - measured) as f32;
    let ceiling = db_to_amp(PEAK_CEILING_DB) as f32;
    let knee = ceiling * 0.8;
    let samples = pcm
        .samples
        .iter()
        .map(|s| {
            let v = s * gain;
            let a = v.abs();
            if a <= knee {
                v
            } else {
                // Smoothly approach the ceiling above the knee.
                let over = (a - knee) / (ceiling - knee);
                v.signum() * (knee + (ceiling - knee) * over.tanh())
            }
        })
        .collect();
    Pcm { rate: pcm.rate, samples }
}
