//! Passwords and tokens live in the OS keychain (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux), never in a file.

use std::collections::HashMap;
use std::sync::Mutex;

pub trait Secrets: Send + Sync + std::fmt::Debug {
    fn get(&self, connection: &str) -> Result<Option<String>, String>;
    /// `None` forgets it.
    fn set(&self, connection: &str, secret: Option<&str>) -> Result<(), String>;
}

pub const SERVICE: &str = "OpenNexus";

#[derive(Debug, Default)]
pub struct Keychain;

fn entry(connection: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("connection:{connection}")).map_err(|e| e.to_string())
}

impl Secrets for Keychain {
    fn get(&self, connection: &str) -> Result<Option<String>, String> {
        match entry(connection)?.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("keychain: {e}")),
        }
    }

    fn set(&self, connection: &str, secret: Option<&str>) -> Result<(), String> {
        let e = entry(connection)?;
        match secret {
            Some(s) => e.set_password(s).map_err(|e| format!("keychain: {e}")),
            None => match e.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(format!("keychain: {e}")),
            },
        }
    }
}

#[derive(Debug, Default)]
pub struct Memory(Mutex<HashMap<String, String>>);

impl Memory {
    pub fn with(pairs: &[(&str, &str)]) -> Self {
        Self(Mutex::new(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        ))
    }
}

impl Secrets for Memory {
    fn get(&self, connection: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().map_err(|e| e.to_string())?.get(connection).cloned())
    }

    fn set(&self, connection: &str, secret: Option<&str>) -> Result<(), String> {
        let mut m = self.0.lock().map_err(|e| e.to_string())?;
        match secret {
            Some(s) => m.insert(connection.to_string(), s.to_string()),
            None => m.remove(connection),
        };
        Ok(())
    }
}
