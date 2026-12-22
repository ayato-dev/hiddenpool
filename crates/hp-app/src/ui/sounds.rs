//! Short sounds for a person who looks elsewhere (07 §16.14): two square-wave notes each, like
//! an old console. They are computed, so there are no files and no licences.

use std::cell::Cell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui_kit::{App, Global};

use super::Ui;
use super::settings_store::SettingsStore;

/// Two sounds are never closer than this.
const PAUSE: Duration = Duration::from_secs(1);
const SAMPLE_RATE: u32 = 22_050;
/// Of the full scale: heard, not startling.
const LOUDNESS: f32 = 0.08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    /// Something the person waited for is ready: up.
    Done,
    /// Something went wrong: down.
    Failed,
    /// Somebody waits for an answer: twice the same.
    Asks,
}

/// A note: hertz and milliseconds.
type Note = (f32, u16);

static DONE: LazyLock<Vec<u8>> = LazyLock::new(|| wav(&[(660., 70), (990., 90)]));
static FAILED: LazyLock<Vec<u8>> = LazyLock::new(|| wav(&[(330., 90), (220., 130)]));
static ASKS: LazyLock<Vec<u8>> = LazyLock::new(|| wav(&[(784., 80), (0., 60), (784., 80)]));

#[derive(Default)]
struct LastPlayed(Cell<Option<Instant>>);

impl Global for LastPlayed {}

/// Plays `sound` unless sounds are off.
pub fn play(sound: Sound, cx: &mut App) {
    if SettingsStore::read(cx).ui.sounds {
        play_anyway(sound, cx);
    }
}

/// For the moment the person turns the sounds on: the setting may not be saved yet.
pub fn play_anyway(sound: Sound, cx: &mut App) {
    if Ui::global(cx).headless {
        return;
    }
    let now = Instant::now();
    let last = &cx.default_global::<LastPlayed>().0;
    if last.get().is_some_and(|last| now - last < PAUSE) {
        return;
    }
    last.set(Some(now));
    hp_platform::desktop::play_sound(match sound {
        Sound::Done => &DONE,
        Sound::Failed => &FAILED,
        Sound::Asks => &ASKS,
    });
}

/// The notes as a WAV file: one channel of 16-bit samples.
fn wav(notes: &[Note]) -> Vec<u8> {
    let samples: Vec<i16> = notes.iter().flat_map(|&note| tone(note)).collect();
    let data = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut file = Vec::with_capacity(samples.len() * 2 + 44);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(data + 36).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16_u32.to_le_bytes());
    file.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    file.extend_from_slice(&1_u16.to_le_bytes()); // channels
    file.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    file.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bytes per second
    file.extend_from_slice(&2_u16.to_le_bytes()); // bytes per sample
    file.extend_from_slice(&16_u16.to_le_bytes()); // bits per sample
    file.extend_from_slice(b"data");
    file.extend_from_slice(&data.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

/// A square wave that fades out in eight steps.
fn tone((hertz, millis): Note) -> impl Iterator<Item = i16> {
    let count = SAMPLE_RATE * u32::from(millis) / 1000;
    (0..count).map(move |at| {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a note has a few thousand samples"
        )]
        let (at, count) = (at as f32, count as f32);
        #[allow(
            clippy::cast_precision_loss,
            reason = "the sample rate is exact in f32"
        )]
        let turns = at * hertz / SAMPLE_RATE as f32;
        let side = if turns.fract() < 0.5 { 1. } else { -1. };
        let fade = 1. - (at / count * 8.).floor() / 8.;
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the loudness keeps the value far inside i16"
        )]
        let sample = (side * fade * LOUDNESS * f32::from(i16::MAX)) as i16;
        sample
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_is_a_well_formed_wav_of_the_right_length() {
        for sound in [&*DONE, &*FAILED] {
            assert_eq!(
                (&sound[..4], &sound[8..16]),
                (&b"RIFF"[..], &b"WAVEfmt "[..])
            );
            let number = |at: usize| u32::from_le_bytes(sound[at..at + 4].try_into().unwrap());
            assert_eq!(number(4) as usize, sound.len() - 8);
            assert_eq!(number(40) as usize, sound.len() - 44);
        }
        // 160 milliseconds of 16-bit samples, up to a sample less for each of the two notes.
        let samples = (DONE.len() - 44) / 2;
        assert!((3526..=3528).contains(&samples), "{samples}");
    }

    #[test]
    fn a_note_is_quiet_and_fades() {
        let samples: Vec<i16> = tone((440., 100)).collect();
        let loudest = samples.iter().map(|sample| sample.unsigned_abs()).max();
        assert!(loudest.is_some_and(|peak| peak < 3000));
        let last = samples[samples.len() - 1].unsigned_abs();
        assert!(last < samples[0].unsigned_abs() / 4);
    }
}
