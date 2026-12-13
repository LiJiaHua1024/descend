use crate::store::{
    compute_y_bounds, detect_overfit, downsample_indices, map_y_val, monotone_cubic_beziers,
    nice_ticks, unmap_y_val, BackgroundAlertKind, LossPoint, OverfitWarning, RenderSnapshot,
    SessionState, SessionStatus, SwitcherInfo,
};
use crate::theme::{color_f, palette, BackdropMode, GridStyle, ThemeId, ThemePalette};
use std::mem::{size_of, ManuallyDrop};
use std::path::Path;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, GENERIC_WRITE, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1Geometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_CUSTOM, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_LINE_JOIN_ROUND, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICBitmap,
    IWICBitmapSource, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    STATFLAG_NONAME, STATSTG,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    ToggleTrim,
    ToggleLog,
    TogglePin,
    Hide,
}

#[derive(Debug, Clone)]
pub struct HudLayout {
    pub width: f32,
    pub height: f32,
    pub top_bar: D2D_RECT_F,
    pub chart_card: D2D_RECT_F,
    pub plot_area: D2D_RECT_F,
    pub bottom_bar: D2D_RECT_F,
    pub gpu_row: Option<D2D_RECT_F>,
    pub buttons: [(ButtonAction, D2D_RECT_F); 4],
}

impl HudLayout {
    pub fn compute(width: f32, height: f32, has_gpu_row: bool) -> Self {
        let w = width.max(240.0);
        let h = height.max(130.0);
        let footer_reserve = if has_gpu_row { 48.0 } else { 32.0 };

        let top_bar = D2D_RECT_F {
            left: 12.0,
            top: 4.0,
            right: w - 12.0,
            bottom: 38.0,
        };
        let chart_card = D2D_RECT_F {
            left: 12.0,
            top: 38.0,
            right: w - 12.0,
            bottom: (h - footer_reserve).max(60.0),
        };
        let plot_area = D2D_RECT_F {
            left: chart_card.left + 10.0,
            top: chart_card.top + 10.0,
            right: (chart_card.right - 10.0).max(chart_card.left + 30.0),
            bottom: (chart_card.bottom - 10.0).max(chart_card.top + 24.0),
        };
        let gpu_row = if has_gpu_row {
            Some(D2D_RECT_F {
                left: 12.0,
                top: (h - 20.0).max(chart_card.bottom + 20.0),
                right: w - 12.0,
                bottom: h - 3.0,
            })
        } else {
            None
        };
        let bottom_bar = D2D_RECT_F {
            left: 12.0,
            top: chart_card.bottom,
            right: w - 12.0,
            bottom: gpu_row.map_or(h, |r| r.top),
        };

        let btn_size = 20.0;
        let btn_gap = 4.0;
        let btn_y = 9.0;
        let actions = [
            ButtonAction::ToggleTrim,
            ButtonAction::ToggleLog,
            ButtonAction::TogglePin,
            ButtonAction::Hide,
        ];
        let mut buttons = [(ButtonAction::Hide, D2D_RECT_F::default()); 4];
        let mut x = w - 12.0 - btn_size;
        for i in (0..4).rev() {
            buttons[i] = (
                actions[i],
                D2D_RECT_F {
                    left: x,
                    top: btn_y,
                    right: x + btn_size,
                    bottom: btn_y + btn_size,
                },
            );
            x -= btn_size + btn_gap;
        }

        Self {
            width: w,
            height: h,
            top_bar,
            chart_card,
            plot_area,
            bottom_bar,
            gpu_row,
            buttons,
        }
    }

    pub fn hit_button(&self, x: f32, y: f32) -> Option<ButtonAction> {
        for (act, r) in &self.buttons {
            if point_in_rect(x, y, r) {
                return Some(*act);
            }
        }
        None
    }

    pub fn in_chart(&self, x: f32, y: f32) -> bool {
        point_in_rect(x, y, &self.chart_card)
    }

    pub fn in_top_bar(&self, _x: f32, y: f32) -> bool {
        y <= self.top_bar.bottom + 2.0
    }
}

pub fn point_in_rect(x: f32, y: f32, r: &D2D_RECT_F) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

pub struct TextStyles {
    pub ui_title: IDWriteTextFormat,
    pub ui_small: IDWriteTextFormat,
    pub ui_center: IDWriteTextFormat,
    pub mono_hero: IDWriteTextFormat,
    pub mono_small: IDWriteTextFormat,
    pub mono_tiny: IDWriteTextFormat,
    pub mono_right: IDWriteTextFormat,
}

impl TextStyles {
    pub fn create(dwrite: &IDWriteFactory) -> windows::core::Result<Self> {
        unsafe {
            let ui_title = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.5,
                w!("en-US"),
            )?;
            let _ = ui_title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = ui_title.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            if let Ok(trim_sign) = dwrite.CreateEllipsisTrimmingSign(&ui_title) {
                let _ = ui_title.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    Some(&trim_sign),
                );
            }

            let ui_small = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                10.5,
                w!("en-US"),
            )?;
            let _ = ui_small.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = ui_small.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

            let ui_center = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.5,
                w!("en-US"),
            )?;
            let _ = ui_center.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = ui_center.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

            let mono_hero = make_mono(dwrite, DWRITE_FONT_WEIGHT_BOLD, 15.5, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let mono_small = make_mono(dwrite, DWRITE_FONT_WEIGHT_MEDIUM, 10.5, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let mono_tiny = make_mono(dwrite, DWRITE_FONT_WEIGHT_NORMAL, 9.5, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let mono_right = make_mono(dwrite, DWRITE_FONT_WEIGHT_NORMAL, 10.0, DWRITE_TEXT_ALIGNMENT_TRAILING)?;

            Ok(Self {
                ui_title,
                ui_small,
                ui_center,
                mono_hero,
                mono_small,
                mono_tiny,
                mono_right,
            })
        }
    }
}

