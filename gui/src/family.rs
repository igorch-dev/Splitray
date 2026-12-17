//! Family profile reader. Push carries only an invalidation, never server data.
use crate::family_policy::{self, Policy};
use crate::family_reports::{self, CatalogRequest};
use crate::model::{Server, State};
use serde::Deserialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Credentials::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const TARGET: PCWSTR = w!("Splitray:family:v1");
const FAILED: &str = "Family sync failed";
const INVALID: &str = "Invalid family profile";
type Result<T> = std::result::Result<T, &'static str>;

pub fn save_key(mut token: String) -> Result<()> {
    if !valid_key(&token) {
        return Err("Use a read-only fine-grained GitHub token");
    }
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(TARGET.0.cast_mut()),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlob: token.as_mut_ptr(),
        CredentialBlobSize: token.len() as u32,
        ..Default::default()
    };
    unsafe { CredWriteW(&credential, 0) }.map_err(|_| FAILED)
}

fn valid_key(key: &str) -> bool {
    key.starts_with("github_pat_")
        && (30..=220).contains(&key.len())
        && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub fn forget() -> Result<()> {
    unsafe { CredDeleteW(TARGET, CRED_TYPE_GENERIC, None) }.map_err(|_| FAILED)
}

pub fn configured() -> bool { key().is_some() }

fn key() -> Option<String> {
    let mut entry = null_mut();
    unsafe {
        CredReadW(TARGET, CRED_TYPE_GENERIC, None, &mut entry).ok()?;
        let size = (*entry).CredentialBlobSize as usize;
        let token = if size > 0 && size <= 220 && !(*entry).CredentialBlob.is_null() {
            let bytes = std::slice::from_raw_parts((*entry).CredentialBlob, size);
            std::str::from_utf8(bytes)
                .ok()
                .filter(|v| valid_key(v))
                .map(str::to_owned)
        } else {
            None
        };
        CredFree(entry.cast());
        token
    }
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(FAILED)
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

// Keep parent handles alive until after the request is closed.
struct Response {
    request: Handle,
    _connection: Handle,
    _session: Handle,
}
impl Response {
    fn open(host: PCWSTR, path: &str, headers: &str, timeout: i32) -> Result<Self> {
        Self::request(host, path, headers, timeout, w!("GET"), None)
    }

    fn request(host: PCWSTR, path: &str, headers: &str, timeout: i32,
        method: PCWSTR, body: Option<&[u8]>) -> Result<Self> {
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("Splitray"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                None,
                None,
                0,
            ))?;
            WinHttpSetTimeouts(session.0, 8000, 8000, 8000, timeout).map_err(|_| FAILED)?;
            let conn = Handle::new(WinHttpConnect(session.0, host, 443, 0))?;
            let req = Handle::new(WinHttpOpenRequest(
                conn.0,
                method,
                &HSTRING::from(path),
                None,
                None,
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            WinHttpSetOption(
                Some(req.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&WINHTTP_DISABLE_REDIRECTS.to_ne_bytes()),
            )
            .map_err(|_| FAILED)?;
            let h: Vec<_> = headers.encode_utf16().collect();
            let bytes = body.unwrap_or_default().len() as u32;
            WinHttpSendRequest(req.0, Some(&h), body.map(|b| b.as_ptr().cast()), bytes, bytes, 0)
                .map_err(|_| FAILED)?;
            WinHttpReceiveResponse(req.0, null_mut()).map_err(|_| FAILED)?;
            let mut status = 0u32;
            let mut size = 4;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                None,
                Some((&raw mut status).cast()),
                &mut size,
                null_mut(),
            )
            .map_err(|_| FAILED)?;
            match status {
                200..=299 => Ok(Self {
                    request: req,
                    _connection: conn,
                    _session: session,
                }),
                401 | 403 | 404 => Err("Check GitHub read access"),
                _ => Err(FAILED),
            }
        }
    }

    fn read(&self, buf: &mut [u8]) -> Result<usize> {
        let mut n = 0;
        unsafe {
            WinHttpReadData(
                self.request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut n,
            )
        }
        .map_err(|_| FAILED)?;
        Ok(n as usize)
    }
}

#[derive(Deserialize)]
struct File {
    schema: u32,
    revision: u64,
    profile: Option<String>,
    topic: String,
}

fn fetch() -> Result<(File, serde_json::Value)> {
    let token = key().ok_or(FAILED)?;
    let http = Response::open(
        w!("api.github.com"),
        "/repos/igorch-dev/CreateVpsVpnKotlinConfig/contents/family.json?ref=main",
        &format!(
            "Authorization: Bearer {token}\r\nAccept: application/vnd.github.raw+json\r\nCache-Control: no-cache\r\n"
        ),
        12000,
    )?;
    let mut buf = vec![0; 512 * 1024 + 1];
    let mut used = 0;
    loop {
        let n = http.read(&mut buf[used..])?;
        if n == 0 {
            break;
        }
        used += n;
        if used == buf.len() {
            return Err(INVALID);
        }
    }
    let raw: serde_json::Value = serde_json::from_slice(&buf[..used]).map_err(|_| INVALID)?;
    let file: File = serde_json::from_value(raw.clone()).map_err(|_| INVALID)?;
    if file.schema != 1
        || file.topic.len() != 48
        || !file.topic.bytes().all(|x| x.is_ascii_hexdigit())
        || (file.revision == 0) != file.profile.is_none()
    {
        return Err(INVALID);
    }
    Ok((file, raw))
}

// Parse only the normalized TCP link emitted by the coordinator.
fn parse(link: &str, revision: u64) -> Result<Server> {
    if link.len() > 4096 || revision == 0 {
        return Err(INVALID);
    }
    let (base, query) = link
        .strip_prefix("vless://")
        .and_then(|v| v.split_once('?'))
        .ok_or(INVALID)?;
    let (uuid, authority) = base.split_once('@').ok_or(INVALID)?;
    let (host, port) = authority.rsplit_once(':').ok_or(INVALID)?;
    let port = port.parse::<u16>().map_err(|_| INVALID)?;
    let mut args = HashMap::new();
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').ok_or(INVALID)?;
        if args.insert(name, value).is_some() {
            return Err(INVALID);
        }
    }
    let arg = |k: &str| args.get(k).copied().unwrap_or("");
    let security = arg("security");
    let sni = arg("sni");
    let fp = arg("fp");
    let flow = arg("flow");
    let name = |s: &str| {
        !s.is_empty()
            && s.len() <= 253
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    };
    let host = if let Some(ip) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        ip.parse::<std::net::Ipv6Addr>().map_err(|_| INVALID)?;
        ip
    } else if name(host) {
        host
    } else {
        return Err(INVALID);
    };
    if port == 0
        || uuid.len() != 36
        || !uuid.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
        || arg("type") != "tcp"
        || !matches!(security, "tls" | "reality")
        || !name(sni)
        || fp.is_empty()
        || fp.len() > 32
        || !fp
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || !matches!(flow, "" | "xtls-rprx-vision")
        || !matches!(arg("encryption"), "" | "none")
    {
        return Err(INVALID);
    }
    let pbk = arg("pbk");
    let sid = arg("sid");
    if security == "reality"
        && (pbk.len() != 43
            || !pbk
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            || sid.len() > 16
            || sid.len() % 2 != 0
            || !sid.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(INVALID);
    }
    Ok(Server {
        name: "AutoXrayClient".into(),
        family_revision: revision,
        address: host.into(),
        port,
        uuid: uuid.into(),
        flow: flow.into(),
        security: security.into(),
        sni: sni.into(),
        public_key: pbk.into(),
        short_id: sid.into(),
        fingerprint: fp.into(),
        ..Default::default()
    })
}

