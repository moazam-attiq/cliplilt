//! Paired devices, kept in SQLite. Only a hash of each token is stored.

use std::net::IpAddr;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, Result, Row, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

pub struct Devices {
    db: Mutex<Connection>,
    /// Tells open connections that a device was added, removed or switched.
    changed: watch::Sender<()>,
}

/// A paired computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
}

/// Any paired device, for showing in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// `phone` or `computer`.
    pub kind: String,
    /// UTC, as `YYYY-MM-DD HH:MM:SS`.
    pub paired_at: String,
    /// Whether this computer syncs with it. The other side has its own switch.
    pub enabled: bool,
}

impl Devices {
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Connection::open(path)?;
        upgrade(&mut db)?;
        Ok(Self {
            db: db.into(),
            changed: watch::Sender::new(()),
        })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This device's own ID, made once and then kept.
    pub fn own_id(&self) -> Result<String> {
        let db = self.db();
        db.execute(
            "INSERT OR IGNORE INTO settings (key, value)
             VALUES ('device_id', lower(hex(randomblob(16))))",
            (),
        )?;
        db.query_row(
            "SELECT value FROM settings WHERE key = 'device_id'",
            (),
            |row| row.get(0),
        )
    }

    /// Whether sync is paused on this device. Survives a restart.
    pub fn paused(&self) -> Result<bool> {
        self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE key = 'paused')",
            (),
            |row| row.get(0),
        )
    }

    pub fn set_paused(&self, paused: bool) -> Result<()> {
        self.db().execute(
            if paused {
                "INSERT OR IGNORE INTO settings (key, value) VALUES ('paused', '1')"
            } else {
                "DELETE FROM settings WHERE key = 'paused'"
            },
            (),
        )?;
        Ok(())
    }

    /// Fires after every later change to the list of devices.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Switches sync with one device on or off. Survives a restart.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        self.db().execute(
            "UPDATE devices SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        self.changed.send_replace(());
        Ok(())
    }

    /// If the switch cannot be read, assume it is off.
    pub(crate) fn enabled(&self, id: &str) -> bool {
        self.db()
            .query_row(
                "SELECT enabled FROM devices WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }

    /// The highest copy counter this device has seen.
    pub(crate) fn counter(&self) -> Result<u64> {
        let counter: Option<String> = self
            .db()
            .query_row(
                "SELECT value FROM settings WHERE key = 'counter'",
                (),
                |row| row.get(0),
            )
            .optional()?;
        Ok(counter.and_then(|c| c.parse().ok()).unwrap_or(0))
    }

    pub(crate) fn set_counter(&self, counter: u64) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('counter', ?1)",
            params![counter.to_string()],
        )?;
        Ok(())
    }

    /// Where a paired computer was last reached, in case discovery cannot find it.
    pub(crate) fn address(&self, id: &str) -> Result<Option<String>> {
        let address = self
            .db()
            .query_row(
                "SELECT address FROM devices WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(address.flatten())
    }

    pub(crate) fn set_address(&self, id: &str, address: IpAddr) -> Result<()> {
        self.db().execute(
            "UPDATE devices SET address = ?2 WHERE id = ?1",
            params![id, address.to_string()],
        )?;
        Ok(())
    }

    pub(crate) fn add_phone(&self, token: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO devices (id, name, kind, token_hash)
             VALUES (lower(hex(randomblob(16))), 'iPhone', 'phone', ?1)",
            params![hash(token)],
        )?;
        Ok(())
    }

    /// Trusts a computer. Pairing the same one again replaces its old entry.
    pub(crate) fn add_computer(&self, peer: &Peer, fingerprint: &str) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        change.execute(
            "DELETE FROM devices WHERE kind = 'computer' AND (id = ?1 OR cert_fingerprint = ?2)",
            params![peer.id, fingerprint],
        )?;
        change.execute(
            "INSERT INTO devices (id, name, kind, cert_fingerprint)
             VALUES (?1, ?2, 'computer', ?3)",
            params![peer.id, peer.name, fingerprint],
        )?;
        change.commit()?;
        drop(db);
        self.changed.send_replace(());
        Ok(())
    }

    /// The paired computer that owns this certificate, if any.
    pub(crate) fn computer_with(&self, fingerprint: &str) -> Result<Option<Peer>> {
        self.db()
            .query_row(
                "SELECT id, name FROM devices WHERE cert_fingerprint = ?1",
                params![fingerprint],
                peer_from_row,
            )
            .optional()
    }

    pub fn computers(&self) -> Result<Vec<Peer>> {
        let db = self.db();
        let mut query =
            db.prepare("SELECT id, name FROM devices WHERE kind = 'computer' ORDER BY name")?;
        query.query_map((), peer_from_row)?.collect()
    }

    /// Every paired device, phones first.
    pub fn all(&self) -> Result<Vec<Device>> {
        let db = self.db();
        let mut query = db.prepare(
            "SELECT id, name, kind, paired_at, enabled FROM devices
             ORDER BY kind DESC, name, paired_at",
        )?;
        query
            .query_map((), |row| {
                Ok(Device {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: row.get(2)?,
                    paired_at: row.get(3)?,
                    enabled: row.get(4)?,
                })
            })?
            .collect()
    }

    /// Unpairs a device, which is then refused.
    pub fn remove(&self, id: &str) -> Result<()> {
        self.db()
            .execute("DELETE FROM devices WHERE id = ?1", params![id])?;
        self.changed.send_replace(());
        Ok(())
    }

    /// Whether the phone with this token is switched on, or `None` for an unknown one.
    /// Looks it up by its hash, so timing reveals nothing useful about a real token.
    pub(crate) fn phone_enabled(&self, token: &str) -> Result<Option<bool>> {
        self.db()
            .query_row(
                "SELECT enabled FROM devices WHERE token_hash = ?1",
                params![hash(token)],
                |row| row.get(0),
            )
            .optional()
    }
}

