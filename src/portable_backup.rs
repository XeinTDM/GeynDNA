use std::{
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

use aes_gcm::{
    Aes256Gcm, Nonce, Tag,
    aead::{AeadInPlace, KeyInit},
};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::{model::Family, storage};

pub const EXTENSION: &str = "geynbackup";
const MAGIC: &[u8] = b"GEYN\0BACKUP";
const VERSION: u8 = 1;
const SALT_START: usize = MAGIC.len() + 1;
const NONCE_START: usize = SALT_START + 16;
const HEADER_BYTES: usize = NONCE_START + 12;

#[derive(Serialize, Deserialize)]
pub struct PortableBackup {
    pub name: String,
    pub family: Family,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BackupKey {
    salt: [u8; 16],
    key: [u8; 32],
}

impl BackupKey {
    pub fn new(password: &[u8]) -> io::Result<Self> {
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self {
            salt,
            key: *derive_key(password, &salt)?,
        })
    }
}

impl Drop for BackupKey {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

pub fn recognizes(path: &Path) -> io::Result<bool> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
    {
        return Ok(true);
    }
    let mut prefix = [0; MAGIC.len()];
    match File::open(path)?.read_exact(&mut prefix) {
        Ok(()) => Ok(prefix == MAGIC),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

impl PortableBackup {
    pub(crate) fn write_when(
        &self,
        path: &Path,
        password: &[u8],
        encrypting: impl FnOnce() -> io::Result<()>,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let key = BackupKey::new(password)?;
        encrypting()?;
        self.write_with_key_when(path, &key, before_commit)
    }

    pub(crate) fn write_with_key(&self, path: &Path, key: &BackupKey) -> io::Result<()> {
        self.write_with_key_when(path, key, || Ok(()))
    }

    fn write_with_key_when(
        &self,
        path: &Path,
        key: &BackupKey,
        before_commit: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut header = [0; HEADER_BYTES];
        header[..MAGIC.len()].copy_from_slice(MAGIC);
        header[MAGIC.len()] = VERSION;
        header[SALT_START..NONCE_START].copy_from_slice(&key.salt);
        // A schedule reuses its derived key and salt. Each file gets a fresh nonce.
        getrandom::fill(&mut header[NONCE_START..])
            .map_err(|error| io::Error::other(error.to_string()))?;
        let cipher = Aes256Gcm::new_from_slice(&key.key).expect("32-byte AES key");
        let mut ciphertext = Zeroizing::new(serde_json::to_vec(self)?);
        let tag = cipher
            .encrypt_in_place_detached(
                Nonce::from_slice(&header[NONCE_START..]),
                &header,
                &mut ciphertext,
            )
            .map_err(|_| io::Error::other("Could not encrypt this backup."))?;
        storage::write_atomic_when(
            path,
            false,
            |file| {
                file.write_all(&header)?;
                file.write_all(&tag)?;
                file.write_all(&ciphertext)
            },
            before_commit,
        )
    }

    #[cfg(test)]
    pub fn read(path: &Path, password: &[u8]) -> io::Result<Self> {
        Self::read_transfer(path, password, None)
    }

    pub(crate) fn read_transfer(
        path: &Path,
        password: &[u8],
        job: Option<&crate::transfer::Transfer>,
    ) -> io::Result<Self> {
        let phase = |stage| job.map_or(Ok(()), |job| job.advance(stage));
        phase("Reading encrypted backup…")?;
        let mut file = File::open(path)?;
        let mut header = [0; HEADER_BYTES];
        let mut tag = [0; 16];
        file.read_exact(&mut header)?;
        if !header.starts_with(MAGIC) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "This file is not a Geyn encrypted backup.",
            ));
        }
        if header[MAGIC.len()] != VERSION {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "This encrypted backup uses a different format version.",
            ));
        }
        file.read_exact(&mut tag)?;
        let mut contents = Zeroizing::new(Vec::new());
        file.read_to_end(&mut contents)?;
        phase("Deriving the backup key…")?;
        let key = derive_key(password, &header[SALT_START..NONCE_START])?;
        phase("Decrypting the backup…")?;
        let cipher = Aes256Gcm::new_from_slice(&key[..]).expect("32-byte AES key");
        cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(&header[NONCE_START..]),
                &header,
                &mut contents,
                Tag::from_slice(&tag),
            )
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The password is incorrect or the backup is damaged.",
                )
            })?;
        phase("Reading and checking tree records and scans…")?;
        let backup: Self = serde_json::from_slice(&contents)?;
        backup
            .family
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(backup)
    }
}

fn derive_key(password: &[u8], salt: &[u8]) -> io::Result<Zeroizing<[u8; 32]>> {
    if password.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Enter a backup password.",
        ));
    }
    // The version fixes Argon2id parameters. File contents cannot raise the work factor.
    let params = Params::new(64 * 1024, 3, 4, Some(32)).expect("valid Argon2id parameters");
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, &mut key[..])
        .map_err(|_| io::Error::other("Could not derive the backup encryption key."))?;
    Ok(key)
}
