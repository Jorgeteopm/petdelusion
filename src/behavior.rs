//! Lo que hace el personaje por su cuenta: pasear y cambiar de animación.

use crate::animations::{AnimationCommand, Animations};
use crate::menu::OpenMenu;
use crate::music::Music;
use crate::pet::{Gait, Pet};
use crate::settings::Settings;
use crate::win32;
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use bevy::window::{CursorOptions, Monitor, PrimaryWindow, RawHandleWrapper, WindowPosition};
use std::ops::Range;

/// Segundos entre un paseo y otro.
const WALK_EVERY: Range<f32> = 60.0..180.0;
/// Segundos sin interacción antes de cambiar de animación.
const TRICK_AFTER: Range<f32> = 120.0..240.0;
/// Segundos entre una animación y la siguiente mientras sigue sin haber interacción.
const NEXT_TRICK_AFTER: f32 = 40.0;

// Medidas en proporción al alto de la ventana, para que valgan a cualquier tamaño.
const SPEED: f32 = 0.11;
const WALK_DISTANCE: Range<f32> = 0.35..1.2;
/// Mitad del ancho visible del personaje; la ventana es más ancha que él.
const HALF_WIDTH: f32 = 0.26;

pub struct BehaviorPlugin;

impl Plugin for BehaviorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Behavior>()
            .add_systems(Update, (notice_user, start_something, walk).chain());
    }
}

#[derive(Resource)]
pub struct Behavior {
    pub walks: bool,
    pub tricks: bool,
    /// Reposo forzado: no pasea ni cambia de animación por su cuenta.
    pub stays: bool,
    until_walk: f32,
    until_trick: f32,
    walk: Option<Walk>,
}

struct Walk {
    /// Centro de la ventana, en píxeles físicos del escritorio.
    x: f32,
    target: f32,
    top: i32,
}

impl FromWorld for Behavior {
    fn from_world(world: &mut World) -> Self {
        let settings = world.resource::<Settings>();
        Self {
            walks: settings.walks,
            tricks: settings.tricks,
            stays: settings.stays,
            until_walk: random(WALK_EVERY),
            until_trick: random(TRICK_AFTER),
            walk: None,
        }
    }
}

impl Behavior {
    pub fn is_walking(&self) -> bool {
        self.walk.is_some()
    }
}

/// Cualquier interacción lo detiene y reinicia la espera. Pedirle una animación lo
/// saca del reposo forzado.
fn notice_user(
    buttons: Res<ButtonInput<MouseButton>>,
    mut wheel: MessageReader<MouseWheel>,
    mut requests: MessageReader<AnimationCommand>,
    menu: Res<OpenMenu>,
    cursor: Single<&CursorOptions, With<PrimaryWindow>>,
    mut behavior: ResMut<Behavior>,
) {
    let scrolled = wheel.read().count() > 0;
    let touched = scrolled || menu.is_open() || buttons.get_pressed().next().is_some();
    if touched {
        behavior.until_walk = random(WALK_EVERY);
        behavior.until_trick = random(TRICK_AFTER);
    }
    let asked = requests.read().any(|request| {
        matches!(
            request,
            AnimationCommand::Play(_) | AnimationCommand::Import(_)
        )
    });
    if asked {
        behavior.stays = false;
    }
    // `hit_test` indica que el cursor está sobre la silueta.
    if touched || cursor.hit_test || !behavior.walks || behavior.stays {
        behavior.walk = None;
    }
}

fn start_something(
    time: Res<Time>,
    animations: Res<Animations>,
    menu: Res<OpenMenu>,
    music: Res<Music>,
    pets: Query<(), With<Pet>>,
    window: Single<(&Window, &RawHandleWrapper, &CursorOptions), With<PrimaryWindow>>,
    monitors: Query<&Monitor>,
    mut behavior: ResMut<Behavior>,
    mut commands: MessageWriter<AnimationCommand>,
) {
    if behavior.stays || menu.is_open() || behavior.is_walking() || pets.is_empty() {
        return;
    }

    if behavior.tricks {
        behavior.until_trick -= time.delta_secs();
        if behavior.until_trick <= 0.0 {
            behavior.until_trick = NEXT_TRICK_AFTER;
            if let Some(trick) = pick_other(animations.names(), animations.current()) {
                info!("Cambia por su cuenta a: {trick}");
                commands.write(AnimationCommand::Play(trick));
                return;
            }
        }
    }

    let (window, handle, cursor) = *window;
    // Un paseo cortaría la música a la mitad.
    if behavior.walks && !cursor.hit_test && !music.is_playing() {
        behavior.until_walk -= time.delta_secs();
        if behavior.until_walk <= 0.0 {
            behavior.until_walk = random(WALK_EVERY);
            behavior.walk = plan_walk(window, handle, &monitors);
        }
    }
}

