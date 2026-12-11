use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW,
    OpenDesktopW, DESKTOP_CONTROL_FLAGS, DESKTOP_CREATEWINDOW, DESKTOP_READOBJECTS,
    DESKTOP_WRITEOBJECTS, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetCurrentThreadId, CREATE_NO_WINDOW, DETACHED_PROCESS, PROCESS_INFORMATION,
    STARTUPINFOW,
};

fn user_object_name(handle: HANDLE) -> Option<String> {
    if handle.0.is_null() {
        return None;
    }
    let mut buf = [0u16; 256];
    let mut needed: u32 = 0;
    let res = unsafe {
        GetUserObjectInformationW(
            handle,
            UOI_NAME,
            Some(buf.as_mut_ptr() as *mut c_void),
            (buf.len() * size_of::<u16>()) as u32,
            Some(&mut needed),
        )
    };
    if res.is_err() || needed == 0 {
        return None;
    }
    let len = (needed as usize / size_of::<u16>()).min(buf.len());
    let name = String::from_utf16_lossy(&buf[..len]);
    let trimmed = name.trim_end_matches('\0').to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn current_window_station_name() -> Option<String> {
    let hwinsta = unsafe { GetProcessWindowStation() }.ok()?;
    user_object_name(HANDLE(hwinsta.0))
}

pub fn current_desktop_name() -> Option<String> {
    let hdesk = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.ok()?;
    user_object_name(HANDLE(hdesk.0))
}

pub fn is_interactive_default_desktop() -> bool {
    let ws_ok = current_window_station_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("WinSta0"));
    let desk_ok = current_desktop_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("Default"));
    ws_ok && desk_ok
}

pub fn can_access_default_desktop() -> bool {
    if !current_window_station_name().is_some_and(|s| s.eq_ignore_ascii_case("WinSta0")) {
        return false;
    }
    let access = DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0;
    match unsafe { OpenDesktopW(w!("Default"), DESKTOP_CONTROL_FLAGS(0), false, access) } {
        Ok(hdesk) => {
            let _ = unsafe { CloseDesktop(hdesk) };
            true
        }
        Err(_) => false,
    }
}

pub fn quote_win_arg(arg: &str) -> String {
    if !arg.is_empty()
        && !arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '"' | '\n' | '\x0b'))
    {
        return arg.to_string();
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

pub fn spawn_on_default_desktop(exe: &Path, args: &[&str]) -> std::io::Result<()> {
    let mut exe_wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
    exe_wide.push(0);

    let mut cmd_parts = Vec::with_capacity(args.len() + 1);
    cmd_parts.push(quote_win_arg(&exe.to_string_lossy()));
    for a in args {
        cmd_parts.push(quote_win_arg(a));
    }
    let cmd_str = cmd_parts.join(" ");
    let mut cmd_wide: Vec<u16> = cmd_str.encode_utf16().chain(std::iter::once(0)).collect();
    let mut desk_wide: Vec<u16> = "WinSta0\\Default\0".encode_utf16().collect();

    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desk_wide.as_mut_ptr()),
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    unsafe {
        CreateProcessW(
            PCWSTR(exe_wide.as_ptr()),
            Some(PWSTR(cmd_wide.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW | DETACHED_PROCESS,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
    }
    .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string()))?;

    unsafe {
        if !pi.hThread.is_invalid() {
            let _ = CloseHandle(pi.hThread);
        }
        if !pi.hProcess.is_invalid() {
            let _ = CloseHandle(pi.hProcess);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_window_station_and_desktop_names_are_readable() {
        let ws = current_window_station_name().expect("window station name");
        let desk = current_desktop_name().expect("desktop name");
        assert!(!ws.trim().is_empty());
        assert!(!desk.trim().is_empty());
    }

    #[test]
    fn quote_win_arg_handles_spaces_quotes_and_unicode() {
        assert_eq!(quote_win_arg("hud"), "hud");
        assert_eq!(quote_win_arg(""), "\"\"");
        assert_eq!(
            quote_win_arg(r#"C:\Users\李家华\My Dir\"#),
            r#""C:\Users\李家华\My Dir\\""#
        );
        assert_eq!(quote_win_arg(r#"a\"b"#), r#""a\\\"b""#);
    }
}
