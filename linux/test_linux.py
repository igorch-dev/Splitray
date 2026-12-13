import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
import threading
import time
import unittest

from helper import session
from model import compile_config, import_xray

XRAY = {
    "protocol": "vless",
    "settings": {"vnext": [{"address": "edge.example.org", "port": 443,
                           "users": [{"id": "45615677-b25e-4616-b94e-606b23114302"}]}]},
    "streamSettings": {"security": "tls", "network": "ws",
                       "wsSettings": {"path": "/ws", "headers": {"Host": "example.org"}}}
}


def profile():
    server = import_xray(XRAY)
    reality = dict(server, security="reality", sni="example.org", network="tcp",
                   public_key="AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA",
                   short_id="01234567", flow="xtls-rprx-vision")
    return dict(servers=[server, reality, dict(server, network="grpc", grpc_service="rpc")],
                active=1, settings=dict(split_enabled=True),
                lists=dict(white_apps="firefox\n/usr/bin/curl", black_apps="firefox",
                           white_domains="https://Example.org/a\n.рф\nfull:api.example.org",
                           black_domains="keyword:test\nregexp:^ads", default_target="srv-2"))


class Routing(unittest.TestCase):
    def test_priority(self):
        config = compile_config(profile())
        self.assertEqual(config["outbounds"][1]["transport"]["headers"]["Host"], "example.org")
        route = config["route"]
        self.assertEqual(route["final"], "srv-2")
        rules = route["rules"]
        self.assertTrue(rules[2]["ip_is_private"])
        self.assertEqual(rules[3]["domain_suffix"], ["example.org", "xn--p1ai"])
        self.assertEqual(rules[4]["domain"], ["api.example.org"])
        self.assertEqual(rules[5]["process_name"], ["firefox"])
        self.assertEqual(rules[6]["process_path"], ["/usr/bin/curl"])
        self.assertEqual([r["outbound"] for r in rules[3:]], ["srv-1"]*4 + ["direct"]*3)

    def test_defaults(self):
        p = profile()
        for value, expected in [("", "srv-1"), ("direct", "direct")]:
            p["lists"]["default_target"] = value
            self.assertEqual(compile_config(p)["route"]["final"], expected)
        p["settings"]["split_enabled"] = False
        route = compile_config(p)["route"]
        self.assertEqual(route["final"], "srv-1")
        self.assertEqual(len(route["rules"]), 3)

    def test_invalid(self):
        for key, value in [("default_target", "srv-9"), ("white_domains", "geosite:cn")]:
            p = profile()
            p["lists"][key] = value
            with self.assertRaises(ValueError):
                compile_config(p)
        for key, value in [("security", "none"), ("port", -1), ("uuid", "bad"), ("network", "unknown")]:
            p = profile()
            p["servers"][0][key] = value
            with self.assertRaises(ValueError):
                compile_config(p)

    @unittest.skipUnless(shutil.which("sing-box"), "sing-box missing")
    def test_core(self):
        for split in (True, False):
            p = profile()
            p["settings"]["split_enabled"] = split
            subprocess.run(["sing-box", "check", "-c", "stdin"], check=True,
                           input=json.dumps(compile_config(p)).encode())


class Lifecycle(unittest.TestCase):
    def test_pipe_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            core = Path(tmp) / "fake"
            pid = Path(tmp) / "pid"
            core.write_text(f"#!/bin/sh\ncat >/dev/null\necho $$ > {pid}\nexec sleep 12\n")
            core.chmod(0o700)
            r, w = os.pipe()
            with os.fdopen(r, "rb") as control:
                def close():
                    for _ in range(100):
                        if pid.exists():
                            break
                        time.sleep(.01)
                    os.close(w)
                thread = threading.Thread(target=close)
                thread.start()
                session({}, control, str(core))
                thread.join()
                with self.assertRaises(ProcessLookupError):
                    os.kill(int(pid.read_text()), 0)

    def test_crash(self):
        with self.assertRaises(RuntimeError):
            session({}, self.control, "/usr/bin/false")

    def setUp(self):
        r, w = os.pipe()
        self.control = os.fdopen(r, "rb")
        self.addCleanup(self.control.close)
        self.addCleanup(os.close, w)


@unittest.skipUnless(os.getenv("QT_QPA_PLATFORM") == "offscreen", "set QT_QPA_PLATFORM=offscreen")
class Interface(unittest.TestCase):
    def test_profile(self):
        ui = runpy.run_path("splitray")
        app = ui["QApplication"]([])
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "profile.json"
            ui["save"].__globals__["PROFILE"] = dest
            window = ui["Window"]()
            window.apply(profile())
            window.show()
            app.processEvents()
            p = window.persist()
            self.assertEqual(p["active"], 1)
            self.assertEqual(p["lists"]["default_target"], "srv-2")
            self.assertEqual(dest.stat().st_mode & 0o777, 0o600)
            self.assertEqual(ui["Window"]().persist(), p)
            window.hide()
