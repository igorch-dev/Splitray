"""Shared profile fields follow gui/src/model.rs. Only emit known sing-box options."""
import re
from urllib.parse import urlsplit
from uuid import UUID


def import_xray(data):
    out = next((o for o in data.get("outbounds", [data]) if o.get("protocol") == "vless"), None)
    if not out:
        raise ValueError("Нет VLESS outbound")
    node = out["settings"]["vnext"][0]
    user = node["users"][0]
    stream = out["streamSettings"]
    security = stream.get("security", "none")
    tls = stream.get(security + "Settings", {})
    ws = stream.get("wsSettings", {})
    return dict(name=out.get("tag") or node["address"], address=node["address"],
                port=node["port"], uuid=user["id"], flow=user.get("flow", ""),
                security=security, network=stream.get("network", "tcp"),
                sni=tls.get("serverName", ""), fingerprint=tls.get("fingerprint", "chrome"),
                public_key=tls.get("publicKey") or tls.get("password", ""),
                short_id=tls.get("shortId", ""), ws_path=ws.get("path", "/"),
                ws_host=ws.get("headers", {}).get("Host", ws.get("host", "")),
                grpc_service=stream.get("grpcSettings", {}).get("serviceName", ""))


def outbound(s, tag):
    if any(not isinstance(v, str) for k, v in s.items() if k not in ("port", "family_revision")):
        raise ValueError("Некорректные поля сервера")
    port = int(s["port"])
    if not 1 <= port <= 65535 or not s["address"].strip():
        raise ValueError("Проверьте адрес и порт")
    flow = s.get("flow", "")
    net = s.get("network", "tcp")
    if net not in ("raw", "tcp", "grpc", "ws") or (flow and
            (flow != "xtls-rprx-vision" or net in ("grpc", "ws"))):
        raise ValueError("Неподдерживаемый транспорт или flow")
    tls = dict(enabled=True, server_name=s.get("sni") or s["address"],
               utls=dict(enabled=True, fingerprint=s.get("fingerprint") or "chrome"))
    if s["security"] == "reality":
        if not s.get("public_key") or not s.get("sni"):
            raise ValueError("Для Reality заполните SNI и публичный ключ")
        tls["reality"] = dict(enabled=True, public_key=s["public_key"], short_id=s.get("short_id", ""))
    elif s["security"] != "tls":
        raise ValueError("Поддерживаются только TLS и Reality")
    result = dict(type="vless", tag=tag, server=s["address"], server_port=port,
                  uuid=str(UUID(s["uuid"])), flow=flow, tls=tls, domain_resolver="local")
    if net == "ws":
        result["transport"] = dict(type="ws", path=s.get("ws_path") or "/",
                                   headers={"Host": s.get("ws_host") or tls["server_name"]})
    if net == "grpc":
        result["transport"] = dict(type="grpc", service_name=s.get("grpc_service", ""))
    return result


def entries(raw):
    return [v for line in raw.splitlines() if (v := line.strip()) and not v.startswith("#")]


def matches(lists, prefix):
    fields = {}
    for value in entries(lists.get(prefix + "_domains", "")):
        kind, sep, body = value.partition(":")
        if not sep or kind in ("http", "https"):
            kind, body = "domain", value
        key = {"full": "domain", "domain": "domain_suffix", "keyword": "domain_keyword",
               "regexp": "domain_regex"}.get(kind)
        if not key or not body:
            raise ValueError(f"Недопустимое правило сайта: {value}")
        if kind in ("full", "domain"):
            host = urlsplit(body if "://" in body else "//" + body).hostname
            if not host or not re.fullmatch(r"[\w.-]+", host.strip(".")):
                raise ValueError(f"Проверьте домен: {value}")
            body = host.strip(".").encode("idna").decode()
        fields.setdefault(key, []).append(body)
    for app in entries(lists.get(prefix + "_apps", "")):
        key = "process_path" if app.startswith("/") else "process_name"
        fields.setdefault(key, []).append(app)
    return fields


def compile_config(profile):
    servers = profile["servers"]
    active = profile["active"]
    if not isinstance(servers, list) or type(active) != int or not 0 <= active < len(servers):
        raise ValueError("Выберите сервер")
    proxy = f"srv-{active}"
    settings, lists = profile["settings"], profile["lists"]
    mtu = int(settings.get("mtu", 1500))
    if not 1280 <= mtu <= 9000:
        raise ValueError("MTU вне диапазона")
    routes = [dict(action="sniff"), dict(port=53, action="hijack-dns"),
              dict(ip_is_private=True, action="route", outbound="direct")]
    final = proxy
    if settings["split_enabled"]:
        for prefix, target in [("white", proxy), ("black", "direct")]:
            for key, values in matches(lists, prefix).items():
                routes.append({key: values, "action": "route", "outbound": target})
        final = lists.get("default_target") or proxy
    outs = [dict(type="direct", tag="direct")]
    for i, server in enumerate(servers):
        outs.append(outbound(server, f"srv-{i}"))
    if final not in [o["tag"] for o in outs]:
        raise ValueError("Выберите маршрут для остального трафика")
    return dict(
        log=dict(level="warn"),
        dns=dict(servers=[dict(type="local", tag="local"),
                          dict(type="tls", tag="remote", server="1.1.1.1", detour=proxy)],
                 final="remote", reverse_mapping=True),
        inbounds=[dict(type="tun", interface_name="splitray0", mtu=mtu,
                       address=["172.29.254.1/30", "fdfe:dcba:9876::1/126"],
                       auto_route=True, strict_route=True, stack="system")],
        outbounds=outs,
        route=dict(auto_detect_interface=True, find_process=True, rules=routes, final=final,
                   default_domain_resolver="local"))