unsafe fn make_mono(
    dwrite: &IDWriteFactory,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    size: f32,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    let fmt = dwrite
        .CreateTextFormat(
            w!("Cascadia Mono"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-US"),
        )
        .or_else(|_| {
            dwrite.CreateTextFormat(
                w!("Consolas"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-US"),
            )
        })?;
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let _ = fmt.SetTextAlignment(align);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    Ok(fmt)
}

pub fn paint_hud(
    rt: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    size: (f32, f32),
    snap: &RenderSnapshot,
) -> windows::core::Result<Option<D2D_RECT_F>> {
    unsafe {
        let has_gpu_row = snap.config.show_gpu_stats && snap.gpu_stats.is_some();
        let layout = HudLayout::compute(size.0, size.1, has_gpu_row);
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        let pal = palette(snap.config.theme);
        let effective_backdrop = if snap.config.click_through {
            BackdropMode::Solid
        } else {
            snap.config.backdrop
        };
        let is_translucent = effective_backdrop != BackdropMode::Solid;

        let is_alerted = snap
            .session
            .as_ref()
            .is_some_and(|s| s.status == SessionStatus::Alerted);
        let overfit = snap.session.as_ref().and_then(|s| {
            if s.status == SessionStatus::Alerted {
                None
            } else {
                detect_overfit(s)
            }
        });

        // ============================================================
        // LAYER 0: Window backdrop + themed border + top sheen
        // ============================================================
        if is_translucent {
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            let tint = match effective_backdrop {
                BackdropMode::Acrylic => pal.bg_acrylic_tint,
                BackdropMode::Mica => pal.bg_mica_tint,
                BackdropMode::Solid => pal.bg_solid,
            };
            let tint_brush = rt.CreateSolidColorBrush(&color_f(tint), None)?;
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: layout.width,
                    bottom: layout.height,
                },
                &tint_brush,
            );
        } else {
            let bg_col = color_f(pal.bg_solid);
            rt.Clear(Some(&bg_col));
        }

        let border_col = if is_alerted {
            color_f(pal.border_alert)
        } else if overfit.is_some() {
            color_f(pal.border_overfit)
        } else {
            color_f(pal.border_normal)
        };
        let border_brush = rt.CreateSolidColorBrush(&border_col, None)?;
        let outer_rect = D2D_RECT_F {
            left: 0.5,
            top: 0.5,
            right: layout.width - 0.5,
            bottom: layout.height - 0.5,
        };
        rt.DrawRectangle(&outer_rect, &border_brush, 1.0, None);

        let sheen_brush = rt.CreateSolidColorBrush(&color_f(pal.top_sheen), None)?;
        rt.DrawLine(
            Vector2::new(1.0, 1.5),
            Vector2::new(layout.width - 1.0, 1.5),
            &sheen_brush,
            1.0,
            None,
        );

        // ============================================================
        // LAYER 1: Inner chart card container + subtle grid (lines or dot matrix)
        // ============================================================
        let chart_fill = if is_translucent {
            pal.chart_bg_translucent
        } else {
            pal.chart_bg_solid
        };
        let chart_bg = rt.CreateSolidColorBrush(&color_f(chart_fill), None)?;
        let chart_border = rt.CreateSolidColorBrush(&color_f(pal.chart_border), None)?;
        let chart_rr = D2D1_ROUNDED_RECT {
            rect: layout.chart_card,
            radiusX: 7.0,
            radiusY: 7.0,
        };
        rt.FillRoundedRectangle(&chart_rr, &chart_bg);
        rt.DrawRoundedRectangle(&chart_rr, &chart_border, 1.0, None);

        let empty_or_single = snap.session.as_ref().map_or(true, |s| s.points.is_empty());

        // Precompute chart geometry & ticks if we have points
        let mut tick_items: Vec<(f32, String)> = Vec::new();
        let mut mapped_points: Vec<(f32, f32, usize)> = Vec::new();
        let mut mapped_raw: Vec<Vector2> = Vec::new();
        let mut mapped_eval: Vec<(f32, f32, f64, f64)> = Vec::new();
        let mut mapped_cmp: Vec<(f32, f32)> = Vec::new();

        // Draw dot-matrix background inside chart card when theme uses DotMatrix
        if pal.grid_style == GridStyle::DotMatrix {
            let dot_brush = rt.CreateSolidColorBrush(&color_f(pal.grid_color), None)?;
            let step_px = 14.0f32;
            let mut gx = layout.chart_card.left + 12.0;
            while gx <= layout.chart_card.right - 10.0 {
                let mut gy = layout.chart_card.top + 10.0;
                while gy <= layout.chart_card.bottom - 10.0 {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(gx, gy),
                            radiusX: 0.75,
                            radiusY: 0.75,
                        },
                        &dot_brush,
                    );
                    gy += step_px;
                }
                gx += step_px;
            }
        }

        if let Some(sess) = &snap.session {
            if !sess.points.is_empty() {
                let pts = &sess.points;
                let cmp_pts = snap.compare_session.as_ref().map(|c| c.points.as_slice());
                let (y_lo, y_hi) = compute_y_bounds(
                    pts,
                    &sess.eval_points,
                    cmp_pts,
                    snap.config.auto_trim,
                    snap.config.log_scale,
                );
                let y_span = (y_hi - y_lo).max(1e-9);

                let x_min = pts.first().unwrap().step;
                let x_max = pts.last().unwrap().step.max(x_min + 1.0);
                let x_span = (x_max - x_min).max(1.0);

                let plot = layout.plot_area;
                let pw = (plot.right - plot.left).max(10.0);
                let ph = (plot.bottom - plot.top).max(10.0);

                let map_x = |step: f64| -> f32 {
                    if pts.len() == 1 {
                        plot.left + pw * 0.5
                    } else {
                        plot.left + (((step - x_min) / x_span) as f32).clamp(0.0, 1.0) * pw
                    }
                };
                let map_y = |val: f64| -> f32 {
                    let mv = map_y_val(val, snap.config.log_scale);
                    let norm = ((mv - y_lo) / y_span) as f32;
                    plot.bottom - norm.clamp(-0.6, 2.2) * ph
                };

                // Gridlines / Y-ticks (Layer 1)
                let grid_brush = rt.CreateSolidColorBrush(&color_f(pal.grid_color), None)?;
                let ticks = nice_ticks(y_lo, y_hi, snap.config.log_scale, 3);
                for tv in ticks {
                    let norm = ((tv - y_lo) / y_span) as f32;
                    let py = plot.bottom - norm * ph;
                    if py >= layout.chart_card.top + 8.0 && py <= layout.chart_card.bottom - 8.0 {
                        if pal.grid_style == GridStyle::HorizontalLines {
                            rt.DrawLine(
                                Vector2::new(layout.chart_card.left + 4.0, py),
                                Vector2::new(layout.chart_card.right - 4.0, py),
                                &grid_brush,
                                1.0,
                                None,
                            );
                        }
                        let label_val = unmap_y_val(tv, snap.config.log_scale);
                        tick_items.push((py, format_loss(label_val)));
                    }
                }

                // Downsample for rendering if long run
                let idxs = downsample_indices(pts.len(), 320);
                for &idx in &idxs {
                    let p = &pts[idx];
                    let sx = map_x(p.step);
                    let sy_ema = map_y(p.ema);
                    let sy_raw = map_y(p.loss);
                    mapped_points.push((sx, sy_ema, idx));
                    mapped_raw.push(Vector2::new(sx, sy_raw));
                }

                for e in &sess.eval_points {
                    let sx = map_x(e.step);
                    let sy = map_y(e.eval_loss);
                    mapped_eval.push((sx, sy, e.step, e.eval_loss));
                }

                if let Some(cmp) = cmp_pts {
                    let c_idxs = downsample_indices(cmp.len(), 200);
                    for idx in c_idxs {
                        let p = &cmp[idx];
                        if p.step >= x_min && p.step <= x_max {
                            let sx = map_x(p.step);
                            let sy = map_y(p.ema);
                            mapped_cmp.push((sx, sy));
                        }
                    }
                }
            }
        }

        // Clip curves cleanly inside chart card
        rt.PushAxisAlignedClip(&layout.chart_card, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        let area_rgb = if is_alerted {
            [pal.alert_curve[0], pal.alert_curve[1], pal.alert_curve[2]]
        } else {
            pal.area_top_rgb
        };
        let end_dot_rgb = if is_alerted {
            [pal.alert_curve[0], pal.alert_curve[1], pal.alert_curve[2]]
        } else {
            [pal.curve_end[0], pal.curve_end[1], pal.curve_end[2]]
        };

        // ============================================================
        // LAYER 2: Vertical area gradient under EMA curve
        // ============================================================
        if mapped_points.len() >= 2 {
            let ema_xy: Vec<(f32, f32)> = mapped_points.iter().map(|&(x, y, _)| (x, y)).collect();
            let beziers = monotone_cubic_beziers(&ema_xy);

            let area_geo = factory.CreatePathGeometry()?;
            let sink = area_geo.Open()?;
            let first = ema_xy[0];
            let last = *ema_xy.last().unwrap();
            sink.BeginFigure(Vector2::new(first.0, layout.chart_card.bottom), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(Vector2::new(first.0, first.1));
            for (c1, c2, end) in &beziers {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: Vector2::new(c1.0, c1.1),
                    point2: Vector2::new(c2.0, c2.1),
                    point3: Vector2::new(end.0, end.1),
                });
            }
            sink.AddLine(Vector2::new(last.0, layout.chart_card.bottom));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(area_rgb[0], area_rgb[1], area_rgb[2], pal.area_top_alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(area_rgb[0], area_rgb[1], area_rgb[2], 0.0),
                },
            ];
            let stop_coll = rt.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let grad_brush = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2::new(0.0, layout.chart_card.top),
                    endPoint: Vector2::new(0.0, layout.chart_card.bottom),
                },
                None,
                &stop_coll,
            )?;
            rt.FillGeometry(&area_geo, &grad_brush, None);

            // ============================================================
            // LAYER 3: Raw noisy loss polyline
            // ============================================================
            if mapped_raw.len() >= 2 {
                let raw_geo = factory.CreatePathGeometry()?;
                let raw_sink = raw_geo.Open()?;
                raw_sink.BeginFigure(mapped_raw[0], D2D1_FIGURE_BEGIN_HOLLOW);
                raw_sink.AddLines(&mapped_raw[1..]);
                raw_sink.EndFigure(D2D1_FIGURE_END_OPEN);
                raw_sink.Close()?;
                let raw_brush = rt.CreateSolidColorBrush(&color_f(pal.raw_line), None)?;
                rt.DrawGeometry(&raw_geo, &raw_brush, 1.0, None);
            }

            // ============================================================
            // LAYER 4: Comparison dashed curve, EMA smooth curve, Eval curve, Latest dot
            // ============================================================
            if mapped_cmp.len() >= 2 {
                let cmp_beziers = monotone_cubic_beziers(&mapped_cmp);
                let cmp_geo = factory.CreatePathGeometry()?;
                let csink = cmp_geo.Open()?;
                csink.BeginFigure(Vector2::new(mapped_cmp[0].0, mapped_cmp[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
                for (c1, c2, end) in &cmp_beziers {
                    csink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(c1.0, c1.1),
                        point2: Vector2::new(c2.0, c2.1),
                        point3: Vector2::new(end.0, end.1),
                    });
                }
                csink.EndFigure(D2D1_FIGURE_END_OPEN);
                csink.Close()?;
                let dash_style = factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        dashStyle: D2D1_DASH_STYLE_CUSTOM,
                        ..Default::default()
                    },
                    Some(&[3.0, 3.0]),
                )?;
                let cmp_brush = rt.CreateSolidColorBrush(&color_f(pal.compare_line), None)?;
                rt.DrawGeometry(&cmp_geo, &cmp_brush, 1.25, Some(&dash_style));
            }

            // Main EMA smooth curve (horizontal gradient from curve_start to curve_end)
            let ema_geo = factory.CreatePathGeometry()?;
            let esink = ema_geo.Open()?;
            esink.BeginFigure(Vector2::new(first.0, first.1), D2D1_FIGURE_BEGIN_HOLLOW);
            for (c1, c2, end) in &beziers {
                esink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: Vector2::new(c1.0, c1.1),
                    point2: Vector2::new(c2.0, c2.1),
                    point3: Vector2::new(end.0, end.1),
                });
            }
            esink.EndFigure(D2D1_FIGURE_END_OPEN);
            esink.Close()?;

            let round_stroke = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    ..Default::default()
                },
                None,
            )?;

            if is_alerted {
                let ema_brush = rt.CreateSolidColorBrush(&color_f(pal.alert_curve), None)?;
                rt.DrawGeometry(&ema_geo, &ema_brush, 2.0, Some(&round_stroke));
            } else {
                let c_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: color_f(pal.curve_start),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: color_f(pal.curve_end),
                    },
                ];
                let c_coll = rt.CreateGradientStopCollection(
                    &c_stops,
                    D2D1_GAMMA_2_2,
                    D2D1_EXTEND_MODE_CLAMP,
                )?;
                let ema_grad = rt.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2::new(layout.plot_area.left, 0.0),
                        endPoint: Vector2::new(layout.plot_area.right, 0.0),
                    },
                    None,
                    &c_coll,
                )?;
                rt.DrawGeometry(&ema_geo, &ema_grad, 2.0, Some(&round_stroke));
            }

            // Eval / Val curve
            if !mapped_eval.is_empty() {
                let eval_brush = rt.CreateSolidColorBrush(&color_f(pal.eval_line), None)?;
                if mapped_eval.len() >= 2 {
                    let ev_xy: Vec<(f32, f32)> = mapped_eval.iter().map(|&(x, y, _, _)| (x, y)).collect();
                    let ev_beziers = monotone_cubic_beziers(&ev_xy);
                    let ev_geo = factory.CreatePathGeometry()?;
                    let ev_sink = ev_geo.Open()?;
                    ev_sink.BeginFigure(Vector2::new(ev_xy[0].0, ev_xy[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
                    for (c1, c2, end) in &ev_beziers {
                        ev_sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: Vector2::new(c1.0, c1.1),
                            point2: Vector2::new(c2.0, c2.1),
                            point3: Vector2::new(end.0, end.1),
                        });
                    }
                    ev_sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    ev_sink.Close()?;
                    rt.DrawGeometry(&ev_geo, &eval_brush, 1.5, Some(&round_stroke));
                }
                let ring_bg = rt.CreateSolidColorBrush(&color_f(pal.eval_dot_ring), None)?;
                for &(ex, ey, _, _) in &mapped_eval {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(ex, ey),
                            radiusX: 3.4,
                            radiusY: 3.4,
                        },
                        &ring_bg,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(ex, ey),
                            radiusX: 2.2,
                            radiusY: 2.2,
                        },
                        &eval_brush,
                    );
                }
            }

            // Latest point glow + dot
            let halo_brush = rt.CreateSolidColorBrush(&rgba(end_dot_rgb[0], end_dot_rgb[1], end_dot_rgb[2], 0.28), None)?;
            let core_brush = rt.CreateSolidColorBrush(&color_f(pal.latest_dot_core), None)?;
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(last.0, last.1),
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &halo_brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(last.0, last.1),
                    radiusX: 2.4,
                    radiusY: 2.4,
                },
                &core_brush,
            );
        } else if let Some(&(sx, sy, _)) = mapped_points.first() {
            let halo_brush = rt.CreateSolidColorBrush(&rgba(end_dot_rgb[0], end_dot_rgb[1], end_dot_rgb[2], 0.28), None)?;
            let core_brush = rt.CreateSolidColorBrush(&color_f(pal.latest_dot_core), None)?;
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(sx, sy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                },
                &halo_brush,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(sx, sy),
                    radiusX: 2.6,
                    radiusY: 2.6,
                },
                &core_brush,
            );
        }

        // ============================================================
        // LAYER 5 (inside chart): Y-axis tick pills + Hover crosshair + Empty state
        // ============================================================
        if empty_or_single {
            let base_brush = rt.CreateSolidColorBrush(&color_f(pal.grid_color), None)?;
            let mid_y = (layout.chart_card.top + layout.chart_card.bottom) * 0.5 + 14.0;
            rt.DrawLine(
                Vector2::new(layout.plot_area.left, mid_y),
                Vector2::new(layout.plot_area.right, mid_y),
                &base_brush,
                1.0,
                None,
            );
            let muted = rt.CreateSolidColorBrush(&color_f(pal.text_muted), None)?;
            draw_text(
                rt,
                "Waiting for training metrics",
                &styles.ui_center,
                &D2D_RECT_F {
                    left: layout.chart_card.left + 8.0,
                    top: layout.chart_card.top,
                    right: layout.chart_card.right - 8.0,
                    bottom: layout.chart_card.bottom - 10.0,
                },
                &muted,
            );
        } else {
            // Tick labels with semi-opaque backing pills so curves NEVER cross text
            let pill_bg = rt.CreateSolidColorBrush(&color_f(pal.tick_pill_bg), None)?;
            let tick_fg = rt.CreateSolidColorBrush(&color_f(pal.tick_fg), None)?;
            for (py, label) in &tick_items {
                let tw = measure_text_width(dwrite, label, &styles.mono_tiny)?;
                let pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: layout.chart_card.left + 6.0,
                        top: *py - 7.0,
                        right: layout.chart_card.left + 12.0 + tw,
                        bottom: *py + 7.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                rt.FillRoundedRectangle(&pill, &pill_bg);
                draw_text(
                    rt,
                    label,
                    &styles.mono_tiny,
                    &D2D_RECT_F {
                        left: pill.rect.left + 3.0,
                        top: pill.rect.top,
                        right: pill.rect.right - 2.0,
                        bottom: pill.rect.bottom,
                    },
                    &tick_fg,
                );
            }
        }

        // Interactive hover crosshair & tooltip pill
        if let (Some((hx, hy)), Some(sess)) = (snap.hover_pos, &snap.session) {
            if layout.in_chart(hx, hy) && !mapped_points.is_empty() {
                if let Some(&(px, py, pt_idx)) = mapped_points
                    .iter()
                    .min_by(|a, b| (a.0 - hx).abs().partial_cmp(&(b.0 - hx).abs()).unwrap())
                {
                    let pt = &sess.points[pt_idx];
                    let hair_brush = rt.CreateSolidColorBrush(&color_f(pal.crosshair), None)?;
                    rt.DrawLine(
                        Vector2::new(px, layout.chart_card.top + 4.0),
                        Vector2::new(px, layout.chart_card.bottom - 4.0),
                        &hair_brush,
                        1.0,
                        None,
                    );

                    let ring_brush = rt.CreateSolidColorBrush(&color_f(pal.hover_ring), None)?;
                    rt.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(px, py),
                            radiusX: 4.0,
                            radiusY: 4.0,
                        },
                        &ring_brush,
                        1.4,
                        None,
                    );

                    // Check if any eval point is near this step
                    let near_eval = sess
                        .eval_points
                        .iter()
                        .min_by(|a, b| (a.step - pt.step).abs().partial_cmp(&(b.step - pt.step).abs()).unwrap())
                        .filter(|e| (e.step - pt.step).abs() <= (sess.current_step as f64 * 0.04).max(1.5));

                    let line1 = format!("step {}  ema {}", format_step(pt.step), format_loss(pt.ema));
                    let line2 = match near_eval {
                        Some(ev) => format!("raw {}  val {}", format_loss(pt.loss), format_loss(ev.eval_loss)),
                        None => format!("raw {}", format_loss(pt.loss)),
                    };

                    let w1 = measure_text_width(dwrite, &line1, &styles.mono_tiny)?;
                    let w2 = measure_text_width(dwrite, &line2, &styles.mono_tiny)?;
                    let box_w = w1.max(w2) + 14.0;
                    let box_h = 32.0;

                    let place_right = px + 10.0 + box_w <= layout.chart_card.right - 4.0;
                    let tx = if place_right {
                        px + 10.0
                    } else {
                        (px - 10.0 - box_w).max(layout.chart_card.left + 4.0)
                    };
                    let ty = (py - box_h * 0.5)
                        .clamp(layout.chart_card.top + 5.0, layout.chart_card.bottom - box_h - 5.0);

                    let tip_rect = D2D_RECT_F {
                        left: tx,
                        top: ty,
                        right: tx + box_w,
                        bottom: ty + box_h,
                    };
                    let tip_rr = D2D1_ROUNDED_RECT {
                        rect: tip_rect,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    let tip_bg = rt.CreateSolidColorBrush(&color_f(pal.tooltip_bg), None)?;
                    let tip_border = rt.CreateSolidColorBrush(&color_f(pal.tooltip_border), None)?;
                    rt.FillRoundedRectangle(&tip_rr, &tip_bg);
                    rt.DrawRoundedRectangle(&tip_rr, &tip_border, 1.0, None);

                    let tip_primary = rt.CreateSolidColorBrush(&color_f(pal.tooltip_primary), None)?;
                    let tip_secondary = rt.CreateSolidColorBrush(&color_f(pal.tooltip_secondary), None)?;
                    draw_text(
                        rt,
                        &line1,
                        &styles.mono_tiny,
                        &D2D_RECT_F {
                            left: tx + 7.0,
                            top: ty + 2.0,
                            right: tx + box_w - 5.0,
                            bottom: ty + 16.0,
                        },
                        &tip_primary,
                    );
                    draw_text(
                        rt,
                        &line2,
                        &styles.mono_tiny,
                        &D2D_RECT_F {
                            left: tx + 7.0,
                            top: ty + 15.0,
                            right: tx + box_w - 5.0,
                            bottom: ty + 29.0,
                        },
                        &tip_secondary,
                    );
                }
            }
        }

        rt.PopAxisAlignedClip();

        // ============================================================
        // LAYER 5 (Top Bar & Bottom Bar): Always above chart card
        // ============================================================
        let title_hit = paint_top_bar(rt, dwrite, styles, &layout, snap, overfit, &pal)?;
        paint_bottom_bar(rt, dwrite, styles, &layout, snap, overfit, &pal)?;
        paint_gpu_row(rt, dwrite, styles, &layout, snap, &pal)?;

        Ok(title_hit)
    }
}

