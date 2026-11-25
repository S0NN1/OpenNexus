//! Home Assistant's WebSocket API. A watch's source is an entity id; its value is the
//! entity's state, or the part of the state object its pointer names (`/attributes/temperature`).

use std::collections::{HashMap, HashSet};

use opennexus_core::Action;
use serde_json::{Value, json};

use crate::value::json_text;
use crate::worker::{Adapter, BrowseReply, Ctx, Ran, TICK};
use crate::ws::Ws;
use crate::{Browse, CONNECT_TIMEOUT, Item};

pub(crate) fn websocket_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let ws = if let Some(r) = base.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = base.strip_prefix("http://") {
        format!("ws://{r}")
    } else {
        base.to_string()
    };
    format!("{ws}/api/websocket")
}

pub(crate) fn login(url: &str, insecure: bool, token: &str) -> Result<(Ws, String), String> {
    let mut ws = Ws::connect(url, &[], insecure, CONNECT_TIMEOUT)?;
    let first = ws.recv_json(CONNECT_TIMEOUT)?;
    if first["type"] != "auth_required" {
        return Err("this is not Home Assistant".into());
    }
    ws.send(&json!({"type": "auth", "access_token": token}).to_string())?;
    let r = ws.recv_json(CONNECT_TIMEOUT)?;
    match r["type"].as_str() {
        Some("auth_ok") => Ok((
            ws,
            format!("Home Assistant {}", r["ha_version"].as_str().unwrap_or(""))
                .trim()
                .to_string(),
        )),
        Some("auth_invalid") => Err("Home Assistant refused the access token".into()),
        _ => Err("unexpected answer from Home Assistant".into()),
    }
}

pub(crate) fn state_value(state: &Value, pointer: &str) -> Option<String> {
    let p = if pointer.is_empty() { "/state" } else { pointer };
    state.pointer(p).and_then(json_text)
}

enum Pending {
    Action(u64),
    Browse(Browse, BrowseReply),
    States,
    Ignore,
}

pub(crate) struct Ha {
    ws: Ws,
    next: u64,
    pending: HashMap<u64, Pending>,
    states: HashMap<String, Value>,
    watched: HashSet<String>,
}

impl Ha {
    fn send(&mut self, mut msg: Value, p: Pending) -> Result<(), String> {
        self.next += 1;
        msg["id"] = json!(self.next);
        if let Err(e) = self.ws.send(&msg.to_string()) {
            // Never sent, so `lost` won't answer it. An action needs nothing here: `Ran::Broken` answers it.
            if let Pending::Browse(_, reply) = p {
                let _ = reply.send(Err(e.clone()));
            }
            return Err(e);
        }
        self.pending.insert(self.next, p);
        Ok(())
    }

    fn show(&self, ctx: &Ctx) {
        ctx.update_watches(|w| {
            self.states
                .get(&w.source)
                .and_then(|s| state_value(s, &w.pointer))
        });
    }

