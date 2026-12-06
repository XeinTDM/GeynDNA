use std::io;

use zeroize::Zeroizing;

pub const MAGIC: &[u8] = b"GEYN\0VAULT\x01";

pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

#[cfg(not(windows))]
pub fn decrypt(_: Zeroizing<Vec<u8>>) -> io::Result<Zeroizing<Vec<u8>>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Open this encrypted file with the Windows account that saved it.",
    ))
}

#[cfg(windows)]
pub use windows::{decrypt, encrypt};

#[cfg(windows)]
mod windows {
    use std::{io::Write, ptr, slice};

    use aes_gcm::{
        Aes256Gcm, Nonce, Tag,
        aead::{AeadInPlace, KeyInit},
    };
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;

    use super::*;

    const NONCE_BYTES: usize = 12;
    const TAG_BYTES: usize = 16;
    const WRAPPED_KEY_LIMIT: usize = 64 * 1024;
    const KEY_BYTES: usize = 32;

    fn random(bytes: &mut [u8]) -> io::Result<()> {
        getrandom::fill(bytes).map_err(|error| io::Error::other(error.to_string()))
    }

    pub fn encrypt(plain: &[u8], output: &mut impl Write) -> io::Result<()> {
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        let mut nonce = [0; NONCE_BYTES];
        random(&mut key[..])?;
        random(&mut nonce)?;
        let wrapped = protect_key(&key[..], false)?;
        let wrapped_len = wrapped.len() as u32;
        if wrapped.is_empty() || wrapped.len() > WRAPPED_KEY_LIMIT {
            return Err(io::Error::other(
                "Windows returned an invalid encryption key.",
            ));
        }
        let mut header = Vec::new();
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&wrapped_len.to_le_bytes());
        header.extend_from_slice(&wrapped);
        header.extend_from_slice(&nonce);
        let mut buffer = Zeroizing::new(plain.to_vec());
        let tag = Aes256Gcm::new_from_slice(&key[..])
            .expect("32-byte AES key")
            .encrypt_in_place_detached(Nonce::from_slice(&nonce), &header, &mut buffer)
            .map_err(|_| io::Error::other("Could not encrypt the local file."))?;
        output.write_all(&header)?;
        output.write_all(&tag)?;
        output.write_all(&buffer)
    }

    pub fn decrypt(mut bytes: Zeroizing<Vec<u8>>) -> io::Result<Zeroizing<Vec<u8>>> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "The encrypted local file is damaged or has an invalid authentication tag.",
            )
        };
        let length_start = MAGIC.len();
        let key_start = length_start + 4;
        let wrapped_len = u32::from_le_bytes(
            bytes
                .get(length_start..key_start)
                .ok_or_else(invalid)?
                .try_into()
                .unwrap(),
        ) as usize;
        if !(1..=WRAPPED_KEY_LIMIT).contains(&wrapped_len) {
            return Err(invalid());
        }
        let key_end = key_start + wrapped_len;
        let header_end = key_end + NONCE_BYTES;
        let content_start = header_end + TAG_BYTES;
        if bytes.len() < content_start {
            return Err(invalid());
        }
        let (prefix, contents) = bytes.split_at_mut(content_start);
        let (header, tag) = prefix.split_at(header_end);
        let key = protect_key(&header[key_start..key_end], true)?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| invalid())?;
        cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(&header[key_end..header_end]),
                header,
                contents,
                Tag::from_slice(tag),
            )
            .map_err(|_| invalid())?;
        let payload_len = contents.len();
        bytes.copy_within(content_start.., 0);
        bytes[payload_len..].zeroize();
        bytes.truncate(payload_len);
        Ok(bytes)
    }

    fn protect_key(data: &[u8], unwrap: bool) -> io::Result<Zeroizing<Vec<u8>>> {
        let mut data = Zeroizing::new(data.to_vec());
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_mut_ptr(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        // DPAPI reads the input buffer for the duration of the call and allocates its output
        // with LocalAlloc. Only the current Windows user account can normally unwrap the key.
        let success = unsafe {
            if unwrap {
                CryptUnprotectData(
                    &input,
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptProtectData(
                    &input,
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if success == 0 {
            let error = io::Error::last_os_error();
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                if unwrap {
                    format!("Windows could not unlock this file with the current account. {error}")
                } else {
                    format!("Windows could not protect the local encryption key. {error}")
                },
            ));
        }
        if output.pbData.is_null() || output.cbData == 0 {
            if !output.pbData.is_null() {
                // SAFETY: DPAPI returned this allocation to our ownership.
                unsafe { LocalFree(output.pbData.cast()) };
            }
            return Err(io::Error::other(
                "Windows returned an empty encryption key.",
            ));
        }
        // SAFETY: The successful DPAPI call owns an allocation of exactly cbData bytes.
        let output_bytes =
            unsafe { slice::from_raw_parts_mut(output.pbData, output.cbData as usize) };
        let result = Zeroizing::new(output_bytes.to_vec());
        output_bytes.zeroize();
        // SAFETY: The DPAPI output belongs to this function and the slice is no longer used.
        unsafe { LocalFree(output.pbData.cast()) };
        Ok(result)
    }
}