unsafe fn paint_top_bar(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    layout: &HudLayout,
    snap: &RenderSnapshot,
    overfit: Option<OverfitWarning>,
    pal: &ThemePalette,
) -> windows::core::Result<Option<D2D_RECT_F>> {
    let session = snap.session.as_ref();
    let dot_rgba = match session.map(|s| s.status) {
        Some(SessionStatus::Running) if overfit.is_some() => pal.status_warn,
        Some(SessionStatus::Running) => pal.status_running,
        Some(SessionStatus::Alerted) => pal.status_alert,
        Some(SessionStatus::Stopped) => pal.status_stopped,
        Some(SessionStatus::Completed(Some(c))) if c != 0 => pal.status_warn,
        Some(SessionStatus::Completed(_)) => pal.status_completed_ok,
        None => pal.status_stopped,
    };

    // Right side: either top-bar hover action buttons OR primary loss + delta badge
    let top_bar_hovered = snap
        .hover_pos
        .is_some_and(|(hx, hy)| layout.in_top_bar(hx, hy));
    let buttons_left = layout.buttons[0].1.left;
    let right_reserved = if top_bar_hovered {
        // Draw 4 subtle action icon buttons
        let hover_pos = snap.hover_pos;
        for (act, rect) in &layout.buttons {
            let is_hov = hover_pos.is_some_and(|(hx, hy)| point_in_rect(hx, hy, rect));
            let is_active = match act {
                ButtonAction::ToggleTrim => snap.config.auto_trim,
                ButtonAction::ToggleLog => snap.config.log_scale,
                ButtonAction::TogglePin => snap.config.always_on_top,
                ButtonAction::Hide => false,
            };
            let bg_col = if is_hov {
                color_f(pal.btn_bg_hover)
            } else if is_active {
                color_f(pal.btn_bg_active)
            } else {
                color_f(pal.btn_bg)
            };
            let bg_brush = rt.CreateSolidColorBrush(&bg_col, None)?;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: *rect,
                    radiusX: 4.5,
                    radiusY: 4.5,
                },
                &bg_brush,
            );
            let fg_col = if is_active {
                color_f(pal.btn_fg_active)
            } else if is_hov {
                color_f(pal.btn_fg_hover)
            } else {
                color_f(pal.btn_fg)
            };
            let fg_brush = rt.CreateSolidColorBrush(&fg_col, None)?;
            draw_button_glyph(rt, *act, rect, &fg_brush);
        }

        // Keep button cluster footprint comparable to the loss + delta cluster so title/badges do not shift.
        buttons_left - 10.0
    } else if let Some(sess) = session {
        if let Some(last) = sess.points.last() {
            let mut right_edge = layout.top_bar.right;
            // Delta percentage pill when >= 2 points
            if sess.points.len() >= 2 {
                let first_v = sess.points[0].ema;
                if first_v.abs() > 1e-9 {
                    let pct = ((last.ema - first_v) / first_v) * 100.0;
                    let delta_str = if pct <= 0.0 {
                        format!("{pct:.0}%")
                    } else {
                        format!("+{pct:.0}%")
                    };
                    let dw = measure_text_width(dwrite, &delta_str, &styles.mono_tiny)?;
                    let pill_w = dw + 12.0;
                    let pill_rect = D2D_RECT_F {
                        left: right_edge - pill_w,
                        top: 11.0,
                        right: right_edge,
                        bottom: 29.0,
                    };
                    let (pbg, pfg) = if pct <= 0.0 {
                        (color_f(pal.delta_down_bg), color_f(pal.delta_down_fg))
                    } else {
                        (color_f(pal.delta_up_bg), color_f(pal.delta_up_fg))
                    };
                    let bg_b = rt.CreateSolidColorBrush(&pbg, None)?;
                    let fg_b = rt.CreateSolidColorBrush(&pfg, None)?;
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pill_rect,
                            radiusX: 4.5,
                            radiusY: 4.5,
                        },
                        &bg_b,
                    );
                    draw_text(
                        rt,
                        &delta_str,
                        &styles.mono_tiny,
                        &D2D_RECT_F {
                            left: pill_rect.left + 6.0,
                            top: pill_rect.top,
                            right: pill_rect.right - 2.0,
                            bottom: pill_rect.bottom,
                        },
                        &fg_b,
                    );
                    right_edge = pill_rect.left - 7.0;
                }
            }

            let loss_str = format_loss(last.ema);
            let lw = measure_text_width(dwrite, &loss_str, &styles.mono_hero)?;
            let hero_fg = rt.CreateSolidColorBrush(&color_f(pal.text_hero), None)?;
            draw_text(
                rt,
                &loss_str,
                &styles.mono_hero,
                &D2D_RECT_F {
                    left: (right_edge - lw - 6.0).max(layout.top_bar.left + 110.0),
                    top: 6.0,
                    right: right_edge,
                    bottom: 34.0,
                },
                &hero_fg,
            );
            (right_edge - lw - 12.0).max(layout.top_bar.left + 100.0)
        } else {
            layout.top_bar.right
        }
    } else {
        layout.top_bar.right
    };

    // Left side: status dot + optional switcher pill + session name + step badge
    let mut name_left = layout.top_bar.left + 15.0;
    let title = session.map(|s| s.name.as_str()).unwrap_or("descend");

    let mut sw_pill: Option<(D2D_RECT_F, String, SwitcherInfo)> = None;
    if let Some(sw) = snap.switcher {
        let show_pill = sw.multiple_running
            || sw.bg_alert != BackgroundAlertKind::None
            || top_bar_hovered;
        if show_pill {
            let text = match sw.index {
                Some(i) => format!("{i}/{}", sw.total),
                None => format!("{} live", sw.total),
            };
            let pw = measure_text_width(dwrite, &text, &styles.mono_tiny)? + 10.0;
            if right_reserved - name_left > pw + 48.0 {
                let pr = D2D_RECT_F {
                    left: name_left,
                    top: 12.0,
                    right: name_left + pw,
                    bottom: 28.0,
                };
                name_left = pr.right + 6.0;
                sw_pill = Some((pr, text, sw));
            }
        }
    }

    let step_badge = session.and_then(|s| {
        if s.current_step == 0 && s.total_steps.is_none() {
            None
        } else if let Some(tot) = s.total_steps {
            Some(format!("{}/{tot}", s.current_step))
        } else {
            Some(format!("step {}", s.current_step))
        }
    });

    let avail = (right_reserved - name_left).max(20.0);
    let title_w = measure_text_width(dwrite, title, &styles.ui_title)?;
    let mut name_right = right_reserved;
    let mut step_badge_draw: Option<(D2D_RECT_F, &str)> = None;

    if let Some(badge) = &step_badge {
        let bw = measure_text_width(dwrite, badge, &styles.mono_tiny)? + 10.0;
        if avail > bw + 56.0 {
            let desired_nw = title_w.min(avail - bw - 8.0);
            let bx = name_left + desired_nw + 7.0;
            let badge_rect = D2D_RECT_F {
                left: bx,
                top: 12.0,
                right: bx + bw,
                bottom: 28.0,
            };
            name_right = bx - 4.0;
            step_badge_draw = Some((badge_rect, badge.as_str()));
        }
    }

    let rendered_title_right = (name_left + title_w).min(name_right).max(name_left + 12.0);
    let title_hit_rect = snap.switcher.map(|_| D2D_RECT_F {
        left: (layout.top_bar.left - 4.0).max(4.0),
        top: 8.0,
        right: (rendered_title_right + 5.0).min(right_reserved),
        bottom: 32.0,
    });

    if let Some(tr) = title_hit_rect {
        if snap.hover_pos.is_some_and(|(hx, hy)| point_in_rect(hx, hy, &tr)) {
            let hov_bg = rt.CreateSolidColorBrush(&color_f(pal.btn_bg), None)?;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: tr,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &hov_bg,
            );
        }
    }

    let dot_center = Vector2::new(layout.top_bar.left + 5.0, 21.0);
    let halo = rt.CreateSolidColorBrush(&rgba(dot_rgba[0], dot_rgba[1], dot_rgba[2], 0.25), None)?;
    let core = rt.CreateSolidColorBrush(&color_f(dot_rgba), None)?;
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: dot_center,
            radiusX: 5.0,
            radiusY: 5.0,
        },
        &halo,
    );
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: dot_center,
            radiusX: 2.6,
            radiusY: 2.6,
        },
        &core,
    );

    if let Some((pr, text, sw)) = sw_pill {
        let (bg, fg, border) = match sw.bg_alert {
            BackgroundAlertKind::Alerted => (pal.alert_pill_bg, pal.alert_pill_fg, None),
            BackgroundAlertKind::Overfit => (
                pal.overfit_pill_bg,
                pal.overfit_pill_fg,
                Some(pal.overfit_pill_border),
            ),
            BackgroundAlertKind::None if sw.multiple_running => {
                (pal.btn_bg_active, pal.btn_fg_active, None)
            }
            BackgroundAlertKind::None => (pal.step_badge_bg, pal.step_badge_fg, None),
        };
        let p_bg = rt.CreateSolidColorBrush(&color_f(bg), None)?;
        let p_fg = rt.CreateSolidColorBrush(&color_f(fg), None)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: pr,
            radiusX: 4.0,
            radiusY: 4.0,
        };
        rt.FillRoundedRectangle(&rr, &p_bg);
        if let Some(bc) = border {
            let p_border = rt.CreateSolidColorBrush(&color_f(bc), None)?;
            rt.DrawRoundedRectangle(&rr, &p_border, 1.0, None);
        }
        draw_text(
            rt,
            &text,
            &styles.mono_tiny,
            &D2D_RECT_F {
                left: pr.left + 5.0,
                top: pr.top,
                right: pr.right - 3.0,
                bottom: pr.bottom,
            },
            &p_fg,
        );
    }

    if let Some((badge_rect, badge)) = step_badge_draw {
        let b_bg = rt.CreateSolidColorBrush(&color_f(pal.step_badge_bg), None)?;
        let b_fg = rt.CreateSolidColorBrush(&color_f(pal.step_badge_fg), None)?;
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: badge_rect,
                radiusX: 4.0,
                radiusY: 4.0,
            },
            &b_bg,
        );
        draw_text(
            rt,
            badge,
            &styles.mono_tiny,
            &D2D_RECT_F {
                left: badge_rect.left + 5.0,
                top: badge_rect.top,
                right: badge_rect.right - 3.0,
                bottom: badge_rect.bottom,
            },
            &b_fg,
        );
    }

    let title_fg = rt.CreateSolidColorBrush(&color_f(pal.text_primary), None)?;
    draw_text(
        rt,
        title,
        &styles.ui_title,
        &D2D_RECT_F {
            left: name_left,
            top: 7.0,
            right: name_right.max(name_left + 12.0),
            bottom: 33.0,
        },
        &title_fg,
    );

    Ok(title_hit_rect)
}

