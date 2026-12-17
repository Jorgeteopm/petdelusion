//! Reproducción e importación de animaciones `.vrma`.
//!
//! Las generales están en `assets/animations` o sus subcarpetas y sirven para todos. Las que acompañan
//! a un modelo en su carpeta son solo suyas y se nombran `<personaje>/<archivo>`.

use crate::files;
use crate::pet::{Characters, Pet, character_folder};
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
/// Las animaciones propias que reemplazan a la pose de reposo y a la caminata.
const IDLE: &str = "idle";
const WALK: &str = "walk";
/// Formatos de sonido que Windows sabe reproducir.
const SOUNDS: [&str; 7] = ["mp3", "m4a", "aac", "wma", "ogg", "flac", "wav"];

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
    /// La elegida; sin ninguna, está en reposo.
    current: Option<String>,
    /// El reposo propio del personaje, si lo tiene.
    idle: Option<String>,
    /// Su forma propia de caminar, si la tiene.
    walk: Option<String>,
    /// Está dando un paseo: la elegida espera a que termine.
    paused: bool,
    /// La que se está viendo o cargando.
    showing: Option<String>,
    /// Cuántas veces ha empezado alguna; distingue una reproducción de otra.
    starts: u32,
    owner: Option<String>,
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
            idle: None,
            walk: None,
            paused: false,
            showing: None,
            starts: 0,
            owner: None,
            loaded: HashMap::default(),
        }
    }
}

impl Animations {
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Las propias del personaje en pantalla, sin contar las de reposo y caminata.
    pub fn own_names(&self) -> Vec<String> {
        let names = self.owner.as_deref().map(own_names).unwrap_or_default();
        names
            .into_iter()
            .filter(|name| !is_named(name, IDLE) && !is_named(name, WALK))
            .collect()
    }

    /// Todas las que puede hacer el personaje en pantalla.
    pub fn names(&self) -> Vec<String> {
        let mut names = self.own_names();
        names.extend(general_names());
        names
    }

    /// La que ya se está moviendo y el número de esa reproducción.
    pub fn playing(&self) -> Option<(&str, u32)> {
        let name = self.showing.as_deref()?;
        let ready = self.loaded.get(name)?.ready;
        ready.then_some((name, self.starts))
    }

    pub fn has_walk(&self) -> bool {
        self.walk.is_some()
    }

    fn wanted(&self) -> Option<&str> {
        if self.paused {
            // Sin caminata propia no se ve ninguna: `pet` mueve las piernas.
            return self.walk.as_deref();
        }
        self.current.as_deref().or(self.idle.as_deref())
    }

    fn repeat_mode(&self) -> RepeatAnimation {
        // El reposo y la caminata no terminan nunca.
        if self.repeat || self.current.is_none() || self.paused {
            RepeatAnimation::Forever
        } else {
            RepeatAnimation::Never
        }
    }

    fn play_event(&mut self, vrma: Entity) -> PlayVrma {
        self.starts += 1;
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
    if animations.repeat || animations.current.is_none() || animations.paused {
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
                choose(&mut commands, &mut animations, Some(name.clone()));
            }
            AnimationCommand::Import(path) => match import(path) {
                Ok(name) => choose(&mut commands, &mut animations, Some(name)),
                Err(error) => win32::show_warning(format!(
                    "No se pudo importar «{}».\n\n{error}",
                    path.file_name().unwrap_or_default().display()
                )),
            },
            AnimationCommand::Rest => {
                if animations.current.is_some() {
                    choose(&mut commands, &mut animations, None);
                }
            }
            AnimationCommand::Pause => animations.paused = true,
            AnimationCommand::Resume => animations.paused = false,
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
        show_wanted(&mut commands, &mut animations, &assets, pet);
    }
}

/// Cambia la elegida. Elegir la que ya se ve la empieza de nuevo.
fn choose(commands: &mut Commands, animations: &mut Animations, name: Option<String>) {
    stop_showing(commands, animations);
    animations.current = name;
    animations.paused = false;
}

