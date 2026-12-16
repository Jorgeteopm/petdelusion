//! Menú del clic derecho.

use crate::animations::{AnimationCommand, Animations, animation_names};
use crate::autostart;
use crate::behavior::Behavior;
use crate::pet::{Characters, ShowCharacter, character_names};
use crate::win32::{self, MenuItem};
use bevy::prelude::*;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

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
    ToggleWalks,
    ToggleTricks,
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
    mut menu: ResMut<OpenMenu>,
) {
    if !buttons.just_released(MouseButton::Right) || menu.0.is_some() {
        return;
    }
    let items = menu_items(&characters, &animations, &behavior);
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
        Ok(MenuChoice::ToggleWalks) => behavior.walks = !behavior.walks,
        Ok(MenuChoice::ToggleTricks) => behavior.tricks = !behavior.tricks,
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
) -> Vec<MenuItem<MenuChoice>> {
    let action = |label: &str, checked, value| MenuItem::Action {
        label: label.into(),
        checked,
        value,
    };
    let current = animations.current();
    let mut list: Vec<_> = animation_names()
        .into_iter()
        .map(|name| MenuItem::Action {
            label: display_name(&name),
            checked: current == Some(name.as_str()),
            value: MenuChoice::Animation(AnimationCommand::Play(name)),
        })
        .collect();
    if !list.is_empty() {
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

    vec![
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
        action(
            "Iniciar con Windows",
            autostart::is_enabled(),
            MenuChoice::ToggleAutostart,
        ),
        action("Salir", false, MenuChoice::Quit),
    ]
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