unsafe fn paint_bottom_bar(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    layout: &HudLayout,
    snap: &RenderSnapshot,
    overfit: Option<OverfitWarning>,
    pal: &ThemePalette,
) -> windows::core::Result<()> {
    let Some(sess) = &snap.session else {
        let muted = rt.CreateSolidColorBrush(&color_f(pal.text_muted), None)?;
        draw_text(
            rt,
            "Ctrl+Shift+L toggle   Right-click tray for menu",
            &styles.ui_small,
            &D2D_RECT_F {
                left: layout.bottom_bar.left,
                top: layout.bottom_bar.top + 4.0,
                right: layout.bottom_bar.right - if snap.copied_feedback { 56.0 } else { 0.0 },
                bottom: layout.bottom_bar.bottom - 2.0,
            },
            &muted,
        );
        if snap.copied_feedback {
            let fg = rt.CreateSolidColorBrush(&color_f(pal.delta_down_fg), None)?;
            draw_text(
                rt,
                "copied",
                &styles.mono_right,
                &D2D_RECT_F {
                    left: layout.bottom_bar.right - 56.0,
                    top: layout.bottom_bar.top + 4.0,
                    right: layout.bottom_bar.right,
                    bottom: layout.bottom_bar.bottom - 2.0,
                },
                &fg,
            );
        }
        return Ok(());
    };

    // Ultra-slim progress track right under chart card
    if let Some(tot) = sess.total_steps {
        if tot > 0 {
            let ratio = (sess.current_step as f32 / tot as f32).clamp(0.0, 1.0);
            let bar_y = layout.bottom_bar.top + 3.0;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: layout.bottom_bar.left,
                    top: bar_y,
                    right: layout.bottom_bar.right,
                    bottom: bar_y + 2.0,
                },
                radiusX: 1.0,
                radiusY: 1.0,
            };
            let track_bg = rt.CreateSolidColorBrush(&color_f(pal.progress_track), None)?;
            rt.FillRoundedRectangle(&track, &track_bg);

            let fill_w = (layout.bottom_bar.right - layout.bottom_bar.left) * ratio;
            if fill_w > 1.0 {
                let fill_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: layout.bottom_bar.left,
                        top: bar_y,
                        right: layout.bottom_bar.left + fill_w,
                        bottom: bar_y + 2.0,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                if sess.status == SessionStatus::Alerted {
                    let fill_brush = rt.CreateSolidColorBrush(&color_f(pal.alert_curve), None)?;
                    rt.FillRoundedRectangle(&fill_rect, &fill_brush);
                } else {
                    let p_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: color_f(pal.curve_start),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: color_f(pal.curve_end),
                        },
                    ];
                    let p_coll = rt.CreateGradientStopCollection(
                        &p_stops,
                        D2D1_GAMMA_2_2,
                        D2D1_EXTEND_MODE_CLAMP,
                    )?;
                    let p_grad = rt.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: Vector2::new(layout.bottom_bar.left, 0.0),
                            endPoint: Vector2::new(layout.bottom_bar.right, 0.0),
                        },
                        None,
                        &p_coll,
                    )?;
                    rt.FillRoundedRectangle(&fill_rect, &p_grad);
                }
            }
        }
    }

    let row_top = layout.bottom_bar.top + 7.0;
    let row_bottom = layout.bottom_bar.bottom - 2.0;

    // Right-most status / ETA / warning pill
    let right_text = if snap.copied_feedback {
        "copied".to_string()
    } else if sess.status == SessionStatus::Alerted {
        "NaN / Inf".to_string()
    } else if let Some(warn) = overfit {
        format!("overfit? +{:.0}%", warn.rise_pct)
    } else if sess.status == SessionStatus::Stopped {
        let dur_s = sess
            .ended_at_ms
            .unwrap_or(snap.now_ms)
            .saturating_sub(sess.started_at_ms)
            / 1000;
        format!("stopped {}", format_duration(dur_s))
    } else if let Some(end_ms) = sess.ended_at_ms {
        let dur_s = end_ms.saturating_sub(sess.started_at_ms) / 1000;
        format!("done {}", format_duration(dur_s))
    } else if let Some(eta_s) = sess.estimate_eta_secs(snap.now_ms) {
        format!("eta {}", format_duration(eta_s))
    } else {
        let elapsed_ms = snap.now_ms.saturating_sub(sess.started_at_ms);
        format_duration(elapsed_ms / 1000)
    };

    let right_w = measure_text_width(dwrite, &right_text, &styles.mono_right)?;
    let has_pill = snap.copied_feedback || sess.status == SessionStatus::Alerted || overfit.is_some();
    let pill_w = right_w + 12.0;

    if snap.copied_feedback {
        let pill_r = D2D_RECT_F {
            left: layout.bottom_bar.right - pill_w,
            top: row_top + 2.0,
            right: layout.bottom_bar.right,
            bottom: row_bottom - 2.0,
        };
        let cbg = rt.CreateSolidColorBrush(&color_f(pal.delta_down_bg), None)?;
        let cfg = rt.CreateSolidColorBrush(&color_f(pal.delta_down_fg), None)?;
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: pill_r,
                radiusX: 4.0,
                radiusY: 4.0,
            },
            &cbg,
        );
        draw_text(
            rt,
            &right_text,
            &styles.mono_right,
            &D2D_RECT_F {
                left: pill_r.left + 2.0,
                top: pill_r.top,
                right: pill_r.right - 6.0,
                bottom: pill_r.bottom,
            },
            &cfg,
        );
    } else if sess.status == SessionStatus::Alerted {
        let pill_r = D2D_RECT_F {
            left: layout.bottom_bar.right - pill_w,
            top: row_top + 2.0,
            right: layout.bottom_bar.right,
            bottom: row_bottom - 2.0,
        };
        let rbg = rt.CreateSolidColorBrush(&color_f(pal.alert_pill_bg), None)?;
        let rfg = rt.CreateSolidColorBrush(&color_f(pal.alert_pill_fg), None)?;
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: pill_r,
                radiusX: 4.0,
                radiusY: 4.0,
            },
            &rbg,
        );
        draw_text(
            rt,
            &right_text,
            &styles.mono_right,
            &D2D_RECT_F {
                left: pill_r.left + 2.0,
                top: pill_r.top,
                right: pill_r.right - 6.0,
                bottom: pill_r.bottom,
            },
            &rfg,
        );
    } else if overfit.is_some() {
        let pill_r = D2D_RECT_F {
            left: layout.bottom_bar.right - pill_w,
            top: row_top + 2.0,
            right: layout.bottom_bar.right,
            bottom: row_bottom - 2.0,
        };
        let abg = rt.CreateSolidColorBrush(&color_f(pal.overfit_pill_bg), None)?;
        let aborder = rt.CreateSolidColorBrush(&color_f(pal.overfit_pill_border), None)?;
        let afg = rt.CreateSolidColorBrush(&color_f(pal.overfit_pill_fg), None)?;
        let rr = D2D1_ROUNDED_RECT {
            rect: pill_r,
            radiusX: 4.0,
            radiusY: 4.0,
        };
        rt.FillRoundedRectangle(&rr, &abg);
        rt.DrawRoundedRectangle(&rr, &aborder, 1.0, None);
        draw_text(
            rt,
            &right_text,
            &styles.mono_right,
            &D2D_RECT_F {
                left: pill_r.left + 2.0,
                top: pill_r.top,
                right: pill_r.right - 6.0,
                bottom: pill_r.bottom,
            },
            &afg,
        );
    } else {
        let rfg = rt.CreateSolidColorBrush(&color_f(pal.text_muted), None)?;
        draw_text(
            rt,
            &right_text,
            &styles.mono_right,
            &D2D_RECT_F {
                left: layout.bottom_bar.right - right_w - 8.0,
                top: row_top,
                right: layout.bottom_bar.right,
                bottom: row_bottom,
            },
            &rfg,
        );
    }

    // Left telemetry chips: raw, val, lr, grad
    let mut cursor_x = layout.bottom_bar.left;
    let max_x = layout.bottom_bar.right - if has_pill { pill_w + 10.0 } else { right_w + 10.0 };
    let lbl_brush = rt.CreateSolidColorBrush(&color_f(pal.text_muted), None)?;
    let val_brush = rt.CreateSolidColorBrush(&color_f(pal.text_secondary), None)?;
    let val_eval = rt.CreateSolidColorBrush(&color_f(pal.eval_line), None)?;

    let mut chips: Vec<(&str, String, bool)> = Vec::new();
    if let Some(last) = sess.points.last() {
        chips.push(("raw", format_loss(last.loss), false));
    }
    if let Some(ev) = sess.eval_points.last() {
        chips.push(("val", format_loss(ev.eval_loss), true));
    }
    if let Some(lr) = sess.latest_lr {
        chips.push(("lr", format_sci(lr), false));
    }
    if let Some(gn) = sess.latest_grad_norm {
        chips.push(("grad", format!("{gn:.2}"), false));
    }

    for (k, v, is_eval) in chips {
        let kw = measure_text_width(dwrite, k, &styles.mono_small)?;
        let vw = measure_text_width(dwrite, &v, &styles.mono_small)?;
        let needed = kw + 4.0 + vw;
        if cursor_x + needed > max_x {
            break;
        }
        draw_text(
            rt,
            k,
            &styles.mono_small,
            &D2D_RECT_F {
                left: cursor_x,
                top: row_top,
                right: cursor_x + kw + 2.0,
                bottom: row_bottom,
            },
            &lbl_brush,
        );
        draw_text(
            rt,
            &v,
            &styles.mono_small,
            &D2D_RECT_F {
                left: cursor_x + kw + 4.0,
                top: row_top,
                right: cursor_x + needed + 2.0,
                bottom: row_bottom,
            },
            if is_eval { &val_eval } else { &val_brush },
        );
        cursor_x += needed + 12.0;
    }

    Ok(())
}