fn stop_showing(commands: &mut Commands, animations: &mut Animations) {
    if let Some(name) = animations.showing.take()
        && let Some(previous) = animations.loaded.get(&name)
        && previous.ready
    {
        commands.trigger(StopVrma {
            entity: previous.entity,
        });
    }
}

/// Hace que se vea la que corresponde: la elegida, la de reposo o ninguna.
fn show_wanted(
    commands: &mut Commands,
    animations: &mut Animations,
    assets: &AssetServer,
    pet: Option<Entity>,
) {
    let Some(pet) = pet else {
        return; // `restart_on_new_pet` la iniciará cuando haya personaje.
    };
    let wanted = animations.wanted().map(ToOwned::to_owned);
    if wanted == animations.showing {
        return;
    }
    stop_showing(commands, animations);
    let Some(name) = wanted else {
        return;
    };
    match animations.loaded.get(&name) {
        Some(animation) if animation.ready => {
            let entity = animation.entity;
            commands.trigger(animations.play_event(entity));
        }
        // Todavía está cargando: `play_when_loaded` la iniciará.
        Some(_) => {}
        None => {
            let entity = commands
                .spawn((
                    VrmaHandle(assets.load(AssetPath::from_path_buf(file(&name)))),
                    ChildOf(pet),
                ))
                .observe(play_when_loaded)
                .id();
            let animation = LoadedAnimation {
                entity,
                ready: false,
            };
            animations.loaded.insert(name.clone(), animation);
        }
    }
    animations.showing = Some(name);
}

/// Las animaciones se adaptan a un esqueleto concreto: al cambiar de personaje se
/// vuelven a cargar, y el nuevo sigue con la que estaba en marcha si también es suya.
fn restart_on_new_pet(
    event: On<Add<Pet>>,
    mut commands: Commands,
    mut animations: ResMut<Animations>,
    characters: Res<Characters>,
    assets: Res<AssetServer>,
) {
    animations.loaded.clear();
    animations.showing = None;
    animations.owner = characters.current().map(ToOwned::to_owned);
    let own = animations
        .owner
        .as_deref()
        .map(own_names)
        .unwrap_or_default();
    if animations
        .current()
        .is_some_and(|name| name.contains('/') && !own.iter().any(|own| own == name))
    {
        animations.current = None;
    }
    let find = |wanted| own.iter().find(|name| is_named(name, wanted)).cloned();
    animations.idle = find(IDLE);
    animations.walk = find(WALK);
    show_wanted(&mut commands, &mut animations, &assets, Some(event.entity));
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
    if animations.showing.as_ref() == Some(&wanted) {
        info!("Animación lista: {wanted}");
        commands.trigger(animations.play_event(event.vrma));
    }
}

/// Nombres de las animaciones que sirven para todos.
pub fn general_names() -> Vec<String> {
    files::find_names(FOLDER, EXTENSION)
}

fn own_names(character: &str) -> Vec<String> {
    let Some(folder) = character_folder(character) else {
        return Vec::new();
    };
    files::names(&files::folder("").join(folder), EXTENSION)
        .into_iter()
        .map(|name| format!("{character}/{name}"))
        .collect()
}

/// `aphelios/aphelios_salto` → `salto`
pub fn short_name(name: &str) -> &str {
    let Some((character, file)) = name.split_once('/') else {
        return name;
    };
    file.strip_prefix(character)
        .and_then(|rest| rest.strip_prefix(['_', '-', ' ']))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(file)
}

/// Si es la animación propia con ese nombre, con o sin el del personaje delante.
fn is_named(name: &str, wanted: &str) -> bool {
    name.contains('/') && short_name(name).eq_ignore_ascii_case(wanted)
}

