//! Invitation and encrypted payload formats shared with src/party.js.
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    rand::{SecureRandom, SystemRandom},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 12;
const NONCE_LEN: usize = 12;

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(bytes)
}

pub(super) fn random_id() -> Option<String> {
    Some(format!("{:016x}", u64::from_be_bytes(random()?)))
}

fn format_code(plain: &str) -> String {
    format!("{}-{}-{}", &plain[..4], &plain[4..8], &plain[8..])
}

pub(super) fn new_code() -> Option<String> {
    let mut plain = String::with_capacity(CODE_LEN);
    // Discard the incomplete final set of alphabet indices before taking a remainder.
    let limit = 256 - 256 % ALPHABET.len();
    loop {
        for byte in random::<16>()? {
            let index = byte as usize;
            if index < limit {
                plain.push(ALPHABET[index % ALPHABET.len()] as char);
                if plain.len() == CODE_LEN {
                    return Some(format_code(&plain));
                }
            }
        }
    }
}

pub(super) fn normalize_code(input: &str) -> Option<String> {
    let mut plain = String::with_capacity(CODE_LEN);
    for c in input.chars().flat_map(char::to_uppercase) {
        if c.is_whitespace() || matches!(c, '-' | '_' | '.' | '\u{feff}') {
            continue;
        }
        if plain.len() >= CODE_LEN || !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
            return None;
        }
        plain.push(c);
    }
    (plain.len() == CODE_LEN).then(|| format_code(&plain))
}

// The legacy UI limits names and map keys in UTF-16 code units.
pub(super) fn truncate(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (offset, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..offset];
        }
    }
    text
}

pub(super) fn name(text: &str) -> &str {
    truncate(
        text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'),
        16,
    )
}

pub(super) fn display_name(text: &str) -> &str {
    match name(text) {
        "" => "Friend",
        value => value,
    }
}

pub(super) fn topic(plain: &str) -> String {
    let hex = format!("{:x}", Sha256::digest(format!("{plain}/topic")));
    format!("tkmm/{}", &hex[..32])
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct Key(LessSafeKey);

impl Key {
    pub fn derive(plain: &str) -> Option<Self> {
        // Match crypto.scryptSync's defaults. Derivation runs only on the party thread.
        let params = scrypt::Params::new(14, 8, 1, 32).ok()?;
        let mut bytes = [0; 32];
        scrypt::scrypt(
            plain.as_bytes(),
            b"tarkov-minimap party v1",
            &params,
            &mut bytes,
        )
        .ok()?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).ok()?;
        Some(Self(LessSafeKey::new(key)))
    }

    pub fn seal(&self, message: &Value) -> Option<Vec<u8>> {
        let nonce = random::<NONCE_LEN>()?;
        let mut body = serde_json::to_vec(message).ok()?;
        self.0
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut body)
            .ok()?;
        let mut data = Vec::with_capacity(NONCE_LEN + body.len());
        data.extend_from_slice(&nonce);
        data.extend_from_slice(&body);
        Some(data)
    }

    pub fn open(&self, data: &mut [u8]) -> Option<Value> {
        if data.len() < NONCE_LEN + AES_256_GCM.tag_len() + 2 {
            return None;
        }
        let (prefix, body) = data.split_at_mut(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(prefix).ok()?;
        let plain = self.0.open_in_place(nonce, Aad::empty(), body).ok()?;
        serde_json::from_slice(plain).ok()
    }
}
