//! Lo que el personaje hace por su cuenta, cada cuánto y con qué volumen, y el panel
//! para cambiarlo.

use crate::autostart;
use crate::win32::{
    self,
    panel::{self, Row},
};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Los tiempos que se pueden elegir, en segundos.
const TIMES: [u32; 16] = [
    10, 15, 20, 30, 40, 60, 90, 120, 180, 240, 300, 420, 600, 900, 1200, 1800,
];
/// El volumen se elige de 5 en 5.
const VOLUME_STEP: u32 = 5;

pub struct PreferencesPlugin;

impl Plugin for PreferencesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OpenPanel>()
            .add_message::<ShowPreferences>()
            .add_systems(Update, (open_panel, read_panel).chain());
    }
}

/// Los tiempos están en segundos y los volúmenes van de 0 a 100.
#[derive(Resource, Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Preferences {
    /// Pasea por la pantalla de vez en cuando.
    pub walks: bool,
    pub walk_every: u32,
    /// Se anima por su cuenta cuando nadie interactúa.
    pub tricks: bool,
    /// Cuánto espera sin interacción antes de la primera animación.
    pub trick_after: u32,
    /// Cuánto dura cada una antes de pasar a otra.
    pub trick_every: u32,
    /// Dice una frase de vez en cuando.
    pub talks: bool,
    pub talk_every: u32,
    pub voice_volume: u8,
    pub music_volume: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            walks: true,
            walk_every: 120,
            tricks: true,
            trick_after: 180,
            trick_every: 40,
            talks: true,
            talk_every: 180,
            voice_volume: 100,
            music_volume: 75,
        }
    }
}

/// Un tiempo parecido al elegido, para que no sea siempre exacto.
pub fn around(seconds: u32) -> f32 {
    seconds as f32 * (0.67 + fastrand::f32() * 0.66)
}

/// Pide abrir el panel de configuración.
#[derive(Message)]
pub struct ShowPreferences;

/// Los cambios que llegan del panel, si está abierto.
#[derive(Resource, Default)]
struct OpenPanel(Option<Mutex<Receiver<Preferences>>>);

/// Aplica el valor de una fila.
type Edit = fn(&mut Preferences, u32);

/// El panel corre en su propio hilo, como el menú.
fn open_panel(
    mut requests: MessageReader<ShowPreferences>,
    preferences: Res<Preferences>,
    mut open: ResMut<OpenPanel>,
) {
    if requests.read().count() == 0 {
        return;
    }
    if open.0.is_some() {
        panel::focus();
        return;
    }
    let mut edited = preferences.clone();
    let (sender, receiver) = channel();
    open.0 = Some(Mutex::new(receiver));
    std::thread::spawn(move || {
        let (rows, edits): (Vec<_>, Vec<_>) = rows(&edited).into_iter().unzip();
        let shown = panel::show("Configuración de la mascota", rows, move |row, value| {
            edits[row](&mut edited, value);
            let _ = sender.send(edited.clone());
        });
        if let Err(error) = shown {
            error!("No se pudo abrir la configuración: {error}");
        }
    });
}

/// Cada cambio se aplica al momento.
fn read_panel(mut open: ResMut<OpenPanel>, mut preferences: ResMut<Preferences>) {
    let Some(Ok(receiver)) = open.0.as_mut().map(Mutex::get_mut) else {
        return;
    };
    let mut latest = None;
    let closed = loop {
        match receiver.try_recv() {
            Ok(change) => latest = Some(change),
            Err(TryRecvError::Empty) => break false,
            Err(TryRecvError::Disconnected) => break true,
        }
    };
    if let Some(latest) = latest {
        preferences.set_if_neq(latest);
    }
    if closed {
        open.0 = None;
    }
}