pub fn apply(state: &mut State, next: Server) -> Result<bool> {
    let index = state.servers.iter().position(|s| s.family_revision > 0);
    if let Some(i) = index {
        let old = &mut state.servers[i];
        if next.family_revision < old.family_revision {
            return Err("Stale family profile");
        }
        if next.family_revision == old.family_revision && next != *old {
            return Err(INVALID);
        }
        old.family_revision = next.family_revision;
        let changed = *old != next;
        *old = next;
        Ok(changed)
    } else {
        if state.servers.len() == 1
            && state.servers[0].address.is_empty()
            && state.servers[0].uuid.is_empty()
        {
            state.servers[0] = next;
        } else {
            state.servers.push(next);
            state.active = state.servers.len() - 1;
        }
        Ok(true)
    }
}

pub struct Publication {
    pub server: Option<Server>,
    pub policy: Result<Option<Policy>>,
    pub catalog: Result<Option<CatalogRequest>>,
    pub report_key: Option<String>,
}

pub struct Upload {
    pub topic: String,
    pub method: UploadMethod,
    pub payload: Vec<u8>,
}
pub enum UploadMethod {
    Report,
    Catalog { title: String, nonce: String },
}

pub struct Sync {
    stop: Arc<AtomicBool>,
    uploads: mpsc::SyncSender<Upload>,
    pub events: mpsc::Receiver<Result<Publication>>,
    pub catalog_acks: mpsc::Receiver<(String, bool)>,
    pub report_acks: mpsc::Receiver<bool>,
}
impl Drop for Sync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Sync {
    pub fn upload(&self, upload: Upload) -> bool {
        self.uploads.try_send(upload).is_ok()
    }
    pub fn spawn(ctx: egui::Context, id: String) -> Option<Self> {
        key()?;
        if !family_policy::valid_id(&id) { return None; }
        let (tx, events) = mpsc::sync_channel(4);
        let (uploads, outgoing) = mpsc::sync_channel::<Upload>(4);
        let (ack_tx, catalog_acks) = mpsc::channel();
        let (report_tx, report_acks) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let send_stop = stop.clone();
        let send_ctx = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(item) = outgoing.recv() {
                if send_stop.load(Ordering::Relaxed) { break; }
                let okay = upload(&item).is_ok();
                match item.method {
                    UploadMethod::Catalog { nonce, .. } => { let _ = ack_tx.send((nonce, okay)); }
                    UploadMethod::Report => { let _ = report_tx.send(okay); }
                }
                send_ctx.request_repaint();
            }
        });
        let cancelled = stop.clone();
        std::thread::spawn(move || {
            let send = |item| {
                if !cancelled.load(Ordering::Relaxed) && tx.try_send(item).is_ok() {
                    ctx.request_repaint();
                }
            };
            let refresh = || -> Result<String> {
                let (f, raw) = fetch()?;
                let server = f.profile.as_deref().map(|s| parse(s, f.revision)).transpose()?;
                let report_key = raw.get("reportKey").and_then(serde_json::Value::as_str)
                    .filter(|s| (350..=500).contains(&s.len()) && family_reports::report_topic(s).is_ok())
                    .map(str::to_owned);
                send(Ok(Publication {
                    server, report_key,
                    policy: family_policy::read(&raw, &id),
                    catalog: CatalogRequest::read(&raw, &id, family_reports::now()),
                }));
                Ok(f.topic)
            };
            let listen = |topic: &str| -> Result<()> {
                let stream = Response::open(
                    w!("ntfy.sh"),
                    &format!("/{topic}/sse"),
                    "Accept: text/event-stream\r\n",
                    90000,
                )?;
                // Catch up after subscribe; notifications are hints, not policy.
                if refresh()? != topic { return Err(FAILED); }
                let mut buf = [0; 4096];
                let mut line = Vec::new();
                let mut last = Instant::now();
                while !cancelled.load(Ordering::Relaxed) {
                    let count = stream.read(&mut buf)?;
                    if count == 0 { return Err(FAILED); }
                    let mut hinted = false;
                    for &c in &buf[..count] {
                        if c != b'\n' {
                            if line.len() >= 8192 { return Err(FAILED); }
                            line.push(c);
                            continue;
                        }
                        if let Some(data) = line.strip_prefix(b"data:")
                            && let Ok(event) = serde_json::from_slice::<serde_json::Value>(data)
                            && event["event"] == "message" && event["message"] == "sync"
                        {
                            hinted = true;
                        }
                        line.clear();
                    }
                    if hinted {
                        std::thread::sleep(Duration::from_secs(2).saturating_sub(last.elapsed()));
                    }
                    if hinted || last.elapsed() >= Duration::from_secs(300) {
                        if refresh()? != topic { return Err(FAILED); }
                        last = Instant::now();
                    }
                }
                Ok(())
            };
            let mut delay = 5;
            while !cancelled.load(Ordering::Relaxed) {
                let start = Instant::now();
                if let Err(e) = refresh().and_then(|topic| listen(&topic)) {
                    send(Err(e));
                }
                if start.elapsed() > Duration::from_secs(120) { delay = 5; }
                for _ in 0..delay {
                    if cancelled.load(Ordering::Relaxed) { return; }
                    std::thread::sleep(Duration::from_secs(1));
                }
                delay = (delay * 2).min(120);
            }
        });
        Some(Self { stop, uploads, events, catalog_acks, report_acks })
    }
}

