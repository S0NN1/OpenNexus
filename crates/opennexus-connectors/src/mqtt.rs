//! QoS 0 both ways: the strip shows the latest value and buttons fire and forget, so nothing
//! needs storing for redelivery.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use opennexus_core::{Action, Connection};
use rumqttc::{
    Client, ConnectReturnCode, ConnectionError, Event, MqttOptions, Packet, QoS, RecvTimeoutError,
};

use crate::worker::{Adapter, BrowseReply, Ctx, Ran};
use crate::{Browse, CONNECT_TIMEOUT, value};

pub(crate) fn host_port(s: &str, default: u16) -> Result<(String, u16), String> {
    let s = s.rsplit_once('@').map_or(s, |(_, h)| h);
    if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or("bad address")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().map_err(|_| format!("bad port {p:?}"))?,
            None => default,
        };
        return Ok((h.to_string(), port));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Ok((h.to_string(), p.parse().map_err(|_| format!("bad port {p:?}"))?)),
        None => Ok((s.to_string(), default)),
    }
}

fn options(conn: &Connection, secret: Option<&str>) -> Result<MqttOptions, String> {
    let (scheme, rest) = conn.url.split_once("://").ok_or("bad address")?;
    let tls = scheme.eq_ignore_ascii_case("mqtts");
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = host_port(hostport, if tls { 8883 } else { 1883 })?;
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    // At most 23 characters: MQTT 3.1.1 §3.1.3.1 lets brokers refuse longer ids. Unique,
    // because a broker drops the older of two clients with the same id.
    let id = format!(
        "opennexus-{:08x}",
        (std::process::id() as u64)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos() as u64)
            ) as u32
    );
    let mut o = MqttOptions::new(id, host, port);
    o.set_keep_alive(Duration::from_secs(30));
    o.set_clean_session(true);
    o.set_max_packet_size(1 << 20, 1 << 20);
    if !conn.username.is_empty() {
        o.set_credentials(conn.username.clone(), secret.unwrap_or("").to_string());
    }
    if tls {
        o.set_transport(rumqttc::Transport::tls_with_config(
            rumqttc::TlsConfiguration::Rustls(crate::tls::client_config(conn.insecure)),
        ));
    }
    Ok(o)
}

fn describe(e: &ConnectionError) -> String {
    match e {
        ConnectionError::ConnectionRefused(code) => refused(*code),
        ConnectionError::Io(e) => match e.kind() {
            std::io::ErrorKind::ConnectionRefused => "connection refused (is the broker running?)".into(),
            _ => crate::ws::describe_io(e),
        },
        ConnectionError::NetworkTimeout => "no answer from the broker".into(),
        e => e.to_string(),
    }
}

fn refused(code: ConnectReturnCode) -> String {
    match code {
        ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized => {
            "the broker refused the user name or password".into()
        }
        c => format!("the broker refused the connection ({c:?})"),
    }
}

fn send(client: &Client, topic: &str, payload: Vec<u8>, retain: bool) -> Result<(), String> {
    if !value::valid_topic(topic) {
        return Err(format!("invalid topic {topic:?}"));
    }
    client
        .try_publish(topic, QoS::AtMostOnce, retain, payload)
        .map_err(|e| e.to_string())
}

fn sync(client: &Client, ctx: &Ctx, subscribed: &mut BTreeSet<String>) {
    let want = ctx.inner().map(|i| i.mqtt_filters(ctx.name)).unwrap_or_default();
    for (f, new) in &want {
        if (*new || !subscribed.contains(f))
            && let Err(e) = client.try_subscribe(f.as_str(), QoS::AtMostOnce)
        {
            log::warn!("connection {}: subscribe {f}: {e}", ctx.name);
        }
    }
    for f in subscribed.iter().filter(|f| !want.contains_key(*f)) {
        let _ = client.try_unsubscribe(f.as_str());
    }
    *subscribed = want.into_keys().collect();
}

