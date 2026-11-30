#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod display;
mod i18n;
mod theme;
mod tray;

use config::{set_autostart, AppConfig, ThemeMode};
use display::{apply_display_mode, enumerate_monitors, BrightnessWorker, DisplayMode, MonitorInfo};
use i18n::{Language, Strings};
use egui::{
    Align, Color32, ComboBox, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand,
};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray::{
    compute_flyout_position, create_tray, win32_hide, win32_show_and_position, window_icon_data,
    TrayCommand, TrayHandle,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

const WINDOW_WIDTH: f32 = 388.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Monitors,
    Settings,
}

struct PendingModeRevert {
    device_name: String,
    previous_mode: DisplayMode,
    applied_mode: DisplayMode,
    deadline: Instant,
}

struct LumiTrayApp {
    config: AppConfig,
    monitors: Vec<MonitorInfo>,
    master_brightness: u32,
    worker: BrightnessWorker,
    tray_rx: Receiver<TrayCommand>,
    _tray_handle: Option<TrayHandle>,
    visible: bool,
    hwnd_shared: Arc<AtomicIsize>,
    last_shown: Instant,
    last_hidden: Instant,
    view: ActiveView,
    pending_revert: Option<PendingModeRevert>,
    status_toast: Option<(String, Instant)>,
    last_window_height: f32,
    has_initialized_visibility: bool,
    keep_open: bool,
}

impl LumiTrayApp {
    fn new(cc: &eframe::CreationContext<'_>, start_minimized_arg: bool) -> Self {
        install_windows_font(&cc.egui_ctx);

        let mut config = AppConfig::load();
        let args: Vec<String> = std::env::args().collect();
        let mut initial_view = ActiveView::Monitors;
        for w in args.windows(2) {
            match w[0].as_str() {
                "--theme" => match w[1].as_str() {
                    "light" => config.theme = ThemeMode::Light,
                    "dark" => config.theme = ThemeMode::Dark,
                    _ => {}
                },
                "--lang" => match w[1].as_str() {
                    "en" => config.language = Language::En,
                    "ru" => config.language = Language::Ru,
                    _ => {}
                },
                "--view" => {
                    if w[1] == "settings" {
                        initial_view = ActiveView::Settings;
                    }
                }
                _ => {}
            }
        }

        let monitors = enumerate_monitors(config.software_gamma_fallback);
        let master_brightness = compute_master_brightness(&monitors, config.brightness_step);

        let keep_open = args.iter().any(|a| a == "--keep-open");
        let should_start_hidden = !keep_open && (start_minimized_arg || config.start_minimized);
        let hwnd_shared = Arc::new(AtomicIsize::new(find_app_hwnd()));

        let (tx, rx) = mpsc::channel();
        let tray_handle = create_tray(tx, cc.egui_ctx.clone(), hwnd_shared.clone()).ok();

        Self {
            config,
            monitors,
            master_brightness,
            worker: BrightnessWorker::spawn(),
            tray_rx: rx,
            _tray_handle: tray_handle,
            visible: !should_start_hidden,
            hwnd_shared,
            last_shown: Instant::now(),
            last_hidden: Instant::now() - Duration::from_secs(10),
            view: initial_view,
            pending_revert: None,
            status_toast: None,
            last_window_height: 360.0,
            has_initialized_visibility: false,
            keep_open,
        }
    }

