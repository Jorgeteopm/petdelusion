//! Las frases de cada personaje: `assets/phrases/<personaje>/*.wav`.

use crate::behavior::pick_other;
use crate::files;
use crate::menu::OpenMenu;
use crate::pet::{Characters, Pet};
use crate::preferences::{Preferences, around};
use crate::win32::Sound;
use bevy::prelude::*;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const FOLDER: &str = "phrases";
const EXTENSION: &str = "wav";
/// Duración de cada medición de volumen y rapidez con la que el cuerpo la sigue.
const LEVEL_SECONDS: f32 = 0.05;
const LEVEL_RATE: f32 = 14.0;
/// Margen para no cortar el final de la frase.
const TAIL_SECONDS: f32 = 0.5;

pub struct VoicePlugin;

impl Plugin for VoicePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Voice>()
            .add_message::<SaySomething>()
            .add_systems(
                Update,
                (hush_when_needed, start_phrase, follow_phrase).chain(),
            );
    }
}

/// Pide que diga una frase ahora mismo.
#[derive(Message)]
pub struct SaySomething;

#[derive(Resource)]
pub struct Voice {
    /// Volumen actual de la voz, de 0 a 1. El cuerpo se mueve con él.
    pub level: f32,
    until_phrase: f32,
    last: Option<String>,
    speaker: Option<String>,
    speech: Option<Speech>,
}

enum Speech {
    /// Otro hilo lee el archivo, para no congelar al personaje si el disco es lento.
    Loading(PathBuf, Mutex<Receiver<Vec<f32>>>),
    Playing {
        sound: Sound,
        levels: Vec<f32>,
        elapsed: f32,
    },
}

impl FromWorld for Voice {
    fn from_world(world: &mut World) -> Self {
        Self {
            level: 0.0,
            until_phrase: around(world.resource::<Preferences>().talk_every),
            last: None,
            speaker: None,
            speech: None,
        }
    }
}

impl Voice {
    pub fn is_speaking(&self) -> bool {
        self.speech.is_some()
    }
}

/// Nombres de las frases de un personaje.
pub fn phrase_names(character: &str) -> Vec<String> {
    files::names(&folder(character), EXTENSION)
}

fn folder(character: &str) -> PathBuf {
    files::folder(FOLDER).join(character)
}

/// Se calla si lo apagan a media frase o si cambia el personaje.
fn hush_when_needed(
    characters: Res<Characters>,
    preferences: Res<Preferences>,
    mut voice: ResMut<Voice>,
    mut talked: Local<bool>,
) {
    let turned_off = *talked && !preferences.talks;
    *talked = preferences.talks;
    let swapped = voice.speaker.as_deref() != characters.chosen();
    if swapped {
        voice.speaker = characters.chosen().map(ToOwned::to_owned);
        voice.last = None;
    }
    if swapped || preferences.is_changed() {
        voice.until_phrase = around(preferences.talk_every);
    }
    if turned_off || swapped || preferences.voice_volume == 0 {
        voice.speech = None;
    }
}

fn start_phrase(
    time: Res<Time>,
    mut requests: MessageReader<SaySomething>,
    menu: Res<OpenMenu>,
    characters: Res<Characters>,
    pets: Query<(), With<Pet>>,
    preferences: Res<Preferences>,
    mut voice: ResMut<Voice>,
) {
    let requested = requests.read().count() > 0;
    if pets.is_empty() || characters.is_loading() || preferences.voice_volume == 0 {
        return;
    }
    if !requested {
        if !preferences.talks || voice.speech.is_some() || menu.is_open() {
            return;
        }
        voice.until_phrase -= time.delta_secs();
        if voice.until_phrase > 0.0 {
            return;
        }
    }
    voice.until_phrase = around(preferences.talk_every);
    let Some(speaker) = voice.speaker.clone() else {
        return;
    };
    let Some(phrase) = pick_other(phrase_names(&speaker), voice.last.as_deref()) else {
        return;
    };
    info!("Dice: {phrase}");
    let path = folder(&speaker).join(format!("{phrase}.{EXTENSION}"));
    voice.last = Some(phrase);
    let (sender, receiver) = channel();
    voice.speech = Some(Speech::Loading(path.clone(), Mutex::new(receiver)));
    std::thread::spawn(
        move || match fs::read(&path).ok().and_then(|data| loudness(&data)) {
            Some(levels) => {
                let _ = sender.send(levels);
            }
            None => warn!("No es un .wav PCM de 16 bits: {}", path.display()),
        },
    );
}

