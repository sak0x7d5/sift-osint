//! The alert when a scan ends and nobody is looking: a Windows notification,
//! and the taskbar button marked until the window is opened again.
//!
//! - Only when another program is in use. The window already shows the end to
//!   someone who is looking at it.
//! - It is decided here, not in the window: a minimised window draws no
//!   frames, so it learns that a scan ended only once it is opened again.
//! - It never names the username. Windows keeps notifications in a list, and
//!   shows them on the lock screen and while the screen is being shared.
//! - Off switch: Windows' own, Settings > System > Notifications > sift-osint.
//! - Clicking it opens the window on the Scan screen (`watch_alert`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use sift_scan::events::{Progress, RunOutcomeKind, ScanCounts};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, UserAttentionType};

/// What the alert says. Fixed words and numbers only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertText {
    pub title: &'static str,
    pub body: String,
}

/// How a scan ended, for the alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanEnd {
    pub outcome: RunOutcomeKind,
    /// Every site's answer, those kept from an earlier scan included.
    pub counts: ScanCounts,
    /// A run over some of a scan's sites ("Check these again"): the counts
    /// are about those sites alone.
    pub again: bool,
}

impl ScanEnd {
    pub fn new(outcome: RunOutcomeKind, progress: &Progress, again: bool) -> Self {
        Self {
            outcome,
            counts: progress.counts,
            again,
        }
    }
}

fn many(count: u64, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

/// Null for a scan that was stopped: whoever stopped it knows.
pub fn text(end: &ScanEnd) -> Option<AlertText> {
    let c = &end.counts;
    let silent = c.inconclusive + c.blocked + c.rejected;
    match end.outcome {
        RunOutcomeKind::Interrupted => None,
        RunOutcomeKind::Failed => Some(AlertText {
            title: "Scan failed",
            body: "Open sift-osint to see why.".to_owned(),
        }),
        RunOutcomeKind::Completed => {
            let mut body = if end.again {
                let checked = many(c.found + c.absent + silent, "site", "sites");
                format!("Checked {checked} again, {} found.", c.found)
            } else {
                // The engine's count has searches and archives in it, and a
                // few accounts twice, so it is pages that it counts.
                format!("{} found.", many(c.found, "page", "pages"))
            };
            if silent > 0 {
                body.push_str(&format!(
                    " {} gave no answer.",
                    many(silent, "site", "sites")
                ));
            }
            Some(AlertText {
                title: "Scan finished",
                body,
            })
        }
    }
}

/// Managed state: whether the window is in use, who to tell about a click,
/// and whether a notification is still there to be cleared.
#[derive(Default)]
pub struct Alerts {
    in_use: AtomicBool,
    watcher: Mutex<Option<Channel<()>>>,
    shown: AtomicBool,
}

impl Alerts {
    /// From the window's focus events. `WebviewWindow::is_focused` cannot be
    /// used: on Windows it is false while the page inside has the keyboard.
    pub fn set_in_use(&self, in_use: bool) {
        self.in_use.store(in_use, Ordering::SeqCst);
    }

    /// The latest registration wins (a reloaded window registers again).
    pub fn watch(&self, on_click: Channel<()>) {
        *self.watcher.lock().unwrap_or_else(PoisonError::into_inner) = Some(on_click);
    }

    fn clicked(&self) {
        if let Some(watcher) = self
            .watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = watcher.send(());
        }
    }
}

/// A scan has ended. Says so unless the window is in use. Best effort: a
/// notification that Windows refuses is no reason to fail anything.
pub fn scan_ended<R: Runtime>(app: &AppHandle<R>, end: &ScanEnd) {
    let alerts = app.state::<Alerts>();
    if alerts.in_use.load(Ordering::SeqCst) {
        return;
    }
    let Some(text) = text(end) else { return };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(UserAttentionType::Informational));
    }
    alerts.shown.store(true, Ordering::SeqCst);
    #[cfg(windows)]
    if let Err(error) = toast::show(app, &text) {
        eprintln!("sift-osint: Windows did not show the notification: {error}");
    }
    #[cfg(not(windows))]
    let _ = text;
}

/// Take the notification away: the window was opened, so it has said its
/// piece, or the app is closing, and a click could not open it any more.
pub fn clear<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<Alerts>().shown.swap(false, Ordering::SeqCst) {
        #[cfg(windows)]
        let _ = toast::clear(&app.config().identifier);
    }
}

/// The notification was clicked: the window comes to the front, and the page
/// goes to the Scan screen.
#[cfg_attr(not(windows), allow(dead_code))]
fn open_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    app.state::<Alerts>().clicked();
}

/// Windows' own notifications, straight from the `windows` crate Tauri is
/// built on: the notification plugin would add commands for the window.
#[cfg(windows)]
mod toast {
    use std::path::Path;

    use tauri::{AppHandle, Manager, Runtime};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::{HSTRING, IInspectable, Result, h};

    use super::AlertText;

    /// `icons/128x128.png`, which Windows can only read from a file.
    const ICON: &[u8] = include_bytes!("../icons/128x128.png");
    const ICON_FILE: &str = "notification-icon.png";

