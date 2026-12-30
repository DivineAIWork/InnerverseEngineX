//! The whole sound of a video from its parts: voices, one piece of music and short effects, mixed into one WAV.

mod audio;
mod mix;

use anyhow::{anyhow, Context, Result};
use mix::{Effect, Level, Music, Voice, VoiceCut};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// Music is opened as far as the video plays it, and at least this far, so that a short piece is repeated as a whole.
const MUSIC_SECONDS: f64 = 900.0;

/// `sound` of a video (docs/JOBS.md). Every `url` is a link, or a file beside the video's own file.
#[derive(Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Sound {
    /// How long it is. The video's own length when it is not given.
    pub seconds: f64,
    /// Silence before everything else.
    pub lead: f64,
    pub loudness: f64,
    pub peak: f32,
    pub voices: Vec<Spoken>,
    pub music: Option<Music>,
    pub effects: Vec<Short>,
}

impl Default for Sound {
    fn default() -> Sound {
        Sound { seconds: 0.0, lead: 0.0, loudness: -14.0, peak: 0.85, voices: vec![], music: None, effects: vec![] }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Spoken {
    pub url: String,
    /// When it is heard.
    pub at: f64,
    /// Bring the whole file to this loudness first.
    pub loudness: Option<f64>,
    /// The part of the file that plays, in seconds of the file.
    pub from: f64,
    pub to: Option<f64>,
    pub speed: f64,
    pub volume: f64,
    /// Soften where it is cut, so that the cut does not click.
    pub soft_start: bool,
    pub soft_end: bool,
}

impl Default for Spoken {
    fn default() -> Spoken {
        Spoken { url: String::new(), at: 0.0, loudness: None, from: 0.0, to: None, speed: 1.0, volume: 1.0, soft_start: false, soft_end: false }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Short {
    pub url: String,
    pub at: f64,
    #[serde(default = "half")]
    pub volume: f32,
}

fn half() -> f32 {
    0.5
}

/// The sound as a WAV, and what the mix measured. `load` reads one of the files.
pub async fn make<F, Fut>(sound: Sound, load: F) -> Result<(Vec<u8>, Value)>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<u8>>>,
{
    let mut voices = vec![];
    // Several voices may play parts of one long file. It is read once, and each keeps only its part.
    let mut long: HashMap<String, audio::Pcm> = HashMap::new();
    for (i, v) in sound.voices.iter().enumerate() {
        let (mut from, mut to) = (v.from.max(0.0), v.to);
        let key = format!("{} {:?}", v.url, v.loudness);
        let pcm = match long.get(&key) {
            Some(whole) => part_of(whole, &mut from, &mut to),
            None => {
                let bytes = load(v.url.clone()).await.context("a voice")?;
                let loudness = v.loudness;
                let whole = tokio::task::spawn_blocking(move || audio::decode(bytes).map(|p| loudness.map_or(p.clone(), |l| audio::normalize(&p, l))))
                    .await?.map_err(|e| anyhow!("a voice cannot be read: {e}"))?;
                if whole.seconds() > 60.0 && sound.voices[i + 1..].iter().any(|n| n.url == v.url && n.loudness == v.loudness) {
                    let part = part_of(&whole, &mut from, &mut to);
                    long.insert(key, whole);
                    part
                } else {
                    whole
                }
            }
        };
        let speed = if v.speed > 0.0 { v.speed.clamp(0.1, 10.0) } else { 1.0 };
        voices.push(Voice { start: v.at, pcm, cut: Some(VoiceCut { from, to, speed, volume: v.volume.clamp(0.0, 1.0), soft_start: v.soft_start, soft_end: v.soft_end }) });
    }
    drop(long);
    let music = match sound.music.clone().filter(|m| !m.url.is_empty()) {
        Some(m) => {
            let bytes = load(m.url.clone()).await.context("the music")?;
            let most = (sound.seconds + m.offset).max(MUSIC_SECONDS);
            let bed = tokio::task::spawn_blocking(move || mix::decode_any(bytes, most)).await?.map_err(|e| anyhow!("the music cannot be read: {e}"))?;
            Some((bed, m))
        }
        None => None,
    };
    let mut effects = vec![];
    let mut read: HashMap<String, Arc<Vec<f32>>> = HashMap::new();
    for e in &sound.effects {
        if !read.contains_key(&e.url) {
            let bytes = load(e.url.clone()).await.context("an effect")?;
            let s = tokio::task::spawn_blocking(move || mix::decode_any(bytes, 30.0).map(|s| mix::resample(&s.l, s.rate, mix::RATE))).await?;
            read.insert(e.url.clone(), Arc::new(s.map_err(|e| anyhow!("an effect cannot be read: {e}"))?));
        }
        effects.push(Effect { at: e.at, sound: read[&e.url].clone(), volume: e.volume.clamp(0.0, 1.0) });
    }
    let (wav, report) = tokio::task::spawn_blocking(move || {
        let level = Level { loudness: sound.loudness, peak: sound.peak.clamp(0.1, 1.0) };
        let (mut out, mut report) = mix::mix(sound.seconds, &voices, music.as_ref().map(|(b, m)| (b, m)), &effects, level);
        if sound.lead > 0.0 {
            let n = (sound.lead * f64::from(out.rate)).round() as usize;
            out.l.splice(0..0, std::iter::repeat_n(0.0, n));
            out.r.splice(0..0, std::iter::repeat_n(0.0, n));
            report.seconds = out.seconds();
        }
        (mix::encode_wav(&out), report)
    })
    .await?;
    Ok((wav, serde_json::to_value(&report).unwrap_or(json!({}))))
}

/// The part of a long sound that one voice plays, with half a second around it. `from` and `to` are then counted from its
/// new start, which is on a sample that is also one at 48 kHz, so parts that follow each other still fit together exactly.
fn part_of(whole: &audio::Pcm, from: &mut f64, to: &mut Option<f64>) -> audio::Pcm {
    let rate = f64::from(whole.rate);
    let first = ((((*from - 0.5).max(0.0) * rate) as usize) / 80 * 80).min(whole.samples.len());
    let last = to.map_or(whole.samples.len(), |t| (((t + 0.5) * rate) as usize).clamp(first, whole.samples.len()));
    let moved = first as f64 / rate;
    *from -= moved;
    *to = to.map(|t| t - moved);
    audio::Pcm { rate: whole.rate, samples: whole.samples[first..last].to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_long_sound_is_the_same_sound() {
        let whole = audio::Pcm { rate: 32_000, samples: (0..32_000 * 90).map(|i| ((i % 977) as f32) / 977.0).collect() };
        let (mut a, mut b) = (30.123, Some(34.5));
        let p = part_of(&whole, &mut a, &mut b);
        let b = b.unwrap();
        assert!((b - a - 4.377).abs() < 1e-9 && a >= 0.5 && p.seconds() < 5.6);
        let at = |x: &audio::Pcm, t: f64| x.samples[(t * 32_000.0).round() as usize];
        assert_eq!(at(&p, a), at(&whole, 30.123));
        assert_eq!(at(&p, b), at(&whole, 34.5));
        // Without an end it runs to the end of the sound.
        assert!((part_of(&whole, &mut 80.0, &mut None).seconds() - 10.5).abs() < 0.01);
    }

    #[test]
    fn a_wrong_word_in_the_file_is_told() {
        let e = serde_json::from_value::<Sound>(json!({ "voices": [{ "url": "a.wav", "volum": 1 }] })).unwrap_err();
        assert!(e.to_string().contains("volum"), "{e}");
    }
}