fn rows(now: &Preferences) -> Vec<(Row, Edit)> {
    let check = |label, checked| Row::Check { label, checked };
    let time = |label, seconds| Row::Slider {
        label,
        position: nearest_time(seconds),
        last: TIMES.len() as u32 - 1,
        describe: |position| describe_time(time_at(position)),
    };
    let volume = |label, volume: u8| Row::Slider {
        label,
        position: u32::from(volume.min(100)) / VOLUME_STEP,
        last: 100 / VOLUME_STEP,
        describe: |position| match position * VOLUME_STEP {
            0 => "Silencio".into(),
            volume => format!("{volume} %"),
        },
    };
    vec![
        (check("Pasear por la pantalla", now.walks), |all, on| {
            all.walks = on != 0;
        }),
        (
            time("Más o menos cada", now.walk_every),
            |all, position| {
                all.walk_every = time_at(position);
            },
        ),
        (check("Animarse solo", now.tricks), |all, on| {
            all.tricks = on != 0;
        }),
        (
            time("Si nadie lo toca en", now.trick_after),
            |all, position| all.trick_after = time_at(position),
        ),
        (
            time("Cambiar de animación cada", now.trick_every),
            |all, position| all.trick_every = time_at(position),
        ),
        (check("Hablar de vez en cuando", now.talks), |all, on| {
            all.talks = on != 0;
        }),
        (
            time("Más o menos cada", now.talk_every),
            |all, position| {
                all.talk_every = time_at(position);
            },
        ),
        (Row::Heading("Volumen"), |_, _| {}),
        (volume("Música", now.music_volume), |all, position| {
            all.music_volume = (position * VOLUME_STEP) as u8;
        }),
        (volume("Frases", now.voice_volume), |all, position| {
            all.voice_volume = (position * VOLUME_STEP) as u8;
        }),
        (
            check("Iniciar con Windows", autostart::is_enabled()),
            |_, on| {
                if let Err(error) = autostart::set_enabled(on != 0) {
                    win32::show_warning(format!(
                        "No se pudo cambiar el inicio automático.\n\n{error}"
                    ));
                }
            },
        ),
    ]
}

fn time_at(position: u32) -> u32 {
    TIMES[(position as usize).min(TIMES.len() - 1)]
}

/// La posición del tiempo más parecido, por si el archivo guardado tiene otro.
fn nearest_time(seconds: u32) -> u32 {
    (0..TIMES.len() as u32)
        .min_by_key(|position| time_at(*position).abs_diff(seconds))
        .unwrap_or(0)
}

fn describe_time(seconds: u32) -> String {
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes, 0) => format!("{minutes} min"),
        (minutes, seconds) => format!("{minutes} min {seconds} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_easy_to_read() {
        assert_eq!(describe_time(40), "40 s");
        assert_eq!(describe_time(90), "1 min 30 s");
        assert_eq!(describe_time(1800), "30 min");
    }

    #[test]
    fn every_time_keeps_its_place() {
        for seconds in TIMES {
            assert_eq!(time_at(nearest_time(seconds)), seconds);
        }
        assert_eq!(time_at(nearest_time(0)), 10);
        assert_eq!(time_at(nearest_time(u32::MAX)), 1800);
    }

    #[test]
    fn each_row_changes_only_its_own_value() {
        let defaults = Preferences::default();
        let mut edited = defaults.clone();
        // La última fila cambia el registro de Windows, no las preferencias.
        let rows = rows(&defaults);
        for (row, edit) in &rows[..rows.len() - 1] {
            let before = edited.clone();
            match row {
                Row::Heading(_) => continue,
                Row::Check { checked, .. } => edit(&mut edited, u32::from(!checked)),
                Row::Slider { position, .. } => edit(&mut edited, position - 1),
            }
            assert_ne!(edited, before);
        }
        assert_eq!(
            edited,
            Preferences {
                walks: false,
                walk_every: 90,
                tricks: false,
                trick_after: 120,
                trick_every: 30,
                talks: false,
                talk_every: 120,
                voice_volume: 95,
                music_volume: 70,
            }
        );
    }
}
