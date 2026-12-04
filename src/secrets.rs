//! Platform credential storage: macOS Keychain or the Linux Secret Service
//! (GNOME Keyring, KWallet and other freedesktop.org implementations).

use anyhow::Result;
use zeroize::Zeroizing;

const SERVICE: &str = "app.ferrum.ssh";

#[cfg(target_os = "macos")]
pub const STORE_NAME: &str = "macOS Keychain";
#[cfg(target_os = "linux")]
pub const STORE_NAME: &str = "the system keyring";

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    const ITEM_NOT_FOUND: i32 = -25300;

    pub fn set(id: &str, secret: &[u8]) -> Result<()> {
        Ok(set_generic_password(SERVICE, id, secret)?)
    }

    pub fn get(id: &str) -> Result<Zeroizing<Vec<u8>>> {
        Ok(Zeroizing::new(get_generic_password(SERVICE, id)?))
    }

    pub fn delete(id: &str) -> Result<()> {
        match delete_generic_password(SERVICE, id) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use keyring::{Entry, Error};

    pub fn set(id: &str, secret: &[u8]) -> Result<()> {
        Ok(Entry::new(SERVICE, id)?.set_secret(secret)?)
    }

    pub fn get(id: &str) -> Result<Zeroizing<Vec<u8>>> {
        Ok(Zeroizing::new(Entry::new(SERVICE, id)?.get_secret()?))
    }

    pub fn delete(id: &str) -> Result<()> {
        match Entry::new(SERVICE, id)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

pub use platform::{delete, get, set};

#[cfg(test)]
mod tests {
    /// Touches the real keychain or keyring, so it runs only on request:
    /// `cargo test -- --ignored secrets`.
    #[test]
    #[ignore]
    fn secret_round_trip() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        super::set(&id, b"hunter2").unwrap();
        assert_eq!(super::get(&id).unwrap().as_slice(), b"hunter2");
        super::delete(&id).unwrap();
        assert!(super::get(&id).is_err());
        super::delete(&id).unwrap();
    }
}
