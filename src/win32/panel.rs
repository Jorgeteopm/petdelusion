//! Una ventana nativa con casillas y controles deslizantes.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, COLOR_BTNFACE, CreateFontIndirectW, DeleteObject, GetMonitorInfoW,
    GetSysColorBrush, HFONT, LOGFONTW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BST_CHECKED, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TBM_SETPAGESIZE,
    TBM_SETPOS, TBM_SETRANGEMAX, TBS_NOTICKS, TRACKBAR_CLASSW, WC_BUTTONW, WC_STATICW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

// No figura en las constantes de la biblioteca.
const TBM_GETPOS: u32 = WM_USER;
// Es la única función que hace falta de `Win32_UI_HiDpi`, y activar ese grupo obligaría
// a recompilar casi todas las dependencias.
windows::core::link!("user32.dll" "system" fn GetDpiForWindow(hwnd: HWND) -> u32);

const CLASS: PCWSTR = w!("DesktopPetPanel");

// Medidas a 96 ppp.
const WIDTH: i32 = 430;
const MARGIN: i32 = 18;
const INDENT: i32 = 20;
const LABEL_WIDTH: i32 = 150;
const VALUE_WIDTH: i32 = 80;
const ROW_HEIGHT: i32 = 28;
const GROUP_GAP: i32 = 12;

/// Una fila del panel. Al apagar una casilla se desactivan los controles deslizantes
/// que la siguen.
pub enum Row {
    Heading(&'static str),
    Check {
        label: &'static str,
        checked: bool,
    },
    Slider {
        label: &'static str,
        position: u32,
        last: u32,
        describe: fn(u32) -> String,
    },
}

/// Los controles de una fila: el principal y los textos que lo acompañan.
struct Controls {
    main: HWND,
    label: Option<HWND>,
    value: Option<HWND>,
}

struct Panel {
    rows: Vec<Row>,
    controls: Vec<Controls>,
    fonts: Cell<[HFONT; 2]>,
    on_change: RefCell<Box<dyn FnMut(usize, u32)>>,
}

/// La ventana abierta, si hay una.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Trae al frente el panel que ya estaba abierto.
pub fn focus() {
    let window = HWND(WINDOW.load(Ordering::Relaxed) as _);
    if !window.is_invalid() {
        // SAFETY: si la ventana ya se cerró, las llamadas solo fallan.
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
    }
}

/// Muestra el panel junto al cursor y espera a que se cierre. `on_change` recibe el
/// número de fila y su nuevo valor: la posición, o 1 y 0 en las casillas. Bloquea el
/// hilo que la llama.
pub fn show(
    title: &str,
    rows: Vec<Row>,
    on_change: impl FnMut(usize, u32) + 'static,
) -> Result<()> {
    // SAFETY: la ventana se crea, usa y destruye en este hilo, y `panel` vive más que ella.
    unsafe {
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        });
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: GetModuleHandleW(None)?.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // La segunda vez falla porque ya existe, y no importa.
        RegisterClassW(&class);

        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;
        let window = CreateWindowExW(
            // Por encima de la mascota, que siempre está delante de todo.
            WS_EX_TOPMOST,
            CLASS,
            &HSTRING::from(title),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
            cursor.x,
            cursor.y,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;
        let controls = rows
            .iter()
            .map(|row| create_controls(window, row))
            .collect::<Result<_>>();
        let controls = match controls {
            Ok(controls) => controls,
            Err(error) => {
                let _ = DestroyWindow(window);
                return Err(error);
            }
        };
        let panel = Panel {
            rows,
            controls,
            fonts: Cell::default(),
            on_change: RefCell::new(Box::new(on_change)),
        };
        SetWindowLongPtrW(window, GWLP_USERDATA, &raw const panel as isize);
        WINDOW.store(window.0 as isize, Ordering::Relaxed);

        panel.refresh();
        let size = panel.arrange(window);
        let corner = keep_on_screen(cursor, size);
        let _ = SetWindowPos(
            window,
            None,
            corner.x,
            corner.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER,
        );
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            // Permite moverse con el tabulador y cerrar con Esc.
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        for font in panel.fonts.take() {
            let _ = DeleteObject(font.into());
        }
    }
    Ok(())
}

