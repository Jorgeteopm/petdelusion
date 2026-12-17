//! Menú del clic derecho.

use crate::animations::{AnimationCommand, Animations, general_names, short_name};
use crate::autostart;
use crate::behavior::Behavior;
use crate::music::Music;
use crate::pet::{Characters, ShowCharacter, character_names};
use crate::voice::{SaySomething, Voice, phrase_names};
use crate::win32::{self, MenuItem};
use bevy::prelude::*;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Los volúmenes que se pueden elegir.
const VOLUMES: [u8; 7] = [100, 75, 50, 35, 20, 10, 0];

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<OpenMenu>()
            .add_systems(Update, (open_menu, read_menu).chain());
    }
}

#[derive(Clone)]
enum MenuChoice {
    Character(ShowCharacter),
    Animation(AnimationCommand),
    ImportAnimation,
    ToggleStay,
    ToggleWalks,
    ToggleTricks,
    ToggleTalks,
    VoiceVolume(u8),
    MusicVolume(u8),
    SaySomething,
    ToggleAutostart,
    Quit,
}

/// Respuesta pendiente del menú abierto, si hay uno.
#[derive(Resource, Default)]
pub struct OpenMenu(Option<Mutex<Receiver<MenuChoice>>>);

impl OpenMenu {
    pub fn is_open(&self) -> bool {
        self.0.is_some()
    }
}

/// El menú corre en su propio hilo para que el personaje no se congele.
fn open_menu(
    buttons: Res<ButtonInput<MouseButton>>,
    characters: Res<Characters>,
    animations: Res<Animations>,
    behavior: Res<Behavior>,
    voice: Res<Voice>,
    music: Res<Music>,
    mut menu: ResMut<OpenMenu>,
) {
    if !buttons.just_released(MouseButton::Right) || menu.0.is_some() {
        return;
    }
    let items = menu_items(&characters, &animations, &behavior, &voice, &music);
    let (sender, receiver) = channel();
    menu.0 = Some(Mutex::new(receiver));
    std::thread::spawn(move || {
        let choice = match win32::popup_menu(items) {
            Ok(Some(MenuChoice::ImportAnimation)) => win32::pick_animation_file()
                .map(|path| MenuChoice::Animation(AnimationCommand::Import(path))),
            Ok(choice) => choice,
            Err(error) => {
                error!("No se pudo abrir el menú: {error}");
                None
            }
        };
        if let Some(choice) = choice {
            let _ = sender.send(choice);
        }
    });
}

fn read_menu(
    mut menu: ResMut<OpenMenu>,
    mut characters: MessageWriter<ShowCharacter>,
    mut animations: MessageWriter<AnimationCommand>,
    mut behavior: ResMut<Behavior>,
    mut voice: ResMut<Voice>,
    mut music: ResMut<Music>,
    mut phrases: MessageWriter<SaySomething>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(receiver) = menu.0.as_mut() else {
        return;
    };
    let Ok(receiver) = receiver.get_mut() else {
        return;
    };
    match receiver.try_recv() {
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => {}
        Ok(MenuChoice::Character(request)) => {
            characters.write(request);
        }
        Ok(MenuChoice::ToggleStay) => {
            behavior.stays = !behavior.stays;
            if behavior.stays {
                animations.write(AnimationCommand::Rest);
            }
        }
        Ok(MenuChoice::ToggleWalks) => behavior.walks = !behavior.walks,
        Ok(MenuChoice::ToggleTricks) => behavior.tricks = !behavior.tricks,
        Ok(MenuChoice::ToggleTalks) => voice.talks = !voice.talks,
        Ok(MenuChoice::VoiceVolume(volume)) => voice.volume = volume,
        Ok(MenuChoice::MusicVolume(volume)) => music.volume = volume,
        Ok(MenuChoice::SaySomething) => {
            phrases.write(SaySomething);
        }
        Ok(MenuChoice::ToggleAutostart) => {
            if let Err(error) = autostart::toggle() {
                win32::show_warning(format!(
                    "No se pudo cambiar el inicio automático.\n\n{error}"
                ));
            }
        }
        Ok(MenuChoice::Animation(command)) => {
            animations.write(command);
        }
        Ok(MenuChoice::Quit) => {
            exit.write(AppExit::Success);
        }
        Ok(MenuChoice::ImportAnimation) => unreachable!("se resuelve en el hilo del menú"),
    }
    menu.0 = None;
}