fn plan_walk(
    window: &Window,
    handle: &RawHandleWrapper,
    monitors: &Query<&Monitor>,
) -> Option<Walk> {
    let origin = win32::window_origin(handle)?;
    let size = window.resolution.physical_size().as_ivec2();
    let feet = origin + IVec2::new(size.x / 2, size.y - 1);
    let (left, right) = monitors.iter().find_map(|monitor| {
        let low = monitor.physical_position;
        let high = low + monitor.physical_size().as_ivec2();
        (feet.cmpge(low).all() && feet.cmplt(high).all()).then_some((low.x as f32, high.x as f32))
    })?;
    let unit = size.y as f32;
    let x = feet.x as f32;
    let room = left + unit * HALF_WIDTH..right - unit * HALF_WIDTH;
    let target = pick_target(x, room, random(WALK_DISTANCE) * unit, fastrand::bool())?;
    info!("Paseo de {x:.0} a {target:.0}");
    Some(Walk {
        x,
        target,
        top: origin.y,
    })
}

/// Avanza y le indica al cuerpo hacia dónde caminar.
fn walk(
    time: Res<Time>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut behavior: ResMut<Behavior>,
    mut gait: ResMut<Gait>,
    mut animations: MessageWriter<AnimationCommand>,
    mut was_walking: Local<bool>,
) {
    // La animación se aparta mientras camina y después continúa.
    if behavior.is_walking() != *was_walking {
        *was_walking = behavior.is_walking();
        animations.write(if *was_walking {
            AnimationCommand::Pause
        } else {
            AnimationCommand::Resume
        });
    }
    let Some(walk) = behavior.walk.as_mut() else {
        gait.direction = 0.0;
        return;
    };
    let left_to_go = walk.target - walk.x;
    gait.direction = left_to_go.signum();
    // Acelera a medida que el cuerpo termina de girar.
    let size = window.resolution.physical_size().as_ivec2();
    let step = SPEED * size.y as f32 * gait.effort() * time.delta_secs();
    if step >= left_to_go.abs() {
        behavior.walk = None;
        return;
    }
    walk.x += step * gait.direction;
    let corner = IVec2::new(walk.x.round() as i32 - size.x / 2, walk.top);
    window.position = WindowPosition::At(corner);
}

pub fn random(range: Range<f32>) -> f32 {
    range.start + fastrand::f32() * (range.end - range.start)
}

/// Elige al azar una distinta de la actual, salvo que sea la única.
pub fn pick_other(mut names: Vec<String>, current: Option<&str>) -> Option<String> {
    if names.len() > 1 {
        names.retain(|name| Some(name.as_str()) != current);
    }
    fastrand::choice(names)
}

/// Destino a cierta distancia dentro de `room`. Si no cabe hacia el lado preferido
/// va hacia el otro, y si no cabe hacia ninguno se queda donde está.
fn pick_target(x: f32, room: Range<f32>, distance: f32, prefer_right: bool) -> Option<f32> {
    let side = if prefer_right { distance } else { -distance };
    [x + side, x - side]
        .into_iter()
        .find(|target| room.contains(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_stay_on_the_screen() {
        assert_eq!(pick_target(500.0, 100.0..900.0, 200.0, true), Some(700.0));
        assert_eq!(pick_target(500.0, 100.0..900.0, 200.0, false), Some(300.0));
        assert_eq!(pick_target(850.0, 100.0..900.0, 200.0, true), Some(650.0));
        assert_eq!(pick_target(500.0, 400.0..600.0, 200.0, true), None);
    }

    #[test]
    fn a_walk_brings_it_back_from_outside_the_screen() {
        assert_eq!(pick_target(50.0, 100.0..900.0, 200.0, false), Some(250.0));
    }

    #[test]
    fn tricks_change_the_current_animation() {
        let names = || vec!["a".to_owned(), "b".to_owned()];
        for _ in 0..20 {
            assert_eq!(pick_other(names(), Some("a")).as_deref(), Some("b"));
        }
        assert_eq!(
            pick_other(vec!["a".into()], Some("a")).as_deref(),
            Some("a")
        );
        assert_eq!(pick_other(Vec::new(), None), None);
    }
}
