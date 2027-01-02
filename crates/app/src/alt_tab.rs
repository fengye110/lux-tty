//! Sending Alt+Tab to VNC and embedded Remote Desktop panes, and the switch in their header.

use rune::{El, Tx};
use tty_core::{Host, HostId};
use tty_lang::t;
use tty_vnc::{Mods, keys};

use crate::actions::Action;
use crate::icons;
use crate::layout::PaneId;
use crate::look::Look;
use crate::state::{Pane, SaveOutcome, Window};
use crate::view::icon_toggle;

/// Whether two hosts are the same saved connection: the same saved entry, through the same route
/// to the same place. An unsaved host has id 0 and is never the same saved host.
pub fn same_saved_place(a: &Host, b: &Host) -> bool {
    a.id != HostId(0) && a.id == b.id && a.jump == b.jump && a.same_place(b)
}

/// Whether a pane is a live VNC or embedded Remote Desktop with a connection to send to.
fn is_connected_desktop(pane: &Pane) -> bool {
    pane.is_desktop()
        && pane.is_live()
        && (pane.desktop_link().is_some() || pane.remote_link().is_some())
}

/// Whether a press that was caught for a token may still act on the watched target now.
fn accepts(watched: Option<tty_capture::Watched>, caught: tty_capture::Caught) -> bool {
    let Some(watched) = watched else {
        return false;
    };
    match caught {
        tty_capture::Caught::AltTab { token, .. } => token == watched.token && watched.capture,
        tty_capture::Caught::Toggle { token } => token == watched.token,
    }
}