fn peer_from_row(row: &Row) -> Result<Peer> {
    Ok(Peer {
        id: row.get(0)?,
        name: row.get(1)?,
    })
}

/// Milestone 4 stored phones only. Version 1 of the table also holds computers,
/// version 2 remembers their addresses, and version 3 has a switch for each device.
fn upgrade(db: &mut Connection) -> Result<()> {
    let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = change.query_row("PRAGMA user_version", (), |row| row.get(0))?;
    if version == 0 {
        change.execute_batch(
            "CREATE TABLE IF NOT EXISTS devices (
                id INTEGER PRIMARY KEY, name TEXT, kind TEXT, token_hash BLOB, paired_at TEXT
            );
            ALTER TABLE devices RENAME TO old_devices;
            CREATE TABLE devices (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                token_hash BLOB UNIQUE,
                cert_fingerprint TEXT UNIQUE,
                paired_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            INSERT INTO devices (id, name, kind, token_hash, paired_at)
                SELECT lower(hex(randomblob(16))), name, kind, token_hash, paired_at
                FROM old_devices;
            DROP TABLE old_devices;
            CREATE TABLE settings (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
            PRAGMA user_version = 1;",
        )?;
    }
    if version < 2 {
        change.execute_batch(
            "ALTER TABLE devices ADD COLUMN address TEXT;
            PRAGMA user_version = 2;",
        )?;
    }
    if version < 3 {
        change.execute_batch(
            "ALTER TABLE devices ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;
            PRAGMA user_version = 3;",
        )?;
    }
    change.commit()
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
        assert_eq!(devices.phone_enabled("secret-token").unwrap(), Some(true));
        assert_eq!(devices.phone_enabled("secret-toke").unwrap(), None);
        assert_eq!(devices.phone_enabled("").unwrap(), None);

        let file = std::fs::read(&path).unwrap();
        assert!(!file.windows(12).any(|w| w == b"secret-token"));
        drop(devices); // Windows cannot delete an open file.
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_phone_paired_in_milestone_4_stays_paired() {
        let path = std::env::temp_dir().join(format!("cliplilt-old-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE devices (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                token_hash BLOB NOT NULL UNIQUE,
                paired_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .unwrap();
        let insert = "INSERT INTO devices (name, kind, token_hash) VALUES ('iPhone', 'phone', ?1)";
        old.execute(insert, params![hash("old-token")]).unwrap();
        drop(old);

        let mut ids = vec![];
        for _ in 0..2 {
            let devices = Devices::open(&path).unwrap();
            ids.push(devices.own_id().unwrap());
            assert_eq!(devices.paused().unwrap(), ids.len() == 2, "pause is kept");
            devices.set_paused(true).unwrap();
            devices.set_paused(true).unwrap();
            assert_eq!(
                devices.counter().unwrap(),
                if ids.len() == 2 { 7 } else { 0 }
            );
            devices.set_counter(7).unwrap();
            // A switch is on at first, and a change to it is kept.
            let enabled = devices.phone_enabled("old-token").unwrap();
            assert_eq!(enabled, Some(ids.len() == 1));
            let phone = &devices.all().unwrap()[0].id;
            devices.set_enabled(phone, false).unwrap();
            assert_eq!(devices.computers().unwrap(), []);
        }
        assert_eq!(ids[0].len(), 32);
        assert_eq!(ids[0], ids[1], "this device keeps its ID");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn pairing_again_replaces_the_old_entry() {
        let devices = Devices::open(":memory:".as_ref()).unwrap();
        let peer = |name: &str| Peer {
            id: "pc".into(),
            name: name.into(),
        };
        devices.add_phone("phone-token").unwrap();
        devices.add_computer(&peer("Old name"), "aa").unwrap();
        devices.add_computer(&peer("New name"), "bb").unwrap();
        assert_eq!(devices.computers().unwrap(), [peer("New name")]);
        assert_eq!(devices.computer_with("aa").unwrap(), None);
        assert_eq!(devices.computer_with("bb").unwrap(), Some(peer("New name")));

        devices.remove("pc").unwrap();
        assert_eq!(devices.computer_with("bb").unwrap(), None);
        assert_eq!(devices.phone_enabled("phone-token").unwrap(), Some(true));
        assert!(!devices.enabled("pc"), "an unknown device counts as off");
    }
}
