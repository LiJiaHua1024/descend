use std::sync::OnceLock;
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Idle,
    Running,
    Alert,
}

pub fn get_tray_icon(kind: TrayIconKind) -> HICON {
    static IDLE: OnceLock<usize> = OnceLock::new();
    static RUNNING: OnceLock<usize> = OnceLock::new();
    static ALERT: OnceLock<usize> = OnceLock::new();

    let cell = match kind {
        TrayIconKind::Idle => &IDLE,
        TrayIconKind::Running => &RUNNING,
        TrayIconKind::Alert => &ALERT,
    };
    let raw = *cell.get_or_init(|| create_icon(kind).0 as usize);
    HICON(raw as *mut core::ffi::c_void)
}

fn create_icon(kind: TrayIconKind) -> HICON {
    const SIZE: usize = 32;
    let mut pixels = vec![0u32; SIZE * SIZE];

    // Draw dark rounded square badge with smooth descending curve + optional status dot
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let d = sd_rounded_box(fx - 16.0, fy - 16.0, 14.0, 14.0, 5.5);
            if d < 0.8 {
                let cov = (0.8 - d).clamp(0.0, 1.0);
                let border = if d > -1.4 {
                    blend_rgba([0x16, 0x1A, 0x24, 255], [0x33, 0x3C, 0x52, 255], (d + 1.4).clamp(0.0, 1.0))
                } else {
                    [0x16, 0x1A, 0x24, 255]
                };
                pixels[y * SIZE + x] = pack_premul(border[0], border[1], border[2], (cov * 255.0) as u8);
            }
        }
    }

    // Smooth descending curve samples across x in [5.5, 26.5]
    let curve_pts: Vec<(f32, f32)> = (0..=42)
        .map(|i| {
            let t = i as f32 / 42.0;
            let x = 5.5 + t * 21.0;
            let y = 9.0 + 13.5 * (1.0 - (-2.8 * t).exp()) / (1.0 - (-2.8f32).exp());
            (x, y)
        })
        .collect();

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dist = min_dist_to_polyline(fx, fy, &curve_pts);
            if dist < 1.85 {
                let alpha = ((1.85 - dist) / 1.15).clamp(0.0, 1.0);
                let idx = y * SIZE + x;
                pixels[idx] = alpha_over_premul(pixels[idx], [0x38, 0xBD, 0xF8], alpha);
            }
        }
    }

    // Status dot in bottom-right corner for Running / Alert
    let dot_color = match kind {
        TrayIconKind::Idle => None,
        TrayIconKind::Running => Some([0x34, 0xD3, 0x99]),
        TrayIconKind::Alert => Some([0xF8, 0x71, 0x71]),
    };
    if let Some(rgb) = dot_color {
        let cx = 25.0f32;
        let cy = 25.0f32;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let fx = x as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                if dist < 5.2 {
                    let dark_cov = (5.2 - dist).clamp(0.0, 1.0);
                    let idx = y * SIZE + x;
                    pixels[idx] = alpha_over_premul(pixels[idx], [0x11, 0x13, 0x18], dark_cov);
                    if dist < 3.6 {
                        let dot_cov = (3.6 - dist).clamp(0.0, 1.0);
                        pixels[idx] = alpha_over_premul(pixels[idx], rgb, dot_cov);
                    }
                }
            }
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE as i32,
                biHeight: -(SIZE as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bmp = CreateDIBSection(
            Some(HDC(std::ptr::null_mut())),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )
        .unwrap_or_default();
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        }
        let mask_bmp = CreateBitmap(SIZE as i32, SIZE as i32, 1, 1, None);
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        if !color_bmp.is_invalid() {
            let _ = DeleteObject(color_bmp.into());
        }
        if !mask_bmp.is_invalid() {
            let _ = DeleteObject(mask_bmp.into());
        }
        let _ = HBITMAP::default();
        icon
    }
}

fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

fn min_dist_to_polyline(px: f32, py: f32, pts: &[(f32, f32)]) -> f32 {
    let mut best = f32::INFINITY;
    for w in pts.windows(2) {
        let (ax, ay) = w[0];
        let (bx, by) = w[1];
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 1e-6 {
            (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cx = ax + t * dx;
        let cy = ay + t * dy;
        best = best.min(((px - cx).powi(2) + (py - cy).powi(2)).sqrt());
    }
    best
}

fn blend_rgba(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let f = |x: u8, y: u8| ((x as f32) * (1.0 - t) + (y as f32) * t).round() as u8;
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2]), f(a[3], b[3])]
}

fn pack_premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let af = a as f32 / 255.0;
    let pr = ((r as f32 * af).round() as u32).min(255);
    let pg = ((g as f32 * af).round() as u32).min(255);
    let pb = ((b as f32 * af).round() as u32).min(255);
    ((a as u32) << 24) | (pr << 16) | (pg << 8) | pb
}

fn alpha_over_premul(dst: u32, src_rgb: [u8; 3], alpha: f32) -> u32 {
    let da = ((dst >> 24) & 0xFF) as f32 / 255.0;
    let dr = ((dst >> 16) & 0xFF) as f32;
    let dg = ((dst >> 8) & 0xFF) as f32;
    let db = (dst & 0xFF) as f32;

    let oa = (alpha + da * (1.0 - alpha)).clamp(0.0, 1.0);
    let or = (src_rgb[0] as f32 * alpha + dr * (1.0 - alpha)).round().min(255.0) as u32;
    let og = (src_rgb[1] as f32 * alpha + dg * (1.0 - alpha)).round().min(255.0) as u32;
    let ob = (src_rgb[2] as f32 * alpha + db * (1.0 - alpha)).round().min(255.0) as u32;
    (((oa * 255.0).round() as u32) << 24) | (or << 16) | (og << 8) | ob
}
