use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    Obsidian,
    PaperLight,
    Phosphor,
    VelvetDusk,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Obsidian,
        ThemeId::PaperLight,
        ThemeId::Phosphor,
        ThemeId::VelvetDusk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeId::Obsidian => "Obsidian",
            ThemeId::PaperLight => "Paper Light",
            ThemeId::Phosphor => "Phosphor",
            ThemeId::VelvetDusk => "Velvet Dusk",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMode {
    #[default]
    Solid,
    Acrylic,
    Mica,
}

impl BackdropMode {
    pub const ALL: [BackdropMode; 3] = [
        BackdropMode::Solid,
        BackdropMode::Acrylic,
        BackdropMode::Mica,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackdropMode::Solid => "Solid",
            BackdropMode::Acrylic => "Acrylic (Frosted Glass)",
            BackdropMode::Mica => "Mica",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridStyle {
    HorizontalLines,
    DotMatrix,
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub grid_style: GridStyle,
    pub dwm_border_colorref: u32,
    pub bg_solid: [u8; 4],
    pub bg_acrylic_tint: [u8; 4],
    pub bg_mica_tint: [u8; 4],
    pub border_normal: [u8; 4],
    pub border_overfit: [u8; 4],
    pub border_alert: [u8; 4],
    pub top_sheen: [u8; 4],
    pub chart_bg_solid: [u8; 4],
    pub chart_bg_translucent: [u8; 4],
    pub chart_border: [u8; 4],
    pub grid_color: [u8; 4],
    pub curve_start: [u8; 4],
    pub curve_end: [u8; 4],
    pub area_top_rgb: [u8; 3],
    pub area_top_alpha: f32,
    pub raw_line: [u8; 4],
    pub eval_line: [u8; 4],
    pub eval_dot_ring: [u8; 4],
    pub compare_line: [u8; 4],
    pub latest_dot_core: [u8; 4],
    pub alert_curve: [u8; 4],
    pub status_running: [u8; 4],
    pub status_stopped: [u8; 4],
    pub status_completed_ok: [u8; 4],
    pub status_warn: [u8; 4],
    pub status_alert: [u8; 4],
    pub text_primary: [u8; 4],
    pub text_hero: [u8; 4],
    pub text_secondary: [u8; 4],
    pub text_muted: [u8; 4],
    pub step_badge_bg: [u8; 4],
    pub step_badge_fg: [u8; 4],
    pub tick_pill_bg: [u8; 4],
    pub tick_fg: [u8; 4],
    pub delta_down_bg: [u8; 4],
    pub delta_down_fg: [u8; 4],
    pub delta_up_bg: [u8; 4],
    pub delta_up_fg: [u8; 4],
    pub btn_bg: [u8; 4],
    pub btn_bg_hover: [u8; 4],
    pub btn_bg_active: [u8; 4],
    pub btn_fg: [u8; 4],
    pub btn_fg_hover: [u8; 4],
    pub btn_fg_active: [u8; 4],
    pub progress_track: [u8; 4],
    pub crosshair: [u8; 4],
    pub hover_ring: [u8; 4],
    pub tooltip_bg: [u8; 4],
    pub tooltip_border: [u8; 4],
    pub tooltip_primary: [u8; 4],
    pub tooltip_secondary: [u8; 4],
    pub overfit_pill_bg: [u8; 4],
    pub overfit_pill_border: [u8; 4],
    pub overfit_pill_fg: [u8; 4],
    pub alert_pill_bg: [u8; 4],
    pub alert_pill_fg: [u8; 4],
}

pub fn color_f(c: [u8; 4]) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c[0] as f32 / 255.0,
        g: c[1] as f32 / 255.0,
        b: c[2] as f32 / 255.0,
        a: c[3] as f32 / 255.0,
    }
}

#[cfg(test)]
pub fn srgb_channel_to_linear(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_channel_to_linear(rgb[0])
        + 0.7152 * srgb_channel_to_linear(rgb[1])
        + 0.0722 * srgb_channel_to_linear(rgb[2])
}

#[cfg(test)]
pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
pub fn alpha_over(fg: [u8; 4], bg: [u8; 3]) -> [u8; 3] {
    let a = fg[3] as f64 / 255.0;
    let inv = 1.0 - a;
    [
        ((fg[0] as f64 * a + bg[0] as f64 * inv).round() as i32).clamp(0, 255) as u8,
        ((fg[1] as f64 * a + bg[1] as f64 * inv).round() as i32).clamp(0, 255) as u8,
        ((fg[2] as f64 * a + bg[2] as f64 * inv).round() as i32).clamp(0, 255) as u8,
    ]
}

