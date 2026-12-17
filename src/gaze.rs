//! En reposo, el personaje sigue el cursor con la cabeza y el torso.
//!
//! `LookAt::Cursor` solo conoce el cursor cuando está dentro de la ventana, así que
//! aquí se calcula para todo el escritorio y los ojos miran al mismo punto.

use crate::animations::Animations;
use crate::behavior::Behavior;
use crate::pet::{PetBone, in_bone_space};
use crate::win32;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, RawHandleWrapper};
use bevy_vrm1::prelude::*;

/// A qué distancia de la cara se imagina el cursor, en proporción a la distancia de
/// la cámara. Cuanto menor es, más gira el personaje.
const DEPTH: f32 = 0.25;
/// Giro máximo hacia los lados y hacia arriba o abajo, en radianes.
const MAX_YAW: f32 = 1.0;
const MAX_PITCH: f32 = 0.45;
/// Rapidez con la que sigue al cursor.
const RATE: f32 = 6.0;

pub struct GazePlugin;

impl Plugin for GazePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Gaze>()
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn((CursorPoint, Transform::default()));
            })
            .add_systems(Update, follow_cursor);
    }
}

/// El lugar de la escena donde está el cursor.
#[derive(Component)]
pub struct CursorPoint;

/// Hacia dónde mira, ya suavizado. Vale cero si mira al frente.
#[derive(Resource, Default)]
pub struct Gaze {
    yaw: f32,
    pitch: f32,
}

fn follow_cursor(
    time: Res<Time>,
    animations: Res<Animations>,
    behavior: Res<Behavior>,
    window: Single<(&Window, &RawHandleWrapper), With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera3d>>,
    bones: Query<(&VrmBone, &RestGlobalTransform), With<PetBone>>,
    mut point: Single<&mut Transform, With<CursorPoint>>,
    mut gaze: ResMut<Gaze>,
) {
    let (window, handle) = *window;
    let (camera, camera_transform) = *camera;
    let mut target = Vec2::ZERO;
    if let Some(face) = face_position(&bones)
        && let Some(cursor) = win32::cursor_in_window(handle)
        && let Ok(ray) = camera.viewport_to_world(
            camera_transform,
            cursor.as_vec2() / window.resolution.scale_factor(),
        )
        && let Some(touched) =
            ray.plane_intersection_point(face, InfinitePlane3d::new(camera_transform.back()))
    {
        let depth = DEPTH * (camera_transform.translation().z - face.z);
        point.translation = touched + Vec3::Z * depth;
        // Una animación o un paseo ya deciden hacia dónde mira el cuerpo.
        if animations.current().is_none() && !behavior.is_walking() {
            let offset = touched - face;
            target.x = offset.x.atan2(depth).clamp(-MAX_YAW, MAX_YAW);
            target.y = offset.y.atan2(depth).clamp(-MAX_PITCH, MAX_PITCH);
        }
    }
    gaze.yaw.smooth_nudge(&target.x, RATE, time.delta_secs());
    gaze.pitch.smooth_nudge(&target.y, RATE, time.delta_secs());
}

/// El punto entre los ojos en la pose original, que no cambia al girar la cabeza.
/// Si el modelo no tiene ojos, usa la base de la cabeza.
fn face_position(bones: &Query<(&VrmBone, &RestGlobalTransform), With<PetBone>>) -> Option<Vec3> {
    let find = |name: &str| {
        bones
            .iter()
            .find(|(bone, _)| bone.0 == name)
            .map(|(_, rest)| rest.translation())
    };
    match (find("leftEye"), find("rightEye")) {
        (Some(left), Some(right)) => Some(left.midpoint(right)),
        _ => find("head"),
    }
}

/// Reparte el giro entre la cabeza y el torso. Se suma a la pose ya mezclada.
pub fn look_pose(
    gaze: Res<Gaze>,
    mut bones: Query<(&VrmBone, &mut Transform, &RestGlobalTransform), With<PetBone>>,
) {
    if gaze.yaw.abs().max(gaze.pitch.abs()) < 0.001 {
        return;
    }
    for (bone, mut transform, rest_global) in &mut bones {
        let (yaw, pitch) = match bone.0.as_str() {
            "head" => (0.5, 0.7),
            "neck" => (0.2, 0.3),
            "chest" => (0.2, 0.0),
            "spine" => (0.1, 0.0),
            _ => continue,
        };
        // El modelo mira hacia +Z: un giro positivo en X le baja la cabeza.
        let rotation =
            Quat::from_rotation_y(yaw * gaze.yaw) * Quat::from_rotation_x(-pitch * gaze.pitch);
        transform.rotation *= in_bone_space(rotation, rest_global.rotation());
    }
}
