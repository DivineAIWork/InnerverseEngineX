//! Mixes voices, music and short effects into one stereo sound at 48 kHz.
//!
//! - Music is repeated or cut to the length, brought to a loudness, faded, and turned down while somebody speaks.
//! - The result gets one gain to the loudness that was asked for (EBU R128), and a limiter that looks ahead keeps the peaks low.

use super::audio::Pcm;
use std::collections::VecDeque;

pub const RATE: u32 = 48_000;

#[derive(Clone, Debug, Default)]
pub struct Stereo {
    pub rate: u32,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Stereo {
    pub fn seconds(&self) -> f64 {
        if self.rate == 0 { 0.0 } else { self.l.len() as f64 / self.rate as f64 }
    }
}

/// How the music plays. `volume` 1 puts it at `loudness`, and `duck_db` is how much quieter it is under a voice (0: not at all).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Music {
    pub url: String,
    pub volume: f64,
    pub loudness: f64,
    pub duck_db: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Where in the music it starts, in seconds.
    pub offset: f64,
    pub lifts: Vec<Lift>,
}

impl Default for Music {
    fn default() -> Self {
        Music { url: String::new(), volume: 1.0, loudness: -20.0, duck_db: 6.0, fade_in: 0.0, fade_out: 1.0, offset: 0.0, lifts: vec![] }
    }
}

/// A part where the music is louder, with a short ramp on both sides.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lift {
    pub from: f64,
    pub to: f64,
    pub db: f64,
}

/// The loudness of the whole (LUFS), and the highest peak (1 is the most a file can hold).
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub loudness: f64,
    pub peak: f32,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct MixReport {
    /// Integrated loudness of the result.
    pub lufs: Option<f64>,
    /// The final linear gain.
    pub gain_db: f64,
    pub bed_lufs: Option<f64>,
    pub music_gain_db: Option<f64>,
    pub ducked: bool,
    pub peak: f32,
    pub seconds: f64,
}

fn db(x: f64) -> f32 {
    10f64.powf(x / 20.0) as f32
}

/// Linear-interpolated resample (to 48 kHz).
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() || from == 0 {
        return x.to_vec();
    }
    let n = ((x.len() as u64 * to as u64) / from as u64) as usize;
    let step = from as f64 / to as f64;
    (0..n)
        .map(|i| {
            let pos = i as f64 * step;
            let j = pos as usize;
            let f = (pos - j as f64) as f32;
            let a = x[j.min(x.len() - 1)];
            let b = x[(j + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// Integrated loudness of a stereo signal.
pub fn loudness(s: &Stereo) -> Option<f64> {
    let mut m = ebur128::EbuR128::new(2, s.rate, ebur128::Mode::I).ok()?;
    let inter: Vec<f32> = s.l.iter().zip(&s.r).flat_map(|(a, b)| [*a, *b]).collect();
    m.add_frames_f32(&inter).ok()?;
    m.loudness_global().ok().filter(|l| l.is_finite() && *l > -70.0)
}

/// Any audio file symphonia reads (MP3, OGG Vorbis, WAV) to stereo float.
pub fn decode_any(bytes: Vec<u8>, most_seconds: f64) -> Result<Stereo, String> {
    let mut out = Stereo::default();
    out.rate = each_sample(bytes, most_seconds, |f| {
        out.l.push(f[0]);
        out.r.push(if f.len() > 1 { f[1] } else { f[0] });
    })?;
    Ok(out)
}

/// The same in one channel.
pub fn decode_mono(bytes: Vec<u8>, most_seconds: f64) -> Result<Pcm, String> {
    let mut samples = vec![];
    let rate = each_sample(bytes, most_seconds, |f| samples.push(f.iter().sum::<f32>() / f.len() as f32))?;
    Ok(Pcm { rate, samples })
}

/// Hands over every moment of the sound (one value for each channel), and returns how many there are in a second.
fn each_sample(bytes: Vec<u8>, most_seconds: f64, mut take: impl FnMut(&[f32])) -> Result<u32, String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| "the music file could not be read".to_string())?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("the music file has no audio")?.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "the music's format is not supported".to_string())?;
    let (mut rate, mut many) = (track.codec_params.sample_rate.unwrap_or(44_100), 0usize);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(_) => break,
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let ch = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(ch) {
            take(frame);
            many += 1;
        }
        if many as f64 >= most_seconds * f64::from(rate) {
            break;
        }
    }
    if many == 0 {
        return Err("the music file has no audio".into());
    }
    Ok(rate)
}