pub fn palette(theme: ThemeId) -> ThemePalette {
    match theme {
        ThemeId::Obsidian => ThemePalette {
            is_dark: true,
            grid_style: GridStyle::HorizontalLines,
            dwm_border_colorref: 0x003A_2B25,
            bg_solid: [0x10, 0x13, 0x18, 255],
            bg_acrylic_tint: [0x10, 0x13, 0x18, 174],
            bg_mica_tint: [0x10, 0x13, 0x18, 138],
            border_normal: [0x2B, 0x33, 0x44, 255],
            border_overfit: [0xF5, 0x9E, 0x0B, 185],
            border_alert: [0xEF, 0x44, 0x44, 210],
            top_sheen: [0xFF, 0xFF, 0xFF, 16],
            chart_bg_solid: [0x14, 0x18, 0x22, 255],
            chart_bg_translucent: [0x12, 0x16, 0x20, 198],
            chart_border: [0x26, 0x2D, 0x3F, 235],
            grid_color: [0xFF, 0xFF, 0xFF, 14],
            curve_start: [0x38, 0xBD, 0xF8, 255],
            curve_end: [0x38, 0xBD, 0xF8, 255],
            area_top_rgb: [0x38, 0xBD, 0xF8],
            area_top_alpha: 0.24,
            raw_line: [0x60, 0xA5, 0xFA, 72],
            eval_line: [0xFB, 0xBF, 0x24, 250],
            eval_dot_ring: [0x14, 0x18, 0x22, 255],
            compare_line: [0x94, 0xA3, 0xB8, 120],
            latest_dot_core: [0xF0, 0xF9, 0xFF, 255],
            alert_curve: [0xF8, 0x71, 0x71, 255],
            status_running: [0x34, 0xD3, 0x99, 255],
            status_stopped: [0x94, 0xA3, 0xB8, 255],
            status_completed_ok: [0x38, 0xBD, 0xF8, 255],
            status_warn: [0xFB, 0xBF, 0x24, 255],
            status_alert: [0xF8, 0x71, 0x71, 255],
            text_primary: [0xF1, 0xF5, 0xF9, 255],
            text_hero: [0xF8, 0xFA, 0xFC, 255],
            text_secondary: [0xE2, 0xE8, 0xF0, 255],
            text_muted: [0xA4, 0xB1, 0xC6, 255],
            step_badge_bg: [0x1C, 0x22, 0x30, 235],
            step_badge_fg: [0xB4, 0xC0, 0xD4, 255],
            tick_pill_bg: [0x12, 0x16, 0x20, 236],
            tick_fg: [0xA4, 0xB1, 0xC6, 255],
            delta_down_bg: [0x10, 0xB9, 0x81, 48],
            delta_down_fg: [0x6E, 0xE7, 0xB7, 255],
            delta_up_bg: [0xEF, 0x44, 0x44, 52],
            delta_up_fg: [0xFC, 0xA5, 0xA5, 255],
            btn_bg: [0x1B, 0x21, 0x2E, 235],
            btn_bg_hover: [0x2A, 0x33, 0x47, 245],
            btn_bg_active: [0x16, 0x31, 0x4D, 245],
            btn_fg: [0xA8, 0xB5, 0xC9, 255],
            btn_fg_hover: [0xF8, 0xFA, 0xFC, 255],
            btn_fg_active: [0x56, 0xCC, 0xFA, 255],
            progress_track: [0x1D, 0x23, 0x30, 220],
            crosshair: [0xE2, 0xE8, 0xF0, 82],
            hover_ring: [0xF8, 0xFA, 0xFC, 245],
            tooltip_bg: [0x0B, 0x0E, 0x14, 245],
            tooltip_border: [0x34, 0x3E, 0x54, 255],
            tooltip_primary: [0xF1, 0xF5, 0xF9, 255],
            tooltip_secondary: [0xB0, 0xBC, 0xD0, 255],
            overfit_pill_bg: [0xF5, 0x9E, 0x0B, 46],
            overfit_pill_border: [0xF5, 0x9E, 0x0B, 110],
            overfit_pill_fg: [0xFD, 0xE6, 0x8A, 255],
            alert_pill_bg: [0xEF, 0x44, 0x44, 54],
            alert_pill_fg: [0xFE, 0xCA, 0xCA, 255],
        },
        ThemeId::PaperLight => ThemePalette {
            is_dark: false,
            grid_style: GridStyle::HorizontalLines,
            dwm_border_colorref: 0x00DF_D8D0,
            bg_solid: [0xF6, 0xF7, 0xFA, 255],
            bg_acrylic_tint: [0xF6, 0xF7, 0xFA, 186],
            bg_mica_tint: [0xF6, 0xF7, 0xFA, 148],
            border_normal: [0xD0, 0xD7, 0xE3, 255],
            border_overfit: [0xB4, 0x53, 0x09, 200],
            border_alert: [0xB9, 0x1C, 0x1C, 210],
            top_sheen: [0xFF, 0xFF, 0xFF, 200],
            chart_bg_solid: [0xFF, 0xFF, 0xFF, 255],
            chart_bg_translucent: [0xFF, 0xFF, 0xFF, 208],
            chart_border: [0xD9, 0xE0, 0xEB, 245],
            grid_color: [0x0F, 0x17, 0x2A, 18],
            curve_start: [0x1D, 0x4E, 0xD8, 255],
            curve_end: [0x25, 0x63, 0xEB, 255],
            area_top_rgb: [0x3B, 0x82, 0xF6],
            area_top_alpha: 0.18,
            raw_line: [0x47, 0x55, 0x69, 64],
            eval_line: [0xAD, 0x34, 0x08, 250],
            eval_dot_ring: [0xFF, 0xFF, 0xFF, 255],
            compare_line: [0x47, 0x55, 0x69, 128],
            latest_dot_core: [0x1E, 0x40, 0xAF, 255],
            alert_curve: [0xB9, 0x1C, 0x1C, 255],
            status_running: [0x05, 0x96, 0x69, 255],
            status_stopped: [0x64, 0x74, 0x8B, 255],
            status_completed_ok: [0x1D, 0x4E, 0xD8, 255],
            status_warn: [0xB4, 0x53, 0x09, 255],
            status_alert: [0xB9, 0x1C, 0x1C, 255],
            text_primary: [0x09, 0x0D, 0x16, 255],
            text_hero: [0x09, 0x0D, 0x16, 255],
            text_secondary: [0x1E, 0x29, 0x3B, 255],
            text_muted: [0x3B, 0x47, 0x5C, 255],
            step_badge_bg: [0xE4, 0xEA, 0xF3, 240],
            step_badge_fg: [0x2C, 0x37, 0x4B, 255],
            tick_pill_bg: [0xFF, 0xFF, 0xFF, 242],
            tick_fg: [0x3B, 0x47, 0x5C, 255],
            delta_down_bg: [0x10, 0xB9, 0x81, 36],
            delta_down_fg: [0x06, 0x5F, 0x46, 255],
            delta_up_bg: [0xEF, 0x44, 0x44, 34],
            delta_up_fg: [0x99, 0x1B, 0x1B, 255],
            btn_bg: [0xE6, 0xEC, 0xF4, 242],
            btn_bg_hover: [0xD6, 0xDF, 0xEC, 255],
            btn_bg_active: [0xDB, 0xEA, 0xFE, 255],
            btn_fg: [0x33, 0x41, 0x55, 255],
            btn_fg_hover: [0x09, 0x0D, 0x16, 255],
            btn_fg_active: [0x1D, 0x4E, 0xD8, 255],
            progress_track: [0xDC, 0xE3, 0xED, 235],
            crosshair: [0x33, 0x41, 0x55, 80],
            hover_ring: [0x0F, 0x17, 0x2A, 240],
            tooltip_bg: [0xFF, 0xFF, 0xFF, 248],
            tooltip_border: [0xCB, 0xD5, 0xE1, 255],
            tooltip_primary: [0x09, 0x0D, 0x16, 255],
            tooltip_secondary: [0x3B, 0x47, 0x5C, 255],
            overfit_pill_bg: [0xF5, 0x9E, 0x0B, 34],
            overfit_pill_border: [0xB4, 0x53, 0x09, 110],
            overfit_pill_fg: [0x78, 0x35, 0x0F, 255],
            alert_pill_bg: [0xEF, 0x44, 0x44, 36],
            alert_pill_fg: [0x99, 0x1B, 0x1B, 255],
        },
        ThemeId::Phosphor => ThemePalette {
            is_dark: true,
            grid_style: GridStyle::DotMatrix,
            dwm_border_colorref: 0x0027_292A,
            bg_solid: [0x14, 0x14, 0x13, 255],
            bg_acrylic_tint: [0x14, 0x14, 0x13, 176],
            bg_mica_tint: [0x14, 0x14, 0x13, 142],
            border_normal: [0x30, 0x2F, 0x2C, 255],
            border_overfit: [0xF5, 0x9E, 0x0B, 185],
            border_alert: [0xEF, 0x44, 0x44, 210],
            top_sheen: [0xFF, 0xFF, 0xFF, 14],
            chart_bg_solid: [0x10, 0x10, 0x0F, 255],
            chart_bg_translucent: [0x0E, 0x0E, 0x0D, 200],
            chart_border: [0x28, 0x27, 0x24, 235],
            grid_color: [0xD6, 0xD3, 0xD1, 32],
            curve_start: [0xFF, 0x67, 0x2E, 255],
            curve_end: [0xFF, 0x86, 0x4E, 255],
            area_top_rgb: [0xFF, 0x5A, 0x1F],
            area_top_alpha: 0.22,
            raw_line: [0xA8, 0xA2, 0x9E, 68],
            eval_line: [0x67, 0xE8, 0xF9, 250],
            eval_dot_ring: [0x10, 0x10, 0x0F, 255],
            compare_line: [0xA8, 0xA2, 0x9E, 118],
            latest_dot_core: [0xFF, 0xED, 0xE5, 255],
            alert_curve: [0xF8, 0x71, 0x71, 255],
            status_running: [0x34, 0xD3, 0x99, 255],
            status_stopped: [0xA8, 0xA2, 0x9E, 255],
            status_completed_ok: [0xFF, 0x67, 0x2E, 255],
            status_warn: [0xFB, 0xBF, 0x24, 255],
            status_alert: [0xF8, 0x71, 0x71, 255],
            text_primary: [0xEE, 0xEC, 0xEA, 255],
            text_hero: [0xFA, 0xFA, 0xF9, 255],
            text_secondary: [0xE2, 0xDF, 0xDD, 255],
            text_muted: [0xAD, 0xA7, 0xA1, 255],
            step_badge_bg: [0x20, 0x1F, 0x1C, 238],
            step_badge_fg: [0xBD, 0xB7, 0xB1, 255],
            tick_pill_bg: [0x10, 0x10, 0x0F, 238],
            tick_fg: [0xAD, 0xA7, 0xA1, 255],
            delta_down_bg: [0x10, 0xB9, 0x81, 44],
            delta_down_fg: [0x6E, 0xE7, 0xB7, 255],
            delta_up_bg: [0xEF, 0x44, 0x44, 48],
            delta_up_fg: [0xFC, 0xA5, 0xA5, 255],
            btn_bg: [0x20, 0x1F, 0x1C, 235],
            btn_bg_hover: [0x2E, 0x2C, 0x28, 245],
            btn_bg_active: [0x45, 0x24, 0x15, 245],
            btn_fg: [0xB3, 0xAD, 0xA7, 255],
            btn_fg_hover: [0xFA, 0xFA, 0xF9, 255],
            btn_fg_active: [0xFF, 0x77, 0x42, 255],
            progress_track: [0x24, 0x23, 0x20, 225],
            crosshair: [0xE7, 0xE5, 0xE4, 82],
            hover_ring: [0xFA, 0xFA, 0xF9, 245],
            tooltip_bg: [0x0C, 0x0C, 0x0B, 245],
            tooltip_border: [0x38, 0x35, 0x31, 255],
            tooltip_primary: [0xFA, 0xFA, 0xF9, 255],
            tooltip_secondary: [0xB5, 0xAF, 0xA9, 255],
            overfit_pill_bg: [0xF5, 0x9E, 0x0B, 46],
            overfit_pill_border: [0xF5, 0x9E, 0x0B, 110],
            overfit_pill_fg: [0xFD, 0xE6, 0x8A, 255],
            alert_pill_bg: [0xEF, 0x44, 0x44, 54],
            alert_pill_fg: [0xFE, 0xCA, 0xCA, 255],
        },
        ThemeId::VelvetDusk => ThemePalette {
            is_dark: true,
            grid_style: GridStyle::HorizontalLines,
            dwm_border_colorref: 0x004D_3431,
            bg_solid: [0x1B, 0x1D, 0x2B, 255],
            bg_acrylic_tint: [0x1B, 0x1D, 0x2B, 178],
            bg_mica_tint: [0x1B, 0x1D, 0x2B, 144],
            border_normal: [0x34, 0x38, 0x52, 255],
            border_overfit: [0xF5, 0x9E, 0x0B, 185],
            border_alert: [0xFB, 0x71, 0x85, 210],
            top_sheen: [0xED, 0xE9, 0xFE, 18],
            chart_bg_solid: [0x15, 0x17, 0x23, 255],
            chart_bg_translucent: [0x13, 0x15, 0x21, 200],
            chart_border: [0x2C, 0x30, 0x47, 235],
            grid_color: [0xE0, 0xE7, 0xFF, 14],
            curve_start: [0xF4, 0x72, 0xB6, 255],
            curve_end: [0xC4, 0xB5, 0xFD, 255],
            area_top_rgb: [0xE8, 0x79, 0xF9],
            area_top_alpha: 0.21,
            raw_line: [0xA5, 0xB4, 0xFC, 68],
            eval_line: [0xFD, 0xE6, 0x8A, 250],
            eval_dot_ring: [0x15, 0x17, 0x23, 255],
            compare_line: [0xA5, 0xB4, 0xFC, 118],
            latest_dot_core: [0xFA, 0xF5, 0xFF, 255],
            alert_curve: [0xFB, 0x71, 0x85, 255],
            status_running: [0x6E, 0xE7, 0xB7, 255],
            status_stopped: [0xA8, 0xAF, 0xD1, 255],
            status_completed_ok: [0xC4, 0xB5, 0xFD, 255],
            status_warn: [0xFD, 0xBA, 0x74, 255],
            status_alert: [0xFB, 0x71, 0x85, 255],
            text_primary: [0xF3, 0xF0, 0xFF, 255],
            text_hero: [0xFA, 0xF8, 0xFF, 255],
            text_secondary: [0xE2, 0xE2, 0xF5, 255],
            text_muted: [0xAD, 0xB3, 0xD4, 255],
            step_badge_bg: [0x26, 0x29, 0x3E, 238],
            step_badge_fg: [0xBE, 0xC4, 0xE4, 255],
            tick_pill_bg: [0x13, 0x15, 0x21, 238],
            tick_fg: [0xAD, 0xB3, 0xD4, 255],
            delta_down_bg: [0x6E, 0xE7, 0xB7, 44],
            delta_down_fg: [0x86, 0xEF, 0xAC, 255],
            delta_up_bg: [0xFB, 0x71, 0x85, 50],
            delta_up_fg: [0xFE, 0xC4, 0xCE, 255],
            btn_bg: [0x26, 0x29, 0x3E, 235],
            btn_bg_hover: [0x34, 0x38, 0x54, 245],
            btn_bg_active: [0x42, 0x2A, 0x52, 245],
            btn_fg: [0xB6, 0xBC, 0xDC, 255],
            btn_fg_hover: [0xFA, 0xF8, 0xFF, 255],
            btn_fg_active: [0xF9, 0x8A, 0xC5, 255],
            progress_track: [0x28, 0x2B, 0x42, 225],
            crosshair: [0xED, 0xE9, 0xFE, 82],
            hover_ring: [0xFA, 0xF5, 0xFF, 245],
            tooltip_bg: [0x12, 0x13, 0x1E, 245],
            tooltip_border: [0x3D, 0x41, 0x60, 255],
            tooltip_primary: [0xF3, 0xF0, 0xFF, 255],
            tooltip_secondary: [0xB8, 0xBE, 0xDE, 255],
            overfit_pill_bg: [0xF5, 0x9E, 0x0B, 46],
            overfit_pill_border: [0xFD, 0xBA, 0x74, 110],
            overfit_pill_fg: [0xFD, 0xE6, 0x8A, 255],
            alert_pill_bg: [0xFB, 0x71, 0x85, 54],
            alert_pill_fg: [0xFF, 0xD6, 0xDC, 255],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb3(c: [u8; 4]) -> [u8; 3] {
        [c[0], c[1], c[2]]
    }

    fn assert_wcag(
        theme: ThemeId,
        mode: &str,
        pair_name: &str,
        fg: [u8; 3],
        bg: [u8; 3],
        min_ratio: f64,
    ) {
        let ratio = contrast_ratio(fg, bg);
        assert!(
            ratio >= min_ratio,
            "WCAG contrast failure in {:?} ({mode}) for `{pair_name}`: ratio {ratio:.2}:1 < {min_ratio:.2}:1 (fg={fg:?}, bg={bg:?})",
            theme
        );
    }

    #[test]
    fn theme_and_backdrop_serde_roundtrip() {
        for t in ThemeId::ALL {
            for b in BackdropMode::ALL {
                let s = serde_json::to_string(&(t, b)).unwrap();
                let (t2, b2): (ThemeId, BackdropMode) = serde_json::from_str(&s).unwrap();
                assert_eq!(t, t2);
                assert_eq!(b, b2);
                let pal = palette(t);
                assert_eq!(pal.is_dark, t != ThemeId::PaperLight);
            }
        }
    }

    #[test]
    fn wcag_2_1_contrast_audit_all_themes() {
        for theme in ThemeId::ALL {
            let p = palette(theme);
            // Worst-case Win11 Acrylic frosted base behind our tint:
            // Dark acrylic (#202020 @ 62% over pure #FFFFFF -> #757575)
            // Light acrylic (#F3F3F3 @ 65% over pure #000000 -> #9E9E9E)
            let worst_frosted_base = if p.is_dark {
                [0x75, 0x75, 0x75]
            } else {
                [0x9E, 0x9E, 0x9E]
            };

            let scenarios = [
                ("solid", rgb3(p.bg_solid), rgb3(p.chart_bg_solid), 7.0),
                (
                    "acrylic_worst_case",
                    alpha_over(p.bg_acrylic_tint, worst_frosted_base),
                    alpha_over(
                        p.chart_bg_translucent,
                        alpha_over(p.bg_acrylic_tint, worst_frosted_base),
                    ),
                    4.5,
                ),
            ];

            for (mode, win_bg, chart_bg, hero_min) in scenarios {
                // Primary / hero text
                assert_wcag(theme, mode, "text_primary", rgb3(p.text_primary), win_bg, hero_min);
                assert_wcag(theme, mode, "text_hero", rgb3(p.text_hero), win_bg, hero_min);
                // Secondary & muted text (WCAG AA >= 4.5:1)
                assert_wcag(theme, mode, "text_secondary", rgb3(p.text_secondary), win_bg, 4.5);
                assert_wcag(theme, mode, "text_muted", rgb3(p.text_muted), win_bg, 4.5);
                assert_wcag(theme, mode, "eval_text", rgb3(p.eval_line), win_bg, 4.5);

                // Badges & pills (WCAG AA >= 4.5:1 against composited pill bg)
                let step_bg = alpha_over(p.step_badge_bg, win_bg);
                assert_wcag(theme, mode, "step_badge", rgb3(p.step_badge_fg), step_bg, 4.5);

                let tick_bg = alpha_over(p.tick_pill_bg, chart_bg);
                assert_wcag(theme, mode, "tick_pill", rgb3(p.tick_fg), tick_bg, 4.5);

                let dd_bg = alpha_over(p.delta_down_bg, win_bg);
                assert_wcag(theme, mode, "delta_down", rgb3(p.delta_down_fg), dd_bg, 4.5);

                let du_bg = alpha_over(p.delta_up_bg, win_bg);
                assert_wcag(theme, mode, "delta_up", rgb3(p.delta_up_fg), du_bg, 4.5);

                let ov_bg = alpha_over(p.overfit_pill_bg, win_bg);
                assert_wcag(theme, mode, "overfit_pill", rgb3(p.overfit_pill_fg), ov_bg, 4.5);

                let al_bg = alpha_over(p.alert_pill_bg, win_bg);
                assert_wcag(theme, mode, "alert_pill", rgb3(p.alert_pill_fg), al_bg, 4.5);

                // Tooltip (WCAG AA >= 4.5:1)
                let tip_bg = alpha_over(p.tooltip_bg, chart_bg);
                assert_wcag(theme, mode, "tooltip_primary", rgb3(p.tooltip_primary), tip_bg, 4.5);
                assert_wcag(theme, mode, "tooltip_secondary", rgb3(p.tooltip_secondary), tip_bg, 4.5);

                // Non-text graphics (WCAG 2.1 SC 1.4.11 >= 3.0:1)
                assert_wcag(theme, mode, "curve_start", rgb3(p.curve_start), chart_bg, 3.0);
                assert_wcag(theme, mode, "curve_end", rgb3(p.curve_end), chart_bg, 3.0);
                assert_wcag(theme, mode, "eval_line", rgb3(p.eval_line), chart_bg, 3.0);
                let btn_bg = alpha_over(p.btn_bg, win_bg);
                assert_wcag(theme, mode, "btn_fg", rgb3(p.btn_fg), btn_bg, 3.0);
                let btn_act_bg = alpha_over(p.btn_bg_active, win_bg);
                assert_wcag(theme, mode, "btn_fg_active", rgb3(p.btn_fg_active), btn_act_bg, 3.0);
            }
        }
    }
}
