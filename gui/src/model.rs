use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Server {
    #[serde(default)]
    pub family_revision: u64,
    #[serde(default)]
    pub name: String,
    pub address: String,
    pub port: u16,
    pub uuid: String,
    pub flow: String,
    pub security: String,
    pub network: String,
    pub sni: String,
    pub public_key: String,
    pub short_id: String,
    pub fingerprint: String,
    pub ws_path: String,
    pub ws_host: String,
    pub grpc_service: String,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            family_revision: 0,
            name: "Server 1".into(),
            address: String::new(),
            port: 443,
            uuid: String::new(),
            flow: "xtls-rprx-vision".into(),
            security: "reality".into(),
            network: "tcp".into(),
            sni: String::new(),
            public_key: String::new(),
            short_id: String::new(),
            fingerprint: "chrome".into(),
            ws_path: "/".into(),
            ws_host: String::new(),
            grpc_service: String::new(),
        }
    }
}

impl Server {
    pub fn label(&self, index: usize) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            if self.address.trim().is_empty() {
                format!("{} {}", crate::i18n::t("Server"), index + 1)
            } else {
                self.address.clone()
            }
        } else {
            name.to_string()
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_language() -> String {
    "en".into()
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    pub log_level: String,
    pub ipv6: bool,
    pub mtu: u32,
    pub block_ads: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub split_enabled: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default)]
    pub vpn_on_start: bool,
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default)]
    pub auto_install: bool,
    /// Legacy field, migration only.
    #[serde(default, rename = "final_outbound", skip_serializing)]
    pub legacy_final_outbound: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            log_level: "info".into(),
            ipv6: true,
            mtu: 1500,
            block_ads: true,
            language: "en".into(),
            split_enabled: true,
            autostart: false,
            start_minimized: false,
            vpn_on_start: false,
            auto_update: true,
            auto_install: false,
            legacy_final_outbound: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Lists {
    /// Whitelist: always through the selected tunnel.
    #[serde(default, alias = "proxy_apps")]
    pub white_apps: String,
    /// Blacklist: always direct (or through its own tunnel).
    #[serde(default, alias = "direct_apps")]
    pub black_apps: String,
    #[serde(default, alias = "proxy_domains")]
    pub white_domains: String,
    #[serde(default, alias = "direct_domains")]
    pub black_domains: String,
    /// Legacy blacklist target. Ignored: "should not work through VPN" always goes direct.
    #[serde(default)]
    pub black_target: String,
    /// Legacy whitelist target. Ignored: "should work through VPN" always uses the active server.
    #[serde(default)]
    pub white_target: String,
    #[serde(default)]
    pub default_target: String,
    /// Legacy active-list selector. Both lists are applied now.
    #[serde(default)]
    pub active_list: String,
}

