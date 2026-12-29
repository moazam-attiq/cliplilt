//! Paired devices, kept in SQLite. Only a hash of each token is stored.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use rusqlite::{Connection, Result, params};
use sha2::{Digest, Sha256};

pub struct Devices(Mutex<Connection>);

impl Devices {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute(
            "CREATE TABLE IF NOT EXISTS devices (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                token_hash BLOB NOT NULL UNIQUE,
                paired_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
            (),
        )?;
        Ok(Self(Mutex::new(db)))
    }

    pub(crate) fn add_phone(&self, token: &str) -> Result<()> {
        let db = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        db.execute(
            "INSERT INTO devices (name, kind, token_hash) VALUES ('iPhone', 'phone', ?1)",
            params![hash(token)],
        )?;
        Ok(())
    }

    /// Looks the token up by its hash, so timing reveals nothing useful about a real token.
    pub(crate) fn knows(&self, token: &str) -> Result<bool> {
        let db = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        db.query_row(
            "SELECT EXISTS (SELECT 1 FROM devices WHERE token_hash = ?1)",
            params![hash(token)],
            |row| row.get(0),
        )
    }
}

/// Tokens are 192 random bits, so a plain hash cannot be reversed by guessing.
fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_survive_a_restart_and_tokens_are_not_stored() {
        let path = std::env::temp_dir().join(format!("cliplilt-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Devices::open(&path)
            .unwrap()
            .add_phone("secret-token")
            .unwrap();

        let devices = Devices::open(&path).unwrap();
        assert!(devices.knows("secret-token").unwrap());
        assert!(!devices.knows("secret-toke").unwrap());
        assert!(!devices.knows("").unwrap());

        let file = std::fs::read(&path).unwrap();
        assert!(!file.windows(12).any(|w| w == b"secret-token"));
        std::fs::remove_file(&path).unwrap();
    }
}
