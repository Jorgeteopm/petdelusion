//! Carga del personaje, encuadre de la cámara, pose de reposo y mezcla de poses.

use crate::animations::Animations;
use crate::files;
use crate::gaze::{self, CursorPoint};
use crate::settings::Settings;
use crate::voice::Voice;
use crate::win32;
use bevy::animation::graph::AnimationNodeIndex;
use bevy::app::AnimationSystems;
use bevy::asset::{AssetPath, LoadState};
use bevy::camera::primitives::Aabb;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::gltf::Gltf;
use bevy::prelude::*;
use bevy_vrm1::prelude::*;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};

const FOLDER: &str = "models";
const EXTENSION: &str = "vrm";
const FOV: f32 = 0.35;
/// Espacio visible sobre la cabeza y bajo los pies, en proporción a la altura.
const HEAD_ROOM: f32 = 0.35;
const FOOT_ROOM: f32 = 0.08;
/// Ángulo con el que los brazos bajan desde la pose en T.
const ARM_DROP: f32 = 1.25;
const BREATH_SECONDS: f32 = 4.0;
/// Al caminar: cuánto gira hacia un lado, pasos por segundo y amplitud de cada gesto.
const WALK_TURN: f32 = 1.0;
const STEPS_PER_SECOND: f32 = 2.6;
const LEG_SWING: f32 = 0.6;
const ARM_SWING: f32 = 0.35;
const WADDLE: f32 = 0.07;
const BOUNCE: f32 = 0.012;
/// Rapidez con la que gira y empieza o deja de caminar.
const GAIT_RATE: f32 = 6.0;
/// Lo más que sube el cuerpo en un salto, en proporción a la altura, para que no se
/// salga de la ventana.
const MAX_RISE: f32 = 0.28;
/// Al hablar: cuánto cabecea y se ladea con la voz.
const TALK_NOD: f32 = 0.16;
const TALK_TILT: f32 = 0.08;
const TALK_TILT_SPEED: f32 = 5.0;
/// Duración de la mezcla al cambiar de animación o repetirla.
const BLEND_SECONDS: f32 = 0.35;

pub struct PetPlugin;

impl Plugin for PetPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Characters>()
            .init_resource::<Gait>()
            .add_message::<ShowCharacter>()
            .add_systems(Startup, (spawn_stage, load_first_character))
            .add_systems(
                Update,
                (
                    load_requested_character,
                    swap_when_loaded,
                    frame_pet,
                    collect_bones,
                    update_gait,
                    idle_pose,
                )
                    .chain(),
            )
            .add_systems(
                PostUpdate,
                (blend_poses, place_body, gaze::look_pose, talk_pose)
                    .chain()
                    .after(AnimationSystems)
                    .before(VrmSystemSets::Constraints),
            );
    }
}

/// El personaje que está en pantalla.
#[derive(Component)]
pub struct Pet;

/// La forma de caminar. `behavior` decide la dirección y el cuerpo la sigue.
#[derive(Resource, Default)]
pub struct Gait {
    /// -1 hacia la izquierda, 1 hacia la derecha y 0 si está quieto.
    pub direction: f32,
    /// La dirección suavizada: también indica cuánto se nota la caminata.
    facing: f32,
    phase: f32,
    /// Las piernas las mueve una animación propia del personaje.
    animated: bool,
}

impl Gait {
    /// De 0, quieto, a 1, caminando con todo el cuerpo hacia donde va.
    pub fn effort(&self) -> f32 {
        (self.facing * self.direction).clamp(0.0, 1.0)
    }
}

fn update_gait(time: Res<Time>, animations: Res<Animations>, mut gait: ResMut<Gait>) {
    gait.animated = animations.has_walk();
    let target = gait.direction;
    gait.facing
        .smooth_nudge(&target, GAIT_RATE, time.delta_secs());
    gait.phase = (gait.phase + time.delta_secs() * STEPS_PER_SECOND * PI) % TAU;
}

/// Pide cambiar al personaje `<nombre>.vrm` de `assets/models` o sus subcarpetas.
#[derive(Message, Clone)]
pub struct ShowCharacter(pub String);

#[derive(Resource, Default)]
pub struct Characters {
    current: Option<String>,
    /// El que se está cargando; el anterior sigue en pantalla mientras tanto.
    loading: Option<(String, Handle<Gltf>)>,
}

