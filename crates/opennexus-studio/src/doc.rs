//! The document being edited. The TOML files stay the source of truth: [`crate::saved`] writes
//! them shortly after each edit and the daemon hot-reloads them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use opennexus_core::{
    AppConfig, Connection, ConnectionSettings, Element, Library, Placement, Profile, Reference, Retarget,
    Screen, Uses, uses,
};

use crate::images::ImagesIn;
use crate::saved::SavedLibrary;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    None,
    Element(usize),
    Empty(u8),
}

const UNDO_LIMIT: usize = 100;

#[derive(Debug)]
pub struct Doc {
    pub root: PathBuf,
    pub lib: Library,
    pub profile: usize,
    pub screen: usize,
    pub selected: Selection,
    /// Bumped when a profile or what is shown changes, not for app settings; previews cache on it.
    pub version: u64,
    pub saved_buttons: Vec<Element>,
    pub last_error: Option<String>,
    /// The part of `last_error` that a save that works clears.
    save_error: Option<String>,
    pub notice: Option<(String, Instant, NoticeLink)>,
    /// (profile, screen shown at the edit, profile before it).
    undo: Vec<(usize, usize, Profile)>,
    redo: Vec<(usize, usize, Profile)>,
    saved: SavedLibrary,
    /// Edits made during one gesture (a focused text field, a held slider) share one undo step.
    gesture: Option<u64>,
    gesture_recorded: bool,
}

impl Doc {
    pub fn load(root: &Path) -> Result<Self, String> {
        let (mut saved, lib, mut saved_buttons) = SavedLibrary::load(root)?;
        let profile = lib
            .app
            .active_profile
            .as_deref()
            .and_then(|n| lib.profiles.iter().position(|p| p.name.eq_ignore_ascii_case(n)))
            .unwrap_or(0);
        let others = lib.profiles.iter().enumerate().filter(|(i, _)| *i != profile);
        let profiles: Vec<&Path> = std::iter::once(&lib.profiles[profile])
            .chain(others.map(|(_, p)| p))
            .map(|p| p.dir.as_path())
            .collect();
        let library = crate::images::library_dir(root);
        let (changed, filled) = crate::images::fill_library(&mut saved_buttons, &library, &profiles);
        if changed {
            saved.buttons_changed();
        }
        let mut doc = Self {
            root: root.into(),
            lib,
            profile,
            screen: 0,
            selected: Selection::None,
            version: 1,
            saved_buttons,
            last_error: None,
            save_error: None,
            notice: None,
            undo: Vec::new(),
            redo: Vec::new(),
            saved,
            gesture: None,
            gesture_recorded: false,
        };
        doc.flush();
        if let Err(e) = filled {
            doc.last_error = Some(format!("could not copy the image: {e}"));
        }
        Ok(doc)
    }

    pub fn profile(&self) -> &Profile {
        &self.lib.profiles[self.profile]
    }
    pub fn screen(&self) -> &Screen {
        &self.profile().screens[self.screen.min(self.profile().screens.len() - 1)]
    }
    pub fn placements(&self) -> Vec<Placement> {
        self.screen().placements()
    }
    pub fn app(&self) -> &AppConfig {
        &self.lib.app
    }

    pub fn select_profile(&mut self, i: usize) {
        self.flush();
        self.profile = i.min(self.lib.profiles.len() - 1);
        self.screen = 0;
        self.selected = Selection::None;
        self.version += 1;
    }
    pub fn select_screen(&mut self, i: usize) {
        self.screen = i.min(self.profile().screens.len() - 1);
        self.selected = Selection::None;
        self.version += 1;
    }