/// One narration clip and where it starts on the video's clock.
pub struct Voice {
    pub start: f64,
    pub pcm: Pcm,
    /// The part of it that plays ; None plays all of it.
    pub cut: Option<VoiceCut>,
}

/// A part of a voice: from `from` to `to` (seconds of the file), at a speed and a volume.
#[derive(Clone, Copy, Debug)]
pub struct VoiceCut {
    pub from: f64,
    pub to: Option<f64>,
    pub speed: f64,
    pub volume: f64,
    /// Soften the cut (5 ms) so it does not click. Off where the neighbour carries on with the same voice.
    pub soft_start: bool,
    pub soft_end: bool,
}

impl VoiceCut {
    /// The part, cut from the whole voice at 48 kHz (so two parts put back to back are the whole, sample for sample).
    fn apply(&self, whole: &[f32]) -> Vec<f32> {
        let at = |t: f64| ((t * RATE as f64).round() as usize).min(whole.len());
        let from = at(self.from);
        let to = self.to.map_or(whole.len(), at).max(from);
        let mut part = if self.speed == 1.0 { whole[from..to].to_vec() } else { stretch(&whole[from..to], self.speed) };
        if self.volume != 1.0 {
            part.iter_mut().for_each(|x| *x *= self.volume as f32);
        }
        let (n, soft) = (part.len(), ((RATE / 200) as usize).min(part.len()));
        for i in 0..soft {
            let g = i as f32 / soft as f32;
            if self.soft_start {
                part[i] *= g;
            }
            if self.soft_end {
                part[n - 1 - i] *= g;
            }
        }
        part
    }
}

/// Plays speech faster or slower without changing its pitch (WSOLA: 40 ms windows laid down every 20 ms, each taken
/// from within 12 ms of its place, where it best carries on from the one before).
pub fn stretch(x: &[f32], speed: f64) -> Vec<f32> {
    let win = (RATE as usize * 40) / 1000;
    let (hop, reach) = (win / 2, (RATE as usize * 12) / 1000);
    let len = (x.len() as f64 / speed).round() as usize;
    if x.len() < win * 2 {
        return resample(x, (RATE as f64 * speed) as u32, RATE);
    }
    let last = x.len() - win;
    let shape: Vec<f32> = (0..win).map(|i| (std::f32::consts::PI * i as f32 / win as f32).sin().powi(2)).collect();
    let mut out = vec![0f32; len + win];
    let mut from = 0usize;
    let mut k = 0usize;
    while k * hop < len {
        let ideal = ((k * hop) as f64 * speed).round() as usize;
        if k > 0 {
            // What would follow the window before, had it just gone on.
            let next = (from + hop).min(last);
            let (lo, hi) = (ideal.saturating_sub(reach).min(last), (ideal + reach).min(last));
            let score = |c: usize| {
                let (mut dot, mut e) = (0f32, 1e-9f32);
                for i in (0..win).step_by(4) {
                    dot += x[c + i] * x[next + i];
                    e += x[c + i] * x[c + i];
                }
                dot / e.sqrt()
            };
            from = (lo..=hi).step_by(3).map(|c| (c, score(c))).fold((ideal.min(last), f32::MIN), |b, c| if c.1 > b.1 { c } else { b }).0;
        }
        for i in 0..win {
            // The first window starts at full strength: nothing comes before it.
            let g = if k == 0 && i < hop { 1.0 } else { shape[i] };
            out[k * hop + i] += x[from + i] * g;
        }
        k += 1;
    }
    out.truncate(len);
    out
}

/// A short sound that starts at `at`.
pub struct Effect {
    pub at: f64,
    pub sound: std::sync::Arc<Vec<f32>>,
    pub volume: f32,
}