    fn s(&self) -> &'static Strings {
        Strings::for_lang(self.config.language)
    }

    fn desired_height(&self) -> f32 {
        match self.view {
            ActiveView::Settings => 425.0,
            ActiveView::Monitors => {
                let header = 92.0;
                let per_monitor = 122.0;
                let count = self.monitors.len().max(1) as f32;
                let revert_extra = if self.pending_revert.is_some() { 54.0 } else { 0.0 };
                let toast_extra = if self.status_toast.is_some() { 28.0 } else { 0.0 };
                (header + count * per_monitor + revert_extra + toast_extra + 24.0).clamp(230.0, 680.0)
            }
        }
    }

    fn ensure_hwnd(&self) -> isize {
        let mut h = self.hwnd_shared.load(Ordering::SeqCst);
        if h == 0 {
            h = find_app_hwnd();
            if h != 0 {
                self.hwnd_shared.store(h, Ordering::SeqCst);
            }
        }
        h
    }

    fn show_popup(&mut self, ctx: &egui::Context) {
        self.visible = true;
        self.last_shown = Instant::now();
        let h = self.desired_height();
        self.last_window_height = h;
        let ppp = ctx.pixels_per_point();
        let pos = compute_flyout_position(WINDOW_WIDTH, h, ppp);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(WINDOW_WIDTH, h)));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        win32_show_and_position(self.ensure_hwnd());
        ctx.request_repaint();
    }

    fn hide_popup(&mut self, ctx: &egui::Context) {
        self.visible = false;
        self.last_hidden = Instant::now();
        win32_hide(self.ensure_hwnd());
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn refresh_monitors(&mut self) {
        self.monitors = enumerate_monitors(self.config.software_gamma_fallback);
        self.master_brightness =
            compute_master_brightness(&self.monitors, self.config.brightness_step);
        let msg = self.s().toast_refreshed;
        self.set_toast(msg);
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn apply_master_brightness(&mut self, new_val: u32) {
        let snapped = snap_step(new_val, self.config.brightness_step);
        let old = self.master_brightness as i32;
        let delta = snapped as i32 - old;
        self.master_brightness = snapped;

        for mon in &mut self.monitors {
            let target = if self.config.sync_master_relative {
                (mon.brightness as i32 + delta).clamp(0, 100) as u32
            } else {
                snapped
            };
            let target = snap_step(target, self.config.brightness_step);
            mon.brightness = target;
            self.worker.set(mon, target);
        }
    }

    fn apply_monitor_brightness(&mut self, idx: usize, new_val: u32) {
        let snapped = snap_step(new_val, self.config.brightness_step);
        if let Some(mon) = self.monitors.get_mut(idx) {
            if mon.brightness != snapped {
                mon.brightness = snapped;
                self.worker.set(mon, snapped);
                self.master_brightness =
                    compute_master_brightness(&self.monitors, self.config.brightness_step);
            }
        }
    }

    fn all_device_names(&self) -> Vec<String> {
        self.monitors.iter().map(|m| m.device_name.clone()).collect()
    }

    fn change_monitor_mode(&mut self, idx: usize, new_mode: DisplayMode, ctx: &egui::Context) {
        let all_devs = self.all_device_names();
        let Some(mon) = self.monitors.get_mut(idx) else {
            return;
        };
        let prev = mon.current_mode;
        if prev == new_mode {
            return;
        }
        let dev = mon.device_name.clone();
        // When confirmation is enabled, apply temporarily first (never corrupts registry!)
        let persist_now = !self.config.confirm_display_change;
        match apply_display_mode(&dev, new_mode, &all_devs, persist_now) {
            Ok(()) => {
                mon.current_mode = new_mode;
                if self.config.confirm_display_change {
                    self.pending_revert = Some(PendingModeRevert {
                        device_name: dev,
                        previous_mode: prev,
                        applied_mode: new_mode,
                        deadline: Instant::now() + Duration::from_secs(15),
                    });
                } else {
                    let s = self.s();
                    self.set_toast(format!(
                        "{} {}×{} @ {} {}",
                        s.toast_applied_prefix,
                        new_mode.width,
                        new_mode.height,
                        new_mode.refresh_hz,
                        s.hz_unit
                    ));
                }
                // Re-anchor popup inside new screen bounds so it never gets pushed off-screen
                self.show_popup(ctx);
            }
            Err(e) => {
                let prefix = self.s().toast_error_prefix;
                self.set_toast(format!("{prefix} {e}"));
            }
        }
    }

    fn confirm_pending_mode(&mut self) {
        if let Some(pending) = self.pending_revert.take() {
            let all_devs = self.all_device_names();
            let _ = apply_display_mode(&pending.device_name, pending.applied_mode, &all_devs, true);
            let msg = self.s().toast_saved;
            self.set_toast(msg);
        }
    }

    fn revert_pending_mode(&mut self, ctx: Option<&egui::Context>) {
        if let Some(pending) = self.pending_revert.take() {
            let all_devs = self.all_device_names();
            if apply_display_mode(&pending.device_name, pending.previous_mode, &all_devs, true)
                .is_ok()
            {
                if let Some(mon) = self
                    .monitors
                    .iter_mut()
                    .find(|m| m.device_name == pending.device_name)
                {
                    mon.current_mode = pending.previous_mode;
                }
                let msg = self.s().toast_reverted;
                self.set_toast(msg);
                if let Some(ctx) = ctx {
                    if self.visible {
                        self.show_popup(ctx);
                    }
                }
            }
        }
    }

    fn handle_tray_commands(&mut self, ctx: &egui::Context) {
        while let Ok(cmd) = self.tray_rx.try_recv() {
            match cmd {
                TrayCommand::ShowPopup => {
                    if self.last_hidden.elapsed() < Duration::from_millis(240) {
                        self.hide_popup(ctx);
                    } else {
                        self.view = ActiveView::Monitors;
                        self.show_popup(ctx);
                    }
                }
                TrayCommand::HidePopup => {
                    self.hide_popup(ctx);
                }
                TrayCommand::OpenSettings => {
                    self.view = ActiveView::Settings;
                    self.show_popup(ctx);
                }
                TrayCommand::ToggleTheme => {
                    self.config.theme = match self.config.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                    self.config.save();
                }
                TrayCommand::RefreshMonitors => {
                    self.refresh_monitors();
                }
                TrayCommand::Quit => {
                    self.revert_pending_mode(None);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
}

impl eframe::App for LumiTrayApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ensure_hwnd();

        if !self.has_initialized_visibility {
            self.has_initialized_visibility = true;
            if self.visible {
                self.show_popup(ctx);
            } else {
                self.hide_popup(ctx);
            }
        }

        self.handle_tray_commands(ctx);

        // Auto-revert countdown check
        if let Some(pending) = &self.pending_revert {
            if Instant::now() >= pending.deadline {
                self.revert_pending_mode(Some(ctx));
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }

        // Toast expiration
        if let Some((_, until)) = &self.status_toast {
            if Instant::now() >= *until {
                self.status_toast = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        // Auto-hide flyout when user clicks outside (like EarTrumpet), unless confirming mode revert
        if self.visible
            && !self.keep_open
            && self.pending_revert.is_none()
            && self.last_shown.elapsed() > Duration::from_millis(300)
        {
            let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
            if !focused {
                self.hide_popup(ctx);
                return;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.hide_popup(ctx);
                return;
            }
        }

        if !self.visible {
            return;
        }

        // Adjust window height dynamically when switching views / banners
        let desired_h = self.desired_height();
        if (desired_h - self.last_window_height).abs() > 2.0 {
            self.last_window_height = desired_h;
            let ppp = ctx.pixels_per_point();
            let pos = compute_flyout_position(WINDOW_WIDTH, desired_h, ppp);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                WINDOW_WIDTH,
                desired_h,
            )));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }

        let palette = theme::apply_theme(ctx, self.config.theme);

        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(palette.bg)
                    .stroke(Stroke::new(1.0_f32, palette.border)),
            )
            .show(ctx, |ui| {
                // === TOP ACCENT HEADER (EarTrumpet style) ===
                Frame::NONE
                    .fill(palette.header_bg)
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // Header title row + quick actions
                        let s = self.s();
                        ui.horizontal(|ui| {
                            let title = match self.view {
                                ActiveView::Monitors => s.title_monitors,
                                ActiveView::Settings => s.title_settings,
                            };
                            ui.label(
                                RichText::new(title)
                                    .size(14.0)
                                    .strong()
                                    .color(palette.header_text),
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // Settings / Back button
                                let settings_tip = if self.view == ActiveView::Settings {
                                    s.tip_back
                                } else {
                                    s.tip_settings
                                };
                                if header_icon_button(ui, settings_tip, palette, |p, rect, col| {
                                    if self.view == ActiveView::Settings {
                                        draw_back_icon(p, rect, col);
                                    } else {
                                        draw_gear_icon(p, rect, col);
                                    }
                                })
                                .clicked()
                                {
                                    self.view = match self.view {
                                        ActiveView::Monitors => ActiveView::Settings,
                                        ActiveView::Settings => ActiveView::Monitors,
                                    };
                                }

                                // Theme toggle button
                                let theme_tip = match self.config.theme {
                                    ThemeMode::Dark => s.tip_light_theme,
                                    ThemeMode::Light => s.tip_dark_theme,
                                };
                                if header_icon_button(ui, theme_tip, palette, |p, rect, col| {
                                    match self.config.theme {
                                        ThemeMode::Dark => draw_sun_icon(p, rect, col),
                                        ThemeMode::Light => draw_moon_icon(p, rect, col),
                                    }
                                })
                                .clicked()
                                {
                                    self.config.theme = match self.config.theme {
                                        ThemeMode::Dark => ThemeMode::Light,
                                        ThemeMode::Light => ThemeMode::Dark,
                                    };
                                    self.config.save();
                                }

                                // Refresh monitors button
                                if header_icon_button(
                                    ui,
                                    s.tip_refresh,
                                    palette,
                                    draw_refresh_icon,
                                )
                                .clicked()
                                {
                                    self.refresh_monitors();
                                }
                            });
                        });

                        // Master brightness slider inside accent header (Monitors view)
                        if self.view == ActiveView::Monitors {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                                draw_sun_icon(ui.painter(), icon_rect, palette.header_text);

                                ui.add_space(4.0);
                                let mut master_val = self.master_brightness;
                                let slider_w = (ui.available_width() - 56.0).max(120.0);
                                let changed = ear_trumpet_slider(
                                    ui,
                                    &mut master_val,
                                    self.config.brightness_step,
                                    slider_w,
                                    palette.slider_header_track,
                                    Color32::from_rgb(130, 206, 255),
                                    Color32::WHITE,
                                );
                                if changed {
                                    self.apply_master_brightness(master_val);
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{}", self.master_brightness))
                                            .size(22.0)
                                            .color(palette.header_text),
                                    );
                                });
                            });
                        }
                    });

                // === BODY ===
                match self.view {
                    ActiveView::Monitors => self.ui_monitors_view(ui, palette),
                    ActiveView::Settings => self.ui_settings_view(ui, palette),
                }
            });
    }
}

