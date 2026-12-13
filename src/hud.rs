use crate::gpu::{GpuPoller, GpuStats};
use crate::icon::{get_tray_icon, TrayIconKind};
use crate::protocol::now_ms;
use crate::renderer::{
    copy_snapshot_to_clipboard, paint_hud, point_in_rect, to_utf16_nul, ButtonAction, HudLayout,
    TextStyles,
};
use crate::server::spawn_server;
use crate::store::{detect_overfit, AppState, SessionStatus};
use crate::theme::{palette, BackdropMode, ThemeId};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, D2DERR_RECREATE_TARGET, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT,
    RECT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    InvalidateRect, MonitorFromWindow, ScreenToClient, ValidateRect, GetMonitorInfoW, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetClientRect, GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassExW, SetCursor, SetForegroundWindow,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
    GWL_EXSTYLE, GWL_USERDATA, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT,
    HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    LWA_ALPHA, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WINDOWPOS, WM_APP, WM_CAPTURECHANGED,
    WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_HOTKEY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST,
    WM_NCLBUTTONDOWN, WM_NCPAINT, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE,
    WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_DATA: u32 = WM_APP + 2;
const HOTKEY_TOGGLE_ID: i32 = 1;
const TIMER_REPAINT_ID: usize = 1;
const TRAY_ICON_ID: u32 = 1;

const IDM_TOGGLE_VISIBLE: u32 = 1001;
const IDM_TOPMOST: u32 = 1002;
const IDM_CLICK_THROUGH: u32 = 1003;
const IDM_AUTO_POPUP: u32 = 1004;
const IDM_AUTO_TRIM: u32 = 1005;
const IDM_LOG_SCALE: u32 = 1006;
const IDM_AUTOSTART: u32 = 1007;
const IDM_CLEAR_COMPARE: u32 = 1008;
const IDM_COPY_SCREENSHOT: u32 = 1009;
const IDM_SHOW_GPU: u32 = 1010;
const IDM_EXIT: u32 = 1099;
const IDM_SELECT_BASE: u32 = 2000;
const IDM_COMPARE_BASE: u32 = 3000;
const IDM_THEME_BASE: u32 = 4000;
const IDM_BACKDROP_BASE: u32 = 4100;

struct HudWindow {
    hwnd: HWND,
    state: Arc<Mutex<AppState>>,
    notify_queued: Arc<AtomicBool>,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    styles: TextStyles,
    rt: Option<ID2D1HwndRenderTarget>,
    dpi: f32,
    hover_pos: Option<(f32, f32)>,
    is_hovered: bool,
    tracking_mouse: bool,
    last_tray_kind: TrayIconKind,
    dirty_repaint: bool,
    copied_until_ms: Option<u64>,
    title_hit_rect: Option<D2D_RECT_F>,
    title_press_pos: Option<(i32, i32)>,
    pressed_button: Option<ButtonAction>,
    gpu: GpuPoller,
    last_gpu_stats: Option<GpuStats>,
}

pub fn detach_if_standalone_console() {
    unsafe {
        let mut pids = [0u32; 4];
        let count = GetConsoleProcessList(&mut pids);
        if count == 1 {
            let _ = FreeConsole();
        }
    }
}