/// Mixes the whole video's sound. `total` seconds long.
pub fn mix(total: f64, voices: &[Voice], music: Option<(&Stereo, &Music)>, effects: &[Effect], level: Level) -> (Stereo, MixReport) {
    let n = (total.max(0.0) * RATE as f64).round() as usize;
    let mut report = MixReport { seconds: n as f64 / RATE as f64, ..Default::default() };
    // The voices, in the middle.
    let mut voice = vec![0f32; n];
    for v in voices {
        let s = resample(&v.pcm.samples, v.pcm.rate, RATE);
        let s = v.cut.map_or(s.clone(), |c| c.apply(&s));
        let at = (v.start.max(0.0) * RATE as f64).round() as usize;
        for (i, x) in s.iter().enumerate() {
            match voice.get_mut(at + i) {
                Some(o) => *o += x,
                None => break,
            }
        }
    }
    let mut l = voice.clone();
    let mut r = voice.clone();

    if let Some((bed, m)) = music.filter(|(b, m)| !b.l.is_empty() && m.volume > 0.0) {
        let bed_l = resample(&bed.l, bed.rate, RATE);
        let bed_r = resample(&bed.r, bed.rate, RATE);
        let bed_lufs = loudness(&Stereo { rate: RATE, l: bed_l.clone(), r: bed_r.clone() }).unwrap_or(-16.0);
        let gain_db = m.loudness - bed_lufs + 20.0 * m.volume.log10();
        report.bed_lufs = Some((bed_lufs * 10.0).round() / 10.0);
        report.music_gain_db = Some((gain_db * 100.0).round() / 100.0);
        let g = db(gain_db);
        let off = (m.offset * RATE as f64) as usize % bed_l.len();
        let fade_in = (m.fade_in * RATE as f64) as usize;
        let fade_out = (m.fade_out * RATE as f64) as usize;
        report.ducked = m.duck_db > 0.0 && voices.iter().any(|v| !v.pcm.samples.is_empty());
        let ducking = if report.ducked { duck_curve(&voice, m.duck_db as f32) } else { vec![] };
        for i in 0..n {
            let j = (off + i) % bed_l.len();
            let mut gain = g;
            if fade_in > 0 && i < fade_in {
                gain *= i as f32 / fade_in as f32;
            }
            if fade_out > 0 && i + fade_out > n {
                gain *= (n - i) as f32 / fade_out as f32;
            }
            let t = i as f64 / RATE as f64;
            let lift: f64 = m.lifts
                .iter()
                .map(|s| {
                    const R: f64 = 0.6;
                    s.db * ((t - (s.from - R)) / R).clamp(0.0, 1.0) * ((s.to - t) / R).clamp(0.0, 1.0)
                })
                .sum();
            if lift != 0.0 {
                gain *= db(lift);
            }
            if let Some(d) = ducking.get(i) {
                gain *= db(-(*d as f64));
            }
            l[i] += bed_l[j] * gain;
            r[i] += bed_r[j] * gain;
        }
    }

    // They do not turn the music down: they are short, and quieter than the voice.
    for e in effects {
        let at = (e.at.max(0.0) * RATE as f64).round() as usize;
        for (i, x) in e.sound.iter().enumerate().take_while(|(i, _)| at + i < n) {
            l[at + i] += x * e.volume;
            r[at + i] += x * e.volume;
        }
    }

    let mut out = Stereo { rate: RATE, l, r };
    let before = loudness(&out);
    let gain_db = before.map(|b| level.loudness - b).unwrap_or(0.0);
    report.gain_db = (gain_db * 100.0).round() / 100.0;
    let g = db(gain_db);
    for x in out.l.iter_mut().chain(out.r.iter_mut()) {
        *x *= g;
    }
    limit(&mut out, level.peak);
    report.peak = out.l.iter().chain(&out.r).fold(0f32, |m, x| m.max(x.abs()));
    report.lufs = loudness(&out).map(|x| (x * 10.0).round() / 10.0);
    (out, report)
}

/// dB the bed is turned down at each sample: a gate on the voice's envelope, 60 ms down, 400 ms back up.
pub fn duck_curve(voice: &[f32], depth_db: f32) -> Vec<f32> {
    let (env_a, env_r) = (coef(0.005), coef(0.08));
    let (duck_a, duck_r) = (coef(0.06), coef(0.4));
    let (mut env, mut duck) = (0f32, 0f32);
    voice
        .iter()
        .map(|x| {
            let a = x.abs();
            env += (a - env) * if a > env { env_a } else { env_r };
            let target = if env > 0.02 { depth_db } else { 0.0 };
            duck += (target - duck) * if target > duck { duck_a } else { duck_r };
            duck
        })
        .collect()
}

/// One-pole smoothing coefficient for a time constant in seconds.
fn coef(seconds: f64) -> f32 {
    (1.0 - (-1.0 / (seconds * RATE as f64)).exp()) as f32
}

