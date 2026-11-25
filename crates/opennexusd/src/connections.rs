use std::collections::HashMap;
use std::time::{Duration, Instant};

use opennexus_connectors::{Browse, DAEMON, Hub, Status};
use opennexus_core::{ElementKind, LiveState, Profile};
use opennexus_ipc::{ConnectionState, Request, Response};

const FLASH: Duration = Duration::from_millis(400);

/// Runs on the IPC thread, since these can take seconds. `None` for every other request.
pub fn answer(hub: &Hub, req: &Request) -> Option<Response> {
    let err = |message: String| Response::Error { message };
    Some(match req {
        Request::SetSecret { connection, secret } => {
            match hub.set_secret(connection, secret.as_deref().filter(|s| !s.is_empty())) {
                Ok(()) => Response::Ok,
                Err(e) => err(e),
            }
        }
        Request::TestConnection {
            name,
            connection,
            secret,
        } => match hub.test(name, connection, secret.as_deref().filter(|s| !s.is_empty())) {
            Ok(message) => Response::Message { message },
            Err(e) => err(e),
        },
        Request::Browse { connection, what } => {
            let what = match what.as_str() {
                "obs-scenes" => Browse::ObsScenes,
                "obs-inputs" => Browse::ObsInputs,
                "ha-entities" => Browse::HaEntities,
                "ha-services" => Browse::HaServices,
                other => return Some(err(format!("cannot list {other:?}"))),
            };
            match hub.browse(connection, what) {
                Ok(items) => Response::Items {
                    items: items.into_iter().map(|i| (i.value, i.label)).collect(),
                },
                Err(e) => err(e),
            }
        }
        _ => return None,
    })
}

pub fn states(hub: &Hub) -> Vec<ConnectionState> {
    hub.statuses()
        .into_iter()
        .map(|(name, s)| {
            let (state, detail) = match s {
                Status::Ready => ("ready", String::new()),
                Status::Connecting => ("connecting", String::new()),
                Status::Connected(d) => ("connected", d),
                Status::Failed(e) => ("failed", e),
            };
            ConnectionState {
                has_secret: hub.has_secret(&name),
                name,
                state: state.into(),
                detail,
            }
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Live {
    /// Action ticket → (profile, screen, element) of its button.
    pending: HashMap<u64, (usize, usize, usize)>,
    /// Element → (succeeded, when the flash ends).
    flash: HashMap<usize, (bool, Instant)>,
    /// (profile, screen).
    watched: Option<(usize, usize)>,
    buttons: Vec<(usize, LiveState)>,
}

impl Live {
    pub fn started(&mut self, ticket: u64, from: (usize, usize, usize)) {
        self.pending.insert(ticket, from);
        // Actions that never report back would pile up (the daemon stays up for weeks).
        if self.pending.len() > 256 {
            let oldest = *self.pending.keys().min().expect("not empty");
            self.pending.remove(&oldest);
        }
    }

    pub fn finished(
        &mut self,
        done: Vec<(u64, Result<(), String>)>,
        shown: (usize, usize),
        now: Instant,
    ) -> bool {
        let mut changed = false;
        for (t, r) in done {
            if let Some((p, s, el)) = self.pending.remove(&t)
                && (p, s) == shown
            {
                self.flash.insert(el, (r.is_ok(), now + FLASH));
                changed = true;
            }
        }
        changed
    }

    pub fn next_change(&self) -> Option<Instant> {
        self.flash.values().map(|(_, t)| *t).min()
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        let n = self.flash.len();
        self.flash.retain(|_, (_, t)| *t > now);
        self.flash.len() != n
    }

    pub fn forget_screen(&mut self) {
        self.watched = None;
        self.flash.clear();
    }

    pub fn render_state(
        &mut self,
        hub: &Hub,
        profile: &Profile,
        at: (usize, usize),
    ) -> opennexus_render::Live {
        if self.watched != Some(at) {
            self.buttons = profile
                .screens
                .get(at.1)
                .map(|s| {
                    s.elements
                        .iter()
                        .enumerate()
                        .filter_map(|(i, e)| match &e.kind {
                            ElementKind::Button { state: Some(st), .. } => Some((i, st.clone())),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let watches: Vec<_> = self.buttons.iter().map(|(_, s)| s.watch()).collect();
            hub.set_watches(DAEMON, &watches);
            self.watched = Some(at);
        }
        opennexus_render::Live {
            lit: self
                .buttons
                .iter()
                .filter(|(_, s)| hub.value(&s.watch()).is_some_and(|v| s.is_on(&v)))
                .map(|(i, _)| *i)
                .collect(),
            flash: self.flash.iter().map(|(i, (ok, _))| (*i, *ok)).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_flash_only_on_the_screen_they_came_from() {
        let mut live = Live::default();
        let t = Instant::now();
        live.started(1, (0, 2, 4));
        live.started(2, (0, 1, 0));
        assert!(live.finished(vec![(1, Ok(())), (2, Err("x".into())), (9, Ok(()))], (0, 2), t));
        assert_eq!(live.flash.get(&4).map(|f| f.0), Some(true));
        assert!(!live.flash.contains_key(&0), "screen 1 is not shown");
        assert_eq!(live.next_change(), Some(t + FLASH));
        assert!(!live.expire(t + FLASH / 2));
        assert!(live.expire(t + FLASH));
        assert!(live.flash.is_empty() && live.next_change().is_none());
        for i in 0..300 {
            live.started(i, (0, 0, 0));
        }
        assert!(live.pending.len() <= 256);
    }
}
