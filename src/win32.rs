//! Envoltorios seguros de las pocas llamadas a Win32 que Bevy no expone.

pub mod panel;

use bevy::math::IVec2;
use bevy::window::RawHandleWrapper;
use raw_window_handle::RawWindowHandle;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::Foundation::Uri;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

fn hwnd(handle: &RawHandleWrapper) -> Option<HWND> {
    match handle.get_window_handle() {
        RawWindowHandle::Win32(win32) => Some(HWND(win32.hwnd.get() as *mut c_void)),
        _ => None,
    }
}

/// Posición del cursor dentro de la ventana, en píxeles físicos. Funciona aunque
/// la ventana esté dejando pasar los clics y no reciba eventos del mouse.
pub fn cursor_in_window(handle: &RawHandleWrapper) -> Option<IVec2> {
    let hwnd = hwnd(handle)?;
    let mut point = POINT::default();
    // SAFETY: `point` es válido y `hwnd` pertenece a una ventana viva.
    unsafe {
        GetCursorPos(&mut point).ok()?;
        ScreenToClient(hwnd, &mut point).ok().ok()?;
    }
    Some(IVec2::new(point.x, point.y))
}

/// Esquina superior izquierda de la ventana en el escritorio.
pub fn window_origin(handle: &RawHandleWrapper) -> Option<IVec2> {
    let mut rect = RECT::default();
    // SAFETY: `rect` es válido y el handle pertenece a una ventana viva.
    unsafe { GetWindowRect(hwnd(handle)?, &mut rect).ok()? };
    Some(IVec2::new(rect.left, rect.top))
}

pub fn mouse_button_down() -> bool {
    // SAFETY: solo consulta el estado del mouse.
    unsafe {
        GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 || GetAsyncKeyState(VK_RBUTTON.0.into()) < 0
    }
}

pub enum MenuItem<T> {
    Action {
        label: String,
        checked: bool,
        value: T,
    },
    Submenu {
        label: String,
        items: Vec<MenuItem<T>>,
    },
    Separator,
}

/// Muestra un menú junto al cursor y espera a que se elija algo. Bloquea el hilo
/// que la llama, así que no debe usarse desde el hilo de la ventana.
pub fn popup_menu<T>(items: Vec<MenuItem<T>>) -> Result<Option<T>> {
    let mut values = Vec::new();
    // SAFETY: todos los objetos se crean, usan y destruyen en este mismo hilo.
    unsafe {
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?;
        let chosen = build_menu(items, &mut values).and_then(|menu| {
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            // Sin esto, el menú no se cierra al hacer clic fuera de él.
            let _ = SetForegroundWindow(owner);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let id = TrackPopupMenu(menu, flags, point.x, point.y, None, owner, None);
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
            DestroyMenu(menu)?;
            Ok(id.0 as usize)
        });
        let _ = DestroyWindow(owner);
        // Los identificadores empiezan en 1; 0 significa que se canceló.
        Ok(chosen?
            .checked_sub(1)
            .filter(|index| *index < values.len())
            .map(|index| values.swap_remove(index)))
    }
}

/// # Safety
/// El menú devuelto debe destruirse en el mismo hilo.
unsafe fn build_menu<T>(items: Vec<MenuItem<T>>, values: &mut Vec<T>) -> Result<HMENU> {
    // SAFETY: cada submenú pasa a ser propiedad del menú que lo contiene.
    unsafe {
        let menu = CreatePopupMenu()?;
        for item in items {
            match item {
                MenuItem::Action {
                    label,
                    checked,
                    value,
                } => {
                    values.push(value);
                    let check = if checked { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(menu, MF_STRING | check, values.len(), &HSTRING::from(label))?;
                }
                MenuItem::Submenu { label, items } => {
                    let submenu = build_menu(items, values)?;
                    AppendMenuW(menu, MF_POPUP, submenu.0 as usize, &HSTRING::from(label))?;
                }
                MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?,
            }
        }
        Ok(menu)
    }
}

/// Pide un archivo `.vrma`. Bloquea el hilo que la llama.
pub fn pick_animation_file() -> Option<PathBuf> {
    let mut path = [0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: w!("Animación VRM (*.vrma)\0*.vrma\0"),
        lpstrTitle: w!("Importar animación"),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: `path` y los textos viven durante toda la llamada.
    let accepted = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    let length = path.iter().position(|unit| *unit == 0)?;
    accepted.then(|| PathBuf::from(String::from_utf16_lossy(&path[..length])))
}

/// Un sonido en marcha. Pueden oírse varios a la vez, y cada uno se detiene al soltarlo.
pub struct Sound(MediaPlayer);

impl Sound {
    /// El volumen va de 0 a 100.
    pub fn play(path: &Path, volume: u8) -> Result<Self> {
        let sound = Self(MediaPlayer::new()?);
        let player = &sound.0;
        // Sin esto aparecería en los controles multimedia de Windows.
        player.CommandManager()?.SetIsEnabled(false)?;
        sound.set_volume(volume)?;
        let address = Uri::CreateUri(&HSTRING::from(file_address(path)))?;
        player.SetSource(&MediaSource::CreateFromUri(&address)?)?;
        player.Play()?;
        Ok(sound)
    }

    pub fn set_volume(&self, volume: u8) -> Result<()> {
        // El oído no es lineal: al cuadrado, 50 suena como la mitad que 100.
        self.0
            .SetVolume((f64::from(volume.min(100)) / 100.0).powi(2))
    }

    pub fn set_repeat(&self, repeat: bool) -> Result<()> {
        self.0.SetIsLoopingEnabled(repeat)
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

fn file_address(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = path
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('\\', "/");
    format!("file:///{path}")
}

/// Avisa de un problema sin detener al personaje.
pub fn show_warning(message: String) {
    std::thread::spawn(move || show_warning_and_wait(&message));
}

/// Avisa de un problema y espera a que se cierre el aviso.
pub fn show_warning_and_wait(message: &str) {
    // SAFETY: los textos viven durante toda la llamada.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("Desktop Pet"),
            MB_OK | MB_ICONWARNING | MB_TOPMOST,
        )
    };
}
