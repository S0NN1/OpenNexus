//! rfd's dialogs block their thread; on the UI thread, GNOME then offers to force quit the studio.
//! So [`open`] runs one on a worker and [`take`], called every frame with the same key, returns its answer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

enum Slot {
    Open,
    Done(Option<PathBuf>),
}

static SLOTS: Mutex<Option<HashMap<egui::Id, Slot>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<egui::Id, Slot>) -> R) -> R {
    let mut g = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// Ignored while `key`'s dialog is still open; an answer nobody took is dropped.
pub fn open(ctx: &egui::Context, key: egui::Id, dialog: impl FnOnce() -> Option<PathBuf> + Send + 'static) {
    let started = with(|m| {
        if matches!(m.get(&key), Some(Slot::Open)) {
            return false;
        }
        m.insert(key, Slot::Open);
        true
    });
    if !started {
        return;
    }
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("file dialog".into())
        .spawn(move || {
            let answer = dialog();
            with(|m| m.insert(key, Slot::Done(answer)));
            ctx.request_repaint();
        });
    if let Err(e) = spawned {
        log::warn!("file dialog: {e}");
        with(|m| m.remove(&key));
    }
}

/// Gives the answer once. `None` while open, after a cancel, or when none was opened.
pub fn take(key: egui::Id) -> Option<PathBuf> {
    with(|m| match m.get(&key) {
        Some(Slot::Done(_)) => match m.remove(&key) {
            Some(Slot::Done(p)) => p,
            _ => None,
        },
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(key: egui::Id) -> Option<PathBuf> {
        for _ in 0..200 {
            if with(|m| matches!(m.get(&key), Some(Slot::Done(_)))) {
                return take(key);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("dialog never finished");
    }

    #[test]
    fn the_answer_arrives_once_and_a_second_open_waits_for_the_first() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("dialog test");
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        open(&ctx, key, move || {
            rx.recv().ok();
            Some(PathBuf::from("first"))
        });
        assert_eq!(take(key), None);
        open(&ctx, key, || Some(PathBuf::from("second")));
        tx.send(()).unwrap();
        assert_eq!(wait(key), Some(PathBuf::from("first")));
        assert_eq!(take(key), None);
    }

    #[test]
    fn a_cancelled_dialog_gives_nothing() {
        let ctx = egui::Context::default();
        let key = egui::Id::unique("dialog cancel test");
        open(&ctx, key, || None);
        assert_eq!(wait(key), None);
        assert!(with(|m| !m.contains_key(&key)));
    }
}
