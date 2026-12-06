//! SleepyF's easter egg: while SleepyF is on, the app icon is the orbital
//! tucked into bed (icons/sleepy/icon.png, built by scripts/sleepy-icon.py).
//!
//! Only the running app's icon changes. On macOS that is the Dock tile, and
//! clearing it puts the bundle's own icon back; the bundle is never touched,
//! so quitting undoes it too. Windows and Linux show the window's icon in the
//! taskbar, so there it is set per window, by each window as it follows
//! SleepyF.

const SLEEPY_ICON: &[u8] = include_bytes!("../icons/sleepy/icon.png");

/// Shows the sleepy icon, or the usual one again.
#[tauri::command]
pub fn set_sleepy_icon(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    platform::set(&window, on)
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSData;

    pub fn set(window: &tauri::WebviewWindow, on: bool) -> Result<(), String> {
        window
            .run_on_main_thread(move || {
                // SAFETY: on the main thread. NSImage's initWithData: takes an
                // NSData and returns a retained image or nil; NSApplication's
                // applicationIconImage takes an image or nil, nil meaning the
                // bundle's icon.
                unsafe {
                    let ns_app: *mut AnyObject =
                        msg_send![class!(NSApplication), sharedApplication];
                    if on {
                        let data = NSData::with_bytes(super::SLEEPY_ICON);
                        let image: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
                        let image: Option<Retained<AnyObject>> =
                            msg_send![image, initWithData: &*data];
                        if let Some(image) = image {
                            let _: () = msg_send![ns_app, setApplicationIconImage: &*image];
                        }
                    } else {
                        let none: Option<&AnyObject> = None;
                        let _: () = msg_send![ns_app, setApplicationIconImage: none];
                    }
                }
            })
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use tauri::image::Image;
    use tauri::Manager;

    pub fn set(window: &tauri::WebviewWindow, on: bool) -> Result<(), String> {
        let icon = if on {
            let rgba =
                image::load_from_memory_with_format(super::SLEEPY_ICON, image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?
                    .into_rgba8();
            let (width, height) = rgba.dimensions();
            Image::new_owned(rgba.into_raw(), width, height)
        } else {
            match window.app_handle().default_window_icon() {
                Some(icon) => icon.clone().to_owned(),
                None => return Ok(()),
            }
        };
        window.set_icon(icon).map_err(|e| e.to_string())
    }
}