    pub fn edit(&mut self, f: impl FnOnce(&mut Profile)) {
        let before = self.profile().clone();
        f(&mut self.lib.profiles[self.profile]);
        if self.lib.profiles[self.profile] == before {
            return;
        }
        if !(self.gesture.is_some() && self.gesture_recorded) {
            self.undo.push((self.profile, self.screen, before));
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.gesture_recorded = self.gesture.is_some();
        self.redo.clear();
        // An edit that has its own note sets it after this returns.
        self.notice = None;
        self.touched();
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now(), NoticeLink::Undo));
    }

    /// A note without an Undo link: nothing changed, or it isn't an undo step.
    pub fn tell(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now(), NoticeLink::None));
    }

    pub fn edit_screen(&mut self, f: impl FnOnce(&mut Screen)) {
        let s = self.screen;
        self.edit(|p| f(&mut p.screens[s]));
    }

    /// So later edits (resizing, inserting into a gap) never shift the other elements.
    pub fn pin_slots(screen: &mut Screen) {
        let placed = screen.placements();
        for p in placed {
            screen.elements[p.index].slot = Some(p.slot);
        }
        // `placements` leaves out elements that don't fit; those keep the slot they had, if any.
        screen.elements.sort_by_key(|e| e.slot.unwrap_or(u8::MAX));
    }

    pub fn set_gesture(&mut self, gesture: Option<u64>) {
        if gesture != self.gesture {
            self.gesture = gesture;
            self.gesture_recorded = false;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) {
        // Edits after this start a new step, even within the same gesture.
        self.gesture_recorded = false;
        if let Some((i, screen, p)) = self.undo.pop() {
            let before = self.selected_place();
            let cur = std::mem::replace(&mut self.lib.profiles[i], p);
            let (what, changed) = describe_change(&cur, &self.lib.profiles[i], screen);
            self.redo.push((i, self.screen, cur));
            self.profile = i;
            self.screen = screen;
            self.after_history(before);
            self.show_history_step(format!("Undid: {what}"), changed, NoticeLink::Redo);
        }
    }
    pub fn redo(&mut self) {
        self.gesture_recorded = false;
        if let Some((i, screen, p)) = self.redo.pop() {
            let before = self.selected_place();
            let cur = std::mem::replace(&mut self.lib.profiles[i], p);
            let (what, changed) = describe_change(&cur, &self.lib.profiles[i], screen);
            self.undo.push((i, self.screen, cur));
            self.profile = i;
            self.screen = screen;
            self.after_history(before);
            self.show_history_step(format!("Redid: {what}"), changed, NoticeLink::Undo);
        }
    }

    /// Selects the changed element, so the step is visible even off to one side of the strip.
    fn show_history_step(&mut self, msg: String, changed: Option<usize>, link: NoticeLink) {
        if let Some(i) = changed.filter(|&i| i < self.screen().elements.len()) {
            self.selected = Selection::Element(i);
        }
        self.notice = Some((msg, Instant::now(), link));
    }

    /// (profile, screen, first slot).
    fn selected_place(&self) -> Option<(usize, usize, u8)> {
        let slot = match self.selected {
            Selection::Element(i) => self.placements().into_iter().find(|p| p.index == i)?.slot,
            Selection::Empty(s) => s,
            Selection::None => return None,
        };
        Some((self.profile, self.screen, slot))
    }

    /// Keeps the slot selected, not the list index, so the inspector shows what is there now.
    /// On another screen nothing is selected.
    fn after_history(&mut self, before: Option<(usize, usize, u8)>) {
        self.screen = self.screen.min(self.profile().screens.len() - 1);
        self.selected = match before {
            Some((p, s, slot)) if p == self.profile && s == self.screen => self
                .placements()
                .into_iter()
                .find(|pl| (pl.slot..pl.slot + pl.slots).contains(&slot))
                .map_or(Selection::Empty(slot), |pl| Selection::Element(pl.index)),
            _ => Selection::None,
        };
        self.touched();
    }

    fn touched(&mut self) {
        self.drop_old_error();
        self.version += 1;
        self.saved.profile_changed(&self.lib.profiles[self.profile]);
    }

    pub fn edit_app(&mut self, f: impl FnOnce(&mut AppConfig)) {
        let before = self.lib.app.clone();
        f(&mut self.lib.app);
        if self.lib.app != before {
            self.drop_old_error();
            self.saved.app_changed();
        }
    }

    pub fn has_unsaved(&self) -> bool {
        self.saved.has_unsaved()
    }

    pub fn autosave(&mut self) -> bool {
        self.saved.due() && self.flush()
    }

    /// False if something couldn't be written: it stays unsaved and `last_error` says why.
    pub fn flush(&mut self) -> bool {
        if !self.saved.has_unsaved() {
            return true;
        }
        match self.saved.save(&self.lib, &self.saved_buttons) {
            Ok(()) => {
                if self.last_error == self.save_error.take() {
                    self.last_error = None;
                }
                true
            }
            Err(e) => {
                self.save_error = Some(e.clone());
                self.last_error = Some(e);
                false
            }
        }
    }

    /// Something else worked since: only a save that failed still matters.
    fn drop_old_error(&mut self) {
        self.last_error.clone_from(&self.save_error);
    }

    /// Picks up outside edits so the next save doesn't write over them. Unsaved edits of the
    /// studio's own win.
    pub fn reload_if_changed(&mut self) -> bool {
        if self.has_unsaved() || self.gesture.is_some() {
            return false;
        }
        let lib = match self.saved.changed_outside() {
            None => return false,
            Some(Ok(l)) => l,
            Some(Err(e)) => {
                self.last_error = Some(format!("not reloaded: {e}"));
                return false;
            }
        };
        if lib.app == self.lib.app && lib.profiles == self.lib.profiles {
            return false;
        }
        let names = |l: &Library| l.profiles.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        if names(&lib) != names(&self.lib) {
            // Undo steps point at profiles by position.
            self.undo.clear();
            self.redo.clear();
        }
        let current = self.profile().name.clone();
        self.lib = lib;
        self.profile = self
            .lib
            .profiles
            .iter()
            .position(|p| p.name == current)
            .unwrap_or(0);
        self.screen = self.screen.min(self.profile().screens.len() - 1);
        if let Selection::Element(i) = self.selected
            && i >= self.screen().elements.len()
        {
            self.selected = Selection::None;
        }
        self.last_error = None;
        self.version += 1;
        self.tell("Reloaded: the config changed outside the studio");
        true
    }

    /// One undo step, buttons included. An empty or taken name changes nothing.
    pub fn rename_screen(&mut self, i: usize, name: &str) {
        let name = name.trim();
        let screens = &self.profile().screens;
        if name.is_empty() || screens.iter().enumerate().any(|(j, s)| j != i && s.name == name) {
            return;
        }
        let old = screens[i].name.clone();
        // Of two screens with one name (a hand-edited file), buttons go to the first.
        let targeted = screens.iter().position(|s| s.name == old) == Some(i);
        self.edit(|p| {
            p.screens[i].name = name.to_string();
            if targeted {
                let map = BTreeMap::from([(old, name.to_string())]);
                Retarget::Screens(&map).screens(&mut p.screens);
            }
        });
    }

    pub fn delete_screen(&mut self, i: usize) {
        let name = self.profile().screens[i].name.clone();
        self.edit(|p| {
            p.screens.remove(i);
        });
        self.select_screen(i.saturating_sub(1));
        let screens = &self.profile().screens;
        // Another screen of that name still answers to it.
        let left = if screens.iter().any(|s| s.name == name) {
            Uses::default()
        } else {
            uses(Reference::Screen(&name), screens, &[], self.app())
        };
        let note = with_uses(format!("Deleted screen {name}"), left, "go to it", "goes to it");
        self.notify(note);
    }

    /// Uses from outside profile `i`: its own buttons go with it.
    pub fn profile_uses(&self, i: usize) -> Uses {
        let others = self
            .lib
            .profiles
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i)
            .flat_map(|(_, p)| &p.screens);
        let name = Reference::Profile(&self.lib.profiles[i].name);
        uses(name, others, &self.saved_buttons, self.app())
    }

    /// Leaves out its foreground-app rules, which are removed with the profile.
    pub fn profile_still_used(&self, i: usize) -> Option<String> {
        let left = Uses {
            rules: 0,
            ..self.profile_uses(i)
        };
        still(left, "go to it", "goes to it")
    }

    /// Buttons, live states and widgets follow a new name. Not an undo step.
    pub fn save_connection(
        &mut self,
        original: Option<&str>,
        name: &str,
        conn: Connection,
        settings: &ConnectionSettings,
    ) {
        self.edit_app(|a| {
            if let Some(o) = original {
                a.connections.remove(o);
            }
            a.connections.insert(name.to_string(), conn);
        });
        if let Some(from) = original.filter(|o| *o != name) {
            self.retarget_everywhere(Retarget::Connection {
                from,
                to: name,
                settings,
            });
            self.flush();
            self.version += 1;
        }
    }

    pub fn remove_connection(&mut self, name: &str, settings: &ConnectionSettings) {
        self.edit_app(|a| {
            a.connections.remove(name);
        });
        let left = uses(
            Reference::Connection(name, settings),
            self.lib.profiles.iter().flat_map(|p| &p.screens),
            &self.saved_buttons,
            self.app(),
        );
        let note = with_uses(format!("Removed {name}"), left, "use it", "uses it");
        self.tell(note);
    }

    /// Includes the undo and redo snapshots, so undoing an earlier edit doesn't bring the old
    /// name back.
    fn retarget_everywhere(&mut self, r: Retarget) {
        for p in &mut self.lib.profiles {
            if r.screens(&mut p.screens) {
                self.saved.profile_changed(p);
            }
        }
        if r.buttons(&mut self.saved_buttons) {
            self.saved.buttons_changed();
        }
        for (_, _, p) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            r.screens(&mut p.screens);
        }
        self.edit_app(|a| {
            r.app(a);
        });
    }

    pub fn save_button(&mut self, mut e: Element) {
        e.slot = None;
        let copied = crate::images::save_element(&mut e, &self.profile().dir, &self.library_dir());
        if self.image_copied(copied).is_none() {
            return;
        }
        self.saved_buttons.push(e);
        self.saved.buttons_changed();
        self.flush();
    }

    pub fn library_dir(&self) -> PathBuf {
        crate::images::library_dir(&self.root)
    }

    /// None if it couldn't be copied; `last_error` says why.
    pub fn add_image(&mut self, src: &Path) -> Option<PathBuf> {
        let added = crate::images::add(src, &self.profile().dir);
        self.image_copied(added)
    }

    /// False if the images couldn't be copied; `last_error` says why.
    pub fn bring_images(&mut self, e: &mut Element, images: ImagesIn) -> bool {
        match images {
            ImagesIn::Profile => true,
            ImagesIn::Library => {
                let copied = crate::images::copy_element(e, &self.library_dir(), &self.profile().dir);
                self.image_copied(copied).is_some()
            }
        }
    }

    fn image_copied<T>(&mut self, copied: Result<T, String>) -> Option<T> {
        match copied {
            Ok(v) => {
                self.drop_old_error();
                Some(v)
            }
            Err(e) => {
                self.last_error = Some(format!("could not copy the image: {e}"));
                None
            }
        }
    }

    pub fn apply_drop(&mut self, drop: crate::placement::Drop) {
        use crate::placement::Drop;
        let (from, to) = match drop {
            Drop::Move { from, to, .. } => (from, to),
            Drop::Swap { a, b, .. } => (a, b),
            Drop::Place { .. } | Drop::Replace { .. } => return,
        };
        self.edit_screen(|s| {
            Self::pin_slots(s);
            let at = |s: &Screen, slot: u8| s.elements.iter().position(|e| e.slot == Some(slot));
            let (Some(a), other) = (at(s, from), at(s, to)) else {
                return;
            };
            if let (Drop::Swap { .. }, Some(b)) = (drop, other) {
                s.elements[b].slot = Some(from);
            }
            s.elements[a].slot = Some(to);
            s.elements.sort_by_key(|e| e.slot.unwrap_or(u8::MAX));
        });
        let idx = self.screen().elements.iter().position(|e| e.slot == Some(to));
        self.selected = idx.map_or(Selection::None, Selection::Element);
    }

    pub fn import_screens(&mut self, screens: Vec<Screen>, clash: crate::bundle::Clash) {
        let mut first = None;
        self.edit(|p| first = crate::bundle::merge_screens(&mut p.screens, screens, clash));
        if let Some(i) = first {
            self.select_screen(i);
        }
    }

    /// Skips buttons already saved, and adds none if an image can't be copied. Returns how many
    /// were added.
    pub fn import_buttons(&mut self, mut buttons: Vec<Element>, from: &Path) -> Result<usize, String> {
        let library = self.library_dir();
        // Copy first: the library's paths are what "already there" compares.
        for b in &mut buttons {
            crate::images::copy_element(b, from, &library)?;
        }
        let new: Vec<Element> = buttons
            .into_iter()
            .filter(|b| !self.saved_buttons.contains(b))
            .collect();
        let n = new.len();
        if n > 0 {
            self.saved_buttons.extend(new);
            self.saved.buttons_changed();
            self.flush();
        }
        Ok(n)
    }

    /// Not an undo step: undoing back to `new_profile`'s placeholder screen would be no use.
    pub fn fill_new_profile(&mut self, screens: Vec<Screen>) {
        if screens.is_empty() {
            return;
        }
        self.lib.profiles[self.profile].screens = screens;
        self.screen = 0;
        self.selected = Selection::None;
        self.touched();
    }

    pub fn remove_button(&mut self, k: usize) {
        if k < self.saved_buttons.len() {
            self.saved_buttons.remove(k);
            self.saved.buttons_changed();
            self.flush();
        }
    }

    pub fn new_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty()
            || self
                .lib
                .profiles
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(name))
        {
            return Err("name is empty or already used".into());
        }
        let profile = self.saved.create_profile(name)?;
        self.lib.profiles.push(profile);
        let i = self.lib.profiles.len() - 1;
        self.select_profile(i);
        Ok(())
    }
}

