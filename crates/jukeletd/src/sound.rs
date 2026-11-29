//! Sound for demo mode, made by the program: short melodies as WAV files.
//!
//! The demo needs something to play that anyone may copy. These tunes are traditional or long out of
//! copyright, and the recordings are sine waves computed here, so nothing in them belongs to anybody else.

use std::f32::consts::TAU;

const RATE: u32 = 22_050;

/// One note: the key on a piano keyboard counted in semitones from the A above middle C (so 0 is 440 Hz and
/// -9 is middle C), and its length in beats. `None` is a rest.
pub type Note = (Option<i8>, f32);

/// A tune as a mono 16-bit WAV file, at `beat` seconds per beat.
pub fn wav(notes: &[Note], beat: f32) -> Vec<u8> {
    let mut samples: Vec<i16> = Vec::new();
    for &(key, beats) in notes {
        let count = (beats * beat * RATE as f32) as usize;
        let frequency = key.map(|key| 440.0 * 2f32.powf(f32::from(key) / 12.0));
        for index in 0..count {
            let time = index as f32 / RATE as f32;
            // A short attack and a longer release, so that notes do not click.
            let attack = (index as f32 / (0.01 * RATE as f32)).min(1.0);
            let release = ((count - index) as f32 / (0.08 * RATE as f32)).min(1.0);
            let wave = match frequency {
                // The octave above, softly, makes a plain sine sound less like a test tone.
                Some(frequency) => {
                    (TAU * frequency * time).sin() + 0.25 * (TAU * 2.0 * frequency * time).sin()
                }
                None => 0.0,
            };
            samples.push((wave * attack * release * 0.45 * f32::from(i16::MAX)) as i16);
        }
    }

    let data = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + data as usize);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + data).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes()); // the size of the format block
    file.extend_from_slice(&1u16.to_le_bytes()); // PCM
    file.extend_from_slice(&1u16.to_le_bytes()); // one channel
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    file.extend_from_slice(&2u16.to_le_bytes()); // bytes per sample
    file.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    file.extend_from_slice(b"data");
    file.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

/// Notes from a line of text: a letter `c d e f g a b` in the octave of middle C, `C D E F G` in the one
/// above, `-` for a rest, and after it the length in beats (one if left out): `"c c g g a a g2"`.
pub fn notes(tune: &str) -> Vec<Note> {
    tune.split_whitespace()
        .map(|word| {
            let (name, beats) = word.split_at(1);
            let key = match name {
                "c" => Some(-9),
                "d" => Some(-7),
                "e" => Some(-5),
                "f" => Some(-4),
                "g" => Some(-2),
                "a" => Some(0),
                "b" => Some(2),
                "C" => Some(3),
                "D" => Some(5),
                "E" => Some(7),
                "F" => Some(8),
                "G" => Some(10),
                _ => None,
            };
            (key, beats.parse().unwrap_or(1.0))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tune_is_a_valid_wav_file_of_the_right_length() {
        let file = wav(&notes("c d2 - e"), 0.5);
        // Five beats of half a second at 22 050 samples a second, two bytes each.
        let data = (2.5 * 22_050.0) as u32 * 2;
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(file[4..8].try_into().unwrap()),
            36 + data
        );
        assert_eq!(&file[8..16], b"WAVEfmt ");
        assert_eq!(
            u16::from_le_bytes(file[20..22].try_into().unwrap()),
            1,
            "PCM"
        );
        assert_eq!(
            u16::from_le_bytes(file[22..24].try_into().unwrap()),
            1,
            "mono"
        );
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 22_050);
        assert_eq!(&file[36..40], b"data");
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()), data);
        assert_eq!(file.len() as u32, 44 + data);
    }

    #[test]
    fn notes_sound_and_rests_are_silent() {
        let sample = |file: &[u8], index: usize| {
            i16::from_le_bytes([file[44 + index * 2], file[45 + index * 2]])
        };
        let file = wav(&notes("a - a"), 1.0);
        let loudest = |from: usize, to: usize| {
            (from..to)
                .map(|index| sample(&file, index).unsigned_abs())
                .max()
                .unwrap()
        };
        assert!(loudest(2_000, 20_000) > 8_000, "the first note is heard");
        assert_eq!(loudest(22_050, 44_100), 0, "the rest is silent");
        assert!(loudest(46_000, 60_000) > 8_000);
        assert_eq!(sample(&file, 0), 0, "a note starts from silence");
        // 440 Hz: the wave is back at zero after a whole number of periods.
        assert_eq!(
            notes("a C2 -"),
            [(Some(0), 1.0), (Some(3), 2.0), (None, 1.0)]
        );
    }
}
