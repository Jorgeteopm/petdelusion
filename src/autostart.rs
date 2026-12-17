//! Inicio automático con Windows, solo para el usuario actual.

use windows_registry::{CURRENT_USER, Result};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "DesktopPet";

/// Solo cuenta si apunta a este mismo ejecutable: si la carpeta se movió, hay que
/// activarlo otra vez.
pub fn is_enabled() -> bool {
    is_registered(RUN_KEY)
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    set_registered(RUN_KEY, enabled)
}

fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.display()))
}

fn is_registered(key: &str) -> bool {
    let registered = CURRENT_USER
        .open(key)
        .and_then(|key| key.get_string(VALUE))
        .ok();
    registered.is_some() && registered == command()
}

fn set_registered(key: &str, enabled: bool) -> Result<()> {
    let key = CURRENT_USER.create(key)?;
    match command() {
        Some(command) if enabled => key.set_string(VALUE, command),
        _ => key.remove_value(VALUE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_can_be_turned_on_and_off() {
        let key = format!(r"Software\DesktopPetTest{}", std::process::id());
        assert!(!is_registered(&key));
        set_registered(&key, true).unwrap();
        assert!(is_registered(&key));
        set_registered(&key, false).unwrap();
        assert!(!is_registered(&key));
        CURRENT_USER.remove_tree(&key).unwrap();
    }
}
