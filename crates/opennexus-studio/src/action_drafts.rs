//! Action edits that aren't saved yet. The old action stands until the new one is finished and can
//! work, so the strip never gets a half-typed one.

use std::collections::{BTreeMap, HashMap};

use opennexus_core::{Action, Connection};

use crate::actions::{Kind, URL_PROMPT, chord_problem, url_problem};
use crate::doc::Doc;
use crate::model::element_title;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionAt {
    pub profile: usize,
    pub screen: usize,
    pub element: usize,
    pub hold: bool,
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub at: ActionAt,
    pub what: String,
}

#[derive(Debug, Default)]
pub struct Drafts {
    /// In the order typed, which is the order they are saved in.
    typed: Vec<Typed>,
    /// With the action each was picked over: the pick belongs to it, so undo or a save drops it.
    picked: HashMap<ActionAt, (Option<Action>, Kind)>,
}

#[derive(Debug)]
struct Typed {
    at: ActionAt,
    kind: Kind,
    /// The saved value it was typed over.
    base: String,
    text: String,
    /// The egui id of the field: while it has focus the person is still typing.
    field: u64,
}

impl Drafts {
    fn picked(&self, at: ActionAt, saved: &Option<Action>) -> Option<Kind> {
        let (over, kind) = self.picked.get(&at)?;
        (over == saved).then_some(*kind)
    }

    pub fn shown(&self, at: ActionAt, saved: &Option<Action>) -> Option<Action> {
        match self.picked(at, saved) {
            // Only kinds that need typing are picked, and none of them uses a connection.
            Some(kind) => Some(kind.start(&BTreeMap::new())),
            None => saved.clone(),
        }
    }

    /// Returns the action to save now, if any (`Some(None)` clears it); a kind that needs typing
    /// waits here until it can work.
    pub fn choose(
        &mut self,
        at: ActionAt,
        saved: &Option<Action>,
        kind: Option<Kind>,
        conns: &BTreeMap<String, Connection>,
    ) -> Option<Option<Action>> {
        let saved_kind = saved.as_ref().map(Kind::of);
        if kind == self.picked(at, saved).or(saved_kind) {
            return None;
        }
        self.picked.remove(&at);
        if kind == saved_kind {
            return None;
        }
        match kind {
            Some(k) if k.typed().is_some() => {
                self.picked.insert(at, (saved.clone(), k));
                None
            }
            _ => Some(kind.map(|k| k.start(conns))),
        }
    }

    /// The field's text, and whether the person typed it.
    pub fn text(&self, at: ActionAt, saved: &Option<Action>) -> (String, bool) {
        let shown = self.shown(at, saved);
        let value = value(&shown);
        let kind = shown.as_ref().map(Kind::of);
        let draft = self
            .typed
            .iter()
            .find(|d| d.at == at && Some(d.kind) == kind && d.base == value);
        match draft {
            Some(d) => (d.text.clone(), true),
            None => (value.to_string(), false),
        }
    }

    pub fn type_text(&mut self, at: ActionAt, saved: &Option<Action>, text: &str, field: u64) {
        let shown = self.shown(at, saved);
        let Some(kind) = shown.as_ref().map(Kind::of).filter(|k| k.typed().is_some()) else {
            return;
        };
        self.typed.retain(|d| (d.at, d.kind) != (at, kind));
        self.typed.push(Typed {
            at,
            kind,
            base: value(&shown).to_string(),
            text: text.to_string(),
            field,
        });
    }

    /// Typed text is saved only once its field is left; until then the studio says so instead of
    /// "All changes saved".
    pub fn editing(&self, focused: Option<u64>) -> Option<ActionAt> {
        self.typed
            .iter()
            .find(|d| Some(d.field) == focused && d.text != d.base)
            .map(|d| d.at)
    }

    pub fn clear(&mut self) {
        self.typed.clear();
        self.picked.clear();
    }

    /// Call once a frame: saves text whose field was left, if it can work; the rest stays a draft.
    /// `closing` saves even the field being typed in.
    pub fn commit(&mut self, doc: &mut Doc, focused: Option<u64>, closing: bool) {
        for d in std::mem::take(&mut self.typed) {
            if focused == Some(d.field) && !closing || !self.settle(doc, &d) {
                self.typed.push(d);
            }
        }
    }

