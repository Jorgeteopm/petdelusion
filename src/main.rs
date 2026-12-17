// Sin consola al abrir la versión final con doble clic.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod animations;
mod autostart;
mod behavior;
mod click_through;
mod desktop_window;
mod files;
mod gaze;
mod menu;
mod music;
mod pet;
mod preferences;
mod settings;
mod voice;
mod win32;

use bevy::prelude::*;
use bevy_vrm1::prelude::{VrmPlugin, VrmaPlugin};

/// Uso: `desktop-pet [personaje] [animación]`
fn main() -> AppExit {
    desktop_window::enable_transparent_swapchain();
    files::locate_assets();
    let settings = settings::Settings::load();

    App::new()
        .add_plugins(
            DefaultPlugins
                .set(desktop_window::window_plugin(settings.height))
                .set(desktop_window::render_plugin()),
        )
        .insert_resource(settings.preferences.clone())
        .insert_resource(settings)
        .add_plugins((VrmPlugin, VrmaPlugin))
        .add_plugins((
            desktop_window::DesktopWindowPlugin,
            click_through::ClickThroughPlugin,
            pet::PetPlugin,
            gaze::GazePlugin,
            animations::AnimationsPlugin,
            menu::MenuPlugin,
            preferences::PreferencesPlugin,
            behavior::BehaviorPlugin,
            voice::VoicePlugin,
            music::MusicPlugin,
            settings::SettingsPlugin,
        ))
        .run()
}
