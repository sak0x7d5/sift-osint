//! What the desktop app's own title bar needs from Windows itself.
//!
//! - [`MaximizeButton`]: the Windows 11 layout menu. Windows opens it only
//!   where a window answers "this is the maximize button" (`HTMAXBUTTON`), and
//!   the page cannot answer: WebView2 covers the whole window with its own.
//!   So a child window that draws nothing sits over the page's button, gives
//!   that answer, and reports the pointer back for the page to draw.
//! - [`sync_window_menu`]: which entries of the window menu (right-click on
//!   the bar) apply. Windows sets them for its own title bar only.
//!
//! Everything here must be called on the thread that runs the window.
#![cfg(windows)]

use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, EnableMenuItem, GWLP_USERDATA, GetClientRect,
    GetSystemMenu, GetWindowLongPtrW, HTMAXBUTTON, IDC_ARROW, IsZoomed, LoadCursorW, MF_BYCOMMAND,
    MF_ENABLED, MF_GRAYED, RegisterClassExW, SC_MAXIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SM_CYFRAME,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WM_NCCREATE, WM_NCDESTROY,
    WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE,
    WM_NCMOUSEMOVE, WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS, WS_VISIBLE,
};

/// What the pointer is doing on the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// Not on it.
    Away,
    Over,
    Pressed,
    /// Let go after a press on it: maximize or restore the window.
    Clicked,
}

/// Where the page draws the button, in physical pixels. Measured from the
/// window's right edge, so it stays right while the window is resized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub right: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// The child window over the page's maximize button. It lives as long as the
/// window it was attached to.
#[derive(Debug, Clone, Copy)]
pub struct MaximizeButton {
    parent: isize,
    child: isize,
}

struct Tracking {
    report: Box<dyn Fn(Pointer)>,
    over: Cell<bool>,
    pressed: Cell<bool>,
}

impl MaximizeButton {
    /// `parent` is the window's HWND. `None` when Windows refuses (the page's
    /// own button then keeps working, without the layout menu).
    pub fn attach(parent: isize, report: impl Fn(Pointer) + 'static) -> Option<Self> {
        let class = class()?;
        let tracking = Rc::new(Tracking {
            report: Box::new(report),
            over: Cell::new(false),
            pressed: Cell::new(false),
        });
        // SAFETY: the class is registered. `tracking` outlives the call, and
        // `procedure` takes its own reference to it in WM_NCCREATE.
        let child = unsafe {
            CreateWindowExW(
                0,
                class as usize as *const u16,
                null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                parent as HWND,
                null_mut(),
                GetModuleHandleW(null()),
                Rc::as_ptr(&tracking).cast(),
            )
        };
        (!child.is_null()).then_some(Self {
            parent,
            child: child as isize,
        })
    }