/// El archivo de una animación, relativo a `assets`.
fn file(name: &str) -> PathBuf {
    let path = match name.split_once('/') {
        Some((character, file)) => character_folder(character).map(|folder| folder.join(file)),
        None => match files::find_named(FOLDER, name, EXTENSION) {
            Some(path) => return path,
            None => None,
        },
    };
    // Si el archivo ya no está, la carga falla y se queda en reposo.
    let path = path.unwrap_or_else(|| Path::new(FOLDER).join(name));
    // No se usa `with_extension`, que cortaría los nombres con puntos.
    let mut path = path.into_os_string();
    path.push(format!(".{EXTENSION}"));
    path.into()
}

/// El sonido que acompaña a una animación, si lo hay.
pub fn sound_file(name: &str) -> Option<PathBuf> {
    sound_beside(
        &files::folder("").join(file(name)),
        &files::folder(FOLDER),
        !name.contains('/'),
    )
}

/// Busca un sonido con el mismo nombre que la animación. Si una animación general
/// tiene su propia carpeta, también vale el único sonido que haya en ella.
fn sound_beside(animation: &Path, root: &Path, general: bool) -> Option<PathBuf> {
    let folder = animation.parent()?;
    let mut sounds: Vec<_> = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| SOUNDS.iter().any(|sound| files::has_extension(path, sound)))
        .collect();
    let twin = sounds
        .iter()
        .position(|sound| sound.file_stem() == animation.file_stem());
    let alone = general
        && folder != root
        && sounds.len() == 1
        && files::names(folder, EXTENSION).len() == 1;
    twin.or(alone.then_some(0))
        .map(|index| sounds.swap_remove(index))
}

/// Copia la animación y su sonido a la carpeta del programa y devuelve su nombre.
fn import(source: &Path) -> Result<String, String> {
    let root = files::folder(FOLDER);
    let name = import_into(source, &root)?;
    // Al importar solo cuenta un sonido con el mismo nombre: la carpeta de origen
    // puede ser, por ejemplo, la de descargas.
    let target = root.join(format!("{name}.{EXTENSION}"));
    if let Some(sound) = sound_beside(source, &root, false)
        && sound_beside(&target, &root, false).is_none()
        && let Some(extension) = sound.extension().and_then(|text| text.to_str())
    {
        fs::copy(&sound, root.join(format!("{name}.{extension}")))
            .map_err(|error| format!("No se pudo copiar su sonido: {error}"))?;
    }
    Ok(name)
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
    fn sounds_are_found_beside_their_animation() {
        let root = std::env::temp_dir().join(format!("desktop-pet-sounds-{}", std::process::id()));
        let own = root.join("baile");
        fs::create_dir_all(&own).unwrap();
        for file in [
            "a.vrma",
            "a.mp3",
            "b.vrma",
            "baile/baile.vrma",
            "baile/tema.OGG",
        ] {
            fs::write(root.join(file), "").unwrap();
        }
        let find = |file: &str, general| sound_beside(&root.join(file), &root, general);
        assert_eq!(find("a.vrma", true), Some(root.join("a.mp3")));
        // En la carpeta común no se adivina de quién es un sonido.
        assert_eq!(find("b.vrma", true), None);
        assert_eq!(find("baile/baile.vrma", true), Some(own.join("tema.OGG")));
        assert_eq!(find("baile/baile.vrma", false), None);
        fs::write(own.join("otro.mp3"), "").unwrap();
        assert_eq!(find("baile/baile.vrma", true), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn own_animations_have_short_names() {
        assert_eq!(short_name("aphelios/aphelios_salto"), "salto");
        assert_eq!(short_name("aphelios/salto"), "salto");
        assert_eq!(short_name("samba"), "samba");
        assert!(is_named("janna/janna_idle", IDLE));
        assert!(is_named("janna/Idle", IDLE));
        assert!(!is_named("idle", IDLE));
        assert!(!is_named("aphelios/aphelios_salto", IDLE));
        assert!(is_named("bryan/bryan_walk", WALK));
        assert!(!is_named("bryan/moonwalk", WALK));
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