    /// Windows shows notifications only for a program it has been told
    /// about: a name and an icon under its id. The installer's Start menu
    /// shortcut would do, but a copy of the app that was never installed has
    /// none. Written each time, so a new name or icon is picked up.
    /// The uninstaller removes it (windows/hooks.nsh).
    pub(super) fn register(id: &str, icon: Option<&Path>) -> Result<()> {
        let key = windows_registry::CURRENT_USER.create(key_path(id))?;
        key.set_string("DisplayName", "sift-osint")?;
        if let Some(icon) = icon {
            key.set_string("IconUri", icon.to_string_lossy())?;
        }
        Ok(())
    }

    pub(super) fn key_path(id: &str) -> String {
        format!(r"Software\Classes\AppUserModelId\{id}")
    }

    /// The icon as a file in the app's own folder. None when it cannot be
    /// written: Windows then shows its plain one.
    fn icon_file<R: Runtime>(app: &AppHandle<R>) -> Option<std::path::PathBuf> {
        let folder = app.path().app_local_data_dir().ok()?;
        let path = folder.join(ICON_FILE);
        if std::fs::read(&path).is_ok_and(|bytes| bytes == ICON) {
            return Some(path);
        }
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::write(&path, ICON).ok()?;
        Some(path)
    }

    pub(super) fn build(text: &AlertText) -> Result<ToastNotification> {
        // Fixed words and numbers (`AlertText`): nothing to escape.
        let xml = XmlDocument::new()?;
        xml.LoadXml(&HSTRING::from(format!(
            "<toast><visual><binding template=\"ToastGeneric\">\
             <text>{}</text><text>{}</text></binding></visual></toast>",
            text.title, text.body
        )))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        // One at a time: the next scan's takes this one's place.
        toast.SetTag(h!("scan"))?;
        toast.SetExpiresOnReboot(true)?;
        Ok(toast)
    }

    pub(super) fn show<R: Runtime>(app: &AppHandle<R>, text: &AlertText) -> Result<()> {
        let id = &app.config().identifier;
        register(id, icon_file(app).as_deref())?;
        let toast = build(text)?;
        let opener = app.clone();
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
            move |_, _| {
                super::open_window(&opener);
                Ok(())
            },
        ))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?.Show(&toast)
    }

    pub(super) fn clear(id: &str) -> Result<()> {
        ToastNotificationManager::History()?.ClearWithId(&HSTRING::from(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(outcome: RunOutcomeKind, counts: ScanCounts, again: bool) -> ScanEnd {
        ScanEnd {
            outcome,
            counts,
            again,
        }
    }

    fn body(counts: ScanCounts, again: bool) -> String {
        let text = text(&end(RunOutcomeKind::Completed, counts, again)).expect("an alert");
        assert_eq!(text.title, "Scan finished");
        text.body
    }

    #[test]
    fn says_what_was_found_and_what_never_answered() {
        let counts = ScanCounts {
            found: 12,
            absent: 400,
            inconclusive: 5,
            blocked: 2,
            rejected: 1,
        };
        assert_eq!(
            body(counts, false),
            "12 pages found. 8 sites gave no answer."
        );
        let counts = ScanCounts {
            found: 1,
            absent: 9,
            blocked: 1,
            ..ScanCounts::default()
        };
        assert_eq!(body(counts, false), "1 page found. 1 site gave no answer.");
        assert_eq!(body(ScanCounts::default(), false), "0 pages found.");
    }

    #[test]
    fn a_second_look_counts_only_its_own_sites() {
        let counts = ScanCounts {
            found: 2,
            absent: 3,
            inconclusive: 3,
            ..ScanCounts::default()
        };
        assert_eq!(
            body(counts, true),
            "Checked 8 sites again, 2 found. 3 sites gave no answer."
        );
    }

    #[test]
    fn a_failed_scan_is_said_and_a_stopped_one_is_not() {
        let failed = text(&end(RunOutcomeKind::Failed, ScanCounts::default(), false));
        assert_eq!(failed.expect("an alert").title, "Scan failed");
        let stopped = end(RunOutcomeKind::Interrupted, ScanCounts::default(), false);
        assert_eq!(text(&stopped), None);
    }

    /// The real thing, short of the pop-up: Windows takes the registration
    /// and the notification, and lists it until it is cleared. Under its own
    /// id, so a developer's installed app is left alone.
    #[cfg(windows)]
    #[test]
    fn windows_takes_the_notification() {
        use windows::UI::Notifications::ToastNotificationManager;
        use windows::core::HSTRING;

        let id = "dev.sift-osint.desktop.test";
        toast::register(id, None).expect("registered");
        let text = AlertText {
            title: "Scan finished",
            body: "12 pages found.".to_owned(),
        };
        let toast = toast::build(&text).expect("built");
        toast.SetSuppressPopup(true).expect("quiet");
        let id_text = HSTRING::from(id);
        ToastNotificationManager::CreateToastNotifierWithId(&id_text)
            .expect("notifier")
            .Show(&toast)
            .expect("shown");
        let listed = || {
            ToastNotificationManager::History()
                .and_then(|history| history.GetHistoryWithId(&id_text))
                .and_then(|list| list.Size())
        };
        // Windows files it a moment later.
        let mut seen = listed();
        for _ in 0..50 {
            if matches!(seen, Ok(count) if count > 0) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            seen = listed();
        }
        let cleared = toast::clear(id);
        let removed = windows_registry::CURRENT_USER.remove_tree(toast::key_path(id));
        assert_eq!(seen.expect("history"), 1);
        cleared.expect("cleared");
        removed.expect("unregistered");
    }
}
