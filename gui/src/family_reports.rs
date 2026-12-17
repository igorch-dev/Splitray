//! Wire compatibility with coordinator FamilyReports.kt and AppCatalog.kt.
//! This module does not publish by itself. The caller must enforce consent and use
//! only a report key/catalog request read from the authenticated family document.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rand::{RngCore, rngs::OsRng};
use rsa::{Oaep, RsaPublicKey, pkcs8::DecodePublicKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const INVALID: &str = "Invalid family profile";
const FAILED: &str = "Family sync failed";
const MAX_WIRE: usize = 1_048_576;
const OVERHEAD: usize = 4 + 256 + 12 + 16;
type Result<T> = std::result::Result<T, &'static str>;

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(result, "{b:02x}");
    }
    result
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn new_device_id() -> Result<String> {
    let mut id = [0; 5];
    OsRng.try_fill_bytes(&mut id).map_err(|_| FAILED)?;
    Ok(hex(&id))
}

fn recipient(public_key_b64: &str) -> Result<RsaPublicKey> {
    if public_key_b64.len() != 392 {
        return Err(INVALID);
    }
    let raw = STANDARD.decode(public_key_b64).map_err(|_| INVALID)?;
    let key = RsaPublicKey::from_public_key_der(&raw).map_err(|_| INVALID)?;
    if key.n().bits() != 2048 || key.e() != &65537u32.into() {
        return Err(INVALID);
    }
    Ok(key)
}

pub fn report_topic(public_key_b64: &str) -> Result<String> {
    recipient(public_key_b64)?;
    Ok(hex(&Sha256::digest(public_key_b64.as_bytes())[..24]))
}

pub struct Report<'a> {
    pub id: &'a str,
    pub on: bool,
    pub revision: u64,
    pub applied: u64,
    pub session_seconds: u64,
    pub mode: &'a str,
    pub app_count: usize,
}

fn report_payload(report: &Report<'_>, at: u64) -> Result<Vec<u8>> {
    if !valid_hex(report.id, 10) || at == 0 {
        return Err(INVALID);
    }
    let mut result = json!({
        "id": report.id, "on": report.on, "t": at, "r": report.revision,
        "p": report.applied, "c": 1, "a": 1,
        "model": "Splitray", "os": "Windows", "v": env!("CARGO_PKG_VERSION"),
        "s": report.session_seconds, "mode": report.mode, "n": report.app_count
    });
    let properties = result.as_object_mut().ok_or(FAILED)?;
    if !matches!(report.mode, "Через VPN" | "В обход" | "В обход VPN" | "Все приложения") {
        properties.remove("mode");
    }
    // RSA-2048 with OAEP SHA-256 accepts no more than 190 octets.
    for field in [None, Some("mode"), Some("s"), Some("n"), Some("v"), Some("os")] {
        if let Some(field) = field {
            result.as_object_mut().ok_or(FAILED)?.remove(field);
        }
        let bytes = serde_json::to_vec(&result).map_err(|_| FAILED)?;
        if bytes.len() <= 190 {
            return Ok(bytes);
        }
    }
    Err(FAILED)
}

fn wrap(key: &RsaPublicKey, message: &[u8]) -> Result<Vec<u8>> {
    key.encrypt(&mut OsRng, Oaep::new_with_mgf_hash::<Sha256, Sha1>(), message).map_err(|_| FAILED)
}