/// Look-ahead peak limiter: 3 ms look-ahead (the gain is down before the peak arrives), 60 ms release.
pub fn limit(s: &mut Stereo, ceiling: f32) {
    let n = s.l.len();
    let look = (0.003 * RATE as f64) as usize;
    let peak: Vec<f32> = s.l.iter().zip(&s.r).map(|(a, b)| a.abs().max(b.abs())).collect();
    // need[i] = the gain the loudest sample in [i, i + look] needs.
    let mut need = vec![1f32; n];
    let mut q: VecDeque<usize> = VecDeque::new();
    for i in (0..n).rev() {
        while q.back().is_some_and(|&j| peak[j] <= peak[i]) {
            q.pop_back();
        }
        q.push_back(i);
        while q.front().is_some_and(|&j| j > i + look) {
            q.pop_front();
        }
        let p = peak[*q.front().unwrap()];
        need[i] = if p > ceiling { ceiling / p } else { 1.0 };
    }
    let release = coef(0.06);
    let mut g = 1f32;
    for i in 0..n {
        g = if need[i] < g { need[i] } else { g + (need[i] - g) * release };
        s.l[i] = (s.l[i] * g).clamp(-ceiling, ceiling);
        s.r[i] = (s.r[i] * g).clamp(-ceiling, ceiling);
    }
}