impl LumiTrayApp {
    fn ui_monitors_view(&mut self, ui: &mut Ui, palette: theme::Palette) {
        let s = self.s();
        // Pending display mode confirmation banner
        if let Some(pending) = &self.pending_revert {
            let secs = pending
                .deadline
                .saturating_duration_since(Instant::now())
                .as_secs();
            let mut keep = false;
            let mut revert = false;

            Frame::NONE
                .fill(palette.warning_bg)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {}{}",
                                s.confirm_keep_prefix,
                                secs + 1,
                                s.sec_unit
                            ))
                            .size(12.5)
                            .strong()
                            .color(palette.warning_text),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(s.btn_revert).clicked() {
                                revert = true;
                            }
                            if ui.button(s.btn_keep).clicked() {
                                keep = true;
                            }
                        });
                    });
                });

            if keep {
                self.confirm_pending_mode();
            } else if revert {
                self.revert_pending_mode(Some(ui.ctx()));
            }
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        if self.monitors.is_empty() {
                            ui.vertical_centered(|ui| {
                                ui.add_space(20.0);
                                ui.label(
                                    RichText::new(s.no_monitors)
                                        .size(14.0)
                                        .color(palette.muted),
                                );
                            });
                            return;
                        }

                        let mut brightness_change: Option<(usize, u32)> = None;
                        let mut mode_change: Option<(usize, DisplayMode)> = None;

                        for (idx, mon) in self.monitors.iter().enumerate() {
                            Frame::NONE
                                .fill(palette.surface)
                                .corner_radius(CornerRadius::same(6))
                                .stroke(Stroke::new(1.0_f32, palette.border))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());

                                    // Row 1: Monitor name + primary indicator + method badge
                                    ui.horizontal(|ui| {
                                        let (mrect, _) = ui.allocate_exact_size(
                                            Vec2::splat(16.0),
                                            Sense::hover(),
                                        );
                                        draw_monitor_icon(
                                            ui.painter(),
                                            mrect,
                                            if mon.is_primary {
                                                palette.accent
                                            } else {
                                                palette.muted
                                            },
                                        );

                                        let label = if mon.is_primary {
                                            format!("{} {}", mon.friendly_name, s.primary_suffix)
                                        } else {
                                            mon.friendly_name.clone()
                                        };
                                        ui.label(
                                            RichText::new(label)
                                                .size(12.5)
                                                .strong()
                                                .color(palette.text),
                                        );

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let badge_text = if mon.brightness_method
                                                == display::BrightnessMethod::Unavailable
                                            {
                                                s.badge_na
                                            } else {
                                                mon.brightness_method.badge()
                                            };
                                            Frame::NONE
                                                .fill(palette.badge_bg)
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(5, 1))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new(badge_text)
                                                            .size(10.5)
                                                            .color(palette.muted),
                                                    );
                                                });
                                        });
                                    });

                                    ui.add_space(4.0);

                                    // Row 2: Brightness slider (step 5% default) + large readout
                                    ui.horizontal(|ui| {
                                        let (srect, _) = ui.allocate_exact_size(
                                            Vec2::splat(20.0),
                                            Sense::hover(),
                                        );
                                        draw_sun_icon(ui.painter(), srect, palette.muted);

                                        let mut b = mon.brightness;
                                        let slider_w = (ui.available_width() - 48.0).max(110.0);
                                        let enabled = mon.brightness_method
                                            != display::BrightnessMethod::Unavailable;
                                        ui.add_enabled_ui(enabled, |ui| {
                                            if ear_trumpet_slider(
                                                ui,
                                                &mut b,
                                                self.config.brightness_step,
                                                slider_w,
                                                palette.slider_track,
                                                palette.accent,
                                                palette.slider_thumb,
                                            ) {
                                                brightness_change = Some((idx, b));
                                            }
                                        });

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!("{}", mon.brightness))
                                                    .size(19.0)
                                                    .color(if enabled {
                                                        palette.text
                                                    } else {
                                                        palette.muted
                                                    }),
                                            );
                                        });
                                    });

                                    ui.add_space(4.0);

                                    // Row 3: Separate Resolution & Refresh Rate (Hz) selectors
                                    ui.horizontal(|ui| {
                                        let cur_res = mon.current_resolution();
                                        let cur_hz = mon.current_mode.refresh_hz;

                                        ui.label(
                                            RichText::new(s.label_screen)
                                                .size(11.5)
                                                .color(palette.muted),
                                        );

                                        ComboBox::from_id_salt(format!("res_{}", mon.id))
                                            .width(126.0)
                                            .selected_text(cur_res.label())
                                            .show_ui(ui, |ui| {
                                                for &res in &mon.resolutions_desc {
                                                    let selected = res == cur_res;
                                                    if ui
                                                        .selectable_label(selected, res.label())
                                                        .clicked()
                                                        && !selected
                                                    {
                                                        let rates = mon
                                                            .modes_by_res
                                                            .get(&res)
                                                            .cloned()
                                                            .unwrap_or_else(|| vec![cur_hz]);
                                                        let next_hz = if rates.contains(&cur_hz) {
                                                            cur_hz
                                                        } else {
                                                            *rates.first().unwrap_or(&60)
                                                        };
                                                        mode_change = Some((
                                                            idx,
                                                            DisplayMode {
                                                                width: res.width,
                                                                height: res.height,
                                                                refresh_hz: next_hz,
                                                            },
                                                        ));
                                                    }
                                                }
                                            });

                                        ui.add_space(6.0);

                                        ui.label(
                                            RichText::new(s.label_hz)
                                                .size(11.5)
                                                .color(palette.muted),
                                        );

                                        let rates = mon.available_hz_for_current_res();
                                        ComboBox::from_id_salt(format!("hz_{}", mon.id))
                                            .width(78.0)
                                            .selected_text(format!("{} {}", cur_hz, s.hz_unit))
                                            .show_ui(ui, |ui| {
                                                for &hz in &rates {
                                                    let selected = hz == cur_hz;
                                                    if ui
                                                        .selectable_label(
                                                            selected,
                                                            format!("{} {}", hz, s.hz_unit),
                                                        )
                                                        .clicked()
                                                        && !selected
                                                    {
                                                        mode_change = Some((
                                                            idx,
                                                            DisplayMode {
                                                                width: cur_res.width,
                                                                height: cur_res.height,
                                                                refresh_hz: hz,
                                                            },
                                                        ));
                                                    }
                                                }
                                            });
                                    });
                                });

                            if idx + 1 < self.monitors.len() {
                                ui.add_space(6.0);
                            }
                        }

                        if let Some((idx, b)) = brightness_change {
                            self.apply_monitor_brightness(idx, b);
                        }
                        if let Some((idx, mode)) = mode_change {
                            self.change_monitor_mode(idx, mode, ui.ctx());
                        }

                        if let Some((msg, _)) = &self.status_toast {
                            ui.add_space(6.0);
                            ui.label(RichText::new(msg).size(11.5).color(palette.accent));
                        }
                    });
            });
    }

    fn ui_settings_view(&mut self, ui: &mut Ui, palette: theme::Palette) {
        let s = self.s();
        Frame::NONE
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Language selector (RU / EN)
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.setting_language).size(13.0).color(palette.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .selectable_label(self.config.language == Language::En, "English")
                            .clicked()
                        {
                            self.config.language = Language::En;
                            self.config.save();
                        }
                        if ui
                            .selectable_label(self.config.language == Language::Ru, "Русский")
                            .clicked()
                        {
                            self.config.language = Language::Ru;
                            self.config.save();
                        }
                    });
                });

                ui.add_space(6.0);

                // Theme selector
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.setting_theme).size(13.0).color(palette.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .selectable_label(self.config.theme == ThemeMode::Light, s.theme_light)
                            .clicked()
                        {
                            self.config.theme = ThemeMode::Light;
                            self.config.save();
                        }
                        if ui
                            .selectable_label(self.config.theme == ThemeMode::Dark, s.theme_dark)
                            .clicked()
                        {
                            self.config.theme = ThemeMode::Dark;
                            self.config.save();
                        }
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                // Step selector
                ui.horizontal(|ui| {
                    ui.label(RichText::new(s.setting_step).size(13.0).color(palette.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for step in [10u32, 5, 1] {
                            if ui
                                .selectable_label(
                                    self.config.brightness_step == step,
                                    format!("{step}%"),
                                )
                                .clicked()
                            {
                                self.config.brightness_step = step;
                                self.config.save();
                            }
                        }
                    });
                });

                ui.add_space(8.0);

                // Autostart checkbox
                let mut autostart = self.config.autostart;
                if ui.checkbox(&mut autostart, s.setting_autostart).changed() {
                    match set_autostart(autostart) {
                        Ok(()) => {
                            self.config.autostart = autostart;
                            self.config.save();
                            self.set_toast(if autostart {
                                s.toast_autostart_on
                            } else {
                                s.toast_autostart_off
                            });
                        }
                        Err(e) => {
                            self.set_toast(e);
                        }
                    }
                }

                // Start minimized
                if ui
                    .checkbox(&mut self.config.start_minimized, s.setting_start_minimized)
                    .changed()
                {
                    self.config.save();
                }

                // Confirm display change
                if ui
                    .checkbox(
                        &mut self.config.confirm_display_change,
                        s.setting_confirm_mode,
                    )
                    .changed()
                {
                    self.config.save();
                }

                // Relative master brightness
                if ui
                    .checkbox(
                        &mut self.config.sync_master_relative,
                        s.setting_relative_master,
                    )
                    .changed()
                {
                    self.config.save();
                }

                // Software gamma fallback
                if ui
                    .checkbox(
                        &mut self.config.software_gamma_fallback,
                        s.setting_soft_gamma,
                    )
                    .changed()
                {
                    self.config.save();
                    self.refresh_monitors();
                }

                if let Some((msg, _)) = &self.status_toast {
                    ui.add_space(6.0);
                    ui.label(RichText::new(msg).size(11.5).color(palette.accent));
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    if ui.button(s.btn_refresh_monitors).clicked() {
                        self.refresh_monitors();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new(s.btn_quit).color(Color32::from_rgb(235, 95, 95)))
                            .clicked()
                        {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}

/// Custom EarTrumpet-style sleek pill slider with step snapping & mouse-wheel support.
fn ear_trumpet_slider(
    ui: &mut Ui,
    value: &mut u32,
    step: u32,
    width: f32,
    track_color: Color32,
    fill_color: Color32,
    thumb_color: Color32,
) -> bool {
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
    let mut changed = false;

    let pad_x = 6.0;
    let track_left = rect.left() + pad_x;
    let track_right = rect.right() - pad_x;
    let track_w = (track_right - track_left).max(1.0);

    if (response.dragged() || response.clicked()) && ui.is_enabled() {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let raw = (t * 100.0).round() as u32;
            let snapped = snap_step(raw, step);
            if snapped != *value {
                *value = snapped;
                changed = true;
            }
        }
    }

    // Mouse wheel support (±step) when hovering over the slider
    if response.hovered() && ui.is_enabled() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 1.0 {
            let dir: i32 = if scroll > 0.0 { 1 } else { -1 };
            let next = ((*value as i32) + dir * (step as i32)).clamp(0, 100) as u32;
            let snapped = snap_step(next, step);
            if snapped != *value {
                *value = snapped;
                changed = true;
            }
        }
    }

    let painter = ui.painter();
    let cy = rect.center().y;
    let t = (*value as f32 / 100.0).clamp(0.0, 1.0);
    let thumb_x = track_left + t * track_w;

    // Background track
    let track_rect = Rect::from_min_max(Pos2::new(track_left, cy - 1.5), Pos2::new(track_right, cy + 1.5));
    painter.rect_filled(track_rect, 1.5, track_color);

    // Filled active track
    let active_rect = Rect::from_min_max(Pos2::new(track_left, cy - 1.5), Pos2::new(thumb_x, cy + 1.5));
    painter.rect_filled(active_rect, 1.5, fill_color);

    // EarTrumpet-style vertical pill thumb
    let thumb_h = if response.hovered() || response.dragged() {
        18.0
    } else {
        16.0
    };
    let thumb_w = 7.0;
    let thumb_rect = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::new(thumb_w, thumb_h));
    painter.rect_filled(thumb_rect, 3.5, thumb_color);

    changed
}