pub fn encode_report(public_key_b64: &str, report: &Report<'_>) -> Result<String> {
    let bytes = report_payload(report, now())?;
    Ok(STANDARD.encode(wrap(&recipient(public_key_b64)?, &bytes)?))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogRequest {
    pub nonce: String,
    pub at: u64,
}

impl CatalogRequest {
    pub fn read(file: &Value, id: &str, at: u64) -> Result<Option<Self>> {
        if !valid_hex(id, 10) {
            return Err(INVALID);
        }
        let Some(map) = file.get("catalogRequests") else { return Ok(None) };
        let Some(entry) = map.as_object().ok_or(INVALID)?.get(id) else { return Ok(None) };
        let entry = entry.as_object().ok_or(INVALID)?;
        let nonce = entry.get("nonce").and_then(Value::as_str).ok_or(INVALID)?;
        let stamp = entry.get("at").and_then(Value::as_u64).ok_or(INVALID)?;
        if entry.len() != 2 || !valid_hex(nonce, 32) || stamp == 0 {
            return Err(INVALID);
        }
        let request = Self { nonce: nonce.to_owned(), at: stamp };
        Ok(request.fresh(at).then_some(request))
    }

    pub fn fresh(&self, at: u64) -> bool {
        self.at > 0 && (at.saturating_sub(7200)..=at.saturating_add(300)).contains(&self.at)
    }
}

/// Package-shaped alias accepted by the existing coordinator. The executable rule
/// and its path never leave Windows. Fold case because Windows process rules ignore it.
pub fn catalog_id(device_id: &str, rule: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"splitray/catalog/v1\0");
    hash.update(device_id.as_bytes());
    hash.update(b"\0");
    hash.update(rule.trim().to_lowercase().as_bytes());
    format!("windows.app.p{}", hex(&hash.finalize()[..16]))
}

fn valid_catalog_id(id: &str) -> bool {
    id.strip_prefix("windows.app.p").is_some_and(|suffix| valid_hex(suffix, 32))
}

pub fn catalog_title(nonce: &str) -> String {
    hex(&Sha256::digest(nonce.as_bytes())[..16])
}

/// Keep the same set of device-local entries during policy resolution and upload.
pub fn catalog_entries<'a>(
    id: &str,
    apps: &'a [crate::apps::AppEntry],
) -> BTreeMap<String, &'a crate::apps::AppEntry> {
    let mut entries = BTreeMap::new();
    for app in apps.iter().filter(|a| !a.key.trim().is_empty()) {
        entries.entry(catalog_id(id, &app.key)).or_insert(app);
        if entries.len() > 512 {
            entries.pop_last();
        }
    }
    entries
}

fn safe_label(app: &crate::apps::AppEntry, alias: &str) -> String {
    let value = app.name.trim();
    let value = if value.contains(['/', '\\', ':']) || value.eq_ignore_ascii_case(&app.path) {
        app.key.trim()
    } else {
        value
    };
    let label: String = value.chars().filter(|x| !x.is_control()).take(100).collect();
    if label.trim().is_empty() || label.contains(['/', '\\', ':']) {
        alias.to_owned()
    } else {
        label
    }
}

fn catalog_payload(
    id: &str,
    request: &CatalogRequest,
    at: u64,
    mode: &str,
    selected: &[String],
    apps: &[crate::apps::AppEntry],
) -> Result<Vec<u8>> {
    if !valid_hex(id, 10)
        || !valid_hex(&request.nonce, 32)
        || at == 0
        || !request.fresh(at)
        || at < request.at.saturating_sub(300)
        || selected.len() > 512
        || !matches!(mode, "all" | "include" | "exclude")
        || (mode == "all") != selected.is_empty()
    {
        return Err(INVALID);
    }
    let mut dedup = BTreeSet::new();
    if selected.iter().any(|id| !valid_catalog_id(id) || !dedup.insert(id)) {
        return Err(INVALID);
    }
    let rows: Vec<_> = catalog_entries(id, apps).into_iter().map(|(pkg, app)| {
        let label = safe_label(app, &pkg);
        json!({"pkg":pkg, "label":label})
    }).collect();
    let bytes = serde_json::to_vec(&json!({
        "id": id, "nonce": request.nonce, "at": at, "apps": rows,
        "routing": { "mode": mode, "apps": selected },
    })).map_err(|_| FAILED)?;
    if bytes.len() > MAX_WIRE - OVERHEAD {
        return Err(FAILED);
    }
    Ok(bytes)
}

