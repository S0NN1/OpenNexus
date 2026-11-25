//! obs-websocket 5 (built into OBS 28 and later). Watch sources: `streaming`, `recording` and
//! `muted:<input>` (`true`/`false`), and `scene` (the program scene's name).

use std::collections::{HashMap, HashSet};

use base64::Engine;
use opennexus_core::{Action, ObsCommand};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::worker::{Adapter, BrowseReply, Ctx, Ran, TICK};
use crate::ws::Ws;
use crate::{Browse, CONNECT_TIMEOUT, Item};

/// obs-websocket `EventSubscription` bits: Scenes, Inputs, Outputs.
const EVENTS: u32 = 4 | 8 | 64;
/// obs-websocket's close code for a wrong password, found in the text of [`Ws::recv`]'s error.
const AUTH_FAILED: &str = "4009";

pub(crate) fn auth(password: &str, salt: &str, challenge: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD;
    let secret = b64.encode(Sha256::digest(format!("{password}{salt}")));
    b64.encode(Sha256::digest(format!("{secret}{challenge}")))
}

pub(crate) fn login(url: &str, insecure: bool, password: Option<&str>) -> Result<(Ws, String), String> {
    let mut ws = Ws::connect(url, &[], insecure, CONNECT_TIMEOUT)?;
    let hello = ws.recv_json(CONNECT_TIMEOUT)?;
    if hello["op"] != 0 {
        return Err("this is not OBS's WebSocket server".into());
    }
    let d = &hello["d"];
    let version = d["obsWebSocketVersion"].as_str().unwrap_or("5").to_string();
    let mut identify = json!({"op": 1, "d": {"rpcVersion": 1, "eventSubscriptions": EVENTS}});
    if let Some(a) = d.get("authentication") {
        let pw = password.ok_or("OBS asks for a password: add it to the connection")?;
        let salt = a["salt"].as_str().unwrap_or_default();
        let challenge = a["challenge"].as_str().unwrap_or_default();
        identify["d"]["authentication"] = json!(auth(pw, salt, challenge));
    }
    ws.send(&identify.to_string())?;
    match ws.recv_json(CONNECT_TIMEOUT) {
        Ok(v) if v["op"] == 2 => Ok((ws, format!("OBS WebSocket {version}"))),
        Ok(_) => Err("unexpected answer from OBS".into()),
        Err(e) if e.contains(AUTH_FAILED) => Err("OBS refused the password".into()),
        Err(e) => Err(e),
    }
}

enum Pending {
    Action(u64),
    Browse(Browse, BrowseReply),
    /// Fills the watch source of this name.
    State(String),
}

pub(crate) struct Obs {
    ws: Ws,
    next: u64,
    pending: HashMap<String, Pending>,
    state: HashMap<String, String>,
    asked: HashSet<String>,
}

impl Obs {
    fn request(&mut self, kind: &str, data: Value, p: Pending) -> Result<(), String> {
        self.next += 1;
        let id = format!("n{}", self.next);
        let msg = json!({"op": 6, "d": {"requestType": kind, "requestId": id, "requestData": data}});
        if let Err(e) = self.ws.send(&msg.to_string()) {
            // Never sent, so `lost` won't answer it. An action needs nothing here: `Ran::Broken` answers it.
            if let Pending::Browse(_, reply) = p {
                let _ = reply.send(Err(e.clone()));
            }
            return Err(e);
        }
        self.pending.insert(id, p);
        Ok(())
    }

    fn set(&mut self, ctx: &Ctx, key: String, value: String) {
        self.state.insert(key, value);
        self.show(ctx);
    }

    fn show(&self, ctx: &Ctx) {
        ctx.update_watches(|w| self.state.get(&w.source).cloned());
    }