impl Doc {
    fn name_taken(&self, name: &str, except: Option<usize>) -> bool {
        self.lib
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| Some(i) != except && p.name.eq_ignore_ascii_case(name))
    }

    /// The folder keeps its name; rules and buttons follow. Not an undo step: earlier steps keep
    /// the new name.
    pub fn rename_profile(&mut self, i: usize, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the profile a name.".into());
        }
        if self.name_taken(name, Some(i)) {
            return Err(format!("A profile called {name} already exists."));
        }
        let old = std::mem::replace(&mut self.lib.profiles[i].name, name.to_string());
        for (k, _, p) in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if *k == i {
                p.name = name.to_string();
            }
        }
        self.saved.profile_changed(&self.lib.profiles[i]);
        self.retarget_everywhere(Retarget::Profile { from: &old, to: name });
        self.flush();
        self.version += 1;
        Ok(())
    }

    pub fn duplicate_profile(&mut self, i: usize) -> Result<(), String> {
        self.flush();
        let src = self.lib.profiles[i].clone();
        let mut name = format!("{} copy", src.name);
        let mut n = 2;
        while self.name_taken(&name, None) {
            name = format!("{} copy {n}", src.name);
            n += 1;
        }
        self.new_profile(&name)?;
        let k = self.profile;
        let dir = self.lib.profiles[k].dir.clone();
        opennexus_pack::copy_dir(&src.dir, &dir)?;
        self.lib.profiles[k].screens = src.screens;
        self.saved.profile_changed(&self.lib.profiles[k]);
        self.flush();
        self.version += 1;
        Ok(())
    }

    /// Moves the folder to `<config>/trash/`, to be restored by hand. Refuses the last profile.
    pub fn delete_profile(&mut self, i: usize) -> Result<(), String> {
        if self.lib.profiles.len() <= 1 {
            return Err("The last profile can't be deleted.".into());
        }
        self.flush();
        let p = self.lib.profiles[i].clone();
        self.saved.trash_profile(&p)?;
        self.lib.profiles.remove(i);
        let fix = |v: &mut Vec<(usize, usize, Profile)>| {
            v.retain(|(k, _, _)| *k != i);
            for (k, _, _) in v.iter_mut() {
                if *k > i {
                    *k -= 1;
                }
            }
        };
        fix(&mut self.undo);
        fix(&mut self.redo);
        self.edit_app(|a| {
            a.auto_switch.retain(|r| !r.profile.eq_ignore_ascii_case(&p.name));
            if a.active_profile
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(&p.name))
            {
                a.active_profile = None;
            }
        });
        let next = if self.profile > i {
            self.profile - 1
        } else {
            self.profile.min(self.lib.profiles.len() - 1)
        };
        self.select_profile(next);
        self.version += 1;
        Ok(())
    }
}

