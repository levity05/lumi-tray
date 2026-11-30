use egui::ViewportCommand;
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow,
    SystemParametersInfoW, HWND_TOPMOST, SPI_GETWORKAREA, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE,
    SW_RESTORE, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[derive(Debug, Clone, Copy)]
pub enum TrayCommand {
    ShowPopup,
    HidePopup,
    OpenSettings,
    ToggleTheme,
    RefreshMonitors,
    Quit,
}

pub struct TrayHandle {
    pub _tray_icon: TrayIcon,
}

/// Generates crisp RGBA sun-on-blue icon pixels (used for both tray icon & window icon).
pub fn generate_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let cx = (s - 1.0) * 0.5;
    let cy = (s - 1.0) * 0.5;
    let scale = s / 32.0;

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - cx) / scale;
            let dy = (y as f32 - cy) / scale;
            let dist = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx);

            let bg_alpha = ((15.4 - dist) / 0.9).clamp(0.0, 1.0);
            if bg_alpha <= 0.01 {
                continue;
            }

            let mut sun_alpha = 0.0f32;
            if dist <= 5.6 {
                sun_alpha = ((6.1 - dist).clamp(0.0, 1.0)).max(sun_alpha);
            }
            if (7.8..=12.4).contains(&dist) {
                let sector = (angle + std::f32::consts::PI) / std::f32::consts::FRAC_PI_4;
                let frac = (sector - sector.round()).abs();
                let ray_half = 0.16 * (10.5 / dist);
                if frac < ray_half {
                    let edge = ((ray_half - frac) / 0.06).clamp(0.0, 1.0);
                    let end_fade = ((12.4 - dist).min(dist - 7.8) / 0.9).clamp(0.0, 1.0);
                    sun_alpha = sun_alpha.max(edge * end_fade);
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            let r = 0.0 * (1.0 - sun_alpha) + 255.0 * sun_alpha;
            let g = 103.0 * (1.0 - sun_alpha) + 224.0 * sun_alpha;
            let b = 192.0 * (1.0 - sun_alpha) + 96.0 * sun_alpha;

            rgba[idx] = r.round() as u8;
            rgba[idx + 1] = g.round() as u8;
            rgba[idx + 2] = b.round() as u8;
            rgba[idx + 3] = (bg_alpha * 255.0).round() as u8;
        }
    }
    rgba
}

pub fn window_icon_data() -> egui::IconData {
    let size = 32;
    egui::IconData {
        rgba: generate_icon_rgba(size),
        width: size,
        height: size,
    }
}

