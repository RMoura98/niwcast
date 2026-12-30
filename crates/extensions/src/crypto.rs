//! Node's `crypto` for extensions. Rules and error codes follow Tinycast's `ExtensionNodeShims.swift`
//! (AGPL-3.0, commit c5328552^), with the RustCrypto crates in place of CryptoKit.

use crate::node::{bytes, encoded, fill, NodeError};
use aes::cipher::{Block, BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use aes_gcm::aead::{Aead, Payload};
use hmac::{Hmac, Mac};
use md5::Md5;
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

type Answer = Result<Value, NodeError>;

pub fn perform(method: &str, args: &[Value]) -> Answer {
    let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("");
    let data = |i: usize| bytes(args.get(i));
    let number = |i: usize| args.get(i).and_then(Value::as_f64).unwrap_or(-1.0);
    match method {
        "uuid" => {
            let mut b = [0u8; 16];
            fill(&mut b)?;
            b[6] = b[6] & 0x0f | 0x40;
            b[8] = b[8] & 0x3f | 0x80;
            let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
            Ok(json!(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])))
        }
        "random" => {
            let mut b = vec![0u8; number(0).clamp(0.0, 16777216.0) as usize];
            fill(&mut b)?;
            Ok(encoded(b))
        }
        "hash" => {
            let input = data(1);
            Ok(encoded(match text(0).to_lowercase().as_str() {
                "md5" => Md5::digest(input).to_vec(),
                "sha1" => Sha1::digest(input).to_vec(),
                "sha224" => Sha224::digest(input).to_vec(),
                "sha256" => Sha256::digest(input).to_vec(),
                "sha384" => Sha384::digest(input).to_vec(),
                "sha512" => Sha512::digest(input).to_vec(),
                other => return Err(NodeError::new("ENOSYS", format!("Unsupported hash algorithm '{other}'."))),
            }))
        }
        "hmac" => {
            let (input, key) = (data(1), data(2));
            macro_rules! mac {
                ($hash:ty) => {{
                    let mut mac = <Hmac<$hash> as hmac::KeyInit>::new_from_slice(&key).expect("any key length works");
                    mac.update(&input);
                    mac.finalize().into_bytes().to_vec()
                }};
            }
            Ok(encoded(match text(0).to_lowercase().as_str() {
                "md5" => mac!(Md5),
                "sha1" => mac!(Sha1),
                "sha224" => mac!(Sha224),
                "sha256" => mac!(Sha256),
                "sha384" => mac!(Sha384),
                "sha512" => mac!(Sha512),
                other => return Err(NodeError::new("ENOSYS", format!("Unsupported HMAC algorithm '{other}'."))),
            }))
        }
        "pbkdf2" => {
            let (password, salt, rounds, length) = (data(1), data(2), number(3), number(4));
            if !(1.0..=2147483647.0).contains(&rounds) {
                return Err(NodeError::new("ERR_OUT_OF_RANGE", "The value of \"iterations\" is out of range."));
            }
            if !(0.0..=16777216.0).contains(&length) {
                return Err(NodeError::new("ERR_OUT_OF_RANGE", "The value of \"keylen\" is out of range."));
            }
            let (mut key, rounds) = (vec![0u8; length as usize], rounds as u32);
            match text(0).to_lowercase().replace('-', "").as_str() {
                "sha1" => pbkdf2::pbkdf2_hmac::<Sha1>(&password, &salt, rounds, &mut key),
                "sha224" => pbkdf2::pbkdf2_hmac::<Sha224>(&password, &salt, rounds, &mut key),
                "sha256" => pbkdf2::pbkdf2_hmac::<Sha256>(&password, &salt, rounds, &mut key),
                "sha384" => pbkdf2::pbkdf2_hmac::<Sha384>(&password, &salt, rounds, &mut key),
                "sha512" => pbkdf2::pbkdf2_hmac::<Sha512>(&password, &salt, rounds, &mut key),
                _ => return Err(NodeError::new("ERR_CRYPTO_INVALID_DIGEST", format!("Invalid digest: {}", text(0)))),
            }
            Ok(encoded(key))
        }
        "cipher" => {
            let decrypt = args.get(1).and_then(Value::as_bool).unwrap_or(false);
            let padding = args.get(5).and_then(Value::as_bool).unwrap_or(true);
            blocks(text(0), decrypt, &data(2), &data(3), data(4), padding).map(encoded)
        }
        "gcmSeal" => {
            let mut sealed = gcm(&data(0), &data(1), &data(2), &data(3), false)?.ok_or_else(|| NodeError::new("EIO", "AES failed."))?;
            let tag = sealed.split_off(sealed.len() - 16);
            Ok(json!({ "ciphertext": encoded(sealed), "tag": encoded(tag) }))
        }
        // Null when the tag doesn't match, so the runtime can raise Node's own error.
        "gcmOpen" => {
            let mut input = data(2);
            input.extend(data(4));
            Ok(gcm(&data(0), &data(1), &input, &data(3), true)?.map_or(Value::Null, encoded))
        }
        _ => Err(NodeError::new("ENOSYS", format!("crypto.{method} is not supported."))),
    }
}

