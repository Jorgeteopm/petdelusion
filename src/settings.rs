//! Recuerda cómo quedó la mascota entre una sesión y otra.

use crate::animations::Animations;
use crate::behavior::Behavior;
use crate::desktop_window;
use crate::pet::Characters;
use crate::preferences::Preferences;
use crate::win32;
use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

const SAVE_INTERVAL: Duration = Duration::from_secs(1);

pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        // Se guarda también mientras está abierta, por si Windows se apaga.
        app.add_systems(
            Last,
            save_changes.run_if(on_timer(SAVE_INTERVAL).or_else(on_message::<AppExit>)),
        );
    }
}

#[derive(Resource, Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub character: String,
    pub animation: Option<String>,
    pub repeat: bool,
    /// Se queda en reposo, sin pasear ni cambiar de animación.
    pub stays: bool,
    #[serde(flatten)]
    pub preferences: Preferences,
    /// Alto de la ventana, en píxeles lógicos.
    pub height: f32,
    /// Punto del escritorio donde están los pies, en píxeles físicos.
    pub feet: Option<IVec2>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            character: "bryan".into(),
            animation: None,
            repeat: true,
            stays: false,
            preferences: Preferences::default(),
            height: desktop_window::DEFAULT_HEIGHT,
            feet: None,
        }
    }
}

impl Settings {
    /// Lo guardado la última vez, salvo lo que se pida por argumentos.
    pub fn load() -> Self {
        let mut settings = file().map_or_else(Self::default, |path| Self::read(&path));
        let mut arguments = std::env::args().skip(1);
        if let Some(character) = arguments.next() {
            settings.character = character;
        }
        if let Some(animation) = arguments.next() {
            settings.animation = Some(animation);
            settings.stays = false;
        }
        settings
    }

    /// Un archivo ausente o dañado equivale a empezar de cero.
    fn read(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // Se reemplaza de una vez para no dejar un archivo a medias.
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }
}

fn file() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("APPDATA")?);
    Some(folder.join("DesktopPet").join("settings.json"))
}

fn save_changes(
    mut saved: ResMut<Settings>,
    characters: Res<Characters>,
    animations: Res<Animations>,
    behavior: Res<Behavior>,
    preferences: Res<Preferences>,
    window: Single<(&Window, &RawHandleWrapper), With<PrimaryWindow>>,
) {
    let (window, handle) = *window;
    let size = window.resolution.physical_size().as_ivec2();
    let current = Settings {
        character: characters.chosen().unwrap_or(&saved.character).to_owned(),
        animation: animations.current().map(ToOwned::to_owned),
        repeat: animations.repeat,
        stays: behavior.stays,
        preferences: preferences.clone(),
        height: window.height(),
        feet: win32::window_origin(handle)
            .map(|origin| origin + IVec2::new(size.x / 2, size.y))
            .or(saved.feet),
    };
    // Durante un paseo la posición cambia sin parar: se guarda al terminar.
    if current == *saved || behavior.is_walking() {
        return;
    }
    if let Some(path) = file()
        && let Err(error) = current.write(&path)
    {
        warn_once!("No se pudo guardar la configuración: {error}");
    }
    *saved = current;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_file(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("desktop-pet-{name}-{}", std::process::id()))
            .join("settings.json")
    }

    #[test]
    fn settings_survive_a_restart() {
        let path = temporary_file("settings");
        let settings = Settings {
            character: "leon9".into(),
            animation: Some("samba".into()),
            repeat: false,
            stays: true,
            preferences: Preferences {
                walks: false,
                talk_every: 600,
                music_volume: 0,
                ..default()
            },
            height: 512.5,
            feet: Some(IVec2::new(-300, 900)),
        };
        settings.write(&path).unwrap();
        settings.write(&path).unwrap();
        assert_eq!(Settings::read(&path), settings);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn damaged_or_partial_files_fall_back_to_defaults() {
        let path = temporary_file("damaged");
        assert_eq!(Settings::read(&path), Settings::default());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ roto").unwrap();
        assert_eq!(Settings::read(&path), Settings::default());
        // También lo que guardó una versión anterior, sin los tiempos.
        fs::write(&path, r#"{"character":"ashley","walks":false}"#).unwrap();
        let partial = Settings {
            character: "ashley".into(),
            preferences: Preferences {
                walks: false,
                ..default()
            },
            ..default()
        };
        assert_eq!(Settings::read(&path), partial);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