#[cfg(test)]
thread_local! {
    /// Runs after the host list is read and before a capture change is saved, to imitate another
    /// window writing the file in between.
    static AFTER_CAPTURE_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

fn after_capture_read() {
    #[cfg(test)]
    {
        let after = AFTER_CAPTURE_READ.with(|slot| slot.borrow_mut().take());
        if let Some(after) = after {
            after();
        }
    }
}

impl Window {
    /// Whether something over the panes keeps the hook from catching keys.
    fn capture_blocked(&self) -> bool {
        self.dialog.is_some()
            || !self.questions.is_empty()
            || self.palette.is_some()
            || self.menu.is_some()
            || self.carry.is_some()
            || self.themes.editor.is_some()
            || self.waiting.is_some()
    }

    /// The pane that has the keyboard, when it is a shown, live, connected VNC or embedded Remote
    /// Desktop.
    pub fn capture_pane(&self) -> Option<PaneId> {
        let id = self.typing?;
        if self.focused() != Some(id) || !self.is_shown(id) {
            return None;
        }
        let pane = self.panes.get(&id)?;
        is_connected_desktop(pane).then_some(id)
    }

    /// What the hook should watch now, if anything.
    pub fn capture_watch(&self) -> Option<tty_capture::Watched> {
        if !self.front || self.capture_blocked() {
            return None;
        }
        let id = self.capture_pane()?;
        let pane = self.panes.get(&id)?;
        let capture = pane.host().is_some_and(|host| host.capture_alt_tab);
        let token = tty_capture::Token([id.0, pane.start_count(), self.capture_epoch]);
        Some(tty_capture::Watched { token, capture })
    }

    /// The configured toggle hotkey, as the hook understands it.
    #[cfg_attr(not(all(windows, not(test))), allow(dead_code))]
    fn capture_hotkey(&self) -> Option<tty_capture::Hotkey> {
        crate::hotkeys::chord(
            &self.settings.hotkeys,
            Action::CaptureKeys,
            crate::keys::MAC,
        )
        .and_then(crate::hotkeys::capture)
    }

    /// Tells the hook what to watch. Called as the view is drawn and as focus and settings change,
    /// so the hook follows at once. If installing it fails or delivery stops, the user is told once.
    pub fn sync_capture(&self) {
        #[cfg(all(windows, not(test)))]
        {
            if let Some(problem) = tty_capture::sync(self.capture_watch(), self.capture_hotkey()) {
                let app = self.link.app.clone();
                app.update(move |s, _| {
                    s.say(match problem {
                        tty_capture::Problem::Install => t("Alt+Tab capture could not start"),
                        tty_capture::Problem::Delivery => t("Alt+Tab capture stopped"),
                    });
                });
            }
        }
    }

    /// Follows the window from front to back and back. A focus change gets a new token and syncs
    /// the hook directly, without waiting for the next frame.
    pub fn note_window_focus(&mut self, front: bool) {
        if self.front != front {
            self.front = front;
            self.capture_epoch = self.capture_epoch.wrapping_add(1);
        }
        self.sync_capture();
    }

    /// A press the hook caught. The target and the capture setting are checked again here, before
    /// anything is sent, so a queued old press can't go to a new desktop or after capture stopped.
    pub fn caught_key(&mut self, caught: tty_capture::Caught) {
        let watched = self.capture_watch();
        if !accepts(watched, caught) {
            return;
        }
        let Some(id) = self.typing else {
            return;
        };
        match caught {
            tty_capture::Caught::AltTab { backward, .. } => {
                self.send_alt_tab(id, backward);
            }
            tty_capture::Caught::Toggle { .. } => self.toggle_capture(id),
        }
    }

    /// Sends a whole Alt(+Shift)+Tab chord to the desktop in `id`.
    fn send_alt_tab(&self, id: PaneId, backward: bool) {
        let Some(pane) = self.panes.get(&id) else {
            return;
        };
        if let Some(link) = pane.desktop_link() {
            link.press(
                Mods {
                    alt: true,
                    shift: backward,
                    ..Mods::NONE
                },
                keys::TAB,
            );
        } else if let Some(link) = pane.remote_link() {
            link.tell(tty_rdp::Order::AltTab { backward });
        }
    }

    /// Toggles capture for the focused desktop, for the hotkey and its action.
    pub fn toggle_capture_focused(&mut self, _tx: &mut Tx) {
        if tty_capture::is_here()
            && self.front
            && !self.capture_blocked()
            && let Some(id) = self.capture_pane()
        {
            self.toggle_capture(id);
        } else {
            self.say(t("Only for remote desktops"));
        }
    }

    /// Toggles capture for `id` and says what Alt+Tab does now.
    pub fn toggle_capture(&mut self, id: PaneId) {
        if !self.panes.get(&id).is_some_and(is_connected_desktop) {
            return;
        }
        if let Some(on) = self.flip_capture(id) {
            self.say(match on {
                true => t("Alt+Tab now goes to the remote desktop"),
                false => t("Alt+Tab goes to local windows again"),
            });
        }
        self.sync_capture();
    }

    /// Flips the capture setting for the host of `id`. The saved host is read once and the new
    /// value is the opposite of the latest saved one. If another window writes the file before the
    /// save, the newer value is loaded and not overwritten; the local change is rolled back only
    /// when saving failed for another reason. Returns the new value when it took effect.
    pub fn flip_capture(&mut self, id: PaneId) -> Option<bool> {
        let host = self.panes.get(&id).and_then(Pane::host).cloned()?;
        self.look_at_hosts();
        after_capture_read();
        let saved = self
            .library
            .host(host.id)
            .cloned()
            .filter(|saved| same_saved_place(&host, saved));
        if let Some(mut saved) = saved {
            saved.capture_alt_tab = !saved.capture_alt_tab;
            let on = saved.capture_alt_tab;
            let before = self.library.clone();
            self.library.put(saved.clone());
            match self.save_library_outcome() {
                SaveOutcome::Ok => {
                    self.adopt_capture_settings();
                    Some(on)
                }
                // `look_at_hosts` has already loaded the value that won.
                SaveOutcome::Changed => None,
                SaveOutcome::Failed => {
                    if self.library.host(saved.id) == Some(&saved) {
                        self.library = before;
                    }
                    None
                }
            }
        } else {
            let host = self.panes.get_mut(&id)?.desktop_host()?;
            host.capture_alt_tab = !host.capture_alt_tab;
            Some(host.capture_alt_tab)
        }
    }

    /// Gives every active desktop pane the capture setting of its saved host, when it still leads
    /// to the same place by the same route. Other hosts and unsaved ones keep theirs.
    pub fn adopt_capture_settings(&mut self) {
        let library = &self.library;
        for pane in self.panes.values_mut() {
            let Some(host) = pane.desktop_host() else {
                continue;
            };
            if let Some(saved) = library
                .host(host.id)
                .filter(|saved| same_saved_place(host, saved))
            {
                host.capture_alt_tab = saved.capture_alt_tab;
            }
        }
    }
}

/// The switch in the header of a live VNC or embedded Remote Desktop pane, on Windows.
pub fn button(s: &Window, l: &'static Look, id: PaneId, pane: &Pane) -> Option<El> {
    if !tty_capture::is_here() || !is_connected_desktop(pane) {
        return None;
    }
    let on = pane.host().is_some_and(|host| host.capture_alt_tab);
    let label = match on {
        true => t("Alt+Tab goes to this desktop"),
        false => t("Send Alt+Tab to this desktop"),
    };
    let help = s.hint(label, Action::CaptureKeys);
    Some(
        icon_toggle(l, format!("capture-{}", id.0), &icons::CAPTURE, &help, on)
            .size(26.0, 26.0)
            .on_press(move |s: &mut Window, tx: &mut Tx| {
                s.focus_pane(id, tx);
                s.toggle_capture(id);
            }),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rune::{App, AppSpec};
    use tty_core::{Host, HostId, Library, NAME, Paths, Protocol};

    use super::*;
    use crate::layout::{Layout, PaneId};
    use crate::state::{Link, Run, Source};

    fn window(threads: &tokio::runtime::Runtime, dir: &Path) -> Window {
        let app = App::new(AppSpec::without_init(
            NAME,
            (800.0, 600.0),
            crate::view::view,
        ));
        let link = Link {
            app: app.handle(),
            runtime: threads.handle().clone(),
        };
        Window::new(link, Some(Paths::in_dir(dir)))
    }

    fn vnc(name: &str) -> Host {
        Host {
            name: name.into(),
            address: "desk.example".into(),
            protocol: Protocol::Vnc,
            ..Host::default()
        }
    }

    fn place(s: &mut Window, host: Host) -> PaneId {
        let id = s.add_pane(Source::Desktop(Box::new(host)));
        let pane = s.panes.get_mut(&id).unwrap();
        pane.run = Run::Live;
        pane.desktop = Some(Box::new(crate::desktop::Desktop::detached_for_test()));
        id
    }

    fn show(s: &mut Window, ids: &[PaneId]) {
        let tab = s.new_tab(Layout::grid(ids), ids[0]);
        s.tabs.push(tab);
        s.active = s.tabs.len() - 1;
        s.tabs[s.active].focus = ids[0];
        s.typing = Some(ids[0]);
    }

    #[test]
    fn the_watched_token_follows_the_pane_focus_and_overlays() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let host = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, host);
        show(&mut s, &[pane]);

        let watched = s.capture_watch().unwrap();
        assert_eq!(
            watched.token,
            tty_capture::Token([pane.0, s.panes[&pane].start_count(), s.capture_epoch])
        );
        assert!(!watched.capture);

        s.note_window_focus(false);
        assert!(s.capture_watch().is_none());
        s.note_window_focus(true);
        let after_focus = s.capture_watch().unwrap();
        assert_ne!(after_focus.token, watched.token);

        s.palette = Some(Default::default());
        assert!(s.capture_watch().is_none());
        s.palette = None;
        assert!(s.capture_watch().is_some());

        s.term_focus(pane, true);
        let after_term = s.capture_watch().unwrap();
        assert_ne!(after_term.token, after_focus.token);

        s.panes
            .get_mut(&pane)
            .unwrap()
            .desktop_host()
            .unwrap()
            .capture_alt_tab = true;
        assert!(s.capture_watch().unwrap().capture);

        s.panes.get_mut(&pane).unwrap().run = Run::Ended("done".into());
        assert!(s.capture_watch().is_none());
    }

    #[test]
    fn a_live_desktop_without_a_link_is_not_watched_or_toggled() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let host = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, host);
        assert!(is_connected_desktop(&s.panes[&pane]));
        s.panes.get_mut(&pane).unwrap().desktop = None;
        show(&mut s, &[pane]);

        assert!(!is_connected_desktop(&s.panes[&pane]));
        assert!(s.capture_pane().is_none());
        assert!(s.capture_watch().is_none());
        if tty_capture::is_here() {
            assert!(button(&s, s.look(), pane, &s.panes[&pane]).is_none());
        }
        s.toggle_capture_focused(&mut rune::Tx::default());
        s.toggle_capture(pane);
        assert!(!s.library.host(hid).unwrap().capture_alt_tab);
        assert!(!s.panes[&pane].host().unwrap().capture_alt_tab);
    }

    #[test]
    fn queued_events_are_checked_against_the_current_token_and_capture() {
        let old = tty_capture::Watched {
            token: tty_capture::Token([7, 1, 2]),
            capture: true,
        };
        assert!(accepts(
            Some(old),
            tty_capture::Caught::AltTab {
                token: old.token,
                backward: false,
            }
        ));
        assert!(!accepts(
            None,
            tty_capture::Caught::AltTab {
                token: old.token,
                backward: false,
            }
        ));
        assert!(!accepts(
            Some(tty_capture::Watched {
                capture: false,
                ..old
            }),
            tty_capture::Caught::AltTab {
                token: old.token,
                backward: false,
            }
        ));
        assert!(accepts(
            Some(tty_capture::Watched {
                capture: false,
                ..old
            }),
            tty_capture::Caught::Toggle { token: old.token }
        ));
        assert!(!accepts(
            Some(old),
            tty_capture::Caught::Toggle {
                token: tty_capture::Token([7, 1, 3])
            }
        ));

        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let host = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, host);
        show(&mut s, &[pane]);
        let watched = s.capture_watch().unwrap();
        let before = s.notice.clone();

        // An old token is dropped.
        s.caught_key(tty_capture::Caught::Toggle {
            token: tty_capture::Token([pane.0, 0, 999]),
        });
        assert!(!s.library.host(hid).unwrap().capture_alt_tab);
        assert_eq!(s.notice, before);

        // The current one toggles the shown desktop.
        s.caught_key(tty_capture::Caught::Toggle {
            token: watched.token,
        });
        assert!(s.library.host(hid).unwrap().capture_alt_tab);
        assert!(s.panes[&pane].host().unwrap().capture_alt_tab);
        assert!(s.notice.is_some());

        // After the focus changed, the event caught before is old too.
        s.term_focus(pane, true);
        s.caught_key(tty_capture::Caught::Toggle {
            token: watched.token,
        });
        assert!(s.library.host(hid).unwrap().capture_alt_tab);
    }

    #[test]
    fn saved_places_need_the_same_entry_route_and_place() {
        let base = Host {
            id: HostId(5),
            address: "desk.example".into(),
            protocol: Protocol::Vnc,
            jump: "gateway".into(),
            ..Host::default()
        };
        assert!(same_saved_place(&base, &base.clone()));
        let different = |change: fn(&mut Host)| {
            let mut host = base.clone();
            change(&mut host);
            !same_saved_place(&base, &host)
        };
        assert!(different(|h| h.id = HostId(0)));
        assert!(different(|h| h.id = HostId(6)));
        assert!(different(|h| h.jump = "other".into()));
        assert!(different(|h| h.user = "someone".into()));
        assert!(different(|h| h.port = 5901));
        assert!(different(|h| h.protocol = Protocol::Rdp));
        let unsaved = Host {
            id: HostId(0),
            ..base
        };
        assert!(!same_saved_place(&unsaved, &unsaved));
    }

    #[test]
    fn flipping_a_saved_host_reaches_its_panes_and_no_other() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let saved = s.library.host(hid).unwrap().clone();

        let first = place(&mut s, saved.clone());
        let second = place(&mut s, saved.clone());
        let other_route = place(
            &mut s,
            Host {
                jump: "gateway".into(),
                ..saved.clone()
            },
        );
        let unsaved = place(
            &mut s,
            Host {
                id: HostId(0),
                ..saved.clone()
            },
        );
        show(&mut s, &[first, second, other_route, unsaved]);

        assert_eq!(s.flip_capture(first), Some(true));
        assert!(s.library.host(hid).unwrap().capture_alt_tab);
        assert!(s.panes[&first].host().unwrap().capture_alt_tab);
        assert!(s.panes[&second].host().unwrap().capture_alt_tab);
        assert!(!s.panes[&other_route].host().unwrap().capture_alt_tab);
        assert!(!s.panes[&unsaved].host().unwrap().capture_alt_tab);
    }

    #[test]
    fn changing_the_host_list_reaches_active_panes() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let saved = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, saved);
        show(&mut s, &[pane]);
        assert!(!s.capture_watch().unwrap().capture);

        assert!(s.change_hosts(|library| {
            let mut host = library.host(hid).unwrap().clone();
            host.capture_alt_tab = true;
            library.put(host);
        }));
        assert!(s.library.host(hid).unwrap().capture_alt_tab);
        assert!(s.panes[&pane].host().unwrap().capture_alt_tab);
        assert!(s.capture_watch().unwrap().capture);
        let on_disk = tty_core::load::<Library>(&dir.path().join("hosts.toml")).unwrap();
        assert!(on_disk.host(hid).unwrap().capture_alt_tab);
    }

    #[test]
    fn undoing_a_host_list_change_restores_active_panes() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let saved = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, saved);
        show(&mut s, &[pane]);
        let before = s.capture_watch().unwrap();
        assert!(!before.capture);

        assert!(s.change_hosts(|library| {
            let mut host = library.host(hid).unwrap().clone();
            host.capture_alt_tab = true;
            library.put(host);
        }));
        assert!(s.capture_watch().unwrap().capture);

        s.undo_hosts();
        assert!(!s.library.host(hid).unwrap().capture_alt_tab);
        assert!(!s.panes[&pane].host().unwrap().capture_alt_tab);
        let after = s.capture_watch().unwrap();
        assert_eq!(after.token, before.token);
        assert!(!after.capture);
        let on_disk = tty_core::load::<Library>(&dir.path().join("hosts.toml")).unwrap();
        assert!(!on_disk.host(hid).unwrap().capture_alt_tab);
    }

    #[test]
    fn flipping_uses_the_latest_saved_value_from_another_window() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut first = window(&threads, dir.path());
        let hid = first.library.put(vnc("desk"));
        assert!(first.save_library());
        let saved = first.library.host(hid).unwrap().clone();
        let pane = place(&mut first, saved);
        show(&mut first, &[pane]);

        let mut second = window(&threads, dir.path());
        let mut changed = second.library.host(hid).unwrap().clone();
        changed.capture_alt_tab = true;
        second.library.put(changed);
        assert!(second.save_library());

        // The first window still has false on its pane, but the saved value is true now.
        assert_eq!(first.flip_capture(pane), Some(false));
        assert!(!first.library.host(hid).unwrap().capture_alt_tab);
        assert!(!first.panes[&pane].host().unwrap().capture_alt_tab);
        let on_disk = tty_core::load::<Library>(&dir.path().join("hosts.toml")).unwrap();
        assert!(!on_disk.host(hid).unwrap().capture_alt_tab);
    }

    #[test]
    fn a_save_conflict_keeps_the_other_windows_value() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.toml");
        let mut s = window(&threads, dir.path());
        let hid = s.library.put(vnc("desk"));
        assert!(s.save_library());
        let saved = s.library.host(hid).unwrap().clone();
        let pane = place(&mut s, saved);
        show(&mut s, &[pane]);

        let writer = path.clone();
        AFTER_CAPTURE_READ.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                let mut library = tty_core::load::<Library>(&writer).unwrap();
                let mut host = library.host(hid).unwrap().clone();
                host.name = "changed elsewhere".into();
                host.capture_alt_tab = true;
                library.put(host);
                tty_core::save(&writer, &library).unwrap();
            }));
        });

        // The flip would have saved its old copy with true; the other window also wrote true, with
        // another name. The reloaded value must reach the active pane too.
        assert_eq!(s.flip_capture(pane), None);
        let on_disk = tty_core::load::<Library>(&path).unwrap();
        assert_eq!(on_disk.host(hid).unwrap().name, "changed elsewhere");
        assert!(on_disk.host(hid).unwrap().capture_alt_tab);
        assert_eq!(s.library.host(hid).unwrap().name, "changed elsewhere");
        assert!(s.library.host(hid).unwrap().capture_alt_tab);
        assert!(s.panes[&pane].host().unwrap().capture_alt_tab);
        assert!(
            s.notice
                .as_deref()
                .is_some_and(|notice| { notice.contains("Host list changed in another window") })
        );
    }

    #[test]
    fn an_unsaved_host_flips_only_the_pane_in_front_of_it() {
        let threads = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut s = window(&threads, dir.path());
        let host = Host {
            id: HostId(0),
            ..vnc("loose")
        };
        let first = place(&mut s, host.clone());
        let second = place(&mut s, host);
        show(&mut s, &[first, second]);
        assert!(s.library.hosts().is_empty());

        assert_eq!(s.flip_capture(first), Some(true));
        assert!(s.panes[&first].host().unwrap().capture_alt_tab);
        assert!(!s.panes[&second].host().unwrap().capture_alt_tab);
        assert!(s.library.hosts().is_empty());
    }
}