fn follow_phrase(time: Res<Time>, preferences: Res<Preferences>, mut voice: ResMut<Voice>) {
    let mut target = 0.0;
    let next = match voice.speech.take() {
        Some(Speech::Loading(path, receiver)) => {
            let answer = receiver
                .lock()
                .map_or(Err(TryRecvError::Disconnected), |inner| inner.try_recv());
            match answer {
                Ok(levels) => match Sound::play(&path, preferences.voice_volume) {
                    Ok(sound) => Some(Speech::Playing {
                        sound,
                        levels,
                        elapsed: 0.0,
                    }),
                    Err(error) => {
                        warn!("No se pudo reproducir {}: {error}", path.display());
                        None
                    }
                },
                Err(TryRecvError::Empty) => Some(Speech::Loading(path, receiver)),
                Err(TryRecvError::Disconnected) => None,
            }
        }
        Some(Speech::Playing {
            sound,
            levels,
            elapsed,
        }) => {
            let elapsed = elapsed + time.delta_secs();
            let level = levels.get((elapsed / LEVEL_SECONDS) as usize).copied();
            target = level.unwrap_or(0.0);
            if preferences.is_changed()
                && let Err(error) = sound.set_volume(preferences.voice_volume)
            {
                warn!("No se pudo ajustar la voz: {error}");
            }
            let length = levels.len() as f32 * LEVEL_SECONDS;
            (elapsed < length + TAIL_SECONDS).then_some(Speech::Playing {
                sound,
                levels,
                elapsed,
            })
        }
        None => None,
    };
    voice.speech = next;
    voice
        .level
        .smooth_nudge(&target, LEVEL_RATE, time.delta_secs());
}

/// Volumen de cada tramo de un `.wav` PCM de 16 bits, relativo al más fuerte.
fn loudness(data: &[u8]) -> Option<Vec<f32>> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WAVE" {
        return None;
    }
    let number = |bytes: &[u8]| bytes.iter().rev().fold(0, |sum, b| sum << 8 | *b as usize);
    let mut rest = &data[12..];
    let mut values_per_level = None;
    while rest.len() >= 8 {
        let (header, body) = rest.split_at(8);
        let size = number(&header[4..8]);
        let chunk = &body[..size.min(body.len())];
        match &header[..4] {
            b"fmt " => {
                let channels = number(chunk.get(2..4)?);
                let rate = number(chunk.get(4..8)?);
                if number(chunk.get(14..16)?) != 16 {
                    return None;
                }
                values_per_level = Some((rate as f32 * LEVEL_SECONDS) as usize * channels);
            }
            b"data" => {
                let length = values_per_level.filter(|length| *length > 0)? * 2;
                let levels: Vec<f32> = chunk.chunks(length).map(volume).collect();
                let loudest = levels.iter().copied().fold(f32::EPSILON, f32::max);
                return Some(levels.iter().map(|level| level / loudest).collect());
            }
            _ => {}
        }
        // Los bloques de tamaño impar llevan un byte de relleno.
        rest = body.get(size + size % 2..)?;
    }
    None
}

fn volume(samples: &[u8]) -> f32 {
    let (values, _) = samples.as_chunks::<2>();
    let energy: f32 = values
        .iter()
        .map(|value| (i16::from_le_bytes(*value) as f32 / 32768.0).powi(2))
        .sum();
    (energy / values.len().max(1) as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(bits: u16, samples: &[i16]) -> Vec<u8> {
        let mut data = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        data.extend(1000u32.to_le_bytes());
        data.extend(2000u32.to_le_bytes());
        data.extend(2u16.to_le_bytes());
        data.extend(bits.to_le_bytes());
        // Un bloque ajeno de tamaño impar, con su relleno.
        data.extend(b"LIST\x03\0\0\0abc\0data");
        data.extend((samples.len() as u32 * 2).to_le_bytes());
        data.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        data
    }

    #[test]
    fn loudness_follows_the_voice() {
        let mut samples = vec![0; 50];
        samples.extend([8000; 50]);
        samples.extend([-4000; 50]);
        let levels = loudness(&wav(16, &samples)).unwrap();
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[0], 0.0);
        assert!((levels[1] - 1.0).abs() < 1e-3);
        assert!((levels[2] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn other_files_are_rejected() {
        assert_eq!(loudness(b"no es un audio"), None);
        assert_eq!(loudness(&wav(24, &[1; 60])), None);
        assert_eq!(loudness(&wav(16, &[1; 60])[..40]), None);
        assert_eq!(loudness(&[]), None);
    }
}