fn create_controls(window: HWND, row: &Row) -> Result<Controls> {
    let create = |class: PCWSTR, text: &str, style: u32| {
        let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style);
        // SAFETY: `window` es válida y los textos viven durante la llamada.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                &HSTRING::from(text),
                style,
                0,
                0,
                0,
                0,
                Some(window),
                None,
                None,
                None,
            )
        }
    };
    let alone = |main| Controls {
        main,
        label: None,
        value: None,
    };
    Ok(match row {
        Row::Heading(text) => alone(create(WC_STATICW, text, 0)?),
        Row::Check { label, checked } => {
            let check = create(WC_BUTTONW, label, WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32)?;
            send(check, BM_SETCHECK, usize::from(*checked), 0);
            alone(check)
        }
        Row::Slider {
            label,
            position,
            last,
            describe,
        } => {
            let text = create(WC_STATICW, label, 0)?;
            let slider = create(TRACKBAR_CLASSW, "", WS_TABSTOP.0 | TBS_NOTICKS)?;
            send(slider, TBM_SETRANGEMAX, 0, *last as isize);
            send(slider, TBM_SETPAGESIZE, 0, 2);
            send(slider, TBM_SETPOS, 1, *position as isize);
            Controls {
                main: slider,
                label: Some(text),
                value: Some(create(WC_STATICW, &describe(*position), 0)?),
            }
        }
    })
}

fn send(control: HWND, message: u32, first: usize, second: isize) -> isize {
    // SAFETY: son mensajes sin punteros a controles propios.
    unsafe { SendMessageW(control, message, Some(WPARAM(first)), Some(LPARAM(second))) }.0
}

