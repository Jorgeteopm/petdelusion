//! Reproducción e importación de animaciones `.vrma`.

use crate::files;
use crate::pet::Pet;
use crate::settings::Settings;
use crate::win32;
use bevy::animation::RepeatAnimation;
use bevy::asset::AssetPath;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy_vrm1::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

const FOLDER: &str = "animations";
const EXTENSION: &str = "vrma";

pub struct AnimationsPlugin;

impl Plugin for AnimationsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Animations>()
            .add_message::<AnimationCommand>()
            .add_observer(restart_on_new_pet)
            .add_systems(
                Update,
                (import_dropped_files, rest_when_finished, run_commands).chain(),
            );
    }
}

#[derive(Message, Clone)]
pub enum AnimationCommand {
    Play(String),
    Rest,
    /// La detiene un momento, sin olvidarla, hasta que llegue `Resume`.
    Pause,
    Resume,
    ToggleRepeat,
    Import(PathBuf),
}

#[derive(Resource)]
pub struct Animations {
    pub repeat: bool,
    current: Option<String>,
    paused: bool,
    /// Las ya pedidas quedan en memoria para volver a usarlas al instante.
    loaded: HashMap<String, LoadedAnimation>,
}

struct LoadedAnimation {
    entity: Entity,
    ready: bool,
}

impl FromWorld for Animations {
    fn from_world(world: &mut World) -> Self {
        let settings = world.resource::<Settings>();
        Self {
            repeat: settings.repeat,
            current: settings.animation.clone(),
            paused: false,
            loaded: HashMap::default(),
        }
    }
}

impl Animations {
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    fn repeat_mode(&self) -> RepeatAnimation {
        if self.repeat {
            RepeatAnimation::Forever
        } else {
            RepeatAnimation::Never
        }
    }

    fn play_event(&self, vrma: Entity) -> PlayVrma {
        PlayVrma {
            vrma,
            repeat: self.repeat_mode(),
            // `pet` ya mezcla las poses en cada cambio.
            transition_duration: Duration::ZERO,
            reset_spring_bones: false,
        }
    }
}

fn import_dropped_files(
    mut drops: MessageReader<FileDragAndDrop>,
    mut commands: MessageWriter<AnimationCommand>,
) {
    for drop in drops.read() {
        if let FileDragAndDrop::DroppedFile { path_buf, .. } = drop {
            commands.write(AnimationCommand::Import(path_buf.clone()));
        }
    }
}

/// Vuelve al reposo cuando termina una animación que no se repite.
fn rest_when_finished(
    animations: Res<Animations>,
    players: Query<&AnimationPlayer, With<AnimationTransitions>>,
    mut commands: MessageWriter<AnimationCommand>,
) {
    if animations.repeat || animations.current.is_none() {
        return;
    }
    if players
        .iter()
        .any(|player| player.playing_animations().next().is_some() && player.all_finished())
    {
        commands.write(AnimationCommand::Rest);
    }
}

fn run_commands(
    mut commands: Commands,
    mut requests: MessageReader<AnimationCommand>,
    mut animations: ResMut<Animations>,
    mut players: Query<&mut AnimationPlayer, With<AnimationTransitions>>,
    assets: Res<AssetServer>,
    pet: Option<Single<Entity, With<Pet>>>,
) {
    let pet = pet.map(|pet| *pet);
    for request in requests.read() {
        match request {
            AnimationCommand::Play(name) => {
                play(&mut commands, &mut animations, &assets, pet, name);
            }
            AnimationCommand::Import(path) => match import(path) {
                Ok(name) => play(&mut commands, &mut animations, &assets, pet, &name),
                Err(error) => win32::show_warning(format!(
                    "No se pudo importar «{}».\n\n{error}",
                    path.file_name().unwrap_or_default().display()
                )),
            },
            AnimationCommand::Rest => stop_current(&mut commands, &mut animations),
            AnimationCommand::Pause => {
                let current = animations.current.clone();
                stop_current(&mut commands, &mut animations);
                animations.current = current;
                animations.paused = true;
            }
            AnimationCommand::Resume => {
                if animations.paused
                    && let Some(name) = animations.current.clone()
                {
                    play(&mut commands, &mut animations, &assets, pet, &name);
                }
                animations.paused = false;
            }
            AnimationCommand::ToggleRepeat => {
                animations.repeat = !animations.repeat;
                let mode = animations.repeat_mode();
                for mut player in &mut players {
                    for (_, animation) in player.playing_animations_mut() {
                        animation.set_repeat(mode);
                    }
                }
            }
        }
    }
}

fn stop_current(commands: &mut Commands, animations: &mut Animations) {
    if let Some(name) = animations.current.take()
        && let Some(previous) = animations.loaded.get(&name)
        && previous.ready
    {
        commands.trigger(StopVrma {
            entity: previous.entity,
        });
    }
}