/// "2 buttons and 1 widget still go to it"; None when nothing does.
fn still(uses: Uses, many: &str, one: &str) -> Option<String> {
    let parts: Vec<String> = [
        (uses.buttons, "button"),
        (uses.widgets, "widget"),
        (uses.backgrounds, "screen background"),
        (uses.rules, "foreground-app rule"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| crate::ui::plural(n, what))
    .collect();
    let (last, rest) = parts.split_last()?;
    let list = if rest.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    let total = uses.buttons + uses.widgets + uses.backgrounds + uses.rules;
    Some(format!("{list} still {}", if total == 1 { one } else { many }))
}

fn with_uses(note: String, uses: Uses, many: &str, one: &str) -> String {
    match still(uses, many, one) {
        Some(s) => format!("{note} · {s}"),
        None => note,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLink {
    None,
    Undo,
    Redo,
}

/// A phrase for an "Undid: …" notice, and the index in `after` of the element it concerns.
fn describe_change(before: &Profile, after: &Profile, screen: usize) -> (String, Option<usize>) {
    let (Some(b), Some(a)) = (before.screens.get(screen), after.screens.get(screen)) else {
        return ("screens".into(), None);
    };
    if before.screens.len() != after.screens.len() {
        return ("screens".into(), None);
    }
    if before
        .screens
        .iter()
        .zip(&after.screens)
        .any(|(x, y)| x.name != y.name)
    {
        return ("screen name".into(), None);
    }
    let title = crate::model::element_title;
    // Without the slot: an edit pins every element's (`pin_slots`), which isn't the person's change.
    let same = |x: &Element, y: &Element| {
        x.kind == y.kind && x.size == y.size && x.on_tap == y.on_tap && x.on_hold == y.on_hold
    };
    if a.elements.len() != b.elements.len() {
        return if a.elements.len() > b.elements.len() {
            let k = (0..a.elements.len())
                .find(|&k| !b.elements.iter().any(|y| same(&a.elements[k], y)))
                .unwrap_or(0);
            (title(&a.elements[k]), Some(k))
        } else {
            let k = (0..b.elements.len())
                .find(|&k| !a.elements.iter().any(|y| same(&b.elements[k], y)))
                .unwrap_or(0);
            (title(&b.elements[k]), None)
        };
    }
    // Content before moves; a slot that was None was only pinned.
    let order = b
        .elements
        .iter()
        .zip(&a.elements)
        .enumerate()
        .filter(|(_, (x, y))| !same(x, y))
        .chain(
            b.elements
                .iter()
                .zip(&a.elements)
                .enumerate()
                .filter(|(_, (x, y))| same(x, y) && x.slot != y.slot && x.slot.is_some()),
        );
    if let Some((k, (x, y))) = order.into_iter().next() {
        let name = title(y);
        let aspect = if x.on_tap != y.on_tap {
            "tap action"
        } else if x.on_hold != y.on_hold {
            "hold action"
        } else if x.size != y.size {
            "size"
        } else if x.slot != y.slot {
            "place"
        } else {
            "look"
        };
        return (format!("{name}'s {aspect}"), Some(k));
    }
    ("the last change".into(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_config() -> (opennexus_pack::TempDir, PathBuf) {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "doc-test").unwrap();
        let p = t.0.join("profiles/Default");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(
            p.join("profile.toml"),
            "name = \"Default\"\n[[screen]]\nname = \"Home\"\n[[screen.element]]\nkind = \"button\"\nlabel = { text = \"A\" }\n",
        )
        .unwrap();
        let root = t.0.clone();
        (t, root)
    }

    #[test]
    fn config_changed_on_disk_is_reloaded() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        let app = root.join("opennexus.toml");
        let wait = |d: &mut Doc| d.saved.check_now();
        std::fs::write(
            &app,
            "[connections.ha]\nkind = \"home-assistant\"\nurl = \"http://h:8123\"\n",
        )
        .unwrap();
        assert!(!d.reload_if_changed(), "checks at most once a second");
        wait(&mut d);
        assert!(d.reload_if_changed());
        assert!(d.app().connections.contains_key("ha"));
        wait(&mut d);
        assert!(!d.reload_if_changed(), "nothing new");

        d.edit_screen(|s| s.elements[0].size = 2);
        std::thread::sleep(Duration::from_millis(20));
        let profile = root.join("profiles/Default/profile.toml");
        let by_hand = std::fs::read_to_string(&profile)
            .unwrap()
            .replace("\"A\"", "\"B\"");
        std::fs::write(&profile, by_hand).unwrap();
        wait(&mut d);
        assert!(!d.reload_if_changed());
        d.flush();
        assert!(Library::load(&root).unwrap().app.connections.contains_key("ha"));
        assert_eq!(d.screen().elements[0].size, 2);
    }

    #[test]
    fn selection_follows_the_slot_through_undo_and_redo() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| {
            Doc::pin_slots(s);
            s.elements[0].size = 2;
        });
        d.edit_screen(|s| {
            s.elements.remove(0);
        });
        d.selected = Selection::Empty(0);
        d.undo();
        assert_eq!(d.selected, Selection::Element(0), "undo: A is back and selected");
        d.redo();
        assert_eq!(d.selected, Selection::Empty(0), "redo: the slot is free again");
        d.undo();
        d.selected = Selection::Empty(1);
        d.redo();
        d.undo();
        assert_eq!(d.selected, Selection::Element(0));
    }

    #[test]
    fn undo_names_and_selects_what_it_changed() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| {
            Doc::pin_slots(s);
            s.elements[0].on_tap = Some(opennexus_core::Action::Brightness { value: 20 });
        });
        d.selected = Selection::Empty(3);
        d.undo();
        assert_eq!(d.selected, Selection::Element(0));
        let (msg, _, link) = d.notice.clone().unwrap();
        assert_eq!((msg.as_str(), link), ("Undid: A's tap action", NoticeLink::Redo));
        d.redo();
        assert_eq!(d.notice.clone().unwrap().0, "Redid: A's tap action");
    }

    // The delete also pinned A's slot; undo must not name A.
    #[test]
    fn undo_of_a_delete_names_the_deleted_element() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| {
            let mut b = s.elements[0].clone();
            if let opennexus_core::ElementKind::Button { label: Some(l), .. } = &mut b.kind {
                l.text = "B".into();
            }
            s.elements.push(b);
        });
        d.edit_screen(|s| {
            Doc::pin_slots(s);
            s.elements.remove(1);
        });
        d.undo();
        assert_eq!(d.notice.clone().unwrap().0, "Undid: B");
        assert_eq!(d.selected, Selection::Element(1));
    }

    #[test]
    fn edit_undo_redo_and_save() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.name = "Main".into());
        assert_eq!(d.screen().name, "Main");
        assert!(d.has_unsaved());
        d.undo();
        assert_eq!(d.screen().name, "Home");
        d.redo();
        assert_eq!(d.screen().name, "Main");
        d.flush();
        assert!(!d.has_unsaved());
        let reloaded = Doc::load(&root).unwrap();
        assert_eq!(reloaded.screen().name, "Main", "written to profile.toml");
    }

    #[test]
    fn drops_move_and_swap_in_one_undo_step() {
        use crate::placement::Drop;
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        let mut b = d.screen().elements[0].clone();
        if let opennexus_core::ElementKind::Button { label: Some(l), .. } = &mut b.kind {
            l.text = "B".into();
        }
        d.edit_screen(|s| s.elements.push(b));
        let label = |d: &Doc, i: usize| match &d.screen().elements[i].kind {
            opennexus_core::ElementKind::Button { label: Some(l), .. } => {
                (l.text.clone(), d.screen().elements[i].slot)
            }
            _ => panic!(),
        };
        d.apply_drop(Drop::Swap { a: 0, b: 1, size: 1 });
        assert_eq!(label(&d, 0), ("B".into(), Some(0)));
        assert_eq!(label(&d, 1), ("A".into(), Some(1)));
        assert_eq!(
            d.selected,
            Selection::Element(1),
            "the dragged element stays selected"
        );
        d.apply_drop(Drop::Move {
            from: 1,
            to: 4,
            size: 1,
        });
        assert_eq!(label(&d, 1), ("A".into(), Some(4)));
        d.undo();
        assert_eq!(label(&d, 1), ("A".into(), Some(1)));
    }

    #[test]
    fn undo_returns_to_the_edited_screen() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit(|p| {
            let mut copy = p.screens[0].clone();
            copy.name = "Second".into();
            p.screens.push(copy);
        });
        d.select_screen(1);
        d.edit_screen(|s| s.name = "Renamed".into());
        d.select_screen(0);
        d.notify("Renamed");
        d.undo();
        assert_eq!(d.screen, 1);
        assert_eq!(d.screen().name, "Second");
        let (msg, _, link) = d.notice.clone().unwrap();
        assert_eq!((msg.as_str(), link), ("Undid: screen name", NoticeLink::Redo));
    }

    #[test]
    fn a_gesture_is_one_undo_step() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.set_gesture(Some(7));
        for name in ["M", "Ma", "Mai", "Main"] {
            d.edit_screen(|s| s.name = name.into());
        }
        d.set_gesture(Some(8));
        d.edit_screen(|s| s.background = Default::default());
        d.edit_screen(|s| s.name = "Main 2".into());
        d.set_gesture(None);
        d.undo();
        assert_eq!(d.screen().name, "Main");
        d.undo();
        assert_eq!(d.screen().name, "Home");
        assert!(!d.can_undo());
        d.edit_screen(|s| s.name = "A".into());
        d.edit_screen(|s| s.name = "B".into());
        d.undo();
        assert_eq!(d.screen().name, "A");
    }

    #[test]
    fn undo_inside_a_gesture_starts_a_new_step() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.set_gesture(Some(1));
        d.edit_screen(|s| s.name = "Ma".into());
        d.undo();
        d.edit_screen(|s| s.name = "X".into());
        d.edit_screen(|s| s.name = "XY".into());
        d.undo();
        assert_eq!(
            d.screen().name,
            "Home",
            "the edits after the undo are their own step"
        );
    }

    #[test]
    fn no_op_edits_are_not_recorded() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit(|_| {});
        assert!(!d.can_undo() && !d.has_unsaved());
    }

    #[test]
    fn rename_duplicate_and_delete_profiles() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_app(|a| {
            a.auto_switch.push(opennexus_core::AutoSwitchRule {
                app: "game.exe".into(),
                profile: "Default".into(),
            })
        });
        d.rename_profile(0, "Desk").unwrap();
        assert_eq!(d.profile().name, "Desk");
        assert_eq!(d.app().auto_switch[0].profile, "Desk", "rules follow a rename");
        assert!(d.rename_profile(0, " ").is_err());

        d.duplicate_profile(0).unwrap();
        assert_eq!(d.profile().name, "Desk copy");
        assert_eq!(d.profile().screens.len(), 1);
        assert!(d.profile().dir.join("profile.toml").is_file());

        let copy_dir = d.profile().dir.clone();
        d.delete_profile(d.profile).unwrap();
        assert_eq!(d.lib.profiles.len(), 1);
        assert!(!copy_dir.exists(), "the folder moved to trash");
        assert!(root.join("trash").read_dir().unwrap().next().is_some());
        assert!(d.delete_profile(0).is_err(), "the last profile stays");
    }

    #[test]
    fn undo_across_profiles_saves_every_profile_it_changed() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.name = "A edited".into());
        d.new_profile("B").unwrap();
        d.edit_screen(|s| s.name = "B edited".into());
        d.flush();
        d.undo();
        d.undo();
        d.flush();
        let on_disk = Library::load(&root).unwrap();
        let screens: Vec<&str> = on_disk.profiles.iter().map(|p| &*p.screens[0].name).collect();
        assert_eq!(screens, ["Home", "Home"]);
    }

    #[test]
    fn a_new_profile_never_takes_a_renamed_profiles_folder() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.rename_profile(0, "Desk").unwrap();
        d.new_profile("Default").unwrap();
        let mut names: Vec<String> = Library::load(&root)
            .unwrap()
            .profiles
            .into_iter()
            .map(|p| p.name)
            .collect();
        names.sort();
        assert_eq!(names, ["Default", "Desk"]);
        // Both names would make the folder `a-b`.
        d.new_profile("a b").unwrap();
        d.new_profile("a/b").unwrap();
        assert_eq!(Library::load(&root).unwrap().profiles.len(), 4);
    }

    #[test]
    fn a_failed_write_stays_unsaved() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.name = "Main".into());
        let dir = d.profile().dir.clone();
        let away = root.join("away");
        std::fs::rename(&dir, &away).unwrap();
        d.flush();
        assert!(d.has_unsaved());
        assert!(d.last_error.is_some());
        std::fs::rename(&away, &dir).unwrap();
        d.flush();
        assert!(!d.has_unsaved());
        assert_eq!(d.last_error, None);
        assert_eq!(Library::load(&root).unwrap().profiles[0].screens[0].name, "Main");
    }

    #[test]
    fn a_save_clears_only_its_own_error() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.name = "Main".into());
        assert!(d.add_image(Path::new("/nowhere/a.png")).is_none());
        d.flush();
        assert!(d.last_error.as_deref().is_some_and(|e| e.contains("image")));
        d.edit_screen(|s| s.name = "Home".into());
        assert_eq!(d.last_error, None, "the next edit moves on");
    }

    #[test]
    fn a_save_does_not_hide_an_outside_change_to_another_file() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        std::fs::write(root.join("opennexus.toml"), "brightness = 5\n").unwrap();
        d.edit_screen(|s| s.name = "Main".into());
        d.flush();
        d.saved.check_now();
        assert!(d.reload_if_changed());
        assert_eq!(d.app().brightness, 5);
        assert_eq!(d.screen().name, "Main");
    }

    #[test]
    fn new_profile_creates_a_folder() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.new_profile("Gaming Rig").unwrap();
        assert_eq!(d.profile().name, "Gaming Rig");
        assert!(root.join("profiles/Gaming-Rig/profile.toml").is_file());
        assert!(d.new_profile("gaming rig").is_err(), "names are unique");
    }

    const DEFAULT: &str = r#"name = "Default"