impl Panel {
    /// Da sitio a cada control según la escala del monitor y devuelve el tamaño total.
    fn arrange(&self, window: HWND) -> POINT {
        // SAFETY: la ventana y sus controles siguen vivos.
        unsafe {
            let scale = GetDpiForWindow(window).max(96) as i32;
            let scaled = |length: i32| length * scale / 96;
            let fonts = [font(scaled(12), 400), font(scaled(12), 600)];
            let place = |control: HWND, x: i32, y: i32, width: i32, height: i32, bold: bool| {
                send(control, WM_SETFONT, fonts[usize::from(bold)].0 as usize, 1);
                let _ = SetWindowPos(
                    control,
                    None,
                    scaled(x),
                    scaled(y),
                    scaled(width),
                    scaled(height),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            };

            let mut y = MARGIN - GROUP_GAP;
            for (row, controls) in self.rows.iter().zip(&self.controls) {
                if !matches!(row, Row::Slider { .. }) {
                    y += GROUP_GAP;
                }
                match row {
                    Row::Heading(_) => {
                        place(controls.main, MARGIN, y, WIDTH - 2 * MARGIN, 20, true);
                    }
                    Row::Check { .. } => {
                        place(controls.main, MARGIN, y, WIDTH - 2 * MARGIN, 20, true);
                    }
                    Row::Slider { .. } => {
                        let x = MARGIN + INDENT;
                        let slider = x + LABEL_WIDTH;
                        let value = WIDTH - MARGIN - VALUE_WIDTH;
                        if let Some(label) = controls.label {
                            place(label, x, y + 4, LABEL_WIDTH, 20, false);
                        }
                        place(controls.main, slider, y, value - slider - 6, 26, false);
                        if let Some(text) = controls.value {
                            place(text, value, y + 4, VALUE_WIDTH, 20, false);
                        }
                    }
                }
                y += ROW_HEIGHT;
            }
            y += MARGIN - 6;

            for old in self.fonts.replace(fonts) {
                let _ = DeleteObject(old.into());
            }

            // El marco y el título se suman al contenido.
            let (mut outer, mut inner) = (RECT::default(), RECT::default());
            let _ = GetWindowRect(window, &mut outer);
            let _ = GetClientRect(window, &mut inner);
            let size = POINT {
                x: scaled(WIDTH) + (outer.right - outer.left) - inner.right,
                y: scaled(y) + (outer.bottom - outer.top) - inner.bottom,
            };
            let _ = SetWindowPos(
                window,
                None,
                0,
                0,
                size.x,
                size.y,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            size
        }
    }

    /// Desactiva lo que depende de una casilla apagada.
    fn refresh(&self) {
        let mut enabled = true;
        for (row, controls) in self.rows.iter().zip(&self.controls) {
            match row {
                Row::Heading(_) => enabled = true,
                Row::Check { .. } => enabled = is_checked(controls.main),
                Row::Slider { .. } => {
                    for control in [Some(controls.main), controls.label, controls.value]
                        .into_iter()
                        .flatten()
                    {
                        // SAFETY: los controles viven tanto como el panel.
                        let _ = unsafe { EnableWindow(control, enabled) };
                    }
                }
            }
        }
    }

    fn changed(&self, control: HWND) {
        let Some(index) = self.controls.iter().position(|row| row.main == control) else {
            return;
        };
        let value = match &self.rows[index] {
            Row::Heading(_) => return,
            Row::Check { .. } => {
                self.refresh();
                u32::from(is_checked(control))
            }
            Row::Slider { describe, .. } => {
                let position = send(control, TBM_GETPOS, 0, 0) as u32;
                if let Some(text) = self.controls[index].value {
                    // SAFETY: el texto vive durante la llamada.
                    let _ = unsafe { SetWindowTextW(text, &HSTRING::from(describe(position))) };
                }
                position
            }
        };
        if let Ok(mut on_change) = self.on_change.try_borrow_mut() {
            on_change(index, value);
        }
    }
}

fn is_checked(control: HWND) -> bool {
    send(control, BM_GETCHECK, 0, 0) == BST_CHECKED.0 as isize
}

fn font(height: i32, weight: i32) -> HFONT {
    let mut description = LOGFONTW {
        lfHeight: -height,
        lfWeight: weight,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };
    for (unit, letter) in description
        .lfFaceName
        .iter_mut()
        .zip("Segoe UI".encode_utf16())
    {
        *unit = letter;
    }
    // SAFETY: la descripción es válida.
    unsafe { CreateFontIndirectW(&description) }
}

/// Corrige la esquina para que la ventana quepa en el monitor del cursor.
fn keep_on_screen(corner: POINT, size: POINT) -> POINT {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `monitor` indica su propio tamaño.
    let known = unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(corner, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    };
    if !known.as_bool() {
        return corner;
    }
    let area = monitor.rcWork;
    POINT {
        x: corner.x.min(area.right - size.x).max(area.left),
        y: corner.y.min(area.bottom - size.y).max(area.top),
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    // SAFETY: el puntero es nulo o apunta al `Panel` de `show`, que no se suelta hasta
    // que termina su bucle de mensajes. Solo se usa por referencia compartida.
    unsafe {
        let panel = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Panel).as_ref();
        match (message, panel) {
            (WM_COMMAND, _) if second.0 == 0 && first.0 & 0xFFFF == IDCANCEL.0 as usize => {
                let _ = DestroyWindow(window);
            }
            (WM_COMMAND, Some(panel)) if (first.0 >> 16) as u32 & 0xFFFF == BN_CLICKED => {
                panel.changed(HWND(second.0 as _));
            }
            (WM_HSCROLL, Some(panel)) => panel.changed(HWND(second.0 as _)),
            (WM_DPICHANGED, Some(panel)) => {
                panel.arrange(window);
            }
            (WM_DESTROY, _) => {
                WINDOW.store(0, Ordering::Relaxed);
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(window, message, first, second),
        }
    }
    LRESULT(0)
}