    /// False if the draft has to wait.
    fn settle(&self, doc: &mut Doc, d: &Typed) -> bool {
        let ActionAt {
            profile,
            screen,
            element,
            hold,
        } = d.at;
        let Some(el) = doc
            .lib
            .profiles
            .get(profile)
            .and_then(|p| p.screens.get(screen))
            .and_then(|s| s.elements.get(element))
        else {
            return true;
        };
        let saved = if hold { &el.on_hold } else { &el.on_tap };
        // Stale: the saved value moved on (a save, undo, another element in this slot).
        if d.base != value(&self.shown(d.at, saved)) {
            return true;
        }
        let Some(new) = d.kind.with_text(&d.text, saved) else {
            return false;
        };
        if d.text == d.base && self.picked(d.at, saved).is_none() {
            return true;
        }
        // Only the profile being edited can change (undo records edits per profile).
        if profile != doc.profile {
            return false;
        }
        let shown_screen = doc.screen;
        doc.screen = screen;
        doc.edit_screen(|s| {
            let e = &mut s.elements[element];
            if hold {
                e.on_hold = Some(new);
            } else {
                e.on_tap = Some(new);
            }
        });
        doc.screen = shown_screen;
        true
    }

    /// Why the edit at `at` isn't saved, if there is one; the old action still stands meanwhile.
    pub fn problem(&self, at: ActionAt, saved: &Option<Action>) -> Option<String> {
        let pending = self.picked(at, saved).is_some();
        let (text, typed) = self.text(at, saved);
        match self.shown(at, saved)? {
            Action::Keys { .. } if typed || pending => {
                if text.trim().is_empty() {
                    Some("no key combination".into())
                } else {
                    chord_problem(&text).map(|m| first_sentence(&m))
                }
            }
            Action::Url { .. } => match url_problem(&text) {
                Some(_) if !typed && pending => Some(first_sentence(URL_PROMPT)),
                Some(m) if typed => Some(first_sentence(m)),
                _ => None,
            },
            Action::Launch { .. } if typed || pending => {
                text.trim().is_empty().then(|| "no program chosen".into())
            }
            Action::Keys { .. }
            | Action::Launch { .. }
            | Action::Screen { .. }
            | Action::Profile { .. }
            | Action::Brightness { .. }
            | Action::Media { .. }
            | Action::Http { .. }
            | Action::Mqtt { .. }
            | Action::Websocket { .. }
            | Action::Obs { .. }
            | Action::HomeAssistant { .. } => None,
        }
    }

    pub fn unsaved(&self, doc: &Doc) -> Option<Draft> {
        for (profile, p) in doc.lib.profiles.iter().enumerate() {
            for (screen, s) in p.screens.iter().enumerate() {
                for (element, el) in s.elements.iter().enumerate() {
                    for (hold, saved) in [(false, &el.on_tap), (true, &el.on_hold)] {
                        let at = ActionAt {
                            profile,
                            screen,
                            element,
                            hold,
                        };
                        if self.problem(at, saved).is_none() {
                            continue;
                        }
                        let noun = self.shown(at, saved).and_then(|a| Kind::of(&a).typed())?;
                        return Some(Draft {
                            at,
                            what: format!("{}'s {noun}", element_title(el)),
                        });
                    }
                }
            }
        }
        None
    }
}

fn value(a: &Option<Action>) -> &str {
    match a {
        Some(Action::Keys { keys }) => keys,
        Some(Action::Url { url }) => url,
        Some(Action::Launch { command, .. }) => command,
        None
        | Some(
            Action::Screen { .. }
            | Action::Profile { .. }
            | Action::Brightness { .. }
            | Action::Media { .. }
            | Action::Http { .. }
            | Action::Mqtt { .. }
            | Action::Websocket { .. }
            | Action::Obs { .. }
            | Action::HomeAssistant { .. },
        ) => "",
    }
}