unsafe fn paint_gpu_row(
    rt: &ID2D1RenderTarget,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    layout: &HudLayout,
    snap: &RenderSnapshot,
    pal: &ThemePalette,
) -> windows::core::Result<()> {
    let Some(gpu_rect) = layout.gpu_row else {
        return Ok(());
    };
    let Some(gpu) = snap.gpu_stats else {
        return Ok(());
    };

    let sep = rt.CreateSolidColorBrush(
        &rgba(pal.chart_border[0], pal.chart_border[1], pal.chart_border[2], 0.55),
        None,
    )?;
    rt.DrawLine(
        Vector2::new(gpu_rect.left, gpu_rect.top),
        Vector2::new(gpu_rect.right, gpu_rect.top),
        &sep,
        0.5,
        None,
    );

    let vram_ratio = if gpu.vram_total_gb > 0.0 {
        (gpu.vram_used_gb / gpu.vram_total_gb).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let vram_hot = vram_ratio >= 0.92;
    let temp_hot = gpu.temp_c >= 82;

    let bar_w = 50.0f32;
    let bar_h = 4.0f32;
    let bar_y = ((gpu_rect.top + gpu_rect.bottom) * 0.5) - (bar_h * 0.5) + 0.5;
    let bar_left = gpu_rect.right - bar_w;

    let track_bg = rt.CreateSolidColorBrush(&color_f(pal.progress_track), None)?;
    rt.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: bar_left,
                top: bar_y,
                right: gpu_rect.right,
                bottom: bar_y + bar_h,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        },
        &track_bg,
    );
    let fill_w = (bar_w * vram_ratio).max(if gpu.vram_used_gb > 0.0 { 2.0 } else { 0.0 });
    if fill_w > 0.0 {
        let fill_col = if vram_hot {
            pal.status_warn
        } else {
            pal.curve_end
        };
        let fill_brush = rt.CreateSolidColorBrush(&color_f(fill_col), None)?;
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: bar_left,
                    top: bar_y,
                    right: (bar_left + fill_w).min(gpu_rect.right),
                    bottom: bar_y + bar_h,
                },
                radiusX: 2.0,
                radiusY: 2.0,
            },
            &fill_brush,
        );
    }

    let lbl_brush = rt.CreateSolidColorBrush(&color_f(pal.text_muted), None)?;
    let val_brush = rt.CreateSolidColorBrush(&color_f(pal.text_secondary), None)?;
    let warn_brush = rt.CreateSolidColorBrush(&color_f(pal.status_warn), None)?;

    let vram_str = gpu.format_vram();
    let util_str = format!("{}%", gpu.util_pct);
    let temp_str = format!("{}°C", gpu.temp_c);

    let items: [(&str, String, bool); 3] = [
        ("vram", vram_str, vram_hot),
        ("gpu", util_str, false),
        ("temp", temp_str, temp_hot),
    ];

    let mut cx = gpu_rect.left;
    let max_x = bar_left - 8.0;
    let text_top = gpu_rect.top + 1.0;
    let text_bottom = gpu_rect.bottom;

    for (lbl, val, is_hot) in items {
        let lw = measure_text_width(dwrite, lbl, &styles.mono_tiny)?;
        let vw = measure_text_width(dwrite, &val, &styles.mono_tiny)?;
        let needed = lw + 4.0 + vw;
        if cx + needed > max_x {
            break;
        }
        draw_text(
            rt,
            lbl,
            &styles.mono_tiny,
            &D2D_RECT_F {
                left: cx,
                top: text_top,
                right: cx + lw + 2.0,
                bottom: text_bottom,
            },
            &lbl_brush,
        );
        draw_text(
            rt,
            &val,
            &styles.mono_tiny,
            &D2D_RECT_F {
                left: cx + lw + 4.0,
                top: text_top,
                right: cx + needed + 2.0,
                bottom: text_bottom,
            },
            if is_hot { &warn_brush } else { &val_brush },
        );
        cx += needed + 12.0;
    }

    Ok(())
}

