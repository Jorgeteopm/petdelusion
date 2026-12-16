//! Deja pasar los clics por las zonas transparentes de la ventana.
//!
//! La silueta sale de la transparencia del último cuadro dibujado: es exacta,
//! sigue a las animaciones y no depende de cuántos triángulos tenga el modelo.

use crate::win32;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::{CursorOptions, PrimaryWindow, RawHandleWrapper};

/// Cada cuánto se actualiza la silueta mientras el cursor está sobre la ventana.
const REFRESH_SECONDS: f32 = 0.08;
/// Si una captura no llega en este tiempo, se pide otra.
const CAPTURE_TIMEOUT: f32 = 1.0;
/// Opacidad mínima para contar como parte del personaje.
const SOLID_ALPHA: u8 = 32;
/// Margen alrededor del borde, en píxeles, para que sea fácil de agarrar.
const GRAB_MARGIN: i32 = 4;

pub struct ClickThroughPlugin;

impl Plugin for ClickThroughPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Silhouette>()
            .add_systems(Update, (refresh_silhouette, update_hit_test).chain());
    }
}

#[derive(Resource, Default)]
struct Silhouette {
    alpha: Vec<u8>,
    size: IVec2,
    capturing: bool,
    age: f32,
}

impl Silhouette {
    fn contains(&self, point: IVec2) -> bool {
        let low = (point - GRAB_MARGIN).max(IVec2::ZERO);
        let high = (point + GRAB_MARGIN).min(self.size - 1);
        (low.y..=high.y).any(|y| {
            (low.x..=high.x).any(|x| self.alpha[(y * self.size.x + x) as usize] >= SOLID_ALPHA)
        })
    }
}

fn refresh_silhouette(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut silhouette: ResMut<Silhouette>,
    window: Single<(&Window, &RawHandleWrapper), With<PrimaryWindow>>,
) {
    let (window, handle) = *window;
    silhouette.age += time.delta_secs();
    let wait = if silhouette.capturing {
        CAPTURE_TIMEOUT
    } else {
        REFRESH_SECONDS
    };
    let size = window.resolution.physical_size().as_ivec2();
    let hovered = win32::cursor_in_window(handle)
        .is_some_and(|cursor| cursor.cmpge(IVec2::ZERO).all() && cursor.cmplt(size).all());
    if !hovered || silhouette.age < wait {
        return;
    }
    silhouette.capturing = true;
    silhouette.age = 0.0;
    commands
        .spawn(Screenshot::primary_window())
        .observe(store_silhouette);
}

fn store_silhouette(capture: On<ScreenshotCaptured>, mut silhouette: ResMut<Silhouette>) {
    silhouette.capturing = false;
    let Some(pixels) = capture.image.data.as_ref() else {
        return;
    };
    // Tanto en RGBA como en BGRA la opacidad es el cuarto byte.
    silhouette.alpha = pixels
        .as_chunks()
        .0
        .iter()
        .map(|[_, _, _, alpha]| *alpha)
        .collect();
    silhouette.size = capture.image.size().as_ivec2();
    if silhouette.alpha.len() as i32 != silhouette.size.element_product() {
        warn_once!("Formato de captura inesperado; los clics no atravesarán la ventana");
        silhouette.alpha = vec![u8::MAX; silhouette.size.element_product() as usize];
    }
}

fn update_hit_test(
    silhouette: Res<Silhouette>,
    window: Single<(&RawHandleWrapper, &mut CursorOptions), With<PrimaryWindow>>,
) {
    // Cambiarlo a mitad de un clic o un arrastre lo interrumpiría.
    if win32::mouse_button_down() {
        return;
    }
    let (handle, mut cursor_options) = window.into_inner();
    let solid = win32::cursor_in_window(handle).is_some_and(|cursor| silhouette.contains(cursor));
    if cursor_options.hit_test != solid {
        cursor_options.hit_test = solid;
    }
}
