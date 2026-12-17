//! El sonido de fondo de las animaciones que lo tienen.

use crate::animations::{Animations, sound_file};
use crate::settings::Settings;
use crate::voice::Voice;
use crate::win32::Sound;
use bevy::prelude::*;

/// Cuánto queda de la música mientras el personaje habla, para que se le entienda.
const UNDER_VOICE: f32 = 0.5;

pub struct MusicPlugin;

impl Plugin for MusicPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Music>()
            .add_systems(Update, (follow_animation, adjust_sound).chain());
    }
}

#[derive(Resource)]
pub struct Music {
    /// De 0 a 100.
    pub volume: u8,
    sound: Option<Sound>,
    /// La reproducción que se está acompañando.
    start: Option<u32>,
}

impl FromWorld for Music {
    fn from_world(world: &mut World) -> Self {
        Self {
            volume: world.resource::<Settings>().music_volume,
            sound: None,
            start: None,
        }
    }
}

impl Music {
    pub fn is_playing(&self) -> bool {
        self.sound.is_some()
    }
}

/// El sonido empieza y termina con su animación.
fn follow_animation(animations: Res<Animations>, mut music: ResMut<Music>) {
    let playing = animations.playing().filter(|_| music.volume > 0);
    let start = playing.map(|(_, start)| start);
    if start == music.start {
        return;
    }
    music.start = start;
    music.sound = None;
    let Some(path) = playing.and_then(|(name, _)| sound_file(name)) else {
        return;
    };
    match Sound::play(&path, music.volume) {
        Ok(sound) => {
            info!("Suena: {}", path.display());
            music.sound = Some(sound);
        }
        Err(error) => warn!("No se pudo reproducir {}: {error}", path.display()),
    }
}

fn adjust_sound(
    animations: Res<Animations>,
    voice: Res<Voice>,
    music: Res<Music>,
    mut last: Local<Option<(Option<u32>, bool, u8)>>,
) {
    let volume = if voice.is_speaking() {
        (music.volume as f32 * UNDER_VOICE) as u8
    } else {
        music.volume
    };
    let state = Some((music.start, animations.repeat, volume));
    let Some(sound) = music.sound.as_ref().filter(|_| *last != state) else {
        return;
    };
    *last = state;
    let adjusted = sound
        .set_volume(volume)
        .and_then(|()| sound.set_repeat(animations.repeat));
    if let Err(error) = adjusted {
        warn!("No se pudo ajustar el sonido: {error}");
    }
}