impl Characters {
    /// El último elegido, aunque todavía se esté cargando.
    pub fn chosen(&self) -> Option<&str> {
        let loading = self.loading.as_ref().map(|(name, _)| name);
        loading.or(self.current.as_ref()).map(String::as_str)
    }

    /// El que está en pantalla.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    fn load(&mut self, assets: &AssetServer, name: String) {
        // Si el archivo ya no está, la carga falla y se avisa.
        let path = character_file(&name)
            .unwrap_or_else(|| Path::new(FOLDER).join(format!("{name}.{EXTENSION}")));
        let model = assets.load(AssetPath::from_path_buf(path));
        self.loading = Some((name, model));
    }
}

/// Nombres de los personajes disponibles.
pub fn character_names() -> Vec<String> {
    files::find_names(FOLDER, EXTENSION)
}

/// El modelo de un personaje, relativo a `assets`.
fn character_file(name: &str) -> Option<PathBuf> {
    files::find_named(FOLDER, name, EXTENSION)
}

/// La carpeta propia de un personaje, relativa a `assets`: donde está su modelo o, si
/// está suelto en `assets/models`, la que lleve su nombre.
pub fn character_folder(name: &str) -> Option<PathBuf> {
    let folder = character_file(name)?.parent()?.to_owned();
    if folder != Path::new(FOLDER) {
        return Some(folder);
    }
    let folder = folder.join(name);
    files::folder("").join(&folder).is_dir().then_some(folder)
}

/// El personaje ya está encuadrado en la ventana.
#[derive(Component)]
struct Framed {
    height: f32,
}

/// Un hueso del personaje, con las poses necesarias para mezclar.
#[derive(Component)]
pub struct PetBone {
    /// La pose que se vio en el último cuadro, si ya hubo alguno.
    shown: Option<Transform>,
    /// La pose desde la que empezó la mezcla actual.
    from: Transform,
}

fn spawn_stage(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            fov: FOV,
            ..default()
        }),
        // Conserva los colores originales del modelo.
        Tonemapping::None,
        DebandDither::Disabled,
        Transform::from_xyz(0.0, 0.9, 5.5),
    ));
    commands.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// Carga el último personaje usado o, si ya no está, el primero que haya.
fn load_first_character(
    mut characters: ResMut<Characters>,
    settings: Res<Settings>,
    assets: Res<AssetServer>,
    mut exit: MessageWriter<AppExit>,
) {
    let names = character_names();
    let name = if names.contains(&settings.character) {
        Some(&settings.character)
    } else {
        names.first()
    };
    match name {
        Some(name) => characters.load(&assets, name.clone()),
        None => {
            win32::show_warning_and_wait(&format!(
                "No hay personajes .vrm en:\n{}",
                files::folder(FOLDER).display()
            ));
            exit.write(AppExit::error());
        }
    }
}

fn load_requested_character(
    mut requests: MessageReader<ShowCharacter>,
    mut characters: ResMut<Characters>,
    assets: Res<AssetServer>,
) {
    let Some(ShowCharacter(name)) = requests.read().last() else {
        return;
    };
    if characters.current.as_ref() == Some(name) {
        characters.loading = None;
    } else {
        characters.load(&assets, name.clone());
    }
}

/// Cambia al personaje nuevo cuando ya está completo en memoria.
fn swap_when_loaded(
    mut commands: Commands,
    mut characters: ResMut<Characters>,
    assets: Res<AssetServer>,
    pets: Query<Entity, With<Pet>>,
    cursor: Single<Entity, With<CursorPoint>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some((name, model)) = characters.loading.as_ref() else {
        return;
    };
    if let LoadState::Failed(error) = assets.load_state(model) {
        let message = format!("No se pudo cargar a «{name}».\n\n{error}");
        characters.loading = None;
        if characters.current.is_some() {
            win32::show_warning(message);
        } else {
            // Sin personaje no hay dónde hacer clic para salir.
            win32::show_warning_and_wait(&message);
            exit.write(AppExit::error());
        }
        return;
    }
    if !assets.is_loaded_with_dependencies(model) {
        return;
    }
    for pet in &pets {
        commands.entity(pet).despawn();
    }
    if let Some((name, model)) = characters.loading.take() {
        commands.spawn((
            Pet,
            VrmHandle(model),
            LookAt::Target(*cursor),
            // Se muestra cuando ya está encuadrado y en pose.
            Visibility::Hidden,
        ));
        characters.current = Some(name);
    }
}

