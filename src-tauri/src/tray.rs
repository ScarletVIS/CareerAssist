use tauri::{
    AppHandle, Manager, Window,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

const ID: &str = "careerassist-tray";
const OPEN: &str = "tray-open";
const CLOSE: &str = "tray-close";

struct TrayMenu {
    open: MenuItem<tauri::Wry>,
    close: MenuItem<tauri::Wry>,
}

pub(crate) fn setup(app: &AppHandle) -> tauri::Result<()> {
    let Some(icon) = app.default_window_icon() else {
        return Ok(());
    };
    let open = MenuItem::with_id(app, OPEN, "Открыть", true, None::<&str>)?;
    let close = MenuItem::with_id(app, CLOSE, "Закрыть", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &close])?;
    #[cfg(target_os = "linux")]
    include_tray_labels_in_layout();
    TrayIconBuilder::with_id(ID)
        .icon(icon.clone())
        .tooltip("CareerAssist")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN => show_window(app),
            CLOSE => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(TrayMenu { open, close });
    Ok(())
}

#[cfg(target_os = "linux")]
fn include_tray_labels_in_layout() {
    use gio::{BusType, Cancellable, DBusMessageType, glib::variant::ToVariant};

    let Ok(bus) = gio::bus_get_sync(BusType::Session, Cancellable::NONE) else {
        return;
    };
    // GNOME AppIndicator requests the structure first. If its separate property
    // fetch is cancelled, the shell keeps two blank rows. Have libdbusmenu
    // include the current GTK labels in that first reply as well.
    let menu_path = format!("/tray_icon_tray_app_{}/Menu", ID.replace('-', "_"));
    let structure = (0, -1, vec!["type", "children-display"]).to_variant();
    let with_labels = (0, -1, vec!["type", "children-display", "label"]).to_variant();
    bus.add_filter(move |_, message, incoming| {
        if incoming
            && message.message_type() == DBusMessageType::MethodCall
            && message.interface().as_deref() == Some("com.canonical.dbusmenu")
            && message.member().as_deref() == Some("GetLayout")
            && message
                .path()
                .is_some_and(|path| path.ends_with(&menu_path))
            && message.body().as_ref() == Some(&structure)
            && let Ok(request) = message.copy()
        {
            request.set_body(&with_labels);
            return Some(request);
        }
        Some(message.clone())
    });
}

pub(crate) fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub(crate) fn hide_window(window: &Window) -> bool {
    if window.app_handle().tray_by_id(ID).is_none() {
        return false;
    }
    // An indicator can exist even if the Linux desktop has no panel to display it.
    #[cfg(target_os = "linux")]
    if !linux_tray_has_host() {
        return false;
    }
    window.hide().is_ok()
}

#[cfg(target_os = "linux")]
fn linux_tray_has_host() -> bool {
    use gio::{BusType, Cancellable, DBusCallFlags, glib::variant::ToVariant};

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    let Ok(bus) = gio::bus_get_sync(BusType::Session, Cancellable::NONE) else {
        return false;
    };
    bus.call_sync(
        Some(WATCHER),
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
        None,
        DBusCallFlags::NO_AUTO_START,
        500,
        Cancellable::NONE,
    )
    .ok()
    .and_then(|reply| reply.get::<(gio::glib::Variant,)>())
    .and_then(|(value,)| value.get::<bool>())
    .unwrap_or(false)
}

#[tauri::command]
pub(crate) fn set_tray_language(app: AppHandle, language: &str) -> Result<(), String> {
    let Some(menu) = app.try_state::<TrayMenu>() else {
        return Ok(());
    };
    let (open, close) = if language == "en" {
        ("Open", "Close")
    } else {
        ("Открыть", "Закрыть")
    };
    menu.open
        .set_text(open)
        .and_then(|()| menu.close.set_text(close))
        .map_err(|error| error.to_string())
}