fn menu_items(
    characters: &Characters,
    animations: &Animations,
    behavior: &Behavior,
    voice: &Voice,
    music: &Music,
) -> Vec<MenuItem<MenuChoice>> {
    let action = |label: &str, checked, value| MenuItem::Action {
        label: label.into(),
        checked,
        value,
    };
    let current = animations.current();
    let mut list = Vec::new();
    // Primero las que solo tiene este personaje.
    for names in [animations.own_names(), general_names()] {
        if names.is_empty() {
            continue;
        }
        list.extend(names.into_iter().map(|name| MenuItem::Action {
            label: display_name(short_name(&name)),
            checked: current == Some(name.as_str()),
            value: MenuChoice::Animation(AnimationCommand::Play(name)),
        }));
        list.push(MenuItem::Separator);
    }
    list.push(action("Importar…", false, MenuChoice::ImportAnimation));

    let chosen = characters.chosen();
    let cast = character_names()
        .into_iter()
        .map(|name| {
            let checked = chosen == Some(name.as_str());
            let mut label = display_name(&name);
            if checked && characters.is_loading() {
                label += " (cargando…)";
            }
            MenuItem::Action {
                label,
                checked,
                value: MenuChoice::Character(ShowCharacter(name)),
            }
        })
        .collect();

    let mut items = vec![
        MenuItem::Submenu {
            label: "Personajes".into(),
            items: cast,
        },
        MenuItem::Submenu {
            label: "Animaciones".into(),
            items: list,
        },
        action(
            "Reposo",
            current.is_none(),
            MenuChoice::Animation(AnimationCommand::Rest),
        ),
        action("Forzar reposo", behavior.stays, MenuChoice::ToggleStay),
        action(
            "Repetir animación",
            animations.repeat,
            MenuChoice::Animation(AnimationCommand::ToggleRepeat),
        ),
        MenuItem::Separator,
        action(
            "Pasear por la pantalla",
            behavior.walks,
            MenuChoice::ToggleWalks,
        ),
        action(
            "Cambiar de animación solo",
            behavior.tricks,
            MenuChoice::ToggleTricks,
        ),
    ];
    // Solo los personajes que tienen frases pueden hablar.
    if chosen.is_some_and(|name| !phrase_names(name).is_empty()) {
        items.extend([
            action(
                "Hablar de vez en cuando",
                voice.talks,
                MenuChoice::ToggleTalks,
            ),
            action("Decir algo ahora", false, MenuChoice::SaySomething),
        ]);
    }
    items.extend([
        MenuItem::Submenu {
            label: "Volumen".into(),
            items: vec![
                volume_menu("Música", music.volume, MenuChoice::MusicVolume),
                volume_menu("Frases", voice.volume, MenuChoice::VoiceVolume),
            ],
        },
        MenuItem::Separator,
        action(
            "Iniciar con Windows",
            autostart::is_enabled(),
            MenuChoice::ToggleAutostart,
        ),
        action("Salir", false, MenuChoice::Quit),
    ]);
    items
}

fn volume_menu(label: &str, current: u8, choice: fn(u8) -> MenuChoice) -> MenuItem<MenuChoice> {
    let items = VOLUMES
        .into_iter()
        .map(|volume| MenuItem::Action {
            label: match volume {
                0 => "Silencio".into(),
                _ => format!("{volume} %"),
            },
            checked: volume == current,
            value: choice(volume),
        })
        .collect();
    MenuItem::Submenu {
        label: label.into(),
        items,
    }
}

/// `wave-with-both-hands` → `Wave with both hands`
fn display_name(name: &str) -> String {
    let text = name.replace(['-', '_'], " ");
    let mut letters = text.chars();
    match letters.next() {
        // En los menús de Windows, `&` marca un atajo y hay que duplicarlo.
        Some(first) => {
            (first.to_uppercase().collect::<String>() + letters.as_str()).replace('&', "&&")
        }
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::display_name;

    #[test]
    fn file_names_become_readable_labels() {
        assert_eq!(display_name("wave-with-both-hands"), "Wave with both hands");
        assert_eq!(display_name("ñandú_loco"), "Ñandú loco");
        assert_eq!(display_name("rock&roll"), "Rock&&roll");
    }
}