/// Ajusta la cámara al tamaño real del modelo, que varía entre personajes.
fn frame_pet(
    mut commands: Commands,
    pets: Query<Entity, (With<Pet>, With<Initialized>, Without<Framed>)>,
    children: Query<&Children>,
    meshes: Query<(&Aabb, &GlobalTransform)>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    for pet in &pets {
        let corners = meshes
            .iter_many(children.iter_descendants(pet))
            .flatten()
            .flat_map(|(aabb, transform)| {
                let (low, high) = (Vec3::from(aabb.min()), Vec3::from(aabb.max()));
                (0..8).map(move |corner| {
                    let pick = BVec3::new(corner & 1 != 0, corner & 2 != 0, corner & 4 != 0);
                    transform.transform_point(Vec3::select(pick, high, low))
                })
            });
        let Some((low, high)) = corners.fold(None, |bounds, point| {
            let (low, high) = bounds.unwrap_or((point, point));
            Some((low.min(point), high.max(point)))
        }) else {
            continue; // Las mallas aún no tienen límites calculados.
        };
        let height = high.y - low.y;
        let bottom = low.y - height * FOOT_ROOM;
        let top = high.y + height * HEAD_ROOM;
        let distance = (top - bottom) * 0.5 / (FOV * 0.5).tan();
        // Se mide desde la cara frontal, que es la que más espacio ocupa en pantalla.
        camera.translation = Vec3::new(
            (low.x + high.x) * 0.5,
            (top + bottom) * 0.5,
            high.z + distance,
        );
        info!("Personaje listo: {height:.2} m de alto");
        commands
            .entity(pet)
            .insert((Framed { height }, Visibility::Inherited));
    }
}

fn collect_bones(
    mut commands: Commands,
    pets: Query<Entity, (With<Pet>, Added<Framed>)>,
    children: Query<&Children>,
    bones: Query<(Entity, &Transform), With<VrmBone>>,
) {
    for pet in &pets {
        for (bone, pose) in bones.iter_many(children.iter_descendants(pet)).flatten() {
            commands.entity(bone).insert(PetBone {
                shown: None,
                from: *pose,
            });
        }
    }
}

/// Brazos relajados, una respiración suave y, si toca, la caminata. Es la pose base
/// de cada cuadro: si hay una animación, esta la reemplaza en los huesos que mueve.
fn idle_pose(
    time: Res<Time>,
    gait: Res<Gait>,
    mut bones: Query<
        (
            &VrmBone,
            &mut Transform,
            &RestTransform,
            &RestGlobalTransform,
        ),
        With<PetBone>,
    >,
) {
    let breath = (time.elapsed_secs() * TAU / BREATH_SECONDS).sin();
    let arm = ARM_DROP - 0.02 * breath;
    let facing = if gait.animated { 0.0 } else { gait.facing };
    let amount = facing.abs();
    let stride = gait.phase.sin() * amount;
    let bounce = gait.phase.cos().abs() * BOUNCE * amount;
    for (bone, mut transform, rest, rest_global) in &mut bones {
        // El modelo mira hacia +Z, así que su lado izquierdo queda en +X.
        let rotation = match bone.0.as_str() {
            "hips" => {
                Quat::from_rotation_y(WALK_TURN * facing) * Quat::from_rotation_z(WADDLE * stride)
            }
            // Cada brazo acompaña a la pierna contraria.
            "leftUpperLeg" => Quat::from_rotation_x(-LEG_SWING * stride),
            "rightUpperLeg" => Quat::from_rotation_x(LEG_SWING * stride),
            "leftUpperArm" => {
                Quat::from_rotation_x(ARM_SWING * stride) * Quat::from_rotation_z(-arm)
            }
            "rightUpperArm" => {
                Quat::from_rotation_x(-ARM_SWING * stride) * Quat::from_rotation_z(arm)
            }
            "chest" => Quat::from_rotation_x(-0.015 * breath),
            "head" => Quat::from_rotation_x(0.01 * breath),
            _ => Quat::IDENTITY,
        };
        let global = rest_global.rotation();
        *transform = rest.0;
        transform.rotation *= in_bone_space(rotation, global);
        if bone.0 == "hips" {
            let parent = global * rest.rotation.inverse();
            transform.translation += parent.inverse() * Vec3::Y * bounce;
        }
    }
}

