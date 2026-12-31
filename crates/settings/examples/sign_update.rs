//! Makes the update key, and signs setup files with it. Nothing is uploaded.
//!
//! `cargo run --example sign_update -- new-key <file>` writes the private key to a new file and prints the public one,
//! which goes into `KEY` in src/updates.rs. Whoever has the file can make updates that every Niwcast accepts: keep it out of
//! the repository.
//! `cargo run --example sign_update -- sign <key file> <version> <setup.exe>` writes `<setup.exe>.sig` beside it.
//! `cargo run --example sign_update -- check <version> <setup.exe>` fails unless installed copies will accept that signature.
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use niwcast_settings::updates::{is_signed, public_key, signed_text, Version, KEY};
use sha2::{Digest, Sha256};
use std::{fs, io::Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new-key", file] => {
            let mut raw = [0u8; 32];
            aes_gcm::aead::rand_core::RngCore::fill_bytes(&mut aes_gcm::aead::OsRng, &mut raw);
            let key = SigningKey::from_bytes(&raw);
            // Never over an existing key.
            fs::File::create_new(file)?.write_all(STANDARD.encode(raw).as_bytes())?;
            println!("Public key: {}", STANDARD.encode(key.verifying_key().as_bytes()));
        }
        ["sign", file, version, setup] => {
            let raw: [u8; 32] = STANDARD.decode(fs::read_to_string(file)?.trim())?.try_into().map_err(|_| "not an update key")?;
            let version = Version::parse(version).ok_or("not a version, such as 1.2.3")?;
            let hash = Sha256::digest(fs::read(setup)?).into();
            let signature = SigningKey::from_bytes(&raw).sign(signed_text(&version, &hash).as_bytes());
            fs::write(format!("{setup}.sig"), STANDARD.encode(signature.to_bytes()))?;
            println!("Signed {setup} as {version}");
        }
        ["check", version, setup] => {
            let key = KEY.and_then(public_key).ok_or("KEY in src/updates.rs isn't set")?;
            let version = Version::parse(version).ok_or("not a version, such as 1.2.3")?;
            let hash = Sha256::digest(fs::read(setup)?).into();
            if !is_signed(&key, &version, &hash, &fs::read_to_string(format!("{setup}.sig"))?) {
                return Err("the signature doesn't belong to KEY in src/updates.rs, so no installed copy would take this update".into());
            }
            println!("Installed copies accept {setup} as {version}");
        }
        _ => return Err("use: new-key <file>, sign <key file> <version> <setup.exe>, or check <version> <setup.exe>".into()),
    }
    Ok(())
}