    fn handle(&mut self, ctx: &Ctx, v: Value) {
        match v["type"].as_str() {
            Some("result") => {
                let Some(p) = v["id"].as_u64().and_then(|id| self.pending.remove(&id)) else {
                    return;
                };
                let ok = v["success"].as_bool().unwrap_or(false);
                let err = || {
                    v["error"]["message"]
                        .as_str()
                        .unwrap_or("Home Assistant refused the request")
                        .to_string()
                };
                let result = &v["result"];
                match p {
                    Pending::Action(t) => ctx.done(t, if ok { Ok(()) } else { Err(err()) }),
                    Pending::Browse(kind, tx) => {
                        let r = if !ok {
                            Err(err())
                        } else if kind == Browse::HaEntities {
                            let mut items: Vec<Item> = result
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|s| {
                                    let id = s["entity_id"].as_str()?;
                                    let name = s["attributes"]["friendly_name"].as_str().unwrap_or(id);
                                    Some(Item {
                                        value: id.to_string(),
                                        label: format!("{name} ({id})"),
                                    })
                                })
                                .collect();
                            items.sort_by(|a, b| a.value.cmp(&b.value));
                            Ok(items)
                        } else {
                            let mut items = Vec::new();
                            for (domain, services) in result.as_object().into_iter().flatten() {
                                for (service, info) in services.as_object().into_iter().flatten() {
                                    let id = format!("{domain}.{service}");
                                    let label = match info["name"].as_str() {
                                        Some(n) if !n.is_empty() => format!("{n} ({id})"),
                                        _ => id.clone(),
                                    };
                                    items.push(Item { value: id, label });
                                }
                            }
                            items.sort_by(|a, b| a.value.cmp(&b.value));
                            Ok(items)
                        };
                        let _ = tx.send(r);
                    }
                    Pending::States if ok => {
                        for s in result.as_array().into_iter().flatten() {
                            if let Some(id) = s["entity_id"].as_str()
                                && self.watched.contains(id)
                            {
                                self.states.insert(id.to_string(), s.clone());
                            }
                        }
                        self.show(ctx);
                    }
                    Pending::States | Pending::Ignore => {}
                }
            }
            Some("event") => {
                let data = &v["event"]["data"];
                if let Some(id) = data["entity_id"].as_str()
                    && self.watched.contains(id)
                {
                    let new = &data["new_state"];
                    if new.is_null() {
                        self.states.remove(id);
                    } else {
                        self.states.insert(id.to_string(), new.clone());
                    }
                    self.show(ctx);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn call_service(service: &str, entity: &str, data: &str) -> Result<Value, String> {
    let (domain, name) = service
        .trim()
        .split_once('.')
        .filter(|(d, s)| !d.is_empty() && !s.is_empty())
        .ok_or_else(|| format!("{service:?} is not a service (use domain.service, e.g. light.toggle)"))?;
    let service_data: Value = if data.trim().is_empty() {
        json!({})
    } else {
        let v: Value = serde_json::from_str(data).map_err(|e| format!("service data is not JSON: {e}"))?;
        if !v.is_object() {
            return Err("service data must be a JSON object".into());
        }
        v
    };
    let mut msg =
        json!({"type": "call_service", "domain": domain, "service": name, "service_data": service_data});
    if !entity.trim().is_empty() {
        msg["target"] = json!({"entity_id": entity.trim()});
    }
    Ok(msg)
}

impl Adapter for Ha {
    fn connect(ctx: &Ctx, secret: Option<String>) -> Result<(Self, Option<String>), String> {
        let token = secret.ok_or("no access token saved")?;
        let (ws, detail) = login(&websocket_url(&ctx.conn.url), ctx.conn.insecure, &token)?;
        let ha = Self {
            ws,
            next: 0,
            pending: HashMap::new(),
            states: HashMap::new(),
            watched: HashSet::new(),
        };
        Ok((ha, Some(detail)))
    }

    fn start(&mut self, ctx: &Ctx) -> Result<(), String> {
        self.send(
            json!({"type": "subscribe_events", "event_type": "state_changed"}),
            Pending::Ignore,
        )?;
        self.resync(ctx)
    }

    fn run(&mut self, _: &Ctx, ticket: u64, action: Action) -> Ran {
        let Action::HomeAssistant {
            service,
            entity,
            data,
            ..
        } = action
        else {
            return Ran::Done(Err("not a Home Assistant action".into()));
        };
        let msg = match call_service(&service, &entity, &data) {
            Ok(msg) => msg,
            Err(e) => return Ran::Done(Err(e)),
        };
        match self.send(msg, Pending::Action(ticket)) {
            Ok(()) => Ran::Waiting,
            Err(e) => Ran::Broken(e),
        }
    }

    fn browse(&mut self, what: Browse, reply: BrowseReply) -> Result<(), String> {
        let request = match what {
            Browse::HaEntities => "get_states",
            Browse::HaServices => "get_services",
            Browse::ObsScenes | Browse::ObsInputs => {
                let _ = reply.send(Err("Home Assistant has entities and services only".into()));
                return Ok(());
            }
        };
        self.send(json!({"type": request}), Pending::Browse(what, reply))
    }

    fn resync(&mut self, ctx: &Ctx) -> Result<(), String> {
        let now: HashSet<String> = ctx
            .watches()
            .into_iter()
            .map(|w| w.source)
            .filter(|s| !s.is_empty())
            .collect();
        let new = now.difference(&self.watched).next().is_some();
        self.watched = now;
        if new {
            self.send(json!({"type": "get_states"}), Pending::States)?;
        }
        self.show(ctx);
        Ok(())
    }

    fn poll(&mut self, ctx: &Ctx) -> Result<Option<String>, String> {
        if let Some(text) = self.ws.recv(TICK)?
            && let Ok(v) = serde_json::from_str(&text)
        {
            self.handle(ctx, v);
        }
        Ok(None)
    }

    fn lost(&mut self, ctx: &Ctx, why: &str) {
        for (_, p) in self.pending.drain() {
            match p {
                Pending::Action(t) => ctx.done(t, Err(why.to_string())),
                Pending::Browse(_, tx) => {
                    let _ = tx.send(Err(why.to_string()));
                }
                Pending::States | Pending::Ignore => {}
            }
        }
    }

    fn close(&mut self) {
        self.ws.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_messages() {
        assert_eq!(
            websocket_url("http://homeassistant.local:8123/"),
            "ws://homeassistant.local:8123/api/websocket"
        );
        assert_eq!(websocket_url("https://h"), "wss://h/api/websocket");
        let m = call_service("light.turn_on", "light.desk", r#"{"brightness_pct": 40}"#).unwrap();
        assert_eq!(m["domain"], "light");
        assert_eq!(m["service"], "turn_on");
        assert_eq!(m["target"]["entity_id"], "light.desk");
        assert_eq!(m["service_data"]["brightness_pct"], 40);
        assert!(call_service("toggle", "", "").is_err());
        assert!(call_service("a.b", "", "[1]").is_err());
        let s = json!({"state": "on", "attributes": {"temperature": 21.5}});
        assert_eq!(state_value(&s, "").as_deref(), Some("on"));
        assert_eq!(
            state_value(&s, "/attributes/temperature").as_deref(),
            Some("21.5")
        );
    }
}
