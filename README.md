# Splitray

A native Windows VPN client for Xray with per-app and per-site split tunneling. It lives in the system tray: close the window and it stays in the tray; exit from the tray and the VPN, TUN adapter and routes are gone.

Core: [Xray-core](https://github.com/XTLS/Xray-core). Protocol: VLESS (Reality/TLS, XTLS Vision, WS, gRPC).

## Why Splitray

Splitray is a VPN client that doesn't leave a background tail behind. Most Windows VPN apps run the tunnel in a separate service: you can close the window, but the service keeps the connection and network settings alive. In Splitray the VPN is part of the app itself. Close the app or kill its process, and the tunnel, the virtual network adapter and the routes disappear with it. Nothing keeps running without you.

The second advantage is flexibility: you can route only the apps and sites you choose through the VPN and leave everything else direct. One process does it all — no separate service and no leftovers in the system.

## Features

- Multiple VLESS servers, each usable as its own tunnel.
- Per-app routing by process name, including MSIX/Store apps such as ChatGPT.
- Per-site routing by domain, suffix, `geosite:` or Xray rule prefixes.
- Three simple sections: **What should work through VPN**, **What should not work through VPN**, and **Everything else**.
- Split tunneling can be switched off entirely: all its settings are hidden and traffic goes through the active server.
- Split-tunneling changes (apps, sites, tunnels, ad blocking) apply to the running core immediately, without reconnecting.
- System tray, start with Windows (no UAC), start minimized, optional auto-connect on startup.
- Normal launches reuse an elevated scheduled task: no UAC prompt after installation.
- Starts in the most compact window size (880×620).
- Import a server from an Xray JSON config; import/export the whole profile.
- English and Russian UI (English by default).
- Automatic update check and one-click update from GitHub Releases.

## Installation

Download from the [Releases](https://github.com/igorch-dev/Splitray/releases) page:

| System | File | Variant |
|---|---|---|
| Windows 10/11 x64 | `Splitray-<version>-setup.exe` | installer |
| Windows 10/11 x64 | `Splitray-windows-x64.zip` | portable |

**Installer.** Run it and confirm UAC. Splitray installs to `Program Files`, creates Start Menu and optional desktop shortcuts, adds an uninstaller, and registers an elevated launch task so later starts need no UAC prompt. **Start with Windows** uses the standard per-user Run entry. Settings live in `%APPDATA%\Splitray`.

**Portable.** Unpack and run `Splitray.exe`. Settings live in `config\` next to the exe; nothing is installed.

On first launch open **Servers**, paste the JSON from your Xray panel, or fill in the fields manually.

## Family sync (optional)

In **Servers → Family sync**, enter a dedicated fine-grained GitHub token with **Contents → Read-only** on the private CreateVpsVpnKotlinConfig repository. Never enter an administrator token. The key stays in Windows Credential Manager. Automatic sync is off until you opt in. **Disconnect sync** deletes the key and keeps the last server as a local profile. Settings exports include the VPN credentials, so keep them private.

The first publication selects a managed AutoXrayClient server. Local servers and routing rules remain in place. The background reader follows ntfy.sh server-sent events on a random topic, also in the tray. The provider sees connection metadata and a sync hint. Only GitHub supplies the versioned profile. Connection recovery checks the latest revision. No profile data is accepted from notifications.

A changed profile restarts a running Xray, with rollback on immediate startup failure. Identical and older revisions do not restart it. When disconnected, the new server is saved without starting the VPN. The managed profile supports the coordinator’s VLESS TCP TLS/REALITY format. **Refresh** forces an immediate check.

## Servers

- **+** adds a server, **−** removes the current one. Each server has its own name.
- The active server is the tunnel used by **What should work through VPN**.
- Import JSON: **Replace current** or **Add as new**.
- Changing the active server while the VPN is running applies after reconnect.

## Tray

- Closing the window minimizes Splitray to the tray; the VPN keeps running.
- **Start with Windows** uses the standard per-user `Run` registry entry. At logon it starts a small non-elevated launcher, which immediately runs the elevated task; the window then follows **Start minimized to tray**.
- Left-click the icon to open the window.
- Menu: **Open Splitray**, **Connect / Disconnect**, **Start with Windows**, **Exit**.
- **Exit** stops Xray: the TUN adapter, routes and WFP filters are removed.
- **Start with Windows** adds a standard per-user `Run` entry that starts Splitray at logon and triggers the elevated task, so no UAC prompt appears. Turning it off removes the `Run` entry and keeps the task for manual no-UAC launches.

## Usage

1. **Servers** — add one or more VLESS servers.
2. **Split** — enable split tunneling, open **What should work through VPN** and add apps and sites that must use it, then configure the other two sections.
3. Click **Connect**. The `splitray` TUN comes up and traffic follows the rules.
4. Close the window — Splitray stays in the tray. Use **Exit** in the tray menu to quit completely.

## Split tunneling

The tab has three sections:

- **What should work through VPN** — applications and sites that always use the active server.
- **What should not work through VPN** — applications and sites that always go direct.
- **Everything else** — the tunnel for all remaining traffic: **Direct**, **Active server**, or a specific server.

Rules:

| # | Rule | Destination |
|---|------|-------------|
| 1 | local addresses (`geoip:private`) | direct |
| 2 | ads (`geosite:category-ads-all`) | block |
| 3 | sites from **What should work through VPN** | active server |
| 4 | applications from **What should work through VPN** | active server |
| 5 | sites from **What should not work through VPN** | direct |
| 6 | applications from **What should not work through VPN** | direct |
| 7 | everything else | the **Everything else** tunnel |

If an item matches both lists, **What should work through VPN** wins.

**Applications.** Pick from the drop-down with icons; the search field inside the drop-down filters the list as you type. Splitray collects programs from the Start Menu, the registry, MSIX manifests and running processes (ChatGPT and other Store apps are found too). **Other…** opens a file picker for an `.exe`; **Refresh** rescans. Added applications are shown as horizontal chips next to the sites.

**Sites.** Add them as chips: type `example.com` or paste `https://example.com/page` and press Enter / **Add**. The input is normalized to `example.com`, and each site becomes a chip with a remove button. There is no predefined site catalog. Xray prefixes such as `full:`, `domain:`, `keyword:`, `regexp:` and `geosite:` are supported.

**Advanced settings** (IPv6, ad blocking, MTU) are hidden in a collapsible section at the bottom of the tab. Ad blocking is applied live; IPv6 and MTU apply after reconnect.

Changes to applications, sites, the **Everything else** tunnel and ad blocking are sent to the running Xray core through its local API. No reconnect is needed.

Domain routing uses TLS SNI / HTTP Host / QUIC sniffing, so even a poisoned DNS answer does not matter: the connection is sent to the server by name, and the server resolves it.

## Settings and updates

- **Language** — English (default) or Russian. Applies immediately, including the tray menu.
- **Export settings…** / **Import settings…** — the whole profile (servers, lists, options) in one JSON file. The file contains UUIDs and keys, so keep it safe.
- **Connect on startup** — connects to the active server when Splitray starts, including autostart at logon.
- **Check for updates on startup** — a silent GitHub Releases check.
- **Install automatically when VPN is off** — download and install an update without asking.
- **About** shows the version, update status, **Check for updates** and **Download and install**.

## Clean exit

- Xray runs as a child process of the GUI with a Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`): if the GUI is killed, Xray is killed too.
- The TUN adapter, routes (`0.0.0.0/1`, `128.0.0.0/1`, `::/1`, `8000::/1`) and dynamic WFP filters belong to the process and disappear with it.
- The system proxy and system DNS are not changed; no service is installed.

## Limitations

- TUN requires administrator rights. The installer registers an elevated launch task, so normal launches and the standard Run-key autostart need no UAC prompt; portable use or a missing/deleted task falls back to UAC.
- Per-app routing on Windows matches the process that owns a connection. Traffic from system services (`svchost`, PID 4) cannot be attributed and follows **Everything else**.
- An app using its own DoH/DoT can bypass domain rules at the DNS level, but TLS SNI is still visible and domain routing still works. Add IP rules for non-TLS traffic.
- IPv6 can be disabled in Advanced settings; `misconfigtun` then blocks it to prevent leaks.
- There is no kill switch: if the VPN fails, traffic goes direct.

## Building from source

Rust (stable, MSVC) and Visual Studio Build Tools with the Windows SDK are required.

```bash
git clone https://github.com/igorch-dev/Splitray.git
cd Splitray/gui
cargo build --release
```

Put the resulting `splitray.exe` next to the `app` folder:

```
Splitray\
  Splitray.exe
  app\xray.exe
  app\wintun.dll
  app\geoip.dat
  app\geosite.dat
```

The core and geo files are not committed: the release workflow downloads `Xray-windows-64.zip` from GitHub.

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
iscc /DMyAppVersion=0.0.8 installer\splitray.iss
```

Noto Sans Symbols 2 and Noto Emoji are distributed under the SIL Open Font License 1.1 (`assets/Noto-OFL.txt`).

License: MIT.


### Управление из CreateVpsVpnKotlin

Один раз включите семейную синхронизацию в Splitray с отдельным fine-grained
токеном GitHub только для чтения `CreateVpsVpnKotlinConfig`. Координатор должен
опубликовать профиль со своим публичным ключом отчётов. Токен хранится в
Диспетчере учётных данных Windows, а не в релизе или настройках приложения.

Пока Splitray открыт или находится в трее, в координаторе появится устройство
Splitray Windows. По коду установки можно включать и выключать VPN и менять
маршрутизацию. Команды загружаются из приватного репозитория и применяются только
к указанной установке один раз. Для запуска VPN Splitray уже должен быть
запущен со штатными правами администратора; команды не обходят UAC.

Сигналы ntfy не содержат команд. В обратном направлении ntfy передаёт только
зашифрованные отчёты и, по явному запросу, зашифрованный перечень приложений.
В каталог не уходят пути, параметры запуска и данные о трафике. Правила из
координатора используют режимы «все», «через VPN» или «в обход VPN» и временно
заменяют локальные правила: локальные списки сохраняются, а ручное изменение
маршрутизации возвращает их в действие.


### Обновления

Splitray может проверять наличие версии при запуске, но не устанавливает
обновления сам. В разделе «О программе» сначала скачайте и проверьте
обновление, затем откройте видимый установщик. Splitray останется открытым.
Чтобы освободить файлы программы, нажмите «Закрыть Splitray для установки»,
а затем продолжите в мастере. При отказе UAC или ошибке запуска программа
останется открытой. Для portable-версии Splitray покажет скачанный архив
и не заменит файлы за вас.