/// rumqttc connects and logs in as it is polled, so commands arrive while that is still
/// under way.
pub(crate) struct Mqtt {
    client: Client,
    connection: rumqttc::Connection,
    subscribed: BTreeSet<String>,
    /// When to give up on the login; None once the broker has accepted it.
    deadline: Option<Instant>,
}

impl Adapter for Mqtt {
    fn connect(ctx: &Ctx, secret: Option<String>) -> Result<(Self, Option<String>), String> {
        let (client, connection) = Client::new(options(ctx.conn, secret.as_deref())?, 64);
        let mqtt = Self {
            client,
            connection,
            subscribed: BTreeSet::new(),
            deadline: Some(Instant::now() + CONNECT_TIMEOUT * 2),
        };
        Ok((mqtt, None))
    }

    fn run(&mut self, _: &Ctx, _: u64, action: Action) -> Ran {
        let Action::Mqtt {
            topic,
            payload,
            retain,
            ..
        } = action
        else {
            return Ran::Done(Err("not an MQTT action".into()));
        };
        Ran::Done(send(&self.client, &topic, payload.into_bytes(), retain))
    }

    fn browse(&mut self, _: Browse, reply: BrowseReply) -> Result<(), String> {
        let _ = reply.send(Err("an MQTT connection has nothing to list".into()));
        Ok(())
    }

    fn resync(&mut self, ctx: &Ctx) -> Result<(), String> {
        sync(&self.client, ctx, &mut self.subscribed);
        Ok(())
    }

    fn publish(&mut self, ctx: &Ctx, topic: &str, payload: Vec<u8>, retain: bool) {
        if let Err(e) = send(&self.client, topic, payload, retain) {
            log::debug!("connection {}: publish: {e}", ctx.name);
        }
    }

    fn poll(&mut self, ctx: &Ctx) -> Result<Option<String>, String> {
        match self.connection.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(Event::Incoming(Packet::ConnAck(ack)))) => {
                if ack.code != ConnectReturnCode::Success {
                    return Err(refused(ack.code));
                }
                self.deadline = None;
                self.subscribed.clear();
                if let Some(i) = ctx.inner() {
                    i.mqtt_connected(ctx.name);
                }
                return Ok(Some("connected".into()));
            }
            Ok(Ok(Event::Incoming(Packet::Publish(p)))) => {
                if let Some(i) = ctx.inner() {
                    i.mqtt_message(ctx.name, &p.topic, &p.payload, p.retain);
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => return Err(describe(&e)),
            Err(RecvTimeoutError::Timeout) => {
                if self.deadline.is_some_and(|d| Instant::now() > d) {
                    return Err("no answer from the broker".into());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err("closed".into()),
        }
        Ok(None)
    }

    fn close(&mut self) {
        let _ = self.client.try_disconnect();
    }
}

pub(crate) fn test(conn: &Connection, secret: Option<&str>) -> Result<String, String> {
    let (client, mut connection) = Client::new(options(conn, secret)?, 8);
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let r = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break Err("no answer from the broker".to_string());
        }
        match connection.recv_timeout(left) {
            Ok(Ok(Event::Incoming(Packet::ConnAck(ack)))) => {
                break if ack.code == ConnectReturnCode::Success {
                    Ok("the broker accepted the connection".to_string())
                } else {
                    Err(refused(ack.code))
                };
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => break Err(describe(&e)),
            Err(_) => break Err("no answer from the broker".into()),
        }
    };
    let _ = client.try_disconnect();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_ports() {
        assert_eq!(host_port("h", 1883).unwrap(), ("h".into(), 1883));
        assert_eq!(host_port("h:1", 1883).unwrap(), ("h".into(), 1));
        assert_eq!(host_port("u:p@h:2", 1883).unwrap(), ("h".into(), 2));
        assert_eq!(host_port("[::1]:3", 1883).unwrap(), ("::1".into(), 3));
        assert_eq!(host_port("[::1]", 1883).unwrap(), ("::1".into(), 1883));
        assert!(host_port("h:x", 1).is_err());
    }
}
