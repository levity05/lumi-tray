use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Ru,
    En,
}

impl Default for Language {
    fn default() -> Self {
        Self::Ru
    }
}

pub struct Strings {
    pub title_monitors: &'static str,
    pub title_settings: &'static str,
    pub tip_back: &'static str,
    pub tip_settings: &'static str,
    pub tip_light_theme: &'static str,
    pub tip_dark_theme: &'static str,
    pub tip_refresh: &'static str,
    pub no_monitors: &'static str,
    pub primary_suffix: &'static str,
    pub label_screen: &'static str,
    pub label_hz: &'static str,
    pub hz_unit: &'static str,
    pub confirm_keep_prefix: &'static str,
    pub sec_unit: &'static str,
    pub btn_keep: &'static str,
    pub btn_revert: &'static str,
    pub setting_language: &'static str,
    pub setting_theme: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub setting_step: &'static str,
    pub setting_autostart: &'static str,
    pub setting_start_minimized: &'static str,
    pub setting_confirm_mode: &'static str,
    pub setting_relative_master: &'static str,
    pub setting_soft_gamma: &'static str,
    pub btn_refresh_monitors: &'static str,
    pub btn_quit: &'static str,
    pub toast_refreshed: &'static str,
    pub toast_saved: &'static str,
    pub toast_reverted: &'static str,
    pub toast_autostart_on: &'static str,
    pub toast_autostart_off: &'static str,
    pub toast_applied_prefix: &'static str,
    pub toast_error_prefix: &'static str,
    pub badge_na: &'static str,
}

impl Strings {
    pub fn for_lang(lang: Language) -> &'static Self {
        match lang {
            Language::Ru => &RU,
            Language::En => &EN,
        }
    }
}

static RU: Strings = Strings {
    title_monitors: "Яркость и экраны",
    title_settings: "Настройки LumiTray",
    tip_back: "Назад к экранам",
    tip_settings: "Настройки",
    tip_light_theme: "Светлая тема",
    tip_dark_theme: "Тёмная тема",
    tip_refresh: "Обновить список мониторов",
    no_monitors: "Мониторы не найдены",
    primary_suffix: "(Основной)",
    label_screen: "Экран:",
    label_hz: "Гц:",
    hz_unit: "Гц",
    confirm_keep_prefix: "Сохранить режим? Откат через",
    sec_unit: "с",
    btn_keep: "Сохранить",
    btn_revert: "Отменить",
    setting_language: "Язык / Language",
    setting_theme: "Тема оформления",
    theme_dark: "Тёмная",
    theme_light: "Светлая",
    setting_step: "Шаг яркости",
    setting_autostart: "Запускать вместе с Windows (автозапуск)",
    setting_start_minimized: "Запускать свёрнутым в системный трей",
    setting_confirm_mode: "Подтверждать смену разрешения и Гц (автооткат 15с)",
    setting_relative_master: "Общая яркость сохраняет разницу между экранами",
    setting_soft_gamma: "Программная яркость (если монитор без DDC/CI)",
    btn_refresh_monitors: "Обновить мониторы",
    btn_quit: "Выход",
    toast_refreshed: "Список мониторов обновлён",
    toast_saved: "Настройки экрана сохранены",
    toast_reverted: "Предыдущий режим экрана восстановлен",
    toast_autostart_on: "Добавлено в автозапуск Windows",
    toast_autostart_off: "Удалено из автозапуска Windows",
    toast_applied_prefix: "Применено:",
    toast_error_prefix: "Ошибка:",
    badge_na: "Н/Д",
};

static EN: Strings = Strings {
    title_monitors: "Brightness & Displays",
    title_settings: "LumiTray Settings",
    tip_back: "Back to displays",
    tip_settings: "Settings",
    tip_light_theme: "Light theme",
    tip_dark_theme: "Dark theme",
    tip_refresh: "Refresh monitors",
    no_monitors: "No monitors detected",
    primary_suffix: "(Primary)",
    label_screen: "Display:",
    label_hz: "Hz:",
    hz_unit: "Hz",
    confirm_keep_prefix: "Keep display mode? Reverting in",
    sec_unit: "s",
    btn_keep: "Keep",
    btn_revert: "Revert",
    setting_language: "Language / Язык",
    setting_theme: "Theme",
    theme_dark: "Dark",
    theme_light: "Light",
    setting_step: "Brightness step",
    setting_autostart: "Start with Windows (Autostart)",
    setting_start_minimized: "Start minimized to system tray",
    setting_confirm_mode: "Confirm resolution & Hz changes (15s auto-revert)",
    setting_relative_master: "Master slider keeps relative offsets",
    setting_soft_gamma: "Software brightness fallback (no DDC/CI)",
    btn_refresh_monitors: "Refresh monitors",
    btn_quit: "Quit",
    toast_refreshed: "Monitor list refreshed",
    toast_saved: "Display settings saved",
    toast_reverted: "Previous display mode restored",
    toast_autostart_on: "Added to Windows startup",
    toast_autostart_off: "Removed from Windows startup",
    toast_applied_prefix: "Applied:",
    toast_error_prefix: "Error:",
    badge_na: "N/A",
};