pub fn encode_catalog(
    public_key_b64: &str,
    id: &str,
    request: &CatalogRequest,
    at: u64,
    mode: &str,
    selected: &[String],
    apps: &[crate::apps::AppEntry],
) -> Result<Vec<u8>> {
    let payload = catalog_payload(id, request, at, mode, selected, apps)?;
    let mut key = Zeroizing::new([0u8; 32]);
    let mut nonce = [0u8; 12];
    OsRng.try_fill_bytes(key.as_mut()).map_err(|_| FAILED)?;
    OsRng.try_fill_bytes(&mut nonce).map_err(|_| FAILED)?;
    let wrapped = wrap(&recipient(public_key_b64)?, key.as_ref())?;
    let cipher = Aes256Gcm::new_from_slice(key.as_ref()).map_err(|_| FAILED)?;
    let ciphertext = cipher.encrypt(Nonce::from_slice(&nonce), payload.as_slice()).map_err(|_| FAILED)?;
    if wrapped.len() != 256 {
        return Err(FAILED);
    }
    let mut wire = Vec::with_capacity(OVERHEAD + payload.len());
    wire.extend_from_slice(b"FCA1");
    wire.extend_from_slice(&wrapped);
    wire.extend_from_slice(&nonce);
    wire.extend_from_slice(&ciphertext);
    Ok(wire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{RsaPrivateKey, pkcs8::EncodePublicKey};

    #[test]
    fn report_and_catalog_decrypt_with_coordinator_parameters() {
        let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
        let public = STANDARD.encode(private.to_public_key().to_public_key_der().unwrap().as_bytes());
        assert_eq!(report_topic(&public).unwrap().len(), 48);
        let id = "0102030405";
        let report = Report { id, on: true, revision: 14, applied: 7, session_seconds: 45,
            mode: "В обход VPN", app_count: 21 };
        let cipher = STANDARD.decode(encode_report(&public, &report).unwrap()).unwrap();
        let unwrapped = private.decrypt(Oaep::new_with_mgf_hash::<Sha256, Sha1>(), &cipher).unwrap();
        let report: Value = serde_json::from_slice(&unwrapped).unwrap();
        assert_eq!(report["p"], 7);
        assert_eq!(report["id"], id);
        assert_eq!(report["on"], true);
        let at = now();
        let req = CatalogRequest { at, nonce: "a1".repeat(16) };
        let apps = [crate::apps::AppEntry { name: r"C:\private\test.exe".into(),
            key: "Test.EXE".into(), path: r"C:\private\test.exe".into() }];
        let alias = catalog_id(id, "test.exe");
        let wire = encode_catalog(&public, id, &req, at, "include", &[alias.clone()], &apps).unwrap();
        assert_eq!(&wire[..4], b"FCA1");
        let key = private.decrypt(Oaep::new_with_mgf_hash::<Sha256, Sha1>(), &wire[4..260]).unwrap();
        let decoded = Aes256Gcm::new_from_slice(&key).unwrap()
            .decrypt(Nonce::from_slice(&wire[260..272]), &wire[272..]).unwrap();
        let payload: Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(payload["id"], id);
        assert_eq!(payload["nonce"], req.nonce);
        assert_eq!(payload["apps"][0]["pkg"], alias);
        assert_eq!(payload["apps"][0]["label"], "Test.EXE");
        assert_eq!(payload["routing"]["apps"][0], alias);
        assert!(!payload.to_string().contains("private"));
    }

    #[test]
    fn requests_are_strict_and_per_installation() {
        let at = 100_000;
        let id = "0102030405";
        let nonce = "f1".repeat(16);
        let doc = json!({"catalogRequests":{(id):{"nonce":nonce,"at":at}}});
        assert!(CatalogRequest::read(&doc, id, at).unwrap().is_some());
        assert!(CatalogRequest::read(&doc, id, at + 7201).unwrap().is_none());
        assert!(CatalogRequest::read(&doc, id, at - 301).unwrap().is_none());
        assert!(CatalogRequest::read(&doc, "0112030405", at).unwrap().is_none());
        assert!(CatalogRequest::read(&doc, "invalid", at).is_err());
        let bad = json!({"catalogRequests":{(id):{"nonce":nonce,"at":at,"extra":false}}});
        assert!(CatalogRequest::read(&bad, id, at).is_err());
        assert_ne!(catalog_id(id,"test.exe"), catalog_id("0112030405","test.exe"));
        assert_eq!(catalog_id(id,"test.exe"),catalog_id(id," TEST.exe "));
    }
}