[[screen]]
name = "Home"
[[screen.element]]
kind = "button"
label = { text = "go" }
on_tap = { action = "screen", target = "Media" }
on_hold = { action = "profile", target = "default" }
[[screen.element]]
kind = "button"
state = { connection = "ha", source = "light.desk" }
on_tap = { action = "mqtt", connection = "ha", topic = "t" }
[[screen.element]]
kind = "widget"
plugin = "value"
settings = { connection = "ha" }
on_tap = { action = "screen", target = "Media" }
[[screen]]
name = "Media"
"#;

    const WORK: &str = r#"name = "Work"
[[screen]]
name = "Media"
[[screen.element]]
kind = "button"
on_tap = { action = "screen", target = "Media" }
on_hold = { action = "profile", target = "DEFAULT" }
[[screen.element]]
kind = "button"
on_tap = { action = "websocket", connection = "ha", message = "m" }
"#;

    fn linked_config() -> (opennexus_pack::TempDir, PathBuf) {
        let (t, root) = temp_config();
        std::fs::write(root.join("profiles/Default/profile.toml"), DEFAULT).unwrap();
        std::fs::create_dir_all(root.join("profiles/Work")).unwrap();
        std::fs::write(root.join("profiles/Work/profile.toml"), WORK).unwrap();
        std::fs::write(
            root.join("library.toml"),
            "[[button]]\nkind = \"button\"\non_tap = { action = \"profile\", target = \"Default\" }\non_hold = { action = \"obs\", connection = \"ha\", command = \"save_replay\" }\n",
        )
        .unwrap();
        std::fs::write(
            root.join("opennexus.toml"),
            "active_profile = \"Default\"\n[[auto_switch]]\napp = \"a.exe\"\nprofile = \"Default\"\n[connections.ha]\nkind = \"home-assistant\"\nurl = \"http://h:8123\"\n",
        )
        .unwrap();
        (t, root)
    }

    fn on_disk(root: &Path) -> String {
        [
            "opennexus.toml",
            "library.toml",
            "profiles/Default/profile.toml",
            "profiles/Work/profile.toml",
        ]
        .map(|f| std::fs::read_to_string(root.join(f)).unwrap())
        .join("\n")
    }

    fn value_keys() -> ConnectionSettings {
        [("value".to_string(), "connection".to_string())].into()
    }

    fn connection(d: &Doc, name: &str) -> Connection {
        d.app().connections[name].clone()
    }

    fn screen_targets(d: &Doc, i: usize) -> Vec<String> {
        d.lib.profiles[i]
            .screens
            .iter()
            .flat_map(|s| &s.elements)
            .filter_map(|e| match &e.on_tap {
                Some(opennexus_core::Action::Screen { target, .. }) => target.clone(),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_screen_rename_takes_its_buttons_along_in_one_undo_step() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        d.rename_screen(1, " Music ");
        assert_eq!(d.screen().name, "Home");
        assert_eq!(d.profile().screens[1].name, "Music");
        assert_eq!(screen_targets(&d, 0), ["Music", "Music"]);
        assert_eq!(screen_targets(&d, 1), ["Media"], "another profile's screen");
        d.undo();
        assert_eq!(d.profile().screens[1].name, "Media");
        assert_eq!(screen_targets(&d, 0), ["Media", "Media"]);
        assert!(!d.can_undo(), "one step");
        d.redo();
        assert_eq!(screen_targets(&d, 0), ["Music", "Music"]);
        assert!(d.flush());
        let text = std::fs::read_to_string(root.join("profiles/Default/profile.toml")).unwrap();
        assert!(!text.contains("Media"), "{text}");
    }

    #[test]
    fn a_screen_rename_to_a_taken_or_empty_name_changes_nothing() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        d.rename_screen(1, "Home");
        d.rename_screen(1, "  ");
        assert!(!d.can_undo() && !d.has_unsaved());
    }

    #[test]
    fn a_profile_rename_reaches_every_holder_and_survives_undo() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.elements[0].size = 2);
        d.select_profile(1);
        d.edit_screen(|s| s.elements[0].size = 2);
        d.rename_profile(0, "Desk").unwrap();
        assert!(d.flush() && !d.has_unsaved());
        let text = on_disk(&root).to_lowercase();
        assert!(!text.contains("\"default\""), "{text}");
        assert_eq!(d.app().active_profile.as_deref(), Some("Desk"));
        d.undo();
        d.undo();
        assert!(d.flush());
        let text = on_disk(&root).to_lowercase();
        assert!(!text.contains("\"default\""), "after undo: {text}");
        d.redo();
        d.redo();
        assert!(d.flush());
        let text = on_disk(&root).to_lowercase();
        assert!(!text.contains("\"default\""), "after redo: {text}");
    }

    #[test]
    fn a_connection_rename_reaches_every_holder_and_survives_undo() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit_screen(|s| s.elements[0].size = 2);
        d.select_profile(1);
        d.edit_screen(|s| s.elements[0].size = 2);
        let conn = connection(&d, "ha");
        d.save_connection(Some("ha"), "house", conn, &value_keys());
        assert!(d.flush() && !d.has_unsaved());
        let text = on_disk(&root);
        assert!(
            !text.contains("\"ha\"") && !text.contains("connections.ha]"),
            "{text}"
        );
        assert_eq!(text.matches("\"house\"").count(), 5, "{text}");
        d.undo();
        d.undo();
        assert!(d.flush());
        let text = on_disk(&root);
        assert!(!text.contains("\"ha\""), "after undo: {text}");
        d.redo();
        d.redo();
        assert!(d.flush());
        let text = on_disk(&root);
        assert!(!text.contains("\"ha\""), "after redo: {text}");
    }

    #[test]
    fn saving_a_connection_under_the_same_name_retargets_nothing() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        let mut conn = connection(&d, "ha");
        conn.url = "http://other:8123".into();
        d.save_connection(Some("ha"), "ha", conn.clone(), &value_keys());
        d.save_connection(None, "spare", conn, &value_keys());
        assert!(d.flush());
        assert_eq!(connection(&d, "ha").url, "http://other:8123");
        assert_eq!(
            std::fs::read_to_string(root.join("profiles/Default/profile.toml")).unwrap(),
            DEFAULT
        );
        assert_eq!(
            std::fs::read_to_string(root.join("profiles/Work/profile.toml")).unwrap(),
            WORK
        );
    }

    #[test]
    fn deletes_say_what_still_points_at_the_thing() {
        let (_tmp, root) = linked_config();
        let mut d = Doc::load(&root).unwrap();
        // Work's buttons and the saved one; Default's own goes with it.
        assert_eq!(
            d.profile_still_used(0).as_deref(),
            Some("2 buttons still go to it")
        );
        assert_eq!(d.profile_still_used(1), None);
        d.delete_screen(1);
        assert_eq!(
            d.notice.clone().unwrap().0,
            "Deleted screen Media · 1 button and 1 widget still go to it"
        );
        d.remove_connection("ha", &value_keys());
        assert_eq!(
            d.notice.clone().unwrap().0,
            "Removed ha · 3 buttons and 1 widget still use it"
        );
    }

    #[test]
    fn deletes_add_nothing_when_nothing_points_there() {
        let (_tmp, root) = temp_config();
        let mut d = Doc::load(&root).unwrap();
        d.edit(|p| p.screens.push(Screen::new("Spare")));
        d.delete_screen(1);
        assert_eq!(d.notice.clone().unwrap().0, "Deleted screen Spare");
        d.remove_connection("gone", &value_keys());
        assert_eq!(d.notice.clone().unwrap().0, "Removed gone");
    }

    fn with_icon(image: &str) -> Element {
        toml::from_str(&format!("kind = \"button\"\nicon = {{ image = \"{image}\" }}")).unwrap()
    }

    fn icon_path(e: &Element) -> &Path {
        e.images().next().expect("has an icon")
    }

    #[test]
    fn saving_a_button_that_cannot_copy_its_image_saves_nothing() {
        let (_tmp, root) = temp_config();
        std::fs::write(root.join("profiles/Default/icon.png"), b"icon").unwrap();
        std::fs::write(root.join("library"), b"in the way").unwrap();
        let mut d = Doc::load(&root).unwrap();
        d.save_button(with_icon("icon.png"));
        assert!(d.saved_buttons.is_empty());
        assert!(!root.join("library.toml").exists());
        assert!(d.last_error.as_deref().is_some_and(|e| e.contains("library")));
    }

    #[test]
    fn imported_buttons_keep_their_images_in_the_library() {
        let (_tmp, root) = temp_config();
        let bundle = root.join("unpacked");
        std::fs::create_dir_all(bundle.join("images")).unwrap();
        std::fs::write(bundle.join("images/icon.png"), b"imported").unwrap();
        std::fs::create_dir_all(root.join("library")).unwrap();
        std::fs::write(root.join("library/icon.png"), b"saved earlier").unwrap();
        let mut d = Doc::load(&root).unwrap();
        let buttons = vec![with_icon("images/icon.png")];
        assert_eq!(d.import_buttons(buttons.clone(), &bundle), Ok(1));
        let path = d.library_dir().join(icon_path(&d.saved_buttons[0]));
        assert_eq!(std::fs::read(path).unwrap(), b"imported");
        assert_eq!(
            std::fs::read(root.join("library/icon.png")).unwrap(),
            b"saved earlier"
        );
        assert!(!root.join("profiles/Default/icon.png").exists());

        assert_eq!(d.import_buttons(buttons, &bundle), Ok(0), "the same again");
        assert_eq!(d.saved_buttons.len(), 1);
        assert_eq!(std::fs::read_dir(d.library_dir()).unwrap().count(), 2);
    }

    #[test]
    fn importing_buttons_whose_images_cannot_be_copied_adds_none() {
        let (_tmp, root) = temp_config();
        std::fs::write(root.join("icon.png"), b"icon").unwrap();
        std::fs::write(root.join("library"), b"in the way").unwrap();
        let mut d = Doc::load(&root).unwrap();
        let buttons = vec![with_icon("gone.png"), with_icon("icon.png")];
        assert!(d.import_buttons(buttons, &root).is_err());
        assert!(d.saved_buttons.is_empty());
    }

    /// As in a `library.toml` written before the library had its own images.
    #[test]
    fn loading_gives_saved_buttons_their_images() {
        let (_tmp, root) = temp_config();
        let other = root.join("profiles/Work");
        std::fs::create_dir_all(other.join("art")).unwrap();
        std::fs::write(
            other.join("profile.toml"),
            "name = \"Work\"\n[[screen]]\nname = \"Home\"\n",
        )
        .unwrap();
        std::fs::write(root.join("opennexus.toml"), "active_profile = \"Work\"\n").unwrap();
        std::fs::write(root.join("profiles/Default/icon.png"), b"of Default").unwrap();
        std::fs::write(other.join("icon.png"), b"of Work").unwrap();
        std::fs::write(root.join("profiles/Default/only.png"), b"only here").unwrap();
        std::fs::write(other.join("art/deep.png"), b"in a folder").unwrap();
        let buttons = ["icon.png", "icon.png", "only.png", "art/deep.png", "nowhere.png"];
        let toml: String = buttons
            .iter()
            .map(|b| format!("[[button]]\nkind = \"button\"\nicon = {{ image = \"{b}\" }}\n"))
            .collect();
        std::fs::write(root.join("library.toml"), &toml).unwrap();

        for _ in 0..2 {
            let d = Doc::load(&root).unwrap();
            assert_eq!(d.last_error, None);
            let paths: Vec<_> = d.saved_buttons.iter().map(icon_path).collect();
            assert_eq!(paths, buttons.map(Path::new), "the config stays as written");
            let read = |p: &str| std::fs::read(d.library_dir().join(p)).unwrap();
            assert_eq!(read("icon.png"), b"of Work");
            assert_eq!(read("only.png"), b"only here");
            assert_eq!(read("art/deep.png"), b"in a folder");
            assert!(!d.library_dir().join("nowhere.png").exists());
            assert_eq!(std::fs::read_dir(d.library_dir()).unwrap().count(), 3);
        }
    }

    #[test]
    fn loading_reports_images_it_cannot_copy() {
        let (_tmp, root) = temp_config();
        std::fs::write(root.join("profiles/Default/icon.png"), b"icon").unwrap();
        std::fs::write(
            root.join("library.toml"),
            "[[button]]\nkind = \"button\"\nicon = { image = \"icon.png\" }\n",
        )
        .unwrap();
        std::fs::write(root.join("library"), b"in the way").unwrap();
        let d = Doc::load(&root).unwrap();
        assert_eq!(d.saved_buttons.len(), 1);
        assert!(d.last_error.is_some());
    }

    /// icon.png is renamed, so `library.toml` is saved; that save must not clear deep.png's error.
    #[test]
    fn a_failed_copy_on_loading_is_still_said_after_the_first_save() {
        let (_tmp, root) = temp_config();
        let profile = root.join("profiles/Default");
        std::fs::create_dir_all(profile.join("art")).unwrap();
        std::fs::write(profile.join("icon.png"), b"icon").unwrap();
        std::fs::write(profile.join("art/deep.png"), b"deep").unwrap();
        std::fs::create_dir_all(root.join("library/icon.png")).unwrap();
        std::fs::write(root.join("library/art"), b"in the way").unwrap();
        std::fs::write(
            root.join("library.toml"),
            "[[button]]\nkind = \"button\"\nicon = { image = \"icon.png\" }\n\
             [[button]]\nkind = \"button\"\nicon = { image = \"art/deep.png\" }\n",
        )
        .unwrap();
        let mut d = Doc::load(&root).unwrap();
        assert_eq!(icon_path(&d.saved_buttons[0]), Path::new("icon-2.png"));
        d.autosave();
        assert!(!d.has_unsaved());
        assert!(d.last_error.as_deref().is_some_and(|e| e.contains("image")));
    }
}
