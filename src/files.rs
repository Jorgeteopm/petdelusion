//! Dónde están los modelos y las animaciones.

use bevy::asset::io::file::FileAssetReader;
use std::cmp::Reverse;
use std::fs;
use std::path::{Path, PathBuf};

const ASSETS: &str = "assets";

/// Bevy busca `assets` junto al ejecutable. Al desarrollar, el `.exe` está en
/// `target/…`, así que se busca también en las carpetas superiores.
pub fn locate_assets() {
    const KEY: &str = "BEVY_ASSET_ROOT";
    if std::env::var_os(KEY).is_some() || std::env::var_os("CARGO_MANIFEST_DIR").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(root) = exe
        .ancestors()
        .skip(1)
        .find(|folder| folder.join(ASSETS).is_dir())
    {
        // SAFETY: se llama al inicio de `main`, antes de crear otros hilos.
        unsafe { std::env::set_var(KEY, root) };
    }
}

pub fn folder(name: &str) -> PathBuf {
    FileAssetReader::get_base_path().join(ASSETS).join(name)
}

/// Nombres, sin extensión y en orden alfabético, de los archivos de una carpeta.
pub fn names(folder: &Path, extension: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| has_extension(path, extension))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Rutas, relativas a `assets`, de los archivos de una carpeta y sus subcarpetas.
fn find(name: &str, extension: &str) -> Vec<PathBuf> {
    let root = folder("");
    let mut found = Vec::new();
    let mut pending = vec![folder(name)];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path);
            } else if has_extension(&path, extension)
                && let Ok(relative) = path.strip_prefix(&root)
            {
                found.push(relative.to_owned());
            }
        }
    }
    // Si un nombre se repite, gana el que tiene su propia carpeta.
    found.sort_by_key(|path| (Reverse(path.components().count()), path.clone()));
    found
}

/// Como `names`, pero incluye las subcarpetas.
pub fn find_names(folder: &str, extension: &str) -> Vec<String> {
    let mut names: Vec<_> = find(folder, extension)
        .iter()
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort_by_key(|name| (name.to_lowercase(), name.clone()));
    names.dedup();
    names
}

/// El archivo con ese nombre, en la carpeta o sus subcarpetas, relativo a `assets`.
pub fn find_named(folder: &str, name: &str, extension: &str) -> Option<PathBuf> {
    find(folder, extension)
        .into_iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == name))
}

pub fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}