fn header_icon_button(
    ui: &mut Ui,
    tooltip: &str,
    palette: theme::Palette,
    draw_fn: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            4.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 36),
        );
    }
    let icon_rect = rect.shrink(5.0);
    draw_fn(ui.painter(), icon_rect, palette.header_text);
    response.on_hover_text(tooltip)
}

fn draw_sun_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.24;
    painter.circle_stroke(c, r, Stroke::new(1.6_f32, color));
    let inner = r * 1.45;
    let outer = r * 2.05;
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        let p1 = Pos2::new(c.x + a.cos() * inner, c.y + a.sin() * inner);
        let p2 = Pos2::new(c.x + a.cos() * outer, c.y + a.sin() * outer);
        painter.line_segment([p1, p2], Stroke::new(1.4_f32, color));
    }
}

fn draw_moon_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.40;
    let mut pts = Vec::new();
    for i in 0..=16 {
        let a = 0.4 + (i as f32 / 16.0) * 4.5;
        pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(1.8_f32, color)));
}

fn draw_monitor_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let screen = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 1.0),
        Pos2::new(rect.right() - 1.0, rect.bottom() - 4.0),
    );
    painter.rect_stroke(screen, 2.0, Stroke::new(1.5_f32, color), StrokeKind::Inside);
    let cx = rect.center().x;
    painter.line_segment(
        [
            Pos2::new(cx, screen.bottom()),
            Pos2::new(cx, rect.bottom() - 1.0),
        ],
        Stroke::new(1.5_f32, color),
    );
    painter.line_segment(
        [
            Pos2::new(cx - 4.0, rect.bottom() - 1.0),
            Pos2::new(cx + 4.0, rect.bottom() - 1.0),
        ],
        Stroke::new(1.5_f32, color),
    );
}

