//! Where account passwords are kept (docs/architecture.md, "Passwords").
//!
//! MeoOS has no keychain for apps yet, so the passwords are sealed in one file with the core's
//! `SealedFileCredentialStore` (AES-256-GCM) under a key derived from a random secret in `secrets.key`, both in
//! Mail's own data folder. That protects them only as well as the sandbox protects the folder. This module is
//! the only place that knows it; a system keychain replaces it here.

use flectar_mail_core::accounts::credentials::{CredentialStoreHandle, SealedFileCredentialStore};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

const MASTER_LEN: usize = 32;

fn master_secret(path: &Path) -> anyhow::Result<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() == MASTER_LEN => return Ok(bytes),
        Ok(_) => anyhow::bail!("{} is not a secret Mail made; it is left as it is", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut secret = vec![0u8; MASTER_LEN];
    rand::fill(&mut secret[..]);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&secret)?;
    file.sync_all()?;
    Ok(secret)
}

/// The store for the profile in `data_dir`.
pub fn store(data_dir: &Path) -> anyhow::Result<CredentialStoreHandle> {
    std::fs::create_dir_all(data_dir)?;
    let mut master = master_secret(&data_dir.join("secrets.key"))?;
    let store = SealedFileCredentialStore::new(data_dir.join("secrets.sealed"), &master)?;
    master.fill(0);
    Ok(Arc::new(store))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flectar_mail_core::accounts::credentials::Slot;

    #[test]
    fn keeps_a_password_across_starts() {
        let dir = std::env::temp_dir().join(format!("meo-mail-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        store(&dir).unwrap().store(7, Slot::Password, "hunter2").unwrap();
        assert_eq!(store(&dir).unwrap().load(7, Slot::Password).unwrap(), "hunter2");
        let sealed = std::fs::read(dir.join("secrets.sealed")).unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"hunter2"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("secrets.key")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