impl Default for Lists {
    fn default() -> Self {
        Self {
            white_apps: "chrome.exe\nfirefox.exe\nmsedge.exe\nbrave.exe\nDiscord.exe\nSpotify.exe\n"
                .into(),
            black_apps: "# Examples — uncomment or add your own:\n# Sberbank.exe\n# Tinkoff.exe\n# steam.exe\n# qbittorrent.exe\n"
                .into(),
            white_domains: "openai.com\nchatgpt.com\nanthropic.com\nclaude.ai\ngoogle.com\ngstatic.com\ngoogleapis.com\ngooglevideo.com\nyoutube.com\nytimg.com\nggpht.com\ngithub.com\ngithubusercontent.com\ngithubassets.com\ngitlab.com\ntelegram.org\nt.me\ntelegram.me\ndiscord.com\ndiscordapp.com\ndiscord.gg\ninstagram.com\ncdninstagram.com\nfacebook.com\nfbcdn.net\nx.com\ntwitter.com\ntwimg.com\nlinkedin.com\nreddit.com\nredd.it\nmedium.com\nwikipedia.org\nwikimedia.org\ndocker.com\ndocker.io\nnpmjs.com\npypi.org\npython.org\nrust-lang.org\ngolang.org\ncloudflare-dns.com\nspotify.com\nsoundcloud.com\nnotion.so\nfigma.com\nslack.com\n"
                .into(),
            black_domains: ".ru\n.рф\nyandex.net\nya.ru\nvk.com\nvk.ru\nok.ru\nmail.ru\ngosuslugi.ru\nsber.ru\nsberbank.ru\ntinkoff.ru\ntbank.ru\nalfabank.ru\nozon.ru\nwildberries.ru\navito.ru\nkinopoisk.ru\nrutube.ru\ndzen.ru\nmax.ru\n2gis.ru\nmos.ru\nnalog.ru\n"
                .into(),
            black_target: "direct".into(),
            white_target: String::new(),
            default_target: String::new(),
            active_list: "white".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct State {
    #[serde(default)]
    pub family_control: crate::family_policy::Control,
    #[serde(default)]
    pub servers: Vec<Server>,
    #[serde(default)]
    pub active: usize,
    /// Legacy single-server field, migration only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub lists: Lists,
}

impl Default for State {
    fn default() -> Self {
        Self {
            family_control: Default::default(),
            servers: vec![Server::default()],
            active: 0,
            server: None,
            settings: Settings::default(),
            lists: Lists::default(),
        }
    }
}

impl State {
    pub fn normalize(&mut self) {
        if self.servers.is_empty() {
            let server = self.server.take().unwrap_or_default();
            self.servers.push(server);
        } else {
            self.server = None;
        }
        if self.active >= self.servers.len() {
            self.active = 0;
        }

        if self.lists.default_target.is_empty()
            && self.settings.legacy_final_outbound == "direct"
        {
            self.lists.default_target = "direct".into();
        }
    }

    pub fn active_server(&self) -> Option<&Server> {
        self.servers.get(self.active)
    }
}

/// Settings directory: next to the exe (portable) or %APPDATA%\Splitray.
pub fn config_dir(root: &std::path::Path) -> std::path::PathBuf {
    if root.join("portable.txt").exists() || root.join("config").exists() {
        root.join("config")
    } else {
        std::env::var_os("APPDATA")
            .map(|p| std::path::PathBuf::from(p).join("Splitray"))
            .unwrap_or_else(|| root.join("config"))
    }
}

pub fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.to_string())
        .collect()
}

pub fn add_app(text: &mut String, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    if lines(text).iter().any(|l| l.eq_ignore_ascii_case(value)) {
        return;
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(value);
    text.push('\n');
}

pub fn remove_app(text: &mut String, value: &str) {
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().eq_ignore_ascii_case(value))
        .collect();
    *text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
}

fn normalize_domain(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    if s.contains(':') {
        return s.to_string();
    }
    let s = s.strip_prefix("*.").unwrap_or(s);
    let s = s.strip_prefix('.').unwrap_or(s);
    format!("domain:{s}")
}

fn domain_rules(list: &[String]) -> Vec<String> {
    list.iter()
        .map(|s| normalize_domain(s))
        .filter(|s| !s.is_empty())
        .collect()
}

fn server_json(s: &Server, index: usize) -> Value {
    let mut user = json!({ "encryption": "none", "id": s.uuid });
    if !s.flow.trim().is_empty() {
        user["flow"] = json!(s.flow.trim());
    }

    let mut stream = json!({ "network": s.network, "security": s.security });
    match s.security.as_str() {
        "reality" => {
            stream["realitySettings"] = json!({
                "fingerprint": s.fingerprint,
                "publicKey": s.public_key,
                "serverName": s.sni,
                "shortId": s.short_id,
                "spiderX": ""
            });
        }
        "tls" => {
            stream["tlsSettings"] = json!({
                "serverName": s.sni,
                "fingerprint": s.fingerprint
            });
        }
        _ => {}
    }
    match s.network.as_str() {
        "ws" => {
            let mut ws = json!({ "path": s.ws_path });
            if !s.ws_host.trim().is_empty() {
                ws["headers"] = json!({ "Host": s.ws_host });
            }
            stream["wsSettings"] = ws;
        }
        "grpc" => {
            stream["grpcSettings"] = json!({ "serviceName": s.grpc_service });
        }
        _ => {}
    }

    json!({
        "tag": format!("srv-{index}"),
        "protocol": "vless",
        "settings": {
            "vnext": [{
                "address": s.address,
                "port": s.port,
                "users": [user]
            }]
        },
        "streamSettings": stream
    })
}

pub fn build_config(state: &State, api_port: u16) -> Value {
    let st = &state.settings;
    let servers = &state.servers;
    let active = if servers.is_empty() {
        0
    } else {
        state.active.min(servers.len() - 1)
    };

    let mut outbounds: Vec<Value> = Vec::new();
    if let Some(server) = servers.get(active) {
        outbounds.push(server_json(server, active));
    }
    for (index, server) in servers.iter().enumerate() {
        if index != active {
            outbounds.push(server_json(server, index));
        }
    }
    outbounds.push(json!({ "tag": "direct", "protocol": "freedom" }));
    outbounds.push(json!({ "tag": "block", "protocol": "blackhole" }));

    let mut gateway = vec!["172.19.0.1/30"];
    let mut routes = vec!["0.0.0.0/1", "128.0.0.0/1"];
    if st.ipv6 {
        gateway.push("fdfe:dcba:9876::1/126");
        routes.push("::/1");
        routes.push("8000::/1");
    }

    let tun = json!({
        "port": 0,
        "protocol": "tun",
        "settings": {
            "name": "splitray",
            "desc": "Splitray",
            "mtu": st.mtu,
            "gateway": gateway,
            "autoSystemRoutingTable": routes,
            "autoOutboundsInterface": "auto",
            "autoSystemWfpBlockLeak": ["misconfigtun"]
        },
        "sniffing": {
            "enabled": true,
            "destOverride": ["http", "tls", "quic"]
        }
    });
    let api = json!({
        "tag": "api",
        "listen": "127.0.0.1",
        "port": api_port,
        "protocol": "dokodemo-door",
        "settings": { "address": "127.0.0.1" }
    });

    json!({
        "log": { "loglevel": st.log_level },
        "api": { "tag": "api", "services": ["RoutingService"] },
        "inbounds": [api, tun],
        "outbounds": outbounds,
        "routing": routing_config(state)
    })
}

/// Routing rules only. Used both for the initial config and for live updates
/// through the Xray API.
pub fn routing_config(state: &State) -> Value {
    let st = &state.settings;
    let servers = &state.servers;
    let active = if servers.is_empty() {
        0
    } else {
        state.active.min(servers.len() - 1)
    };

    let resolve = |target: &str| -> String {
        if target == "direct" {
            return "direct".into();
        }
        if let Some(rest) = target.strip_prefix("srv-") {
            if let Ok(index) = rest.parse::<usize>() {
                if index < servers.len() {
                    return format!("srv-{index}");
                }
            }
        }
        format!("srv-{active}")
    };

    let default = if st.split_enabled {
        resolve(&state.lists.default_target)
    } else {
        format!("srv-{active}")
    };

    let mut rules: Vec<Value> = Vec::new();
    rules.push(json!({ "type": "field", "inboundTag": ["api"], "outboundTag": "api" }));
    rules.push(json!({ "type": "field", "ip": ["geoip:private"], "outboundTag": "direct" }));

    if st.block_ads {
        rules.push(json!({
            "type": "field",
            "domain": ["geosite:category-ads-all"],
            "outboundTag": "block"
        }));
    }

    if let Some(routes) = &state.family_control.routing {
        use crate::family_policy::Mode;
        let proxy = format!("srv-{active}");
        let (listed, rest) = match routes.mode {
            Mode::All => (None, proxy),
            Mode::Include => (Some(proxy), "direct".into()),
            Mode::Exclude => (Some("direct".into()), proxy),
        };
        if let Some(target) = listed {
            rules.push(json!({"type":"field","process":routes.apps,"outboundTag":target}));
        }
        rules.push(json!({"type":"field","network":"tcp,udp","outboundTag":rest}));
        return json!({"domainStrategy":"AsIs","rules":rules});
    }

    // Both lists are always applied: "should work through VPN" wins over
    // "should not work through VPN", and everything unmatched goes to the
    // target chosen in "Everything else".
    if st.split_enabled {
        let vpn = format!("srv-{active}");

        let domains = domain_rules(&lines(&state.lists.white_domains));
        if !domains.is_empty() {
            rules.push(json!({ "type": "field", "domain": domains, "outboundTag": vpn }));
        }
        let apps = lines(&state.lists.white_apps);
        if !apps.is_empty() {
            rules.push(json!({ "type": "field", "process": apps, "outboundTag": vpn }));
        }

        let domains = domain_rules(&lines(&state.lists.black_domains));
        if !domains.is_empty() {
            rules.push(json!({ "type": "field", "domain": domains, "outboundTag": "direct" }));
        }
        let apps = lines(&state.lists.black_apps);
        if !apps.is_empty() {
            rules.push(json!({ "type": "field", "process": apps, "outboundTag": "direct" }));
        }
    }

    rules.push(json!({ "type": "field", "network": "tcp,udp", "outboundTag": default }));

    json!({
        "domainStrategy": "AsIs",
        "rules": rules
    })
}

/// Import from an Xray panel: JSON with outbounds[].protocol == "vless".
pub fn import_xray_json(text: &str) -> Result<Server, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("JSON: {e}"))?;
    let list = v
        .get("outbounds")
        .and_then(|o| o.as_array())
        .ok_or("No outbounds in the JSON")?;
    let ob = list
        .iter()
        .find(|o| o.get("protocol").and_then(|p| p.as_str()) == Some("vless"))
        .ok_or("No outbound with protocol = vless")?;

    let vnext = ob
        .pointer("/settings/vnext/0")
        .ok_or("Missing settings.vnext[0]")?;
    let user = vnext
        .pointer("/users/0")
        .ok_or("Missing settings.vnext[0].users[0]")?;
    let stream = ob.get("streamSettings").cloned().unwrap_or(json!({}));
    let reality = stream.get("realitySettings").cloned().unwrap_or(json!({}));

    let address = vnext
        .get("address")
        .and_then(|x| x.as_str())
        .ok_or("Missing address")?
        .to_string();

    let server = Server {
        family_revision: 0,
        name: address.clone(),
        address,
        port: vnext
            .get("port")
            .and_then(|x| x.as_u64())
            .unwrap_or(443) as u16,
        uuid: user
            .get("id")
            .and_then(|x| x.as_str())
            .ok_or("Missing id")?
            .to_string(),
        flow: user
            .get("flow")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        security: stream
            .get("security")
            .and_then(|x| x.as_str())
            .unwrap_or("none")
            .to_string(),
        network: stream
            .get("network")
            .and_then(|x| x.as_str())
            .unwrap_or("tcp")
            .to_string(),
        sni: reality
            .get("serverName")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        public_key: reality
            .get("publicKey")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        short_id: reality
            .get("shortId")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        fingerprint: reality
            .get("fingerprint")
            .and_then(|x| x.as_str())
            .unwrap_or("chrome")
            .to_string(),
        ws_path: stream
            .pointer("/wsSettings/path")
            .and_then(|x| x.as_str())
            .unwrap_or("/")
            .to_string(),
        ws_host: stream
            .pointer("/wsSettings/headers/Host")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        grpc_service: stream
            .pointer("/grpcSettings/serviceName")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
    };
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule_with<'a>(rules: &'a [Value], key: &str, value: &str) -> &'a Value {
        rules
            .iter()
            .find(|rule| {
                rule[key]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item == value))
            })
            .expect("rule not found")
    }

    #[test]
    fn both_lists_are_applied() {
        let mut state = State::default();
        state.settings.split_enabled = true;
        state.lists.white_apps = "vpn.exe".into();
        state.lists.black_apps = "direct.exe".into();
        state.lists.white_domains = "vpn.example".into();
        state.lists.black_domains = "direct.example".into();
        state.lists.default_target = "direct".into();

        let cfg = build_config(&state, 18085);
        let rules = cfg["routing"]["rules"].as_array().unwrap();

        assert_eq!(rules[0]["inboundTag"][0].as_str(), Some("api"));
        assert_eq!(rules[0]["outboundTag"].as_str(), Some("api"));
        assert_eq!(
            rule_with(rules, "process", "vpn.exe")["outboundTag"].as_str(),
            Some("srv-0")
        );
        assert_eq!(
            rule_with(rules, "process", "direct.exe")["outboundTag"].as_str(),
            Some("direct")
        );
        assert_eq!(
            rule_with(rules, "domain", "domain:vpn.example")["outboundTag"].as_str(),
            Some("srv-0")
        );
        assert_eq!(
            rule_with(rules, "domain", "domain:direct.example")["outboundTag"].as_str(),
            Some("direct")
        );
        assert_eq!(rules.last().unwrap()["outboundTag"].as_str(), Some("direct"));
    }

    #[test]
    fn coordinator_routes_match_android_one_list_modes() {
        use crate::family_policy::{LocalRouting, Mode};
        for (mode, listed, remainder) in [
            (Mode::All, None, "srv-0"),
            (Mode::Include, Some("srv-0"), "direct"),
            (Mode::Exclude, Some("direct"), "srv-0"),
        ] {
            let mut state = State::default();
            let original = state.lists.white_domains.clone();
            state.family_control.routing = Some(LocalRouting { mode, apps: if mode == Mode::All {
                vec![]
            } else { vec!["fixture.exe".into()] } });
            let config = routing_config(&state);
            let rules = config["rules"].as_array().unwrap();
            assert_eq!(rules.last().unwrap()["outboundTag"], remainder);
            assert_eq!(rules.iter().find(|r| r["process"] == json!(["fixture.exe"]))
                .and_then(|r| r["outboundTag"].as_str()), listed);
            assert!(!rules.iter().any(|r| r["domain"].as_array().is_some_and(|domains| domains.contains(&json!("domain:openai.com")))));
            assert_eq!(state.lists.white_domains, original);
        }
    }

    #[test]
    fn everything_else_can_use_another_server() {
        let mut state = State::default();
        state.servers.push(Server::default());
        state.settings.split_enabled = true;
        state.lists.white_apps.clear();
        state.lists.black_apps.clear();
        state.lists.white_domains.clear();
        state.lists.black_domains.clear();
        state.lists.default_target = "srv-1".into();

        let cfg = build_config(&state, 18085);
        let rules = cfg["routing"]["rules"].as_array().unwrap();
        assert_eq!(rules.last().unwrap()["outboundTag"].as_str(), Some("srv-1"));
    }
}