fn upload(item: &Upload) -> Result<()> {
    let lowercase_hex = |s: &str, len| s.len() == len && s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !lowercase_hex(&item.topic, 48) || item.payload.is_empty() || item.payload.len() > 1024 * 1024 {
        return Err(INVALID);
    }
    let (method, headers) = match &item.method {
        UploadMethod::Report => (w!("POST"), "Firebase: no\r\nContent-Type: text/plain\r\n".to_owned()),
        UploadMethod::Catalog { title, .. } if lowercase_hex(title, 32) => (
            w!("PUT"), format!("Filename: family-apps.bin\r\nFirebase: no\r\nTitle: {title}\r\n"),
        ),
        _ => return Err(INVALID),
    };
    Response::request(w!("ntfy.sh"), &format!("/{}", item.topic), &headers, 15000,
        method, Some(&item.payload)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        format!(
            "vless://11111111-2222-4333-8444-555555555555@vpn.example.org:443?security=reality&type=tcp&sni=www.example.org&fp=chrome&flow=xtls-rprx-vision&pbk={}&sid=af",
            "A".repeat(43)
        )
    }

    #[test]
    fn canonical_profiles_only() {
        let link = sample();
        assert_eq!(parse(&link, 1).unwrap().port, 443);
        for bad in [
            link.replace("tcp", "ws"),
            link.replace("sid=af", "sid=g"),
            link.replace("443", "0"),
            link.replace("reality", "none"),
            link.replace("www.", "www/"),
            link.replace("pbk=A", "pbk="),
            link.clone() + "&security=tls",
        ] {
            assert!(parse(&bad, 2).is_err());
        }
        assert!(!valid_key("ghp_not_a_reader"));
        assert!(!valid_key("github_pat_injected\r\nAuthorization: secret"));
    }

    #[test]
    fn revisions_and_routing() {
        let mut state = State::default();
        state.servers[0].address = "mine".into();
        let route = state.lists.white_apps.clone();
        let link = sample();
        assert!(apply(&mut state, parse(&link, 1).unwrap()).unwrap());
        assert_eq!(state.active, 1);
        assert_eq!(state.servers[0].address, "mine");
        assert!(!apply(&mut state, parse(&link, 2).unwrap()).unwrap());
        let next = link.replace("vpn.example", "other.example");
        assert!(apply(&mut state, parse(&next, 2).unwrap()).is_err());
        assert!(apply(&mut state, parse(&next, 3).unwrap()).unwrap());
        assert!(apply(&mut state, parse(&link, 2).unwrap()).is_err());
        assert_eq!(state.servers[1].address, "other.example.org");
        assert_eq!(state.lists.white_apps, route);
        assert_eq!(state.servers.len(), 2);
    }
}
