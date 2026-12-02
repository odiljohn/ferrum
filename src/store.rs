use std::{env, fs, os::unix::fs::DirBuilderExt, path::PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

const KEYCHAIN_SERVICE: &str = "app.ferrum.ssh";

#[derive(Clone)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub fingerprint: String,
    pub key_path: String,
    pub credential_id: Option<String>,
}

impl Profile {
    pub fn address(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == 22 {
            format!("{}@{host}", self.user)
        } else {
            format!("{}@{host}:{}", self.user, self.port)
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Recipe {
    pub directory: String,
    pub build: String,
    pub migrate: String,
    pub restart: String,
}

pub struct Store(Connection);

impl Store {
    pub fn open() -> Result<Self> {
        let directory = match env::var_os("FERRUM_DATA_DIR").filter(|path| !path.is_empty()) {
            Some(path) => PathBuf::from(path),
            None => PathBuf::from(env::var_os("HOME").context("HOME is unavailable")?)
                .join("Library/Application Support/Ferrum"),
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)?;
        Self::initialize(Connection::open(directory.join("ferrum.sqlite3"))?)
    }

    fn initialize(db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS profiles (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, group_name TEXT NOT NULL,
                host TEXT NOT NULL, port INTEGER NOT NULL CHECK(port BETWEEN 1 AND 65535),
                username TEXT NOT NULL, fingerprint TEXT NOT NULL, key_path TEXT NOT NULL,
                credential_id TEXT
             );
             CREATE TABLE IF NOT EXISTS recipes (
                profile_id TEXT PRIMARY KEY REFERENCES profiles(id) ON DELETE CASCADE,
                payload TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS retired_credentials (id TEXT PRIMARY KEY);",
        )?;
        Ok(Self(db))
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut stmt = self.0.prepare(
            "SELECT id, name, group_name, host, port, username, fingerprint, key_path, credential_id
             FROM profiles ORDER BY group_name COLLATE NOCASE, name COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Profile {
                id: row.get(0)?,
                name: row.get(1)?,
                group: row.get(2)?,
                host: row.get(3)?,
                port: row.get(4)?,
                user: row.get(5)?,
                fingerprint: row.get(6)?,
                key_path: row.get(7)?,
                credential_id: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn save(&mut self, profile: &Profile, secret: Zeroizing<String>) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old_id: Option<String> = tx
            .query_row(
                "SELECT credential_id FROM profiles WHERE id = ?1",
                [&profile.id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let new_id = if secret.is_empty() {
            if let Some(saved) = &profile.credential_id {
                anyhow::ensure!(
                    old_id.as_ref() == Some(saved),
                    "The saved credentials were changed in another window"
                );
            }
            profile.credential_id.clone()
        } else {
            Some(Uuid::new_v4().to_string())
        };
        if let Some(old) = old_id.as_ref().filter(|_| old_id != new_id) {
            tx.execute(
                "INSERT OR IGNORE INTO retired_credentials VALUES (?1)",
                [old],
            )?;
        }
        tx.execute(
            "INSERT INTO profiles VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, group_name=excluded.group_name,
             host=excluded.host, port=excluded.port, username=excluded.username,
             fingerprint=CASE WHEN profiles.host=excluded.host AND profiles.port=excluded.port
                              THEN profiles.fingerprint ELSE '' END,
             key_path=excluded.key_path,
             credential_id=excluded.credential_id",
            params![
                profile.id,
                profile.name,
                profile.group,
                profile.host,
                profile.port,
                profile.user,
                profile.fingerprint,
                profile.key_path,
                new_id
            ],
        )?;
        let added = new_id.as_ref().filter(|_| new_id != old_id);
        if let Some(id) = added {
            set_generic_password(KEYCHAIN_SERVICE, id, secret.as_bytes())
                .context("Could not save credentials to macOS Keychain")?;
        }
        if let Err(error) = tx.commit() {
            if let Some(id) = added {
                let _ = delete_generic_password(KEYCHAIN_SERVICE, id);
            }
            return Err(error.into());
        }
        self.reap_credentials();
        Ok(())
    }

    pub fn update_host_key(&self, profile: &Profile, fingerprint: &str) -> Result<Vec<Profile>> {
        let updated = self.0.execute(
            "UPDATE profiles SET fingerprint = ?1
             WHERE id = ?2 AND host = ?3 AND port = ?4 AND fingerprint = ?5",
            params![
                fingerprint,
                profile.id,
                profile.host,
                profile.port,
                profile.fingerprint
            ],
        )?;
        anyhow::ensure!(
            updated == 1,
            "This server profile or its saved host key changed. Reopen the profile."
        );
        self.profiles()
    }

    pub fn remove(&mut self, profile: &Profile) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let credential_id: Option<String> = tx
            .query_row(
                "SELECT credential_id FROM profiles WHERE id = ?1",
                [&profile.id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(id) = &credential_id {
            tx.execute(
                "INSERT OR IGNORE INTO retired_credentials VALUES (?1)",
                [id],
            )?;
        }
        tx.execute("DELETE FROM profiles WHERE id = ?1", [&profile.id])?;
        tx.commit()?;
        self.reap_credentials();
        Ok(())
    }

    pub fn reap_credentials(&self) {
        if let Err(error) = self.reap() {
            tracing::warn!(%error, "Keychain cleanup will retry at startup");
        }
    }

    fn reap(&self) -> Result<()> {
        let mut stmt = self.0.prepare("SELECT id FROM retired_credentials")?;
        let ids = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            match delete_generic_password(KEYCHAIN_SERVICE, &id) {
                Ok(()) => {}
                Err(error) if error.code() == -25300 => {}
                Err(error) => return Err(error.into()),
            }
            self.0
                .execute("DELETE FROM retired_credentials WHERE id = ?1", [id])?;
        }
        Ok(())
    }

    pub fn recipe(&self, id: &str) -> Result<Recipe> {
        let payload: Option<String> = self
            .0
            .query_row(
                "SELECT payload FROM recipes WHERE profile_id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        payload
            .map(|json| serde_json::from_str(&json))
            .transpose()
            .map(|r| r.unwrap_or_default())
            .map_err(Into::into)
    }

    pub fn save_recipe(&self, id: &str, recipe: &Recipe) -> Result<()> {
        self.0.execute(
            "INSERT INTO recipes VALUES (?1, ?2)
             ON CONFLICT(profile_id) DO UPDATE SET payload = excluded.payload",
            params![id, serde_json::to_string(recipe)?],
        )?;
        Ok(())
    }
}

pub fn credential(id: &Option<String>) -> Result<Option<Zeroizing<Vec<u8>>>> {
    id.as_ref()
        .map(|id| {
            get_generic_password(KEYCHAIN_SERVICE, id)
                .map(Zeroizing::new)
                .context("Could not read credentials from macOS Keychain")
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_is_preserved_for_the_same_endpoint_and_cleared_after_an_address_change() {
        let mut store = Store::initialize(Connection::open_in_memory().unwrap()).unwrap();
        let mut profile = Profile {
            id: "test-server".into(),
            name: "Server".into(),
            group: String::new(),
            host: "server.example.com".into(),
            port: 22,
            user: "user".into(),
            fingerprint: String::new(),
            key_path: "/tmp/fixture-key".into(),
            credential_id: None,
        };
        store.save(&profile, Zeroizing::new(String::new())).unwrap();
        assert_eq!(
            store.update_host_key(&profile, "SHA256:test-key").unwrap()[0].fingerprint,
            "SHA256:test-key"
        );
        assert!(
            store
                .update_host_key(&profile, "SHA256:stale-approval")
                .is_err()
        );

        profile.name = "Renamed server".into();
        store.save(&profile, Zeroizing::new(String::new())).unwrap();
        let trusted = store.profiles().unwrap().remove(0);
        assert_eq!(trusted.fingerprint, "SHA256:test-key");

        profile.port = 2222;
        store.save(&profile, Zeroizing::new(String::new())).unwrap();
        assert!(store.profiles().unwrap()[0].fingerprint.is_empty());
        assert!(store.update_host_key(&trusted, "").is_err());
    }
}
