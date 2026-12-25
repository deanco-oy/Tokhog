//! Tray icon on Windows, menu bar icon on macOS.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Action;
#[cfg(not(target_os = "macos"))]
use crate::icon;

/// Left click shows or hides the window; right click offers Quit.
///
/// Also gives the item that turns the pet on and off, where there is one.
pub fn create(
    ctx: &egui::Context,
    send: Sender<Action>,
    pet_on: bool,
) -> Option<(TrayIcon, CheckMenuItem)> {
    let pet = CheckMenuItem::new("Desktop pet", true, pet_on, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::new();
    if cfg!(windows) {
        menu.append(&pet).ok()?;
    }
    menu.append(&quit).ok()?;

    let (click_ctx, click_send) = (ctx.clone(), send.clone());
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = click_send.send(Action::Toggle);
            click_ctx.request_repaint();
        }
    }));
    let (menu_ctx, quit_id, pet_id) = (ctx.clone(), quit.id().clone(), pet.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let action = if event.id == quit_id {
            Action::Quit
        } else if event.id == pet_id {
            Action::Pet
        } else {
            return;
        };
        let _ = send.send(action);
        menu_ctx.request_repaint();
    })));

    let builder = TrayIconBuilder::new()
        .with_tooltip("Tokhog")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    // The Mac colours this one itself to suit the menu bar.
    #[cfg(target_os = "macos")]
    let builder = builder
        .with_icon(Icon::from_rgba(include_bytes!("../icons/mac.rgba").to_vec(), 36, 36).ok()?)
        .with_icon_as_template(true);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(picture(None)?);
    Some((builder.build().ok()?, pet))
}

/// What the icon shows: the used part of a limit, whether it is running out, and
/// the words for it.
pub type Shown = Option<(u32, bool, String)>;

/// Shows the most used limit, or only the logo without one.
pub fn show(tray: &TrayIcon, limit: &Shown) {
    // Nothing is lost if the system refuses; the next change tries again.
    #[cfg(target_os = "macos")]
    tray.set_title(limit.as_ref().map(|(percent, ..)| format!("{percent}%")));
    #[cfg(not(target_os = "macos"))]
    let _ = tray.set_icon(picture(limit.as_ref()));
    let words = limit.as_ref().map_or("Tokhog", |l| l.2.as_str());
    let _ = tray.set_tooltip(Some(words));
}

#[cfg(not(target_os = "macos"))]
fn picture(limit: Option<&(u32, bool, String)>) -> Option<Icon> {
    let pixels = match limit {
        Some((percent, hot, _)) => icon::number(*percent, *hot, dark_taskbar()),
        None => icon::NO_NUMBER.to_vec(),
    };
    Icon::from_rgba(pixels, icon::SIZE, icon::SIZE).ok()
}

/// Windows has one choice for the taskbar and another for programs.
pub fn dark_taskbar() -> bool {
    #[cfg(windows)]
    {
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        let light = windows_registry::CURRENT_USER
            .open(KEY)
            .and_then(|key| key.get_u32("SystemUsesLightTheme"));
        // Without the choice, as before Windows 10 had it, the taskbar is dark.
        !light.is_ok_and(|light| light == 1)
    }
    #[cfg(not(windows))]
    false
}