fn play(
    commands: &mut Commands,
    animations: &mut Animations,
    assets: &AssetServer,
    pet: Option<Entity>,
    name: &str,
) {
    stop_current(commands, animations);
    animations.paused = false;
    animations.current = Some(name.into());
    let Some(pet) = pet else {
        return; // `restart_on_new_pet` la iniciará cuando haya personaje.
    };
    match animations.loaded.get(name) {
        Some(animation) if animation.ready => {
            commands.trigger(animations.play_event(animation.entity));
        }
        // Todavía está cargando: `play_when_loaded` la iniciará.
        Some(_) => {}
        None => {
            let path = Path::new(FOLDER).join(format!("{name}.{EXTENSION}"));
            let entity = commands
                .spawn((
                    VrmaHandle(assets.load(AssetPath::from_path_buf(path))),
                    ChildOf(pet),
                ))
                .observe(play_when_loaded)
                .id();
            let animation = LoadedAnimation {
                entity,
                ready: false,
            };
            animations.loaded.insert(name.into(), animation);
        }
    }
}

/// Las animaciones se adaptan a un esqueleto concreto: al cambiar de personaje se
/// vuelven a cargar, y el nuevo sigue con la que estaba en marcha.
fn restart_on_new_pet(
    event: On<Add<Pet>>,
    mut commands: Commands,
    mut animations: ResMut<Animations>,
    assets: Res<AssetServer>,
) {
    animations.loaded.clear();
    if let Some(name) = animations.current.take() {
        let pet = Some(event.entity);
        play(&mut commands, &mut animations, &assets, pet, &name);
    }
}

fn play_when_loaded(
    event: On<LoadedVrma>,
    mut commands: Commands,
    mut animations: ResMut<Animations>,
) {
    let Some((name, animation)) = animations
        .loaded
        .iter_mut()
        .find(|(_, animation)| animation.entity == event.vrma)
    else {
        return;
    };
    animation.ready = true;
    let wanted = name.clone();
    if animations.current() == Some(wanted.as_str()) && !animations.paused {
        info!("Animación lista: {wanted}");
        commands.trigger(animations.play_event(event.vrma));
    }
}

/// Nombres de las animaciones disponibles.
pub fn animation_names() -> Vec<String> {
    files::names(&files::folder(FOLDER), EXTENSION)
}

/// Copia la animación a la carpeta del programa y devuelve su nombre.
fn import(source: &Path) -> Result<String, String> {
    import_into(source, &files::folder(FOLDER))
}

fn import_into(source: &Path, folder: &Path) -> Result<String, String> {
    if !files::has_extension(source, EXTENSION) {
        return Err("Solo se pueden importar archivos .vrma.".into());
    }
    let describe = |error: io::Error| error.to_string();
    let data = fs::read(source).map_err(describe)?;
    if !is_vrm_animation(&data) {
        return Err("El archivo está dañado o no es una animación VRM.".into());
    }
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or("El nombre del archivo no es válido.")?;

    fs::create_dir_all(folder).map_err(describe)?;
    for copy in 1.. {
        let name = if copy == 1 {
            stem.to_owned()
        } else {
            format!("{stem}-{copy}")
        };
        let target = folder.join(format!("{name}.{EXTENSION}"));
        match fs::read(&target) {
            // Ya estaba importada.
            Ok(existing) if existing == data => return Ok(name),
            // Otra animación usa ese nombre: no se sobrescribe.
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::write(target, &data).map_err(describe)?;
                return Ok(name);
            }
            Err(error) => return Err(describe(error)),
        }
    }
    unreachable!("el bucle solo termina al devolver un nombre")
}

/// Un `.vrma` es un GLB cuyo JSON declara la extensión `VRMC_vrm_animation`.
fn is_vrm_animation(data: &[u8]) -> bool {
    const HEADER: usize = 20;
    const MARKER: &[u8] = b"\"VRMC_vrm_animation\"";
    let Some(length) = data.get(12..16).and_then(|bytes| bytes.try_into().ok()) else {
        return false;
    };
    let length = u32::from_le_bytes(length) as usize;
    data.starts_with(b"glTF")
        && data
            .get(HEADER..HEADER.saturating_add(length))
            .is_some_and(|json| json.windows(MARKER.len()).any(|window| window == MARKER))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn animation(extra: &str) -> Vec<u8> {
        let json = format!(r#"{{"extensionsUsed":["VRMC_vrm_animation"],"x":"{extra}"}}"#);
        let mut data = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        data.extend((json.len() as u32).to_le_bytes());
        data.extend(b"JSON");
        data.extend(json.bytes());
        data
    }

    /// Carpeta temporal que se borra al terminar la prueba.
    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("desktop-pet-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn importing_never_overwrites_a_different_animation() {
        let temp = TempFolder::new("import");
        let library = temp.0.join("library");
        let first = temp.file("a/dance.vrma", &animation("1"));
        let second = temp.file("b/dance.vrma", &animation("2"));

        assert_eq!(import_into(&first, &library).unwrap(), "dance");
        assert_eq!(import_into(&first, &library).unwrap(), "dance");
        assert_eq!(import_into(&second, &library).unwrap(), "dance-2");
        assert_eq!(
            fs::read(library.join("dance.vrma")).unwrap(),
            animation("1")
        );
    }

    #[test]
    fn invalid_files_are_rejected() {
        let temp = TempFolder::new("invalid");
        let library = temp.0.join("library");
        for (name, data) in [
            ("model.vrm", animation("1")),
            ("text.vrma", b"hola".to_vec()),
            ("cut.vrma", animation("1")[..30].to_vec()),
        ] {
            assert!(import_into(&temp.file(name, &data), &library).is_err());
        }
        assert!(!library.exists());
    }
}
