//! The window's own title bar. The page draws it (TitleBar.svelte); this side
//! says what state the window is in and does what its three buttons ask.
//!
//! - Windows only. Elsewhere `run` gives the window its system title bar
//!   back, and the page then draws no buttons (`own_bar`).
//! - Moving the window needs no command: WebView2 does it wherever the page's
//!   CSS says `app-region: drag`.
//! - Close goes through `CloseRequested`, so a running scan still asks first.
//! - The Windows 11 layout menu needs a native window over the maximize
//!   button (the `sift-window` crate). That window takes the mouse there, so
//!   the pointer is reported to the page, which draws the button.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use sift_app::AppError;
use tauri::ipc::Channel;
use tauri::{Manager, Runtime, State, WebviewWindow, Window};

/// What the page draws the bar from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct WindowState {
    /// False where the system still draws a title bar.
    pub own_bar: bool,
    pub maximized: bool,
    pub focused: bool,
    pub maximize_button: Pointer,
}

/// The pointer on the maximize button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointer {
    #[default]
    Away,
    Over,
    Pressed,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowAction {
    Minimize,
    ToggleMaximize,
    Close,
}

/// Where the page draws the maximize button, in physical pixels; `right` is
/// its distance from the window's right edge.
#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct ButtonPlace {
    right: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// Managed state.
#[derive(Default)]
pub struct TitleBar {
    state: Mutex<WindowState>,
    watcher: Mutex<Option<Channel<WindowState>>>,
    #[cfg(windows)]
    button: Mutex<Option<(sift_window::MaximizeButton, sift_window::Place)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TitleBar {
    /// Change the state, and tell the page if that made a difference.
    fn change(&self, change: impl FnOnce(&mut WindowState)) {
        let now = {
            let mut state = lock(&self.state);
            let before = *state;
            change(&mut state);
            if *state == before {
                return;
            }
            *state
        };
        if let Some(watcher) = lock(&self.watcher).as_ref() {
            let _ = watcher.send(now);
        }
    }

    pub fn set_focused(&self, focused: bool) {
        self.change(|state| state.focused = focused);
    }
}

/// The window was resized, maximized or restored.
pub fn on_resized<R: Runtime>(window: &Window<R>) {
    let bar = window.state::<TitleBar>();
    let maximized = window.is_maximized().unwrap_or(false);
    bar.change(|state| state.maximized = maximized);
    #[cfg(windows)]
    {
        if let Ok(handle) = window.hwnd() {
            sift_window::sync_window_menu(handle.0 as isize);
        }
        let button = *lock(&bar.button);
        if let Some((button, place)) = button {
            button.place(place);
        }
    }
}

/// The page registers here once and gets the state now, then every change.
/// The latest registration wins (a reloaded window registers again).
#[tauri::command(rename_all = "snake_case")]
pub fn watch_window<R: Runtime>(
    window: WebviewWindow<R>,
    bar: State<'_, TitleBar>,
    on_event: Channel<WindowState>,
) -> Result<(), AppError> {
    let own_bar = !window.is_decorated().unwrap_or(true);
    let maximized = window.is_maximized().unwrap_or(false);
    let now = {
        let mut state = lock(&bar.state);
        state.own_bar = own_bar;
        state.maximized = maximized;
        *state
    };
    let _ = on_event.send(now);
    *lock(&bar.watcher) = Some(on_event);
    Ok(())
}

/// One of the bar's three buttons. Best effort: a window that will not
/// minimize is no error to show anyone.
#[tauri::command(rename_all = "snake_case")]
pub fn window_action<R: Runtime>(
    window: WebviewWindow<R>,
    action: WindowAction,
) -> Result<(), AppError> {
    let _ = match action {
        WindowAction::Minimize => window.minimize(),
        WindowAction::ToggleMaximize => toggle_maximize(&window),
        // Asks (`CloseRequested`); it does not destroy the window.
        WindowAction::Close => window.close(),
    };
    Ok(())
}

fn toggle_maximize<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    if window.is_maximized()? {
        window.unmaximize()
    } else {
        window.maximize()
    }
}

/// The page says where it draws the maximize button: on start, and when the
/// scale of the screen changes.
#[tauri::command(rename_all = "snake_case")]
pub fn place_maximize_button<R: Runtime>(
    window: WebviewWindow<R>,
    place: ButtonPlace,
) -> Result<(), AppError> {
    #[cfg(windows)]
    {
        let place = sift_window::Place {
            right: place.right.round() as i32,
            top: place.top.round() as i32,
            width: place.width.round() as i32,
            height: place.height.round() as i32,
        };
        let on_main = window.clone();
        // A window belongs to the thread that made it, and this one must
        // belong to the app window's.
        let _ = window.run_on_main_thread(move || cover(&on_main, place));
    }
    #[cfg(not(windows))]
    let _ = (window, place);
    Ok(())
}

#[cfg(windows)]
fn cover<R: Runtime>(window: &WebviewWindow<R>, place: sift_window::Place) {
    // The mock runtime of the tests has no native window.
    let Ok(handle) = window.hwnd() else { return };
    let bar = window.state::<TitleBar>();
    let known = lock(&bar.button).map(|(button, _)| button);
    let Some(button) = known.or_else(|| {
        let window = window.clone();
        sift_window::MaximizeButton::attach(handle.0 as isize, move |pointer| {
            report(&window, pointer);
        })
    }) else {
        return;
    };
    *lock(&bar.button) = Some((button, place));
    button.place(place);
    sift_window::sync_window_menu(handle.0 as isize);
}

#[cfg(windows)]
fn report<R: Runtime>(window: &WebviewWindow<R>, pointer: sift_window::Pointer) {
    let pointer = match pointer {
        sift_window::Pointer::Away => Pointer::Away,
        sift_window::Pointer::Over => Pointer::Over,
        sift_window::Pointer::Pressed => Pointer::Pressed,
        sift_window::Pointer::Clicked => {
            let _ = toggle_maximize(window);
            return;
        }
    };
    window
        .state::<TitleBar>()
        .change(|state| state.maximize_button = pointer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tauri::ipc::InvokeResponseBody;

    #[test]
    fn the_page_hears_of_changes_only() {
        let bar = TitleBar::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let log = heard.clone();
        *lock(&bar.watcher) = Some(Channel::new(move |body| {
            if let InvokeResponseBody::Json(json) = body {
                lock(&log).push(json);
            }
            Ok(())
        }));
        bar.set_focused(true);
        bar.set_focused(true);
        bar.change(|state| state.maximize_button = Pointer::Over);
        assert_eq!(
            *lock(&heard),
            [
                r#"{"own_bar":false,"maximized":false,"focused":true,"maximize_button":"away"}"#,
                r#"{"own_bar":false,"maximized":false,"focused":true,"maximize_button":"over"}"#,
            ]
        );
    }
}
