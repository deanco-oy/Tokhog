//! Short messages from the system's own corner of the screen.

/// Shows a message, if the system and the person's quiet hours allow it.
#[cfg(windows)]
pub fn show(tray: Option<&tray_icon::TrayIcon>, title: &str, text: &str) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_INFO, NIIF_LARGE_ICON, NIIF_RESPECT_QUIET_TIME, NIIF_USER, NIM_MODIFY, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW;

    let Some(tray) = tray else { return };
    // SAFETY: the structure is plain, and the calls only read it.
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = tray.window_handle();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_RESPECT_QUIET_TIME;
        // The program's own icon has the number 1.
        data.hBalloonIcon = LoadIconW(GetModuleHandleW(std::ptr::null()), 1 as _);
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, text);
        // The number of the icon is not told. It is the only one, so it is a low one,
        // and the system refuses the others.
        for id in 0..4 {
            data.uID = id;
            if Shell_NotifyIconW(NIM_MODIFY, &data) != 0 {
                break;
            }
        }
    }
}

/// Copies what fits, and leaves the zero at the end.
#[cfg(windows)]
fn fill(place: &mut [u16], words: &str) {
    let room = place.len() - 1;
    for (to, from) in place[..room].iter_mut().zip(words.encode_utf16()) {
        *to = from;
    }
}

#[cfg(target_os = "macos")]
pub fn show(_: Option<&tray_icon::TrayIcon>, title: &str, text: &str) {
    // The words go beside the script, never into it.
    let script =
        "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run";
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", script, title, text])
        .spawn();
}