unsafe fn draw_button_glyph(
    rt: &ID2D1RenderTarget,
    action: ButtonAction,
    rect: &D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    match action {
        ButtonAction::ToggleTrim => {
            // Crop / trim icon: two crossed L-corners
            rt.DrawLine(Vector2::new(cx - 4.0, cy - 4.0), Vector2::new(cx - 4.0, cy + 2.5), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx - 4.0, cy + 2.5), Vector2::new(cx + 4.0, cy + 2.5), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx - 2.0, cy - 2.5), Vector2::new(cx + 4.0, cy - 2.5), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx + 4.0, cy - 2.5), Vector2::new(cx + 4.0, cy + 4.0), brush, 1.3, None);
        }
        ButtonAction::ToggleLog => {
            // Concave log curve + axes
            rt.DrawLine(Vector2::new(cx - 4.5, cy + 4.0), Vector2::new(cx + 4.5, cy + 4.0), brush, 1.2, None);
            rt.DrawLine(Vector2::new(cx - 4.5, cy + 4.0), Vector2::new(cx - 4.5, cy - 4.0), brush, 1.2, None);
            rt.DrawLine(Vector2::new(cx - 3.5, cy + 2.5), Vector2::new(cx - 1.0, cy - 1.5), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx - 1.0, cy - 1.5), Vector2::new(cx + 4.0, cy - 3.0), brush, 1.3, None);
        }
        ButtonAction::TogglePin => {
            // Pin / topmost: diamond head + stem
            rt.DrawLine(Vector2::new(cx - 3.5, cy - 3.5), Vector2::new(cx + 3.5, cy - 3.5), brush, 1.4, None);
            rt.DrawLine(Vector2::new(cx - 2.5, cy), Vector2::new(cx + 2.5, cy), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx, cy), Vector2::new(cx, cy + 4.5), brush, 1.3, None);
            rt.DrawLine(Vector2::new(cx - 2.5, cy - 3.5), Vector2::new(cx - 2.5, cy), brush, 1.2, None);
            rt.DrawLine(Vector2::new(cx + 2.5, cy - 3.5), Vector2::new(cx + 2.5, cy), brush, 1.2, None);
        }
        ButtonAction::Hide => {
            // Minimize dash
            rt.DrawLine(Vector2::new(cx - 4.0, cy + 1.0), Vector2::new(cx + 4.0, cy + 1.0), brush, 1.5, None);
        }
    }
}

unsafe fn draw_text(
    rt: &ID2D1RenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: &D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide = to_utf16_no_nul(text);
    rt.DrawText(
        &wide,
        fmt,
        rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn measure_text_width(
    dwrite: &IDWriteFactory,
    text: &str,
    fmt: &IDWriteTextFormat,
) -> windows::core::Result<f32> {
    let wide = to_utf16_no_nul(text);
    let layout = dwrite.CreateTextLayout(&wide, fmt, 1000.0, 100.0)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    layout.GetMetrics(&mut metrics)?;
    Ok(metrics.widthIncludingTrailingWhitespace)
}

pub fn to_utf16_no_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn to_utf16_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn format_loss(v: f64) -> String {
    let av = v.abs();
    if av >= 100.0 {
        format!("{v:.1}")
    } else if av >= 10.0 {
        format!("{v:.2}")
    } else if av >= 0.01 || av == 0.0 {
        format!("{v:.3}")
    } else {
        format!("{v:.2e}")
    }
}

fn format_sci(v: f64) -> String {
    if v == 0.0 {
        "0".to_string()
    } else if v.abs() >= 1e-2 && v.abs() < 10.0 {
        format!("{v:.4}")
    } else {
        format!("{v:.1e}")
    }
}

fn format_step(s: f64) -> String {
    if (s - s.round()).abs() < 1e-6 {
        format!("{}", s.round() as u64)
    } else {
        format!("{s:.1}")
    }
}

fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m:02}:{s:02}")
    }
}

unsafe fn render_snap_to_wic_bitmap(
    d2d: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    wic: &IWICImagingFactory,
    styles: &TextStyles,
    dip_size: (f32, f32),
    scale: f32,
    snap: &RenderSnapshot,
) -> Result<IWICBitmap, Box<dyn std::error::Error>> {
    let px_w = (dip_size.0 * scale).round().max(1.0) as u32;
    let px_h = (dip_size.1 * scale).round().max(1.0) as u32;
    let bitmap = wic.CreateBitmap(px_w, px_h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let rt: ID2D1RenderTarget = d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?;
    rt.BeginDraw();
    let _ = paint_hud(&rt, d2d, dwrite, styles, dip_size, snap)?;
    rt.EndDraw(None, None)?;
    Ok(bitmap)
}

unsafe fn write_wic_bitmap_png(
    wic: &IWICImagingFactory,
    bitmap: &IWICBitmap,
    px_w: u32,
    px_h: u32,
    out_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let wide = to_utf16_nul(&out_path.to_string_lossy());
    let stream = wic.CreateStream()?;
    stream.InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)?;
    let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    let mut opts = None;
    encoder.CreateNewFrame(&mut frame, &mut opts)?;
    let frame = frame.ok_or("no PNG frame")?;
    frame.Initialize(None)?;
    frame.SetSize(px_w, px_h)?;
    let mut fmt = GUID_WICPixelFormat32bppPBGRA;
    frame.SetPixelFormat(&mut fmt)?;
    frame.WriteSource(&bitmap.cast::<IWICBitmapSource>()?, std::ptr::null())?;
    frame.Commit()?;
    encoder.Commit()?;
    Ok(())
}