fn wrong_key() -> NodeError {
    NodeError::new("ERR_CRYPTO_INVALID_KEYLEN", "Invalid key length")
}

fn gcm(key: &[u8], iv: &[u8], data: &[u8], aad: &[u8], open: bool) -> Result<Option<Vec<u8>>, NodeError> {
    use aes_gcm::{aead::consts::{U12, U16}, AesGcm, Nonce};
    macro_rules! with {
        ($cipher:ty, $size:ty) => {{
            let cipher = <AesGcm<$cipher, $size> as aes_gcm::KeyInit>::new_from_slice(key).map_err(|_| wrong_key())?;
            let nonce = Nonce::<$size>::try_from(iv).expect("the length was matched");
            let payload = Payload { msg: data, aad };
            if open { cipher.decrypt(&nonce, payload).ok() } else { cipher.encrypt(&nonce, payload).ok() }
        }};
    }
    Ok(match (key.len(), iv.len()) {
        (16, 12) => with!(Aes128, U12),
        (24, 12) => with!(Aes192, U12),
        (32, 12) => with!(Aes256, U12),
        (16, 16) => with!(Aes128, U16),
        (24, 16) => with!(Aes192, U16),
        (32, 16) => with!(Aes256, U16),
        (16 | 24 | 32, _) => return Err(NodeError::new("ERR_CRYPTO_INVALID_IV", "Invalid initialization vector")),
        _ => return Err(wrong_key()),
    })
}

fn blocks(mode: &str, decrypt: bool, key: &[u8], iv: &[u8], data: Vec<u8>, padding: bool) -> Result<Vec<u8>, NodeError> {
    match key.len() {
        16 => chain(Aes128::new_from_slice(key).map_err(|_| wrong_key())?, mode, decrypt, iv, data, padding),
        24 => chain(Aes192::new_from_slice(key).map_err(|_| wrong_key())?, mode, decrypt, iv, data, padding),
        32 => chain(Aes256::new_from_slice(key).map_err(|_| wrong_key())?, mode, decrypt, iv, data, padding),
        _ => Err(wrong_key()),
    }
}

/// CBC and ECB with Node's PKCS#7 padding rules.
fn chain<C: BlockCipherEncrypt + BlockCipherDecrypt>(
    cipher: C,
    mode: &str,
    decrypt: bool,
    iv: &[u8],
    mut data: Vec<u8>,
    padding: bool,
) -> Result<Vec<u8>, NodeError> {
    let cbc = match mode {
        "cbc" if iv.len() == 16 => true,
        "cbc" => return Err(NodeError::new("ERR_CRYPTO_INVALID_IV", "Invalid initialization vector")),
        "ecb" => false,
        _ => return Err(NodeError::new("ERR_CRYPTO_UNKNOWN_CIPHER", "Unknown cipher")),
    };
    if !decrypt && padding {
        let pad = 16 - data.len() % 16;
        data.extend(std::iter::repeat_n(pad as u8, pad));
    }
    if data.len() % 16 != 0 || decrypt && padding && data.is_empty() {
        return Err(NodeError::new("ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH", "error:1C80006B:Provider routines::wrong final block length"));
    }
    let mut previous = [0u8; 16];
    if cbc {
        previous.copy_from_slice(iv);
    }
    for piece in data.chunks_exact_mut(16) {
        let before: [u8; 16] = (&*piece).try_into().expect("16 bytes");
        if !decrypt && cbc {
            piece.iter_mut().zip(previous).for_each(|(b, p)| *b ^= p);
        }
        let block: &mut Block<C> = piece.try_into().map_err(|_| NodeError::new("EIO", "AES failed."))?;
        if decrypt { cipher.decrypt_block(block) } else { cipher.encrypt_block(block) }
        if cbc {
            if decrypt {
                piece.iter_mut().zip(previous).for_each(|(b, p)| *b ^= p);
                previous = before;
            } else {
                previous.copy_from_slice(piece);
            }
        }
    }
    if decrypt && padding {
        let pad = *data.last().unwrap_or(&0) as usize;
        if !(1..=16).contains(&pad) || !data.ends_with(&vec![pad as u8; pad]) {
            return Err(NodeError::new("ERR_OSSL_BAD_DECRYPT", "error:1C800064:Provider routines::bad decrypt"));
        }
        data.truncate(data.len() - pad);
    }
    Ok(data)
}