/// 16-bit stereo WAV.
pub fn encode_wav(s: &Stereo) -> Vec<u8> {
    let frames = s.l.len();
    let data = (frames * 4) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&s.rate.to_le_bytes());
    out.extend_from_slice(&(s.rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for (a, b) in s.l.iter().zip(&s.r) {
        for x in [a, b] {
            out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: Level = Level { loudness: -14.0, peak: 0.82 };

    fn tone(rate: u32, secs: f64, hz: f64, amp: f32) -> Vec<f32> {
        (0..(secs * rate as f64) as usize).map(|i| amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin() as f32).collect()
    }

    fn rms_db(x: &[f32]) -> f64 {
        let e: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64;
        10.0 * e.max(1e-12).log10()
    }

    #[test]
    fn mix_hits_target_loudness_and_ducks_the_bed() {
        // 6 s: voice from 2 to 4 s, music throughout.
        let voice = Pcm { rate: 24_000, samples: tone(24_000, 2.0, 300.0, 0.3) };
        let bed = Stereo { rate: 44_100, l: tone(44_100, 1.0, 110.0, 0.3), r: tone(44_100, 1.0, 110.0, 0.3) };
        let m = Music { fade_out: 0.0, ..Default::default() };
        let (out, rep) = mix(6.0, &[Voice { start: 2.0, pcm: voice, cut: None }], Some((&bed, &m)), &[], LEVEL);
        assert_eq!(out.l.len(), 6 * RATE as usize);
        assert!((rep.lufs.unwrap() - LEVEL.loudness).abs() < 1.0, "lufs {:?}", rep.lufs);
        assert!(rep.peak <= LEVEL.peak + 1e-6);
        assert!(rep.ducked);
        assert!(rms_db(&out.l[RATE as usize * 5..]).is_finite());
    }

    #[test]
    fn a_split_voice_mixes_to_the_very_same_samples() {
        let pcm = Pcm { rate: 24_000, samples: (0..24_000 * 4).map(|i| ((i * 7919 % 997) as f32 / 997.0 - 0.5) * 0.4).collect() };
        let bed = Stereo { rate: 44_100, l: tone(44_100, 3.0, 110.0, 0.3), r: tone(44_100, 3.0, 130.0, 0.3) };
        let m = Music { lifts: vec![Lift { from: 1.0, to: 5.35, db: 2.5 }], ..Default::default() };
        let whole = mix(6.0, &[Voice { start: 1.0, pcm: pcm.clone(), cut: None }], Some((&bed, &m)), &[], LEVEL).0;
        for at in [0.033, 1.7, 3.967] {
            let a = Some(VoiceCut { from: 0.0, to: Some(at), speed: 1.0, volume: 1.0, soft_start: false, soft_end: false });
            let b = Some(VoiceCut { from: at, to: None, speed: 1.0, volume: 1.0, soft_start: false, soft_end: false });
            let parts = [Voice { start: 1.0, pcm: pcm.clone(), cut: a }, Voice { start: 1.0 + at, pcm: pcm.clone(), cut: b }];
            let split = mix(6.0, &parts, Some((&bed, &m)), &[], LEVEL).0;
            assert!(whole.l == split.l && whole.r == split.r, "split at {at}");
        }
    }

    #[test]
    fn a_faster_voice_is_shorter_and_keeps_its_pitch() {
        let x = tone(RATE, 2.0, 200.0, 0.5);
        for speed in [0.25, 0.5, 1.5, 2.0] {
            let y = stretch(&x, speed);
            assert_eq!(y.len(), (x.len() as f64 / speed).round() as usize);
            let mid = &y[4800..y.len() - 9600];
            let ups = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64;
            let hz = ups / (mid.len() as f64 / RATE as f64);
            assert!((hz - 200.0).abs() < 6.0, "{speed}: {hz} Hz");
            assert!((rms_db(mid) - rms_db(&x)).abs() < 1.0, "{speed}: the level holds");
        }
    }

    #[test]
    fn a_muted_or_cut_voice_is_quiet_where_it_should_be() {
        let pcm = Pcm { rate: 24_000, samples: tone(24_000, 3.0, 300.0, 0.3) };
        let cut = |from, to, volume| Some(VoiceCut { from, to, speed: 1.0, volume, soft_start: true, soft_end: true });
        let (out, _) = mix(4.0, &[Voice { start: 0.0, pcm: pcm.clone(), cut: cut(1.0, Some(2.0), 1.0) }], None, &[], LEVEL);
        let r = RATE as usize;
        assert!(rms_db(&out.l[r / 4..r / 2]) > -30.0);
        assert!(out.l[r + 10..].iter().all(|x| *x == 0.0));
        let (out, _) = mix(4.0, &[Voice { start: 0.0, pcm, cut: cut(0.0, None, 0.0) }], None, &[], LEVEL);
        assert!(out.l.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn ducking_is_about_six_db_under_the_voice_and_recovers() {
        let r = RATE as usize;
        let mut voice = vec![0f32; r * 3];
        voice[r..2 * r].copy_from_slice(&tone(RATE, 1.0, 300.0, 0.3));
        let d = duck_curve(&voice, 6.0);
        assert!(d[r / 2] < 0.01, "no ducking before the voice");
        assert!((d[r + r / 2] - 6.0).abs() < 0.2, "ducked {} dB under the voice", d[r + r / 2]);
        assert!(d[3 * r - 1] < 1.0, "mostly back up 1 s after the voice (400 ms release): {}", d[3 * r - 1]);
    }

    #[test]
    fn small_sounds_are_heard_at_their_time_and_stay_under_the_voice() {
        let voice = || vec![Voice { start: 0.0, pcm: Pcm { rate: 24_000, samples: tone(24_000, 6.0, 220.0, 0.3) }, cut: None }];
        let pop = std::sync::Arc::new(tone(RATE, 0.12, 700.0, 0.6));
        let fx = [Effect { at: 3.0, sound: pop.clone(), volume: 0.2 }, Effect { at: 99.0, sound: pop, volume: 0.2 }];
        let (a, _) = mix(6.0, &voice(), None, &[], LEVEL);
        let (b, r) = mix(6.0, &voice(), None, &fx, LEVEL);
        let part = |x: &Stereo, y: &Stereo, from: f64, to: f64| {
            let k = |t: f64| (t * RATE as f64) as usize;
            rms_db(&x.l[k(from)..k(to)].iter().zip(&y.l[k(from)..k(to)]).map(|(p, q)| p - q).collect::<Vec<_>>())
        };
        assert!(part(&a, &b, 3.0, 3.15) > part(&a, &b, 1.0, 2.9) + 12.0);
        assert!(part(&a, &b, 3.0, 3.15) < rms_db(&b.l) - 6.0);
        assert_eq!(b.l.len(), a.l.len());
        assert!(r.peak <= 1.0);
    }

    #[test]
    fn limiter_holds_the_ceiling() {
        let mut s = Stereo { rate: RATE, l: vec![0.0, 0.5, 1.4, -2.0, 0.3, 0.0], r: vec![0.0; 6] };
        limit(&mut s, LEVEL.peak);
        assert!(s.l.iter().all(|x| x.abs() <= LEVEL.peak + 1e-6));
    }

    #[test]
    fn wav_round_trips_through_symphonia() {
        let s = Stereo { rate: RATE, l: tone(RATE, 0.5, 440.0, 0.5), r: tone(RATE, 0.5, 220.0, 0.5) };
        assert!(decode_any(encode_wav(&s), s.seconds() / 2.0).unwrap().l.len() < s.l.len(), "stops when it has enough");
        let back = decode_any(encode_wav(&s), 900.0).unwrap();
        assert_eq!(back.rate, RATE);
        assert_eq!(back.l.len(), s.l.len());
        assert!((back.r[1000] - s.r[1000]).abs() < 0.001);
    }

    #[test]
    fn resample_keeps_duration() {
        assert_eq!(resample(&vec![0.0; 24_000], 24_000, 48_000).len(), 48_000);
        assert_eq!(resample(&vec![0.0; 44_100], 44_100, 48_000).len(), 48_000);
    }
}