pub fn render_preview_suite(out_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let styles = TextStyles::create(&dwrite)?;

        let dip_w = 384.0f32;
        let dip_h = 200.0f32;
        let scale = 2.0f32; // 2x HiDPI crisp preview
        let px_w = (dip_w * scale) as u32;
        let px_h = (dip_h * scale) as u32;

        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * scale,
            dpiY: 96.0 * scale,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };

        let cases = build_preview_cases();
        for (filename, snap) in cases {
            let bitmap = render_snap_to_wic_bitmap(&d2d, &dwrite, &wic, &styles, (dip_w, dip_h), scale, &snap)?;

            let final_bitmap = if snap.config.backdrop != BackdropMode::Solid {
                let comp_bmp = wic.CreateBitmap(px_w, px_h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let comp_rt: ID2D1RenderTarget = d2d.CreateWicBitmapRenderTarget(&comp_bmp, &props)?;
                let fg_d2d = comp_rt.CreateBitmapFromWicBitmap(&bitmap, None)?;
                comp_rt.BeginDraw();
                comp_rt.Clear(Some(&rgba(0x75, 0x75, 0x75, 1.0)));
                comp_rt.DrawBitmap(
                    &fg_d2d,
                    Some(&D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: dip_w,
                        bottom: dip_h,
                    }),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                comp_rt.EndDraw(None, None)?;
                comp_bmp
            } else {
                bitmap
            };

            write_wic_bitmap_png(&wic, &final_bitmap, px_w, px_h, &out_dir.join(filename))?;
        }

        render_theme_showcase(&d2d, &dwrite, &wic, &styles, &out_dir.join("showcase.png"))?;
    }
    Ok(())
}

unsafe fn render_theme_showcase(
    d2d: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    wic: &IWICImagingFactory,
    styles: &TextStyles,
    out_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::store::HudConfig;

    let card_w = 384.0f32;
    let card_h = 200.0f32;
    let pad = 16.0f32;
    let gap = 16.0f32;
    let total_w = pad * 2.0 + card_w * 2.0 + gap; // 816 DIP
    let total_h = pad * 2.0 + card_h * 2.0 + gap; // 448 DIP
    let scale = 2.0f32;
    let px_w = (total_w * scale) as u32; // 1632 px
    let px_h = (total_h * scale) as u32; // 896 px

    let s_obs = make_showcase_session("qwen35-9b-gold-sft", 150, 96, false, false, true);
    let mut s_cmp = make_showcase_session("baseline-v4", 150, 96, false, false, false);
    for p in &mut s_cmp.points {
        p.ema += 0.18;
    }
    let s_paper = make_showcase_session("coldread-qlora-r16", 120, 110, true, false, false);
    let s_phos = make_showcase_session("stave-v7-s1-sft", 80, 80, false, true, true);
    let s_velvet = make_showcase_session("stave-v7-s2-dpo", 160, 118, false, false, true);

    let cfg_solid = |theme: ThemeId| HudConfig {
        theme,
        backdrop: BackdropMode::Solid,
        ..HudConfig::default()
    };

    let cards = [
        (
            pad,
            pad,
            false,
            RenderSnapshot {
                session: Some(s_obs),
                compare_session: Some(s_cmp),
                config: cfg_solid(ThemeId::Obsidian),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            pad + card_w + gap,
            pad,
            true,
            RenderSnapshot {
                session: Some(s_paper),
                compare_session: None,
                config: cfg_solid(ThemeId::PaperLight),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 110 * 2400,
            },
        ),
        (
            pad,
            pad + card_h + gap,
            false,
            RenderSnapshot {
                session: Some(s_phos),
                compare_session: None,
                config: cfg_solid(ThemeId::Phosphor),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 80 * 2400,
            },
        ),
        (
            pad + card_w + gap,
            pad + card_h + gap,
            false,
            RenderSnapshot {
                session: Some(s_velvet),
                compare_session: None,
                config: cfg_solid(ThemeId::VelvetDusk),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 118 * 2400,
            },
        ),
    ];

    let canvas = wic.CreateBitmap(px_w, px_h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let rt: ID2D1RenderTarget = d2d.CreateWicBitmapRenderTarget(&canvas, &props)?;
    let layer = rt.CreateLayer(None)?;

    let mut card_bitmaps = Vec::with_capacity(4);
    for (_, _, _, snap) in &cards {
        let bmp = render_snap_to_wic_bitmap(d2d, dwrite, wic, styles, (card_w, card_h), scale, snap)?;
        let d2d_bmp = rt.CreateBitmapFromWicBitmap(&bmp, None)?;
        card_bitmaps.push(d2d_bmp);
    }

    rt.BeginDraw();
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba(0x0E, 0x12, 0x1A, 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgba(0x17, 0x1D, 0x29, 1.0),
        },
    ];
    let stop_coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
    let bg_grad = rt.CreateLinearGradientBrush(
        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2::new(0.0, 0.0),
            endPoint: Vector2::new(0.0, total_h),
        },
        None,
        &stop_coll,
    )?;
    rt.FillRectangle(
        &D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: total_w,
            bottom: total_h,
        },
        &bg_grad,
    );

    let shadow_outer = rt.CreateSolidColorBrush(&rgba(0x00, 0x00, 0x00, 0.24), None)?;
    let shadow_inner = rt.CreateSolidColorBrush(&rgba(0x00, 0x00, 0x00, 0.34), None)?;
    let dark_border = rt.CreateSolidColorBrush(&rgba(0xFF, 0xFF, 0xFF, 0.10), None)?;
    let light_border = rt.CreateSolidColorBrush(&rgba(0x0F, 0x17, 0x2A, 0.16), None)?;

    for ((x, y, is_light, _), d2d_bmp) in cards.iter().zip(card_bitmaps.iter()) {
        let dest = D2D_RECT_F {
            left: *x,
            top: *y,
            right: *x + card_w,
            bottom: *y + card_h,
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: dest,
            radiusX: 8.0,
            radiusY: 8.0,
        };
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: dest.left - 1.5,
                    top: dest.top + 3.0,
                    right: dest.right + 1.5,
                    bottom: dest.bottom + 5.5,
                },
                radiusX: 10.0,
                radiusY: 10.0,
            },
            &shadow_outer,
        );
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: dest.left,
                    top: dest.top + 2.0,
                    right: dest.right,
                    bottom: dest.bottom + 3.0,
                },
                radiusX: 9.0,
                radiusY: 9.0,
            },
            &shadow_inner,
        );

        let clip_geom = d2d.CreateRoundedRectangleGeometry(&rr)?;
        let clip_mask: ID2D1Geometry = clip_geom.cast()?;
        let mut params = D2D1_LAYER_PARAMETERS {
            contentBounds: dest,
            geometricMask: ManuallyDrop::new(Some(clip_mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        rt.PushLayer(&params, &layer);
        rt.DrawBitmap(d2d_bmp, Some(&dest), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        rt.PopLayer();
        ManuallyDrop::drop(&mut params.geometricMask);
        ManuallyDrop::drop(&mut params.opacityBrush);

        rt.DrawRoundedRectangle(
            &rr,
            if *is_light { &light_border } else { &dark_border },
            1.0,
            None,
        );
    }

    rt.EndDraw(None, None)?;
    write_wic_bitmap_png(wic, &canvas, px_w, px_h, out_path)?;
    Ok(())
}

fn make_showcase_session(
    name: &str,
    total: u64,
    steps: u64,
    with_eval_overfit: bool,
    completed: bool,
    with_eval: bool,
) -> SessionState {
    use crate::store::{ema_step, EvalPoint};

    let mut s = SessionState::new(name.into(), name.into(), 1000);
    s.total_steps = Some(total);
    s.current_step = steps;
    s.last_progress_ms = 1000 + steps * 2400;
    if completed {
        s.status = SessionStatus::Completed(Some(0));
        s.ended_at_ms = Some(1000 + steps * 2400);
    }
    let mut ema = None;
    for i in 1..=steps {
        let t = i as f64 / total.max(1) as f64;
        let spike = if i <= 3 { 5.0 * (-(i as f64) * 0.9).exp() } else { 0.0 };
        let jitter = ((i as f64 * 1.73).sin() * 0.09) + ((i as f64 * 4.11).cos() * 0.045);
        let base = 0.88 + 1.55 * (-3.1 * t).exp() + spike;
        let raw = (base + jitter).max(0.12);
        let e = ema_step(ema, raw, 0.18);
        ema = Some(e);
        let lr = 1e-4 * (0.5 * (1.0 + (std::f64::consts::PI * t).cos()));
        let gn = 0.72 + (i as f64 * 0.7).sin().abs() * 0.35;
        s.points.push(LossPoint {
            step: i as f64,
            loss: raw,
            ema: e,
            lr: Some(lr),
            grad_norm: Some(gn),
            epoch: Some(t * 3.0),
            ts_ms: 1000 + i * 2400,
        });
        s.latest_lr = Some(lr);
        s.latest_grad_norm = Some(gn);
        if with_eval && i % 15 == 0 {
            let eval_v = if with_eval_overfit && i > (steps * 60 / 100) {
                e + 0.12 + ((i - steps * 60 / 100) as f64) * 0.011
            } else {
                e + 0.10
            };
            s.eval_points.push(EvalPoint {
                step: i as f64,
                eval_loss: eval_v,
                ts_ms: 1000 + i * 2400,
            });
        } else if with_eval_overfit && i % 15 == 0 {
            let eval_v = if i > (steps * 60 / 100) {
                e + 0.12 + ((i - steps * 60 / 100) as f64) * 0.011
            } else {
                e + 0.10
            };
            s.eval_points.push(EvalPoint {
                step: i as f64,
                eval_loss: eval_v,
                ts_ms: 1000 + i * 2400,
            });
        }
    }
    s
}

fn build_preview_cases() -> Vec<(&'static str, RenderSnapshot)> {
    use crate::store::{ema_step, EvalPoint, HudConfig};

    let make_session = |name: &str, total: u64, steps: u64, with_eval_overfit: bool, with_nan: bool| -> SessionState {
        let mut s = SessionState::new("prev".into(), name.into(), 1000);
        s.total_steps = Some(total);
        s.current_step = steps;
        s.last_progress_ms = 1000 + steps * 2400;
        let mut ema = None;
        for i in 1..=steps {
            let t = i as f64 / total as f64;
            let spike = if i <= 3 { 5.0 * (-(i as f64) * 0.9).exp() } else { 0.0 };
            let jitter = ((i as f64 * 1.73).sin() * 0.09) + ((i as f64 * 4.11).cos() * 0.045);
            let base = 0.88 + 1.55 * (-3.1 * t).exp() + spike;
            let raw = (base + jitter).max(0.12);
            let e = ema_step(ema, raw, 0.18);
            ema = Some(e);
            let lr = 1e-4 * (0.5 * (1.0 + (std::f64::consts::PI * t).cos()));
            let gn = 0.72 + (i as f64 * 0.7).sin().abs() * 0.35;
            s.points.push(LossPoint {
                step: i as f64,
                loss: raw,
                ema: e,
                lr: Some(lr),
                grad_norm: Some(gn),
                epoch: Some(t * 3.0),
                ts_ms: 1000 + i * 2400,
            });
            s.latest_lr = Some(lr);
            s.latest_grad_norm = Some(gn);
            if i % 15 == 0 {
                let eval_v = if with_eval_overfit && i > (steps * 60 / 100) {
                    e + 0.12 + ((i - steps * 60 / 100) as f64) * 0.011
                } else {
                    e + 0.10
                };
                s.eval_points.push(EvalPoint {
                    step: i as f64,
                    eval_loss: eval_v,
                    ts_ms: 1000 + i * 2400,
                });
            }
        }
        if with_nan {
            s.status = SessionStatus::Alerted;
            s.alert_message = Some("non-finite loss".into());
        }
        s
    };

    let s_norm = make_session("qwen35-9b-gold-sft", 150, 96, false, false);
    let mut s_cmp = make_session("baseline-v4", 150, 96, false, false);
    for p in &mut s_cmp.points {
        p.ema += 0.18;
    }

    let s_eval = make_session("coldread-qlora-r16", 120, 110, true, false);

    let cfg_with = |theme: ThemeId| -> HudConfig {
        HudConfig {
            theme,
            backdrop: BackdropMode::Solid,
            ..HudConfig::default()
        }
    };

    vec![
        (
            "theme_obsidian.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: Some(s_cmp),
                config: cfg_with(ThemeId::Obsidian),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_obsidian_gpu.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::Obsidian),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: Some(crate::gpu::GpuStats {
                    vram_used_gb: 19.4,
                    vram_total_gb: 24.0,
                    util_pct: 98,
                    temp_c: 71,
                }),
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_obsidian_multi_switcher.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::Obsidian),
                hover_pos: Some((60.0, 20.0)),
                is_window_hovered: true,
                copied_feedback: false,
                gpu_stats: None,
                switcher: Some(SwitcherInfo {
                    index: Some(1),
                    total: 2,
                    multiple_running: true,
                    bg_alert: BackgroundAlertKind::Overfit,
                }),
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_obsidian_chart_hover.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::Obsidian),
                hover_pos: Some((200.0, 110.0)),
                is_window_hovered: true,
                copied_feedback: false,
                gpu_stats: None,
                switcher: Some(SwitcherInfo {
                    index: Some(1),
                    total: 2,
                    multiple_running: true,
                    bg_alert: BackgroundAlertKind::None,
                }),
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_paper_light.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::PaperLight),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_phosphor.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::Phosphor),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_velvet_dusk.png",
            RenderSnapshot {
                session: Some(s_norm.clone()),
                compare_session: None,
                config: cfg_with(ThemeId::VelvetDusk),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_velvet_dusk_acrylic_white_bg.png",
            RenderSnapshot {
                session: Some(s_norm),
                compare_session: None,
                config: HudConfig {
                    theme: ThemeId::VelvetDusk,
                    backdrop: BackdropMode::Acrylic,
                    ..HudConfig::default()
                },
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 96 * 2400,
            },
        ),
        (
            "theme_paper_light_overfit.png",
            RenderSnapshot {
                session: Some(s_eval),
                compare_session: None,
                config: cfg_with(ThemeId::PaperLight),
                hover_pos: None,
                is_window_hovered: false,
                copied_feedback: false,
                gpu_stats: None,
                switcher: None,
                now_ms: 1000 + 110 * 2400,
            },
        ),
    ]
}