fn draw_gear_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.25;
    painter.circle_stroke(c, r, Stroke::new(1.6_f32, color));
    for i in 0..6 {
        let a = (i as f32) * (std::f32::consts::TAU / 6.0);
        let p1 = Pos2::new(c.x + a.cos() * (r * 1.1), c.y + a.sin() * (r * 1.1));
        let p2 = Pos2::new(c.x + a.cos() * (r * 1.8), c.y + a.sin() * (r * 1.8));
        painter.line_segment([p1, p2], Stroke::new(1.8_f32, color));
    }
}

fn draw_refresh_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.38;
    let mut pts = Vec::new();
    for i in 0..=16 {
        let a = -0.3 + (i as f32 / 16.0) * 5.0;
        pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(1.6_f32, color)));
    let tip = Pos2::new(c.x + (-0.3f32).cos() * r, c.y + (-0.3f32).sin() * r);
    painter.line_segment(
        [tip, Pos2::new(tip.x - 4.0, tip.y - 1.0)],
        Stroke::new(1.6_f32, color),
    );
    painter.line_segment(
        [tip, Pos2::new(tip.x + 0.5, tip.y - 4.0)],
        Stroke::new(1.6_f32, color),
    );
}

fn draw_back_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let cy = rect.center().y;
    let l = rect.left() + 2.0;
    let r = rect.right() - 2.0;
    painter.line_segment([Pos2::new(l, cy), Pos2::new(r, cy)], Stroke::new(1.7_f32, color));
    painter.line_segment(
        [Pos2::new(l, cy), Pos2::new(l + 5.0, cy - 4.5)],
        Stroke::new(1.7_f32, color),
    );
    painter.line_segment(
        [Pos2::new(l, cy), Pos2::new(l + 5.0, cy + 4.5)],
        Stroke::new(1.7_f32, color),
    );
}

