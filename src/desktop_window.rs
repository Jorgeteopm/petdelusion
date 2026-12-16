//! Ventana sin bordes ni fondo que flota sobre el escritorio.

use crate::settings::Settings;
use crate::win32;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{Backends, InstanceFlags, WgpuSettings};
use bevy::window::{
    CompositeAlphaMode, Monitor, PrimaryMonitor, PrimaryWindow, RawHandleWrapper, WindowLevel,
    WindowPlugin, WindowPosition,
};

/// Es más grande que el personaje para que quepan los bailes; lo que sobra es
/// transparente y deja pasar los clics.
pub const DEFAULT_HEIGHT: f32 = 720.0;
const ASPECT: f32 = 680.0 / 720.0;
const MIN_HEIGHT: f32 = 240.0;
const MAX_HEIGHT: f32 = 1600.0;
/// Cambio de tamaño por cada paso de la rueda.
const ZOOM_STEP: f32 = 1.08;
/// Equivalencia para paneles táctiles, que reportan píxeles en lugar de pasos.
const PIXELS_PER_STEP: f32 = 100.0;
/// Espacio para la barra de tareas, en píxeles lógicos.
const TASKBAR: f32 = 48.0;

/// En Windows, DX12 solo admite ventanas transparentes si presenta a través de
/// DirectComposition, y Bevy solo expone esa opción como variable de entorno.
pub fn enable_transparent_swapchain() {
    const KEY: &str = "WGPU_DX12_PRESENTATION_SYSTEM";
    if std::env::var_os(KEY).is_none() {
        // SAFETY: se llama al inicio de `main`, antes de crear otros hilos.
        unsafe { std::env::set_var(KEY, "Visual") };
    }
}

pub fn window_plugin(height: f32) -> WindowPlugin {
    let height = height.clamp(MIN_HEIGHT, MAX_HEIGHT);
    let size = Vec2::new(height * ASPECT, height);
    WindowPlugin {
        primary_window: Some(Window {
            title: "Desktop Pet".into(),
            resolution: size.round().as_uvec2().into(),
            transparent: true,
            composite_alpha_mode: CompositeAlphaMode::PreMultiplied,
            decorations: false,
            has_shadow: false,
            resizable: false,
            window_level: WindowLevel::AlwaysOnTop,
            ..default()
        }),
        ..default()
    }
}

pub fn render_plugin() -> RenderPlugin {
    let mut settings = WgpuSettings {
        backends: Some(Backends::DX12),
        ..default()
    };
    // El compilador de shaders que trae Windows (FXC) falla al optimizar los de
    // Bevy y cierra la versión final al arrancar; `DEBUG` omite esa optimización.
    settings.instance_flags |= InstanceFlags::DEBUG;
    RenderPlugin {
        render_creation: settings.into(),
        ..default()
    }
}

pub struct DesktopWindowPlugin;

impl Plugin for DesktopWindowPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::NONE)).add_systems(
            Update,
            (place_window, drag_window, resize_with_wheel, quit_on_escape),
        );
    }
}

/// Devuelve la ventana a donde estaba la última vez. Si ese lugar ya no existe,
/// por ejemplo al desconectar un monitor, usa la esquina inferior derecha.
fn place_window(
    mut placed: Local<bool>,
    settings: Res<Settings>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    monitors: Query<&Monitor>,
    primary: Single<&Monitor, With<PrimaryMonitor>>,
) {
    if *placed {
        return;
    }
    *placed = true;
    let size = window.resolution.physical_size().as_ivec2();
    let bounds = |monitor: &Monitor| {
        let low = monitor.physical_position;
        (low, low + monitor.physical_size().as_ivec2())
    };
    let remembered = settings.feet.filter(|feet| {
        monitors.iter().any(|monitor| {
            let (low, high) = bounds(monitor);
            feet.cmpge(low).all() && feet.cmple(high).all()
        })
    });
    let feet = remembered.unwrap_or_else(|| {
        let taskbar = (TASKBAR * window.scale_factor()) as i32;
        bounds(&primary).1 - IVec2::new(size.x / 2, taskbar)
    });
    window.position = WindowPosition::At(feet - IVec2::new(size.x / 2, size.y));
}

fn drag_window(
    buttons: Res<ButtonInput<MouseButton>>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
) {
    if buttons.just_pressed(MouseButton::Left) {
        window.start_drag_move();
    }
}

/// Cambia el tamaño manteniendo los pies del personaje en su sitio.
fn resize_with_wheel(
    mut wheel: MessageReader<MouseWheel>,
    window: Single<(&mut Window, &RawHandleWrapper), With<PrimaryWindow>>,
) {
    let steps: f32 = wheel
        .read()
        .map(|event| match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / PIXELS_PER_STEP,
        })
        .sum();
    if steps == 0.0 {
        return;
    }
    let (mut window, handle) = window.into_inner();
    let Some(origin) = win32::window_origin(handle) else {
        return;
    };
    let old = window.resolution.physical_size().as_ivec2();
    let height = (window.height() * ZOOM_STEP.powf(steps)).clamp(MIN_HEIGHT, MAX_HEIGHT);
    window.resolution.set(height * ASPECT, height);
    let grown = window.resolution.physical_size().as_ivec2() - old;
    window.position = WindowPosition::At(origin - IVec2::new(grown.x / 2, grown.y));
}

fn quit_on_escape(keys: Res<ButtonInput<KeyCode>>, mut exit: MessageWriter<AppExit>) {
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}
