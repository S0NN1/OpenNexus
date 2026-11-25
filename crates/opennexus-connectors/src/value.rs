/// An empty `pointer` gives all of `raw`, trimmed, JSON or not. None when `raw` is not JSON, or
/// has nothing or null at the pointer.
pub fn extract(raw: &str, pointer: &str) -> Option<String> {
    if pointer.is_empty() {
        return Some(raw.trim().to_string());
    }
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    json_text(v.pointer(pointer)?)
}

pub fn json_text(v: &serde_json::Value) -> Option<String> {
    Some(match v {
        serde_json::Value::Null => return None,
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        other => other.to_string(),
    })
}

pub fn topic_matches(filter: &str, topic: &str) -> bool {
    // MQTT 3.1.1 §4.7.2: a leading wildcard doesn't match topics starting with '$' (broker internals).
    if topic.starts_with('$') && (filter.starts_with('+') || filter.starts_with('#')) {
        return false;
    }
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub fn valid_filter(filter: &str) -> bool {
    if filter.is_empty() || filter.contains('\0') {
        return false;
    }
    let levels: Vec<&str> = filter.split('/').collect();
    levels.iter().enumerate().all(|(i, l)| match *l {
        "#" => i == levels.len() - 1,
        "+" => true,
        l => !l.contains('#') && !l.contains('+'),
    })
}

pub fn valid_topic(topic: &str) -> bool {
    !topic.is_empty() && !topic.contains(['#', '+', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers() {
        let j = r#"{"main":{"temp":21.5,"name":"Kitchen","on":true,"none":null},"list":[1,2]}"#;
        assert_eq!(extract(j, "/main/temp").as_deref(), Some("21.5"));
        assert_eq!(extract(j, "/main/name").as_deref(), Some("Kitchen"));
        assert_eq!(extract(j, "/main/on").as_deref(), Some("true"));
        assert_eq!(extract(j, "/list").as_deref(), Some("[1,2]"));
        assert_eq!(extract(j, "/list/1").as_deref(), Some("2"));
        assert_eq!(extract(j, "/main/none"), None);
        assert_eq!(extract(j, "/nope"), None);
        assert_eq!(extract(" ON \n", "").as_deref(), Some("ON"));
        assert_eq!(extract("not json", "/a"), None);
    }

    #[test]
    fn topics() {
        assert!(topic_matches("home/+/temp", "home/kitchen/temp"));
        assert!(!topic_matches("home/+/temp", "home/kitchen/hum"));
        assert!(topic_matches("home/#", "home"));
        assert!(topic_matches("home/#", "home/a/b"));
        assert!(topic_matches("#", "anything/at/all"));
        assert!(!topic_matches("#", "$SYS/broker"));
        assert!(topic_matches("$SYS/#", "$SYS/broker"));
        assert!(topic_matches("a/b", "a/b"));
        assert!(!topic_matches("a/b", "a/b/c"));
        assert!(!topic_matches("a/b/c", "a/b"));
        assert!(valid_filter("a/+/#") && !valid_filter("a/#/b") && !valid_filter("a/b#"));
        assert!(valid_topic("a/b") && !valid_topic("a/+") && !valid_topic(""));
    }
}