/// Pasa una rotación del espacio del modelo al del hueso.
pub fn in_bone_space(rotation: Quat, bone: Quat) -> Quat {
    bone.inverse() * rotation * bone
}

/// Coloca el cuerpo de una animación en la ventana: suaviza los saltos muy altos y, si
/// camina con una propia, lo gira hacia donde va y lo mantiene en el centro, porque de
/// avanzar ya se encarga la ventana.
fn place_body(
    gait: Res<Gait>,
    pets: Query<&Framed, With<Pet>>,
    mut bones: Query<
        (
            &VrmBone,
            &mut Transform,
            &RestTransform,
            &RestGlobalTransform,
        ),
        With<PetBone>,
    >,
) {
    let Ok(Framed { height }) = pets.single() else {
        return;
    };
    let facing = if gait.animated { gait.facing } else { 0.0 };
    // Se suelta al final del giro, cuando ya se mezcló con la pose siguiente.
    let centered = (facing.abs() * 10.0).min(1.0);
    let limit = MAX_RISE * height;
    for (bone, mut transform, rest, rest_global) in &mut bones {
        if bone.0 != "hips" {
            continue;
        }
        // De los ejes del modelo a los del hueso que contiene a la cadera.
        let parent = rest_global.rotation() * rest.rotation.inverse();
        let mut moved = parent * (transform.translation - rest.translation);
        moved.x *= 1.0 - centered;
        moved.z *= 1.0 - centered;
        if moved.y > 0.0 {
            // Casi igual en movimientos pequeños, y nunca pasa del límite.
            moved.y = limit * (moved.y / limit).tanh();
        }
        transform.translation = rest.translation + parent.inverse() * moved;
        let turn = Quat::from_rotation_y(WALK_TURN * facing);
        transform.rotation = parent.inverse() * turn * parent * transform.rotation;
    }
}

/// Los modelos no mueven la boca, así que la cabeza acompaña la voz. Se suma a la
/// pose ya mezclada para que también se note durante una animación.
fn talk_pose(
    time: Res<Time>,
    voice: Res<Voice>,
    mut bones: Query<(&VrmBone, &mut Transform, &RestGlobalTransform), With<PetBone>>,
) {
    if voice.level < 0.001 {
        return;
    }
    let tilt = (time.elapsed_secs() * TALK_TILT_SPEED).sin() * TALK_TILT;
    let rotation =
        Quat::from_rotation_z(tilt * voice.level) * Quat::from_rotation_x(TALK_NOD * voice.level);
    for (bone, mut transform, rest_global) in &mut bones {
        if bone.0 == "head" {
            transform.rotation *= in_bone_space(rotation, rest_global.rotation());
        }
    }
}

/// Suaviza los saltos: al empezar, terminar o repetir una animación, parte de la
/// última pose que se vio y se acerca poco a poco a la nueva.
fn blend_poses(
    time: Res<Time>,
    players: Query<&AnimationPlayer, With<AnimationTransitions>>,
    mut bones: Query<(&mut Transform, &mut PetBone)>,
    mut playing: Local<Vec<(AnimationNodeIndex, u32)>>,
    mut elapsed: Local<f32>,
) {
    let now: Vec<_> = players
        .iter()
        .flat_map(|player| player.playing_animations())
        .map(|(node, animation)| (*node, animation.completions()))
        .collect();
    let changed = now != *playing;
    if changed {
        *playing = now;
        *elapsed = 0.0;
    }
    *elapsed += time.delta_secs();
    let progress = EaseFunction::SmoothStep.sample_clamped(*elapsed / BLEND_SECONDS);

    for (mut pose, mut bone) in &mut bones {
        // Un hueso recién cargado empieza en la pose actual, no en la pose en T.
        if changed || bone.shown.is_none() {
            bone.from = bone.shown.unwrap_or(*pose);
        }
        if progress < 1.0 {
            pose.translation = bone.from.translation.lerp(pose.translation, progress);
            pose.rotation = bone.from.rotation.slerp(pose.rotation, progress);
        }
        bone.shown = Some(*pose);
    }
}