/// Immediately shows, repositions inside the current monitor work area, and focuses the HWND.
pub fn win32_show_and_position(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let mut wrect = RECT::default();
        let (win_w, win_h) = if GetWindowRect(hwnd, &mut wrect).is_ok() {
            ((wrect.right - wrect.left).max(320), (wrect.bottom - wrect.top).max(200))
        } else {
            (388, 320)
        };

        let mut work = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let margin = 10;
            let mut pt = windows::Win32::Foundation::POINT::default();
            let desired_x = if GetCursorPos(&mut pt).is_ok() && pt.y >= work.bottom - 100 {
                (pt.x - win_w / 2).clamp(work.left + margin, (work.right - win_w - margin).max(work.left))
            } else {
                (work.right - win_w - margin).max(work.left)
            };
            let desired_y = (work.bottom - win_h - margin).max(work.top + margin);

            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                desired_x,
                desired_y,
                0,
                0,
                SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn win32_hide(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn win32_is_visible(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        IsWindowVisible(hwnd).as_bool()
    }
}

pub fn create_tray(
    tx: Sender<TrayCommand>,
    egui_ctx: egui::Context,
    hwnd_shared: Arc<AtomicIsize>,
) -> Result<TrayHandle, String> {
    let menu = Menu::new();
    let item_open = MenuItem::new("Открыть LumiTray", true, None);
    let item_theme = MenuItem::new("Сменить тему (Светлая / Тёмная)", true, None);
    let item_refresh = MenuItem::new("Обновить мониторы", true, None);
    let item_settings = MenuItem::new("Настройки", true, None);
    let item_quit = MenuItem::new("Выход", true, None);

    let id_open = item_open.id().clone();
    let id_theme = item_theme.id().clone();
    let id_refresh = item_refresh.id().clone();
    let id_settings = item_settings.id().clone();
    let id_quit = item_quit.id().clone();

    let _ = menu.append(&item_open);
    let _ = menu.append(&item_theme);
    let _ = menu.append(&item_refresh);
    let _ = menu.append(&item_settings);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let icon = Icon::from_rgba(generate_icon_rgba(32), 32, 32).expect("valid RGBA tray icon");
    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("LumiTray — Яркость, разрешение и Гц")
        .with_icon(icon)
        .build()
        .map_err(|e| format!("Не удалось создать иконку в трее: {e}"))?;

    let tx_click = tx.clone();
    let ctx_click = egui_ctx.clone();
    let hwnd_click = hwnd_shared.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let hwnd = hwnd_click.load(Ordering::SeqCst);
            if win32_is_visible(hwnd) {
                win32_hide(hwnd);
                let _ = tx_click.send(TrayCommand::HidePopup);
                ctx_click.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                win32_show_and_position(hwnd);
                let _ = tx_click.send(TrayCommand::ShowPopup);
                ctx_click.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx_click.send_viewport_cmd(ViewportCommand::Focus);
            }
            ctx_click.request_repaint();
        }
    }));

    let tx_menu = tx;
    let ctx_menu = egui_ctx;
    let hwnd_menu = hwnd_shared;
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let hwnd = hwnd_menu.load(Ordering::SeqCst);
        if event.id == id_open {
            win32_show_and_position(hwnd);
            let _ = tx_menu.send(TrayCommand::ShowPopup);
            ctx_menu.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx_menu.send_viewport_cmd(ViewportCommand::Focus);
            ctx_menu.request_repaint();
        } else if event.id == id_theme {
            let _ = tx_menu.send(TrayCommand::ToggleTheme);
            ctx_menu.request_repaint();
        } else if event.id == id_refresh {
            let _ = tx_menu.send(TrayCommand::RefreshMonitors);
            ctx_menu.request_repaint();
        } else if event.id == id_settings {
            win32_show_and_position(hwnd);
            let _ = tx_menu.send(TrayCommand::OpenSettings);
            ctx_menu.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx_menu.send_viewport_cmd(ViewportCommand::Focus);
            ctx_menu.request_repaint();
        } else if event.id == id_quit {
            let _ = tx_menu.send(TrayCommand::Quit);
            ctx_menu.send_viewport_cmd(ViewportCommand::Close);
            ctx_menu.request_repaint();
        }
    }));

    Ok(TrayHandle {
        _tray_icon: tray_icon,
    })
}

/// Computes the top-left logical position (in egui points) to anchor the flyout
/// right above the system tray (bottom-right of primary work area), like EarTrumpet.
pub fn compute_flyout_position(width_pts: f32, height_pts: f32, ppp: f32) -> egui::Pos2 {
    let scale = if ppp > 0.1 { ppp } else { 1.0 };
    unsafe {
        let mut work = RECT::default();
        let ok = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();

        if ok {
            let work_right = work.right as f32 / scale;
            let work_bottom = work.bottom as f32 / scale;
            let work_left = work.left as f32 / scale;
            let work_top = work.top as f32 / scale;

            let margin = 10.0;
            let mut pt = windows::Win32::Foundation::POINT::default();
            let desired_x = if GetCursorPos(&mut pt).is_ok() {
                let cx = pt.x as f32 / scale;
                let cy = pt.y as f32 / scale;
                if cy >= work_bottom - 80.0 {
                    (cx - width_pts * 0.5)
                        .clamp(work_left + margin, (work_right - width_pts - margin).max(work_left))
                } else {
                    (work_right - width_pts - margin).max(work_left)
                }
            } else {
                (work_right - width_pts - margin).max(work_left)
            };

            let desired_y = (work_bottom - height_pts - margin).max(work_top + margin);
            return egui::pos2(desired_x, desired_y);
        }
    }
    egui::pos2(800.0, 400.0)
}