pub fn run_hud(
    addr: String,
    start_hidden: bool,
    allow_hidden_desktop: bool,
    no_desktop_hop: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if !allow_hidden_desktop && !crate::desktop::is_interactive_default_desktop() {
        if !no_desktop_hop && crate::desktop::can_access_default_desktop() {
            if let Ok(exe) = std::env::current_exe() {
                let mut args = vec!["hud", "--addr", &addr, "--no-desktop-hop"];
                if start_hidden {
                    args.push("--hidden");
                }
                if crate::desktop::spawn_on_default_desktop(&exe, &args).is_ok() {
                    return Ok(());
                }
            }
        }
        let ws = crate::desktop::current_window_station_name().unwrap_or_else(|| "<unknown>".into());
        let desk = crate::desktop::current_desktop_name().unwrap_or_else(|| "<unknown>".into());
        return Err(format!(
            "current desktop is '{ws}\\{desk}' (not interactive WinSta0\\Default); refusing to start an invisible HUD"
        )
        .into());
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Single-instance mutex
        let mutex_name = w!("Local\\descend_hud_single_instance_v1");
        let _mutex = CreateMutexW(None, false, mutex_name)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = crate::client::send_control_once(&addr, "show");
            return Ok(());
        }

        let state = Arc::new(Mutex::new(AppState::load()));
        if start_hidden {
            if let Ok(mut g) = state.lock() {
                g.config.visible = false;
            }
        }

        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let styles = TextStyles::create(&dwrite)?;
        let notify_queued = Arc::new(AtomicBool::new(false));

        let instance = GetModuleHandleW(None)?;
        let class_name = w!("DescendLossHudClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance.into(),
            hIcon: get_tray_icon(TrayIconKind::Idle),
            hIconSm: get_tray_icon(TrayIconKind::Idle),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let (init_x, init_y, init_w, init_h, init_top, init_ct, init_vis, init_gpu) = {
            let g = state.lock().unwrap();
            let w = g.config.width.max(280);
            let h = g.config.height.max(150);
            (
                g.config.x,
                g.config.y,
                w,
                h,
                g.config.always_on_top,
                g.config.click_through,
                g.config.visible,
                g.config.show_gpu_stats,
            )
        };

        let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if init_top {
            ex_style |= WS_EX_TOPMOST;
        }
        if init_ct {
            ex_style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
        }

        let gpu = GpuPoller::start(init_gpu && init_vis);
        let init_gpu_stats = gpu.latest();

        let mut win = Box::new(HudWindow {
            hwnd: HWND::default(),
            state: Arc::clone(&state),
            notify_queued: Arc::clone(&notify_queued),
            d2d,
            dwrite,
            styles,
            rt: None,
            dpi: 96.0,
            hover_pos: None,
            is_hovered: false,
            tracking_mouse: false,
            last_tray_kind: TrayIconKind::Idle,
            dirty_repaint: false,
            copied_until_ms: None,
            title_hit_rect: None,
            title_press_pos: None,
            pressed_button: None,
            gpu,
            last_gpu_stats: init_gpu_stats,
        });

        let raw_ptr = &mut *win as *mut HudWindow as *const core::ffi::c_void;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("descend"),
            WS_POPUP | WS_THICKFRAME,
            init_x.unwrap_or(100),
            init_y.unwrap_or(100),
            init_w,
            init_h,
            None,
            None,
            Some(instance.into()),
            Some(raw_ptr),
        )?;

        win.hwnd = hwnd;
        win.dpi = GetDpiForWindow(hwnd) as f32;
        if win.dpi <= 0.0 {
            win.dpi = 96.0;
        }

        // Apply saved or default bottom-right work-area position scaled properly
        let scale = win.dpi / 96.0;
        let phys_w = (init_w as f32 * scale).round() as i32;
        let phys_h = (init_h as f32 * scale).round() as i32;
        let (px, py) = match (init_x, init_y) {
            (Some(x), Some(y)) => clamp_to_nearest_monitor(hwnd, x, y, phys_w, phys_h),
            _ => default_bottom_right_pos(hwnd, phys_w, phys_h),
        };
        let _ = SetWindowPos(hwnd, None, px, py, phys_w, phys_h, SWP_NOZORDER | SWP_NOACTIVATE);

        win.apply_appearance(false);

        // Tray icon + hotkey + repaint coalescing timer
        add_tray_icon(hwnd, TrayIconKind::Idle, "descend");
        let _ = RegisterHotKey(
            Some(hwnd),
            HOTKEY_TOGGLE_ID,
            HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_NOREPEAT.0),
            b'L' as u32,
        );
        let _ = SetTimer(Some(hwnd), TIMER_REPAINT_ID, 250, None);

        // Start TCP listener for incoming CLI logs
        if let Err(e) = spawn_server(
            addr,
            Arc::clone(&state),
            hwnd.0 as usize,
            WM_APP_DATA,
            Arc::clone(&notify_queued),
        ) {
            remove_tray_icon(hwnd);
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_TOGGLE_ID);
            let _ = DestroyWindow(hwnd);
            drop(win);
            return Err(Box::new(e));
        }

        if init_vis {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        // Leak Box into window lifecycle; freed on WM_DESTROY
        let _ = Box::into_raw(win);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE || msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_NCACTIVATE || msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if msg == WM_CREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWL_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(0);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWL_USERDATA) as *mut HudWindow;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let win = &mut *ptr;

    match msg {
        WM_PAINT => {
            if let Err(err) = win.paint() {
                if err.code() == D2DERR_RECREATE_TARGET {
                    win.rt = None;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            let _ = ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if let Some(rt) = &win.rt {
                let _ = rt.Resize(&D2D_SIZE_U { width: w.max(1), height: h.max(1) });
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            win.dpi = (wparam.0 & 0xFFFF) as f32;
            if let Some(rt) = &win.rt {
                rt.SetDpi(win.dpi, win.dpi);
            }
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: (lparam.0 as i16) as i32,
                y: ((lparam.0 >> 16) as i16) as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let phys_w = rc.right - rc.left;
            let phys_h = rc.bottom - rc.top;
            let scale = win.dpi / 96.0;
            let border = (6.0 * scale).round() as i32;

            let left = pt.x < border;
            let right = pt.x >= phys_w - border;
            let top = pt.y < border;
            let bottom = pt.y >= phys_h - border;

            let hit = match (left, top, right, bottom) {
                (true, true, _, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, _, true, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTTOP,
                (_, _, true, _) => HTRIGHT,
                (_, _, _, true) => HTBOTTOM,
                _ => HTCLIENT,
            };
            LRESULT(hit as isize)
        }
        WM_SETCURSOR => {
            let ht = (lparam.0 & 0xFFFF) as u32;
            if ht == HTCLIENT {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    let _ = ScreenToClient(hwnd, &mut pt);
                    let scale = win.dpi / 96.0;
                    let dip_x = pt.x as f32 / scale;
                    let dip_y = pt.y as f32 / scale;
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let layout = HudLayout::compute(
                        (rc.right - rc.left) as f32 / scale,
                        (rc.bottom - rc.top) as f32 / scale,
                        win.has_gpu_row(),
                    );
                    let interactive = win.hit_title_switcher(dip_x, dip_y)
                        || (layout.in_top_bar(dip_x, dip_y)
                            && layout.hit_button(dip_x, dip_y).is_some());
                    let cursor_id = if interactive { IDC_HAND } else { IDC_ARROW };
                    if let Ok(cur) = LoadCursorW(None, cursor_id) {
                        SetCursor(Some(cur));
                        return LRESULT(1);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let px = (lparam.0 as i16) as i32;
            let py = ((lparam.0 >> 16) as i16) as i32;
            let scale = win.dpi / 96.0;
            let dip_x = px as f32 / scale;
            let dip_y = py as f32 / scale;
            win.hover_pos = Some((dip_x, dip_y));
            win.is_hovered = true;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let layout = HudLayout::compute(
                (rc.right - rc.left) as f32 / scale,
                (rc.bottom - rc.top) as f32 / scale,
                win.has_gpu_row(),
            );
            if layout.in_top_bar(dip_x, dip_y) {
                if let Some(act) = layout.hit_button(dip_x, dip_y) {
                    win.pressed_button = Some(act);
                    SetCapture(hwnd);
                    return LRESULT(0);
                }
            }
            if win.hit_title_switcher(dip_x, dip_y) {
                win.title_press_pos = Some((px, py));
                SetCapture(hwnd);
                return LRESULT(0);
            }
            if !layout.in_chart(dip_x, dip_y) {
                start_window_drag(hwnd);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            win.title_press_pos = None;
            win.pressed_button = None;
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let px = (lparam.0 as i16) as i32;
            let py = ((lparam.0 >> 16) as i16) as i32;
            if let Some((sx, sy)) = win.title_press_pos {
                if (px - sx).abs() >= 4 || (py - sy).abs() >= 4 {
                    win.title_press_pos = None;
                    let _ = ReleaseCapture();
                    start_window_drag(hwnd);
                    return LRESULT(0);
                }
            }
            if !win.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                win.tracking_mouse = true;
            }
            let scale = win.dpi / 96.0;
            let dip_x = px as f32 / scale;
            let dip_y = py as f32 / scale;
            win.hover_pos = Some((dip_x, dip_y));
            win.is_hovered = true;
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            win.tracking_mouse = false;
            win.is_hovered = false;
            win.hover_pos = None;
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let px = (lparam.0 as i16) as i32;
            let py = ((lparam.0 >> 16) as i16) as i32;
            let scale = win.dpi / 96.0;
            let dip_x = px as f32 / scale;
            let dip_y = py as f32 / scale;

            if let Some(pressed) = win.pressed_button.take() {
                let _ = ReleaseCapture();
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let layout = HudLayout::compute(
                    (rc.right - rc.left) as f32 / scale,
                    (rc.bottom - rc.top) as f32 / scale,
                    win.has_gpu_row(),
                );
                if layout.in_top_bar(dip_x, dip_y) && layout.hit_button(dip_x, dip_y) == Some(pressed) {
                    win.handle_button(pressed);
                }
                return LRESULT(0);
            }

            if win.title_press_pos.take().is_some() {
                let _ = ReleaseCapture();
                win.cycle_session();
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            win.show_context_menu();
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            let wp = &mut *(lparam.0 as *mut WINDOWPOS);
            if (wp.flags.0 & SWP_NOMOVE.0) == 0 {
                snap_to_monitor_edges(hwnd, wp);
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            win.save_window_geometry();
            win.sync_hover_from_cursor();
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_ID {
                win.toggle_visibility();
            }
            LRESULT(0)
        }
        WM_APP_DATA => {
            win.notify_queued.store(false, Ordering::Release);
            win.handle_incoming_data();
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_REPAINT_ID {
                win.on_timer();
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP => win.toggle_visibility(),
                WM_RBUTTONUP => win.show_context_menu(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_TOGGLE_ID);
            SetWindowLongPtrW(hwnd, GWL_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl HudWindow {
    unsafe fn ensure_rt(&mut self) -> windows::core::Result<()> {
        if self.rt.is_some() {
            return Ok(());
        }
        let mut rc = RECT::default();
        let _ = GetClientRect(self.hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1) as u32;
        let h = (rc.bottom - rc.top).max(1) as u32;

        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: self.hwnd,
            pixelSize: D2D_SIZE_U { width: w, height: h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let rt = self.d2d.CreateHwndRenderTarget(&props, &hwnd_props)?;
        self.rt = Some(rt);
        Ok(())
    }

    unsafe fn paint(&mut self) -> windows::core::Result<()> {
        self.ensure_rt()?;
        let mut rc = RECT::default();
        let _ = GetClientRect(self.hwnd, &mut rc);
        let phys_w = (rc.right - rc.left).max(1) as u32;
        let phys_h = (rc.bottom - rc.top).max(1) as u32;
        if let Some(hwnd_rt) = &self.rt {
            let cur_sz = hwnd_rt.GetPixelSize();
            if cur_sz.width != phys_w || cur_sz.height != phys_h {
                let _ = hwnd_rt.Resize(&D2D_SIZE_U {
                    width: phys_w,
                    height: phys_h,
                });
            }
        }
        let scale = self.dpi / 96.0;
        let dip_w = phys_w as f32 / scale;
        let dip_h = phys_h as f32 / scale;

        let gpu_now = self.current_gpu_stats();
        self.last_gpu_stats = gpu_now;
        let mut snap = {
            let g = self.state.lock().unwrap();
            g.snapshot(self.hover_pos, self.is_hovered)
        };
        snap.copied_feedback = self.copied_until_ms.is_some_and(|t| snap.now_ms < t);
        snap.gpu_stats = gpu_now;

        let rt: ID2D1RenderTarget = self.rt.as_ref().unwrap().cast()?;
        rt.BeginDraw();
        let res = paint_hud(&rt, &self.d2d, &self.dwrite, &self.styles, (dip_w, dip_h), &snap);
        let end_res = rt.EndDraw(None, None);
        self.title_hit_rect = res?;
        end_res?;
        Ok(())
    }

    unsafe fn handle_button(&mut self, action: ButtonAction) {
        match action {
            ButtonAction::ToggleTrim => {
                let mut g = self.state.lock().unwrap();
                g.config.auto_trim = !g.config.auto_trim;
                g.save_config();
            }
            ButtonAction::ToggleLog => {
                let mut g = self.state.lock().unwrap();
                g.config.log_scale = !g.config.log_scale;
                g.save_config();
            }
            ButtonAction::TogglePin => {
                self.toggle_topmost();
            }
            ButtonAction::Hide => {
                self.set_visible(false);
            }
        }
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }

    unsafe fn handle_incoming_data(&mut self) {
        let (auto_show, ctrl_action) = {
            let mut g = self.state.lock().unwrap();
            let auto_show = g.pending_auto_show;
            g.pending_auto_show = false;
            let ctrl = g.pending_control_action.take();
            (auto_show, ctrl)
        };

        if let Some(act) = ctrl_action {
            match act.as_str() {
                "show" => self.set_visible(true),
                "hide" => self.set_visible(false),
                "toggle" => self.toggle_visibility(),
                "quit" => {
                    let _ = DestroyWindow(self.hwnd);
                    return;
                }
                _ => {}
            }
        } else if auto_show {
            self.set_visible(true);
        }

        self.refresh_tray_status();
        self.dirty_repaint = true;
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }

    unsafe fn refresh_tray_status(&mut self) {
        let (tray_kind, tip) = {
            let g = self.state.lock().unwrap();
            let kind = if g.any_alerted() {
                TrayIconKind::Alert
            } else if g.any_running() {
                TrayIconKind::Running
            } else {
                TrayIconKind::Idle
            };
            let tip = match g.active_session() {
                Some(s) => {
                    let base = match s.points.last() {
                        Some(p) => format!("descend - {} ({:.3})", s.name, p.ema),
                        None => format!("descend - {}", s.name),
                    };
                    if s.status != SessionStatus::Alerted && detect_overfit(s).is_some() {
                        format!("{base} [overfit?]")
                    } else {
                        base
                    }
                }
                None => "descend".to_string(),
            };
            (kind, tip)
        };

        if tray_kind != self.last_tray_kind {
            self.last_tray_kind = tray_kind;
            update_tray_icon(self.hwnd, tray_kind, &tip);
        } else {
            update_tray_tip(self.hwnd, tray_kind, &tip);
        }
    }

    fn hit_title_switcher(&self, dip_x: f32, dip_y: f32) -> bool {
        self.title_hit_rect
            .is_some_and(|r| point_in_rect(dip_x, dip_y, &r))
    }

    unsafe fn sync_hover_from_cursor(&mut self) {
        let mut pt = POINT::default();
        let mut rc = RECT::default();
        if GetCursorPos(&mut pt).is_ok()
            && ScreenToClient(self.hwnd, &mut pt).as_bool()
            && GetClientRect(self.hwnd, &mut rc).is_ok()
            && pt.x >= rc.left
            && pt.x < rc.right
            && pt.y >= rc.top
            && pt.y < rc.bottom
        {
            let scale = (self.dpi / 96.0).max(0.5);
            self.hover_pos = Some((pt.x as f32 / scale, pt.y as f32 / scale));
            self.is_hovered = true;
        } else {
            self.hover_pos = None;
            self.is_hovered = false;
            self.tracking_mouse = false;
        }
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }

    unsafe fn cycle_session(&mut self) {
        let changed = self.state.lock().unwrap().cycle_active_session();
        if changed {
            self.refresh_tray_status();
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    unsafe fn on_timer(&mut self) {
        let running = {
            let g = self.state.lock().unwrap();
            g.any_running()
        };
        let mut need_repaint = running || self.dirty_repaint;
        let gpu_now = self.current_gpu_stats();
        if gpu_now != self.last_gpu_stats {
            self.last_gpu_stats = gpu_now;
            need_repaint = true;
        }
        if let Some(until) = self.copied_until_ms {
            if now_ms() >= until {
                self.copied_until_ms = None;
                need_repaint = true;
            }
        }
        if need_repaint {
            self.dirty_repaint = false;
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    unsafe fn set_visible(&mut self, vis: bool) {
        let show_gpu = {
            let mut g = self.state.lock().unwrap();
            g.config.visible = vis;
            g.save_config();
            g.config.show_gpu_stats
        };
        self.gpu.set_enabled(vis && show_gpu);
        if !vis {
            self.last_gpu_stats = None;
        }
        if vis {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        } else {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    unsafe fn toggle_visibility(&mut self) {
        let cur = { self.state.lock().unwrap().config.visible };
        self.set_visible(!cur);
    }

    unsafe fn toggle_topmost(&mut self) {
        let next = {
            let mut g = self.state.lock().unwrap();
            g.config.always_on_top = !g.config.always_on_top;
            g.save_config();
            g.config.always_on_top
        };
        let insert_after = if next { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let _ = SetWindowPos(self.hwnd, Some(insert_after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }

    unsafe fn copy_screenshot(&mut self) {
        let mut rc = RECT::default();
        let _ = GetClientRect(self.hwnd, &mut rc);
        let scale = (self.dpi / 96.0).max(0.5);
        let dip_w = ((rc.right - rc.left).max(1) as f32) / scale;
        let dip_h = ((rc.bottom - rc.top).max(1) as f32) / scale;
        let mut snap = {
            let g = self.state.lock().unwrap();
            g.snapshot(None, false)
        };
        snap.gpu_stats = self.current_gpu_stats();
        if copy_snapshot_to_clipboard(
            self.hwnd,
            &self.d2d,
            &self.dwrite,
            &self.styles,
            (dip_w, dip_h),
            &snap,
        )
        .is_ok()
        {
            self.copied_until_ms = Some(now_ms().saturating_add(1500));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    unsafe fn apply_appearance(&mut self, recreate_rt: bool) {
        let (theme, backdrop, click_through) = {
            let g = self.state.lock().unwrap();
            (g.config.theme, g.config.backdrop, g.config.click_through)
        };
        let pal = palette(theme);

        let mut ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
        if click_through {
            ex |= (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);
            let _ = SetLayeredWindowAttributes(
                self.hwnd,
                windows::Win32::Foundation::COLORREF(0),
                185,
                LWA_ALPHA,
            );
        } else {
            ex &= !((WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex);
        }

        let dark_val: i32 = if pal.is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            self.hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const core::ffi::c_void,
            4,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            self.hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const core::ffi::c_void,
            4,
        );
        let _ = DwmSetWindowAttribute(
            self.hwnd,
            DWMWA_BORDER_COLOR,
            &pal.dwm_border_colorref as *const _ as *const core::ffi::c_void,
            4,
        );

        let effective_backdrop = if click_through {
            BackdropMode::Solid
        } else {
            backdrop
        };
        match effective_backdrop {
            BackdropMode::Solid => {
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &DWMSBT_NONE as *const _ as *const core::ffi::c_void,
                    4,
                );
                let _ = DwmExtendFrameIntoClientArea(
                    self.hwnd,
                    &MARGINS {
                        cyBottomHeight: 1,
                        ..Default::default()
                    },
                );
            }
            BackdropMode::Acrylic => {
                let _ = DwmExtendFrameIntoClientArea(
                    self.hwnd,
                    &MARGINS {
                        cxLeftWidth: -1,
                        cxRightWidth: -1,
                        cyTopHeight: -1,
                        cyBottomHeight: -1,
                    },
                );
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &DWMSBT_TRANSIENTWINDOW as *const _ as *const core::ffi::c_void,
                    4,
                );
            }
            BackdropMode::Mica => {
                let _ = DwmExtendFrameIntoClientArea(
                    self.hwnd,
                    &MARGINS {
                        cxLeftWidth: -1,
                        cxRightWidth: -1,
                        cyTopHeight: -1,
                        cyBottomHeight: -1,
                    },
                );
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &DWMSBT_MAINWINDOW as *const _ as *const core::ffi::c_void,
                    4,
                );
            }
        }

        if recreate_rt {
            self.rt = None;
        }
        let _ = SetWindowPos(
            self.hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }

    unsafe fn toggle_click_through(&mut self) {
        {
            let mut g = self.state.lock().unwrap();
            g.config.click_through = !g.config.click_through;
            g.save_config();
        }
        self.apply_appearance(true);
    }

    fn current_gpu_stats(&self) -> Option<GpuStats> {
        let enabled = self.state.lock().unwrap().config.show_gpu_stats;
        if enabled {
            self.gpu.latest()
        } else {
            None
        }
    }

    fn has_gpu_row(&self) -> bool {
        self.last_gpu_stats.is_some() && self.state.lock().unwrap().config.show_gpu_stats
    }

    unsafe fn save_window_geometry(&mut self) {
        let mut rc = RECT::default();
        if GetWindowRect(self.hwnd, &mut rc).is_ok() {
            let scale = self.dpi / 96.0;
            let mut g = self.state.lock().unwrap();
            g.config.x = Some(rc.left);
            g.config.y = Some(rc.top);
            g.config.width = ((rc.right - rc.left) as f32 / scale).round() as i32;
            g.config.height = ((rc.bottom - rc.top) as f32 / scale).round() as i32;
            g.save_config();
        }
    }

    unsafe fn show_context_menu(&mut self) {
        let (vis, top, ct, auto_pop, trim, log, show_gpu, cur_theme, cur_backdrop, sessions_info, active_id, compare_id) = {
            let g = self.state.lock().unwrap();
            let list: Vec<(String, String, Option<f64>, SessionStatus)> = g
                .sessions
                .iter()
                .rev()
                .take(10)
                .map(|s| {
                    (
                        s.id.clone(),
                        s.name.clone(),
                        s.points.last().map(|p| p.ema),
                        s.status,
                    )
                })
                .collect();
            (
                g.config.visible,
                g.config.always_on_top,
                g.config.click_through,
                g.config.auto_popup,
                g.config.auto_trim,
                g.config.log_scale,
                g.config.show_gpu_stats,
                g.config.theme,
                g.config.backdrop,
                list,
                g.active_id.clone(),
                g.compare_id.clone(),
            )
        };

        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let Ok(theme_menu) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            return;
        };
        let Ok(backdrop_menu) = CreatePopupMenu() else {
            let _ = DestroyMenu(theme_menu);
            let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            return;
        };
        let Ok(sess_menu) = CreatePopupMenu() else {
            let _ = DestroyMenu(backdrop_menu);
            let _ = DestroyMenu(theme_menu);
            let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            return;
        };
        let Ok(cmp_menu) = CreatePopupMenu() else {
            let _ = DestroyMenu(sess_menu);
            let _ = DestroyMenu(backdrop_menu);
            let _ = DestroyMenu(theme_menu);
            let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            return;
        };

        let toggle_lbl = if vis {
            "Hide HUD\tCtrl+Shift+L"
        } else {
            "Show HUD\tCtrl+Shift+L"
        };
        append_item(menu, IDM_TOGGLE_VISIBLE, toggle_lbl, false, false);
        append_item(menu, IDM_TOPMOST, "Always on Top", top, false);
        append_item(menu, IDM_CLICK_THROUGH, "Click-Through", ct, false);
        append_item(menu, IDM_AUTO_POPUP, "Auto-Show on New Run", auto_pop, false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append_item(menu, IDM_AUTO_TRIM, "Auto-Trim Warmup Spike", trim, false);
        append_item(menu, IDM_LOG_SCALE, "Logarithmic Y-Axis", log, false);
        append_item(menu, IDM_SHOW_GPU, "Show GPU Stats", show_gpu, false);
        append_item(menu, IDM_COPY_SCREENSHOT, "Copy Screenshot", false, false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

        if sessions_info.is_empty() {
            append_item(sess_menu, 0, "(No sessions yet)", false, true);
            append_item(cmp_menu, 0, "(No sessions yet)", false, true);
        } else {
            for (idx, (id, name, last_loss, status)) in sessions_info.iter().enumerate() {
                let tag = match status {
                    SessionStatus::Running => " [running]",
                    SessionStatus::Stopped => " [stopped]",
                    SessionStatus::Alerted => " [alert]",
                    SessionStatus::Completed(_) => "",
                };
                let label = match last_loss {
                    Some(v) => format!("{name} ({v:.3}){tag}"),
                    None => format!("{name}{tag}"),
                };
                let is_active = active_id.as_ref() == Some(id);
                let is_cmp = compare_id.as_ref() == Some(id);
                append_item(sess_menu, IDM_SELECT_BASE + idx as u32, &label, is_active, false);
                append_item(cmp_menu, IDM_COMPARE_BASE + idx as u32, &label, is_cmp, is_active);
            }
            if compare_id.is_some() {
                let _ = AppendMenuW(cmp_menu, MF_SEPARATOR, 0, None);
                append_item(cmp_menu, IDM_CLEAR_COMPARE, "Clear Reference", false, false);
            }
        }

        for (idx, t) in ThemeId::ALL.iter().enumerate() {
            append_item(theme_menu, IDM_THEME_BASE + idx as u32, t.label(), *t == cur_theme, false);
        }
        for (idx, b) in BackdropMode::ALL.iter().enumerate() {
            append_item(backdrop_menu, IDM_BACKDROP_BASE + idx as u32, b.label(), *b == cur_backdrop, false);
        }
        let tm_title = to_utf16_nul("Theme");
        let _ = AppendMenuW(menu, MF_POPUP, theme_menu.0 as usize, PCWSTR(tm_title.as_ptr()));
        let bm_title = to_utf16_nul("Backdrop");
        let _ = AppendMenuW(menu, MF_POPUP, backdrop_menu.0 as usize, PCWSTR(bm_title.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let sm_title = to_utf16_nul("Sessions");
        let _ = AppendMenuW(menu, MF_POPUP, sess_menu.0 as usize, PCWSTR(sm_title.as_ptr()));
        let cm_title = to_utf16_nul("Compare Reference");
        let _ = AppendMenuW(menu, MF_POPUP, cmp_menu.0 as usize, PCWSTR(cm_title.as_ptr()));

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append_item(menu, IDM_AUTOSTART, "Start with Windows", is_autostart_enabled(), false);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append_item(menu, IDM_EXIT, "Exit", false, false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(self.hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            self.hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));

        let cmd_id = cmd.0 as u32;
        match cmd_id {
            0 => {}
            IDM_TOGGLE_VISIBLE => self.toggle_visibility(),
            IDM_TOPMOST => {
                self.toggle_topmost();
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            IDM_CLICK_THROUGH => self.toggle_click_through(),
            IDM_AUTO_POPUP => {
                let mut g = self.state.lock().unwrap();
                g.config.auto_popup = !g.config.auto_popup;
                g.save_config();
            }
            IDM_AUTO_TRIM => {
                let mut g = self.state.lock().unwrap();
                g.config.auto_trim = !g.config.auto_trim;
                g.save_config();
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            IDM_LOG_SCALE => {
                let mut g = self.state.lock().unwrap();
                g.config.log_scale = !g.config.log_scale;
                g.save_config();
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            IDM_SHOW_GPU => {
                let (next_gpu, vis) = {
                    let mut g = self.state.lock().unwrap();
                    g.config.show_gpu_stats = !g.config.show_gpu_stats;
                    g.save_config();
                    (g.config.show_gpu_stats, g.config.visible)
                };
                self.gpu.set_enabled(next_gpu && vis);
                if !next_gpu {
                    self.last_gpu_stats = None;
                }
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            IDM_AUTOSTART => {
                set_autostart(!is_autostart_enabled());
            }
            IDM_CLEAR_COMPARE => {
                let mut g = self.state.lock().unwrap();
                g.compare_id = None;
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            IDM_COPY_SCREENSHOT => {
                self.copy_screenshot();
            }
            IDM_EXIT => {
                let _ = DestroyWindow(self.hwnd);
                return;
            }
            x if (IDM_SELECT_BASE..IDM_SELECT_BASE + 20).contains(&x) => {
                let idx = (x - IDM_SELECT_BASE) as usize;
                if let Some((id, ..)) = sessions_info.get(idx) {
                    {
                        let mut g = self.state.lock().unwrap();
                        g.active_id = Some(id.clone());
                    }
                    self.refresh_tray_status();
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            x if (IDM_COMPARE_BASE..IDM_COMPARE_BASE + 20).contains(&x) => {
                let idx = (x - IDM_COMPARE_BASE) as usize;
                if let Some((id, ..)) = sessions_info.get(idx) {
                    let mut g = self.state.lock().unwrap();
                    if g.compare_id.as_ref() == Some(id) {
                        g.compare_id = None;
                    } else {
                        g.compare_id = Some(id.clone());
                    }
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            x if (IDM_THEME_BASE..IDM_THEME_BASE + 16).contains(&x) => {
                let idx = (x - IDM_THEME_BASE) as usize;
                if let Some(&t) = ThemeId::ALL.get(idx) {
                    {
                        let mut g = self.state.lock().unwrap();
                        g.config.theme = t;
                        g.save_config();
                    }
                    self.apply_appearance(false);
                }
            }
            x if (IDM_BACKDROP_BASE..IDM_BACKDROP_BASE + 16).contains(&x) => {
                let idx = (x - IDM_BACKDROP_BASE) as usize;
                if let Some(&b) = BackdropMode::ALL.get(idx) {
                    {
                        let mut g = self.state.lock().unwrap();
                        g.config.backdrop = b;
                        g.save_config();
                    }
                    self.apply_appearance(true);
                }
            }
            _ => {}
        }
        self.sync_hover_from_cursor();
    }
}

unsafe fn start_window_drag(hwnd: HWND) {
    let mut spt = POINT::default();
    let _ = GetCursorPos(&mut spt);
    let lp = ((spt.x as i16 as u16) as isize) | (((spt.y as i16 as u16) as isize) << 16);
    let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
        hwnd,
        WM_NCLBUTTONDOWN,
        Some(WPARAM(HTCAPTION as usize)),
        Some(LPARAM(lp)),
    );
}

unsafe fn append_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: u32,
    text: &str,
    checked: bool,
    disabled: bool,
) {
    let mut flags = MF_STRING;
    if checked {
        flags |= MF_CHECKED;
    } else {
        flags |= MF_UNCHECKED;
    }
    if disabled {
        flags |= MF_GRAYED;
    }
    let wide = to_utf16_nul(text);
    let _ = AppendMenuW(menu, flags, id as usize, PCWSTR(wide.as_ptr()));
}

unsafe fn make_nid(hwnd: HWND, kind: TrayIconKind, tip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: get_tray_icon(kind),
        ..Default::default()
    };
    let utf16: Vec<u16> = tip.encode_utf16().take(127).collect();
    for (i, ch) in utf16.into_iter().enumerate() {
        nid.szTip[i] = ch;
    }
    nid
}

unsafe fn add_tray_icon(hwnd: HWND, kind: TrayIconKind, tip: &str) {
    let nid = make_nid(hwnd, kind, tip);
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn update_tray_icon(hwnd: HWND, kind: TrayIconKind, tip: &str) {
    let nid = make_nid(hwnd, kind, tip);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn update_tray_tip(hwnd: HWND, kind: TrayIconKind, tip: &str) {
    let nid = make_nid(hwnd, kind, tip);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = make_nid(hwnd, TrayIconKind::Idle, "");
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn default_bottom_right_pos(hwnd: HWND, phys_w: i32, phys_h: i32) -> (i32, i32) {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        let wa = mi.rcWork;
        let x = (wa.right - phys_w - 20).max(wa.left);
        let y = (wa.bottom - phys_h - 20).max(wa.top);
        return (x, y);
    }
    (100, 100)
}

unsafe fn clamp_to_nearest_monitor(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        let wa = mi.rcWork;
        let nx = x.clamp(wa.left, (wa.right - w).max(wa.left));
        let ny = y.clamp(wa.top, (wa.bottom - h).max(wa.top));
        return (nx, ny);
    }
    (x, y)
}

unsafe fn snap_to_monitor_edges(hwnd: HWND, wp: &mut WINDOWPOS) {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return;
    }
    let wa = mi.rcWork;
    let margin = 16;
    if (wp.x - wa.left).abs() < margin {
        wp.x = wa.left + 8;
    } else if ((wp.x + wp.cx) - wa.right).abs() < margin {
        wp.x = wa.right - wp.cx - 8;
    }
    if (wp.y - wa.top).abs() < margin {
        wp.y = wa.top + 8;
    } else if ((wp.y + wp.cy) - wa.bottom).abs() < margin {
        wp.y = wa.bottom - wp.cy - 8;
    }
}

fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, Some(0), KEY_READ, &mut hkey).is_ok() {
            let val = w!("descend");
            let ok = RegQueryValueExW(hkey, val, None, None, None, None).is_ok();
            let _ = RegCloseKey(hkey);
            return ok;
        }
    }
    false
}

fn set_autostart(enable: bool) {
    unsafe {
        let mut hkey = windows::Win32::System::Registry::HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub, Some(0), KEY_WRITE, &mut hkey).is_ok() {
            let val = w!("descend");
            if enable {
                if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\" hud --hidden", exe.display());
                    let wide = to_utf16_nul(&cmd);
                    let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                    let _ = RegSetValueExW(hkey, val, Some(0), REG_SZ, Some(bytes));
                }
            } else {
                let _ = RegDeleteValueW(hkey, val);
            }
            let _ = RegCloseKey(hkey);
        }
    }
}