    fn handle(&mut self, ctx: &Ctx, v: Value) {
        let d = &v["d"];
        match v["op"].as_u64() {
            // RequestResponse
            Some(7) => {
                let Some(p) = d["requestId"].as_str().and_then(|id| self.pending.remove(id)) else {
                    return;
                };
                let status = &d["requestStatus"];
                let ok = status["result"].as_bool().unwrap_or(false);
                let err = || {
                    status["comment"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("OBS error {}", status["code"]))
                };
                let data = &d["responseData"];
                match p {
                    Pending::Action(t) => ctx.done(t, if ok { Ok(()) } else { Err(err()) }),
                    Pending::Browse(kind, tx) => {
                        let r = if !ok {
                            Err(err())
                        } else if kind == Browse::ObsScenes {
                            // OBS lists scenes bottom first; show them as its scene list does.
                            let mut items = names(&data["scenes"], "sceneName");
                            items.reverse();
                            Ok(items)
                        } else {
                            Ok(names(&data["inputs"], "inputName"))
                        };
                        let _ = tx.send(r);
                    }
                    Pending::State(key) if ok => {
                        let value = match key.as_str() {
                            "streaming" | "recording" => {
                                data["outputActive"].as_bool().map(|b| b.to_string())
                            }
                            "scene" => data["currentProgramSceneName"]
                                .as_str()
                                .or(data["sceneName"].as_str())
                                .map(str::to_string),
                            _ => data["inputMuted"].as_bool().map(|b| b.to_string()),
                        };
                        if let Some(value) = value {
                            self.set(ctx, key, value);
                        }
                    }
                    Pending::State(_) => {}
                }
            }
            // Event.
            Some(5) => {
                let e = &d["eventData"];
                match d["eventType"].as_str().unwrap_or_default() {
                    "CurrentProgramSceneChanged" => {
                        if let Some(s) = e["sceneName"].as_str() {
                            self.set(ctx, "scene".into(), s.into());
                        }
                    }
                    "StreamStateChanged" => {
                        if let Some(b) = e["outputActive"].as_bool() {
                            self.set(ctx, "streaming".into(), b.to_string());
                        }
                    }
                    "RecordStateChanged" => {
                        if let Some(b) = e["outputActive"].as_bool() {
                            self.set(ctx, "recording".into(), b.to_string());
                        }
                    }
                    "InputMuteStateChanged" => {
                        if let (Some(n), Some(b)) = (e["inputName"].as_str(), e["inputMuted"].as_bool()) {
                            self.set(ctx, format!("muted:{n}"), b.to_string());
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn names(list: &Value, key: &str) -> Vec<Item> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x[key].as_str())
        .map(|n| Item {
            value: n.to_string(),
            label: n.to_string(),
        })
        .collect()
}

pub(crate) fn request_for(command: ObsCommand, target: &str) -> (&'static str, Value) {
    match command {
        ObsCommand::Scene => ("SetCurrentProgramScene", json!({"sceneName": target})),
        ObsCommand::ToggleStream => ("ToggleStream", json!({})),
        ObsCommand::ToggleRecord => ("ToggleRecord", json!({})),
        ObsCommand::ToggleMute => ("ToggleInputMute", json!({"inputName": target})),
        ObsCommand::SaveReplay => ("SaveReplayBuffer", json!({})),
    }
}

impl Adapter for Obs {
    fn connect(ctx: &Ctx, secret: Option<String>) -> Result<(Self, Option<String>), String> {
        let (ws, detail) = login(&ctx.conn.url, ctx.conn.insecure, secret.as_deref())?;
        let obs = Self {
            ws,
            next: 0,
            pending: HashMap::new(),
            state: HashMap::new(),
            asked: HashSet::new(),
        };
        Ok((obs, Some(detail)))
    }

    fn start(&mut self, ctx: &Ctx) -> Result<(), String> {
        self.request("GetStreamStatus", json!({}), Pending::State("streaming".into()))?;
        self.request("GetRecordStatus", json!({}), Pending::State("recording".into()))?;
        self.request(
            "GetCurrentProgramScene",
            json!({}),
            Pending::State("scene".into()),
        )?;
        self.resync(ctx)
    }

    fn run(&mut self, _: &Ctx, ticket: u64, action: Action) -> Ran {
        let Action::Obs { command, target, .. } = action else {
            return Ran::Done(Err("not an OBS action".into()));
        };
        if matches!(command, ObsCommand::Scene | ObsCommand::ToggleMute) && target.is_empty() {
            return Ran::Done(Err("pick a scene or input first".into()));
        }
        let (kind, data) = request_for(command, &target);
        match self.request(kind, data, Pending::Action(ticket)) {
            Ok(()) => Ran::Waiting,
            Err(e) => Ran::Broken(e),
        }
    }

    fn browse(&mut self, what: Browse, reply: BrowseReply) -> Result<(), String> {
        let request = match what {
            Browse::ObsScenes => "GetSceneList",
            Browse::ObsInputs => "GetInputList",
            Browse::HaEntities | Browse::HaServices => {
                let _ = reply.send(Err("OBS has scenes and inputs only".into()));
                return Ok(());
            }
        };
        self.request(request, json!({}), Pending::Browse(what, reply))
    }

    fn resync(&mut self, ctx: &Ctx) -> Result<(), String> {
        for w in ctx.watches() {
            if let Some(input) = w.source.strip_prefix("muted:")
                && self.asked.insert(w.source.clone())
            {
                self.request(
                    "GetInputMute",
                    json!({"inputName": input}),
                    Pending::State(w.source.clone()),
                )?;
            }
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
                Pending::State(_) => {}
            }
        }
    }

    fn close(&mut self) {
        self.ws.close();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn auth_matches_the_protocol_example() {
        // From the obs-websocket protocol docs' worked example.
        assert_eq!(
            super::auth(
                "supersecretpassword",
                "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
                "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY="
            ),
            "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
        );
    }
}