    /// Put it over the page's button. Call again whenever the window's size
    /// changes.
    pub fn place(&self, place: Place) {
        let parent = self.parent as HWND;
        let mut client = RECT::default();
        // SAFETY: plain calls on a window handle; a stale one makes them fail.
        unsafe {
            if GetClientRect(parent, &mut client) == 0 {
                return;
            }
            // The top edge of a window that is not maximized resizes it.
            let edge = if IsZoomed(parent) != 0 {
                0
            } else {
                GetSystemMetricsForDpi(SM_CYFRAME, GetDpiForWindow(parent))
            };
            let top = place.top.max(edge);
            SetWindowPos(
                self.child as HWND,
                null_mut(),
                client.right - place.right - place.width,
                top,
                place.width,
                (place.top + place.height - top).max(0),
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
}

/// Grey out the entries of the window menu that do not apply right now.
pub fn sync_window_menu(window: isize) {
    let window = window as HWND;
    // SAFETY: plain calls on a window handle; a stale one makes them fail.
    unsafe {
        let menu = GetSystemMenu(window, 0);
        if menu.is_null() {
            return;
        }
        let maximized = IsZoomed(window) != 0;
        for (entry, applies) in [
            (SC_RESTORE, maximized),
            (SC_MAXIMIZE, !maximized),
            (SC_MOVE, !maximized),
            (SC_SIZE, !maximized),
        ] {
            let state = if applies { MF_ENABLED } else { MF_GRAYED };
            EnableMenuItem(menu, entry, MF_BYCOMMAND | state);
        }
    }
}

/// The window class, registered once.
fn class() -> Option<u16> {
    static CLASS: OnceLock<u16> = OnceLock::new();
    let atom = *CLASS.get_or_init(|| {
        let name: Vec<u16> = "SIFT_MAXIMIZE_BUTTON\0".encode_utf16().collect();
        // SAFETY: every pointer in the class is valid for the call, and
        // `procedure` lives as long as the program.
        unsafe {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            })
        }
    });
    (atom != 0).then_some(atom)
}

/// The child window's messages. No background brush and no painting: what is
/// under it shows.
unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `lparam` of WM_NCCREATE is a CREATESTRUCTW whose parameter is
    // the pointer `attach` passed. The reference taken there is given back in
    // WM_NCDESTROY, the last message; in between the pointer is valid, and
    // the clone keeps it so while `report` runs.
    let tracking = unsafe {
        if message == WM_NCCREATE {
            let created = (*(lparam as *const CREATESTRUCTW)).lpCreateParams as *const Tracking;
            Rc::increment_strong_count(created);
            SetWindowLongPtrW(window, GWLP_USERDATA, created as isize);
        }
        let stored = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Tracking;
        if stored.is_null() {
            return DefWindowProcW(window, message, wparam, lparam);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            drop(Rc::from_raw(stored));
            return DefWindowProcW(window, message, wparam, lparam);
        }
        Rc::increment_strong_count(stored);
        Rc::from_raw(stored)
    };
    match message {
        WM_NCHITTEST => return HTMAXBUTTON as LRESULT,
        WM_NCMOUSEMOVE => {
            if !tracking.over.replace(true) {
                let mut leave = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                // SAFETY: `leave` is valid for the call.
                unsafe { TrackMouseEvent(&mut leave) };
                (tracking.report)(Pointer::Over);
            }
        }
        WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
            tracking.over.set(false);
            tracking.pressed.set(false);
            (tracking.report)(Pointer::Away);
        }
        // Not passed on: Windows would draw its own button and wait there.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            tracking.pressed.set(true);
            (tracking.report)(Pointer::Pressed);
            return 0;
        }
        WM_NCLBUTTONUP => {
            if tracking.pressed.replace(false) {
                (tracking.report)(Pointer::Over);
                (tracking.report)(Pointer::Clicked);
            }
            return 0;
        }
        _ => {}
    }
    // SAFETY: the message as Windows sent it.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, GetMenuState, GetWindowRect, SW_MAXIMIZE, SW_SHOWNOACTIVATE, SendMessageW,
        ShowWindow, WS_MAXIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    const PLACE: Place = Place {
        right: 46,
        top: 0,
        width: 46,
        height: 37,
    };

    /// A real window without a Windows title bar, as the app's.
    fn window() -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a system class and no pointers that outlive the call.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MAXIMIZEBOX,
                50,
                50,
                900,
                600,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!window.is_null());
        // SAFETY: the window was just made.
        unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        window
    }

    fn send(button: &MaximizeButton, message: u32) -> LRESULT {
        // SAFETY: the child window is alive in every test that sends to it.
        unsafe { SendMessageW(button.child as HWND, message, HTMAXBUTTON as WPARAM, 0) }
    }

    /// Left, top, right, bottom of the button inside the window.
    fn bounds(window: HWND, button: &MaximizeButton) -> [i32; 4] {
        let mut rect = RECT::default();
        // SAFETY: both windows are alive; a RECT is two POINTs.
        unsafe {
            GetWindowRect(button.child as HWND, &mut rect);
            MapWindowPoints(null_mut(), window, (&raw mut rect).cast::<POINT>(), 2);
        }
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    #[test]
    fn windows_is_told_it_is_the_maximize_button_and_a_click_is_reported_once() {
        let window = window();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let button = MaximizeButton::attach(window as isize, move |pointer| {
            log.borrow_mut().push(pointer)
        })
        .expect("attached");
        button.place(PLACE);
        assert_eq!(send(&button, WM_NCHITTEST), HTMAXBUTTON as LRESULT);

        send(&button, WM_NCLBUTTONDOWN);
        send(&button, WM_NCLBUTTONUP);
        assert_eq!(
            seen.take(),
            [Pointer::Pressed, Pointer::Over, Pointer::Clicked]
        );
        // Let go here after a press elsewhere, or after leaving: no click.
        send(&button, WM_NCLBUTTONUP);
        assert_eq!(seen.take(), []);
        send(&button, WM_NCLBUTTONDOWN);
        send(&button, WM_NCMOUSELEAVE);
        send(&button, WM_NCLBUTTONUP);
        assert_eq!(seen.take(), [Pointer::Pressed, Pointer::Away]);

        // SAFETY: made by this test. Its child goes with it, and so does the
        // child's hold on the callback.
        unsafe { DestroyWindow(window) };
        assert_eq!(Rc::strong_count(&seen), 1);
    }

    #[test]
    fn it_covers_the_drawn_button_but_not_the_edge_that_resizes() {
        let window = window();
        let button = MaximizeButton::attach(window as isize, |_| {}).expect("attached");
        let right = |window| {
            let mut client = RECT::default();
            // SAFETY: the window is alive.
            unsafe { GetClientRect(window, &mut client) };
            client.right
        };

        button.place(PLACE);
        let [left, top, end, bottom] = bounds(window, &button);
        assert_eq!([left, end], [right(window) - 92, right(window) - 46]);
        assert!(top > 0, "the top edge is left free");
        assert_eq!(bottom, 37);

        // SAFETY: the window is alive.
        unsafe { ShowWindow(window, SW_MAXIMIZE) };
        button.place(PLACE);
        let [left, top, _, bottom] = bounds(window, &button);
        assert_eq!([left, top, bottom], [right(window) - 92, 0, 37]);
        // SAFETY: made by this test.
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn the_window_menu_offers_what_applies() {
        let window = window();
        let greyed = |entry| {
            sync_window_menu(window as isize);
            // SAFETY: the window is alive.
            unsafe { GetMenuState(GetSystemMenu(window, 0), entry, MF_BYCOMMAND) & MF_GRAYED != 0 }
        };
        assert!(greyed(SC_RESTORE));
        assert!(!greyed(SC_MAXIMIZE) && !greyed(SC_SIZE));
        // SAFETY: the window is alive.
        unsafe { ShowWindow(window, SW_MAXIMIZE) };
        assert!(!greyed(SC_RESTORE));
        assert!(greyed(SC_MAXIMIZE) && greyed(SC_MOVE));
        // SAFETY: made by this test.
        unsafe { DestroyWindow(window) };
    }
}