/// Lower-cased to follow "Not saved: ".
fn first_sentence(m: &str) -> String {
    let m = m.split(". ").next().unwrap_or(m);
    let mut c = m.chars();
    c.next()
        .map(|f| f.to_lowercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: u64 = 7;

    fn tap(element: usize) -> ActionAt {
        ActionAt {
            profile: 0,
            screen: 0,
            element,
            hold: false,
        }
    }

    fn keys(k: &str) -> Option<Action> {
        Some(Action::Keys { keys: k.into() })
    }

    fn doc() -> (opennexus_pack::TempDir, Doc) {
        let t = opennexus_pack::TempDir::new(&std::env::temp_dir(), "drafts").unwrap();
        for (name, elements) in [
            (
                "A",
                "[[screen.element]]\nkind = \"button\"\nslot = 0\nlabel = { text = \"Mic\" }\n\
                 on_tap = { action = \"keys\", keys = \"ctrl+m\" }\n\
                 on_hold = { action = \"url\", url = \"https://a.example\" }\n\
                 [[screen.element]]\nkind = \"button\"\nslot = 1\nlabel = { text = \"Cam\" }\n\
                 on_tap = { action = \"keys\", keys = \"ctrl+m\" }\n",
            ),
            (
                "B",
                "[[screen.element]]\nkind = \"button\"\nslot = 0\n\
                 on_tap = { action = \"media\", key = \"mute\" }\n",
            ),
        ] {
            let p = t.0.join("profiles").join(name);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(
                p.join("profile.toml"),
                format!("name = \"{name}\"\n[[screen]]\nname = \"Home\"\n{elements}"),
            )
            .unwrap();
        }
        let doc = Doc::load(&t.0).unwrap();
        (t, doc)
    }

    fn on_tap(doc: &Doc, i: usize) -> Option<Action> {
        doc.screen().elements[i].on_tap.clone()
    }

    #[test]
    fn typed_text_waits_until_the_field_is_left() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+m".into(), false));
        drafts.type_text(tap(0), &saved, "ctrl+k", FIELD);
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+k".into(), true));
        assert_eq!(drafts.editing(Some(FIELD)), Some(tap(0)));
        assert_eq!(drafts.editing(Some(8)), None);
        drafts.commit(&mut doc, Some(FIELD), false);
        assert_eq!(on_tap(&doc, 0), keys("ctrl+m"), "still typing");
        drafts.commit(&mut doc, None, false);
        assert_eq!(on_tap(&doc, 0), keys("ctrl+k"));
        assert_eq!(drafts.editing(Some(FIELD)), None);
    }

    #[test]
    fn what_cannot_work_stays_a_draft() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.type_text(tap(0), &saved, "ctrl+banana", FIELD);
        drafts.commit(&mut doc, None, false);
        assert_eq!(on_tap(&doc, 0), saved);
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+banana".into(), true));
        assert_eq!(
            drafts.problem(tap(0), &saved).as_deref(),
            Some("“banana” isn't a key")
        );
        let found = drafts.unsaved(&doc).unwrap();
        assert_eq!((found.at, found.what.as_str()), (tap(0), "Mic's keystroke"));
    }

    #[test]
    fn closing_the_window_saves_the_field_being_typed_in() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let hold = doc.screen().elements[0].on_hold.clone();
        let at = ActionAt { hold: true, ..tap(0) };
        drafts.type_text(at, &hold, "  https://b.example ", FIELD);
        drafts.commit(&mut doc, Some(FIELD), true);
        assert_eq!(
            doc.screen().elements[0].on_hold,
            Some(Action::Url {
                url: "https://b.example".into()
            })
        );
    }

    #[test]
    fn a_draft_stays_with_its_element() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.type_text(tap(0), &saved, "ctrl+banana", FIELD);
        assert_eq!(drafts.text(tap(1), &saved), ("ctrl+m".into(), false));
        assert_eq!(drafts.problem(tap(1), &saved), None);
        drafts.commit(&mut doc, None, false);
        assert_eq!(on_tap(&doc, 1), saved);
    }

    #[test]
    fn a_change_from_elsewhere_makes_a_draft_stale() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.type_text(tap(0), &saved, "ctrl+k", FIELD);
        doc.edit_screen(|s| s.elements[0].on_tap = keys("f5"));
        assert_eq!(drafts.text(tap(0), &keys("f5")), ("f5".into(), false));
        drafts.commit(&mut doc, None, false);
        assert_eq!(on_tap(&doc, 0), keys("f5"));
        doc.undo();
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+m".into(), false));
    }

    #[test]
    fn clearing_forgets_text_and_picked_kinds() {
        let (_t, doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.type_text(tap(0), &saved, "ctrl+k", FIELD);
        drafts.choose(tap(1), &saved, Some(Kind::Launch), &Default::default());
        drafts.clear();
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+m".into(), false));
        assert_eq!(drafts.shown(tap(1), &saved), saved);
        assert!(drafts.unsaved(&doc).is_none());
    }

    #[test]
    fn a_kind_that_needs_no_typing_is_saved_at_once() {
        let (_t, doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        let none = BTreeMap::new();
        assert_eq!(
            drafts.choose(tap(0), &saved, Some(Kind::Brightness), &none),
            Some(Some(Action::Brightness { value: 50 }))
        );
        assert_eq!(drafts.choose(tap(0), &saved, None, &none), Some(None));
        assert_eq!(drafts.choose(tap(0), &saved, Some(Kind::Keys), &none), None);
    }

    #[test]
    fn a_picked_kind_waits_for_what_it_needs() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        assert_eq!(
            drafts.choose(tap(0), &saved, Some(Kind::Launch), &Default::default()),
            None
        );
        let shown = drafts.shown(tap(0), &saved);
        assert_eq!(shown.as_ref().map(Kind::of), Some(Kind::Launch));
        assert_eq!(
            drafts.problem(tap(0), &saved).as_deref(),
            Some("no program chosen")
        );
        drafts.type_text(tap(0), &saved, " obs ", FIELD);
        drafts.commit(&mut doc, None, false);
        assert_eq!(
            on_tap(&doc, 0),
            Some(Action::Launch {
                command: "obs".into(),
                args: vec![]
            })
        );
    }

    #[test]
    fn an_untouched_link_asks_for_the_address() {
        let (_t, doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.choose(tap(0), &saved, Some(Kind::Url), &Default::default());
        assert_eq!(drafts.text(tap(0), &saved), ("https://".into(), false));
        assert_eq!(
            drafts.problem(tap(0), &saved).as_deref(),
            Some("type the address, such as https://example.com")
        );
    }

    #[test]
    fn going_back_to_the_saved_kind_drops_the_pick() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        let none = BTreeMap::new();
        drafts.choose(tap(0), &saved, Some(Kind::Url), &none);
        drafts.type_text(tap(0), &saved, "exam", FIELD);
        assert_eq!(drafts.choose(tap(0), &saved, Some(Kind::Keys), &none), None);
        assert_eq!(drafts.shown(tap(0), &saved), saved);
        assert_eq!(drafts.problem(tap(0), &saved), None);
        drafts.commit(&mut doc, None, false);
        drafts.choose(tap(0), &saved, Some(Kind::Url), &none);
        assert_eq!(drafts.text(tap(0), &saved), ("https://".into(), false));
    }

    #[test]
    fn switching_to_another_typed_kind_drops_the_text() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        let none = BTreeMap::new();
        drafts.type_text(tap(0), &saved, "ctrl+banana", FIELD);
        drafts.commit(&mut doc, None, false);
        drafts.choose(tap(0), &saved, Some(Kind::Url), &none);
        assert_eq!(drafts.text(tap(0), &saved), ("https://".into(), false));
        drafts.commit(&mut doc, None, false);
        drafts.choose(tap(0), &saved, Some(Kind::Keys), &none);
        assert_eq!(drafts.text(tap(0), &saved), ("ctrl+m".into(), false));
    }

    #[test]
    fn a_program_keeps_its_arguments() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = Some(Action::Launch {
            command: "obs".into(),
            args: vec!["--minimize".into()],
        });
        doc.edit_screen(|s| s.elements[0].on_tap = saved.clone());
        drafts.type_text(tap(0), &saved, "vlc", FIELD);
        drafts.commit(&mut doc, None, false);
        assert_eq!(
            on_tap(&doc, 0),
            Some(Action::Launch {
                command: "vlc".into(),
                args: vec!["--minimize".into()]
            })
        );
    }

    #[test]
    fn another_profiles_draft_waits_until_it_is_edited_again() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        drafts.type_text(tap(0), &saved, "ctrl+k", FIELD);
        doc.select_profile(1);
        drafts.commit(&mut doc, None, false);
        assert_eq!(doc.lib.profiles[0].screens[0].elements[0].on_tap, saved);
        doc.select_profile(0);
        drafts.commit(&mut doc, None, false);
        assert_eq!(on_tap(&doc, 0), keys("ctrl+k"));
    }

    #[test]
    fn several_fields_are_saved_in_the_order_typed() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 0);
        doc.select_profile(1);
        drafts.type_text(tap(1), &saved, "f1", FIELD);
        drafts.type_text(tap(0), &saved, "f2", 8);
        doc.select_profile(0);
        drafts.commit(&mut doc, None, false);
        assert_eq!((on_tap(&doc, 0), on_tap(&doc, 1)), (keys("f2"), keys("f1")));
        doc.undo();
        assert_eq!((on_tap(&doc, 0), on_tap(&doc, 1)), (saved, keys("f1")));
    }

    #[test]
    fn a_draft_for_an_element_that_is_gone_is_dropped() {
        let (_t, mut doc) = doc();
        let mut drafts = Drafts::default();
        let saved = on_tap(&doc, 1);
        drafts.type_text(tap(1), &saved, "ctrl+banana", FIELD);
        doc.edit_screen(|s| {
            s.elements.pop();
        });
        drafts.commit(&mut doc, None, false);
        assert_eq!(drafts.text(tap(1), &saved), ("ctrl+m".into(), false));
    }
}