fn snap_step(val: u32, step: u32) -> u32 {
    let step = step.max(1);
    let rounded = ((val + step / 2) / step) * step;
    rounded.min(100)
}

fn compute_master_brightness(monitors: &[MonitorInfo], step: u32) -> u32 {
    if monitors.is_empty() {
        return 100;
    }
    let sum: u32 = monitors.iter().map(|m| m.brightness).sum();
    snap_step(sum / monitors.len() as u32, step)
}

fn install_windows_font(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), FontData::from_owned(bytes).into());
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "segoe_ui".to_owned());
        }
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|s| {
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(13.0));
    });
}

fn find_app_hwnd() -> isize {
    unsafe {
        let title: Vec<u16> = "LumiTray"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr()))
            .map(|h| h.0 as isize)
            .unwrap_or(0)
    }
}

fn acquire_single_instance_mutex() -> bool {
    unsafe {
        let name: Vec<u16> = "Local\\LumiTray_SingleInstance_Mutex"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        if handle.is_err() {
            return false;
        }
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

fn main() -> eframe::Result<()> {
    // Diagnostic mode: write detected monitors & capabilities to diag.txt and exit
    if std::env::args().any(|a| a == "--diag") {
        let cfg = AppConfig::load();
        let mons = enumerate_monitors(cfg.software_gamma_fallback);
        let mut out = format!("Monitors detected: {}\n", mons.len());
        for m in &mons {
            out.push_str(&format!(
                "- {} ({}) primary={} brightness={}% method={:?} mode={}x{}@{}Hz resolutions={} rates_for_cur={:?}\n",
                m.friendly_name,
                m.device_name,
                m.is_primary,
                m.brightness,
                m.brightness_method,
                m.current_mode.width,
                m.current_mode.height,
                m.current_mode.refresh_hz,
                m.resolutions_desc.len(),
                m.available_hz_for_current_res(),
            ));
        }
        let _ = std::fs::write("diag.txt", out);
        return Ok(());
    }

    if !acquire_single_instance_mutex() {
        return Ok(());
    }

    let start_minimized_arg = std::env::args().any(|a| a == "--minimized");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LumiTray")
            .with_icon(window_icon_data())
            .with_inner_size([WINDOW_WIDTH, 320.0])
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_visible(!start_minimized_arg),
        ..Default::default()
    };

    eframe::run_native(
        "LumiTray",
        native_options,
        Box::new(move |cc| Ok(Box::new(LumiTrayApp::new(cc, start_minimized_arg)))),
    )
}