pub fn render_snapshot_clipboard_images(
    d2d: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    dip_size: (f32, f32),
    snap: &RenderSnapshot,
) -> Result<(Vec<u8>, Vec<u8>), Box<dyn std::error::Error>> {
    let mut clean_snap = snap.clone();
    clean_snap.hover_pos = None;
    clean_snap.is_window_hovered = false;
    clean_snap.copied_feedback = false;
    clean_snap.config.backdrop = BackdropMode::Solid;

    let scale = 2.0f32;
    let px_w = (dip_size.0 * scale).round().max(1.0) as u32;
    let px_h = (dip_size.1 * scale).round().max(1.0) as u32;

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = render_snap_to_wic_bitmap(d2d, dwrite, &wic, styles, dip_size, scale, &clean_snap)?;

        // Encode PNG to an in-memory IStream
        let istream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&istream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut opts = None;
        encoder.CreateNewFrame(&mut frame, &mut opts)?;
        let frame = frame.ok_or("no PNG frame")?;
        frame.Initialize(None)?;
        frame.SetSize(px_w, px_h)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(&bitmap.cast::<IWICBitmapSource>()?, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut stat = STATSTG::default();
        istream.Stat(&mut stat, STATFLAG_NONAME)?;
        let png_len = stat.cbSize as usize;
        let hglobal = GetHGlobalFromStream(&istream)?;
        let png_ptr = GlobalLock(hglobal);
        if png_ptr.is_null() {
            return Err("GlobalLock failed reading encoded PNG".into());
        }
        let png_bytes = std::slice::from_raw_parts(png_ptr as *const u8, png_len).to_vec();
        let _ = GlobalUnlock(hglobal);

        // Build bottom-up 32bpp CF_DIB
        let stride = (px_w * 4) as usize;
        let mut top_down = vec![0u8; stride * px_h as usize];
        bitmap.CopyPixels(std::ptr::null(), stride as u32, &mut top_down)?;

        let hdr = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: px_w as i32,
            biHeight: px_h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: top_down.len() as u32,
            ..Default::default()
        };
        let hdr_bytes = std::slice::from_raw_parts(
            &hdr as *const BITMAPINFOHEADER as *const u8,
            size_of::<BITMAPINFOHEADER>(),
        );
        let mut dib_bytes = Vec::with_capacity(hdr_bytes.len() + top_down.len());
        dib_bytes.extend_from_slice(hdr_bytes);
        for y in (0..px_h as usize).rev() {
            dib_bytes.extend_from_slice(&top_down[y * stride..(y + 1) * stride]);
        }

        Ok((png_bytes, dib_bytes))
    }
}

unsafe fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
    let ptr = GlobalLock(hmem);
    if ptr.is_null() {
        let _ = GlobalFree(Some(hmem));
        return Err("GlobalLock failed for clipboard buffer".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    let _ = GlobalUnlock(hmem);
    if SetClipboardData(format, Some(HANDLE(hmem.0))).is_err() {
        let _ = GlobalFree(Some(hmem));
        return Err("SetClipboardData failed".into());
    }
    Ok(())
}

pub fn copy_snapshot_to_clipboard(
    hwnd: HWND,
    d2d: &ID2D1Factory,
    dwrite: &IDWriteFactory,
    styles: &TextStyles,
    dip_size: (f32, f32),
    snap: &RenderSnapshot,
) -> Result<(), Box<dyn std::error::Error>> {
    let (png_bytes, dib_bytes) =
        render_snapshot_clipboard_images(d2d, dwrite, styles, dip_size, snap)?;
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let res = (|| -> Result<(), Box<dyn std::error::Error>> {
            EmptyClipboard()?;
            set_clipboard_bytes(CF_DIB.0 as u32, &dib_bytes)?;
            let png_fmt = RegisterClipboardFormatW(w!("PNG"));
            if png_fmt != 0 {
                set_clipboard_bytes(png_fmt, &png_bytes)?;
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_snapshot_clipboard_images_produces_valid_png_and_dib() {
        unsafe {
            let d2d: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            let styles = TextStyles::create(&dwrite).unwrap();
            let cases = build_preview_cases();
            let snap = &cases[0].1;

            let (png, dib) = render_snapshot_clipboard_images(
                &d2d,
                &dwrite,
                &styles,
                (384.0, 200.0),
                snap,
            )
            .unwrap();

            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert!(png.len() > 2000);
            let expected_dib_len = 40 + (768 * 400 * 4);
            assert_eq!(dib.len(), expected_dib_len);
            assert!(dib[40..].iter().any(|&b| b != 0));
        }
    }

    #[test]
    fn hud_layout_in_top_bar_triggers_only_in_header() {
        let layout = HudLayout::compute(384.0, 200.0, false);
        assert!(layout.in_top_bar(60.0, 0.0));
        assert!(layout.in_top_bar(340.0, 20.0));
        assert!(layout.in_top_bar(200.0, 40.0));
        assert!(!layout.in_top_bar(200.0, 41.0));
        assert!(!layout.in_top_bar(200.0, 110.0));
        assert!(layout.in_chart(200.0, 110.0));
    }
}
