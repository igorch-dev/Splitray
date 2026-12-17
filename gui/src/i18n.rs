use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En = 0,
    Ru = 1,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("ru") { Lang::Ru } else { Lang::En }
    }

    pub fn code(self) -> &'static str {
        match self { Lang::En => "en", Lang::Ru => "ru" }
    }

    pub fn name(self) -> &'static str {
        match self { Lang::En => "English", Lang::Ru => "Русский" }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn current_lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::Ru } else { Lang::En }
}

pub fn t(en: &'static str) -> &'static str {
    if current_lang() == Lang::En { return en; }
    match en {
        "Family sync" => "Семейный VPN",
        "Family sync failed" => "Ошибка синхронизации",
        "Use a read-only fine-grained GitHub token" => "Нужен fine-grained токен GitHub только для чтения",
        "Read-only token for CreateVpsVpnKotlinConfig. Signals via ntfy.sh. The family server will be selected." => "Токен только для чтения CreateVpsVpnKotlinConfig. Сигналы через ntfy.sh. Будет выбран семейный сервер.",
        "Check GitHub read access" => "Проверьте доступ к GitHub",
        "Enable sync" => "Подключить",
        "Disconnect sync" => "Отключить синхронизацию",
        "Checking GitHub" => "Проверка GitHub…",
        "Up to date" => "Профиль актуален",
        "Waiting for coordinator" => "Ожидание публикации",
        "Invalid family profile" => "Неверный профиль",
        "Stale family profile" => "Устаревшая версия",
        "Invalid device policy" => "Неверная команда координатора",
        "Unknown application" => "Приложение не найдено. Обновите список в координаторе",
        "Administrator required" => "Для включения VPN нужны права администратора",
        "Checking VPN start" => "Проверка запуска VPN…",
        "Installation ID" => "Код установки",
        "Coordinator routing" => "Маршрутизация координатора",
        "All applications" => "Все приложения",
        "Admin" => "Админ",
        "Address" => "Адрес",
        "Active server" => "Активный сервер",
        "Active list:" => "Активный список:",
        "Security" => "Безопасность",
        "White" => "Белый",
        "Whitelist" => "Белый список",
        "Block ads (geosite:category-ads-all)" => "Блокировать рекламу (geosite:category-ads-all)",
        "Enable split tunneling" => "Включить раздельное туннелирование",
        "Everything else:" => "Всё остальное:",
        "Paste the whole JSON — the server will be added or replace the current one." => "Вставьте JSON целиком — сервер добавится или заменит текущий.",
        "Choose a program" => "Выберите программу",
        "Exit" => "Выход",
        "yes" => "да",
        "Add" => "Добавить",
        "Add as new" => "Добавить как новый",
        "Add application…" => "Добавить приложение…",
        "Add server" => "Добавить сервер",
        "Add a server" => "Добавьте сервер",
        "Advanced settings" => "Дополнительные настройки",
        "Other… (choose .exe)" => "Другое… (выбрать .exe)",
        "Replace current" => "Заменить текущий",
        "Fill in the server address and UUID" => "Заполните адрес сервера и UUID",
        "Fill in the Reality publicKey" => "Заполните Reality publicKey",
        "Fill in SNI / serverName" => "Заполните SNI / serverName",
        "Start with Windows" => "Запускать при входе",
        "Start with Windows (no UAC)" => "Запускать при входе в Windows (без UAC)",
        "Start minimized to tray" => "Запускать свёрнутым в трей",
        "Connect on startup" => "Включать VPN при запуске",
        "The tray icon could not be created: closing the window will exit the app." => "Иконка трея не создалась: при закрытии окно закроется полностью.",
        "Import from Xray config (JSON)" => "Импорт из конфига Xray (JSON)",
        "Import Splitray settings" => "Импорт настроек Splitray",
        "Import settings…" => "Импорт настроек…",
        "Settings folder:" => "Каталог настроек:",
        "Config" => "Конфиг",
        "Log" => "Лог",
        "Name" => "Название",
        "e.g. Netherlands" => "например, Нидерланды",
        "Direct" => "Напрямую",
        "Settings" => "Настройки",
        "Settings imported" => "Настройки импортированы",
        "Settings exported" => "Настройки экспортированы",
        "Could not read the settings file" => "Не удалось прочитать файл настроек",
        "Could not create the tray icon" => "Не удалось создать иконку в трее",
        "no" => "нет",
        "Nothing found" => "Ничего не найдено",
        "About" => "О программе",
        "Refresh" => "Обновить",
        "Refresh the list of found programs" => "Обновить список найденных программ",
        "Updates" => "Обновления",
        "Stop" => "Остановить",
        "Disconnect" => "Отключить",
        "Open folder" => "Открыть папку",
        "Open releases page" => "Открыть страницу релизов",
        "Open Splitray" => "Открыть Splitray",
        "Clear" => "Очистить",
        "Folder" => "Папка",
        "Connect" => "Подключить",
        "Search apps…" => "Поиск приложения…",
        "Empty for now — add a domain above." => "Пока пусто — добавьте домен выше.",
        "Port" => "Порт",
        "Applications" => "Приложения",
        "Applies after reconnect." => "Применяется после переподключения.",
        "IPv6 and MTU apply after reconnect." => "IPv6 и MTU применяются после переподключения.",
        "Check for updates" => "Проверить обновления",
        "No check has been run yet." => "Проверка ещё не выполнялась.",
        "Check for updates on startup" => "Проверять обновления при запуске",
        "Download v{}" => "Скачать v{}",
        "Update v{} downloaded and verified." => "Обновление v{} скачано и проверено.",
        "Open installer" => "Открыть установщик",
        "Show downloaded archive" => "Показать скачанный архив",
        "Close Splitray for installation" => "Закрыть Splitray для установки",
        "The installer is open. Close Splitray using the button above, then continue in Setup." => "Установщик открыт. Закройте Splitray кнопкой выше и продолжите в установщике.",
        "Closing Splitray also stops its VPN." => "При закрытии Splitray его VPN отключится.",
        "Installer launch cancelled" => "Запуск установщика отменён.",
        "Could not open update: {e}" => "Не удалось открыть обновление: {e}",
        "Checking GitHub Releases…" => "Проверяю GitHub Releases…",
        "Programs" => "Программы",
        "Empty" => "Пусто",
        "Split" => "Разделение",
        "Split tunneling" => "Раздельное туннелирование",
        "Sites" => "Сайты",
        "Server added" => "Сервер добавлен",
        "Server imported" => "Сервер импортирован",
        "Servers" => "Серверы",
        "Scanning programs…" => "Сканирую программы…",
        "scanning…" => "сканирую…",
        "Copy" => "Скопировать",
        "Changing the server will apply after reconnect." => "Смена сервера применится после переподключения.",
        "Saved" => "Сохранено",
        "Save" => "Сохранить",
        "Transport" => "Транспорт",
        "Tunnel IPv6" => "Туннелировать IPv6",
        "Tunnel:" => "Туннель:",
        "Remove" => "Удалить",
        "Delete server" => "Удалить сервер",
        "The latest version is installed." => "Установлена последняя версия.",
        "The file contains server addresses, UUIDs and keys — keep it safe." => "Файл содержит адреса, UUID и ключи серверов — храните его в безопасности.",
        "Black" => "Чёрный",
        "Blacklist" => "Чёрный список",
        "Export Splitray settings" => "Экспорт настроек Splitray",
        "Export settings…" => "Экспорт настроек…",
        "Core" => "Ядро",
        "example.com or https://example.com/page" => "example.com или https://example.com/page",
        "Splitray — VPN on" => "Splitray — VPN включён",
        "Splitray — VPN off" => "Splitray — VPN выключен",
        "VPN on" => "VPN включён",
        "VPN off" => "VPN выключен",
        "VPN started" => "VPN запущен",
        "VPN stopped" => "VPN остановлен",
        "xray exited. See the Log tab." => "xray завершился. Смотрите вкладку «Лог».",
        "xtls-rprx-vision or empty" => "xtls-rprx-vision или пусто",
        "Language" => "Язык",
        "Version: v{}" => "Версия: v{}",
        "Version v{} is available." => "Доступна версия v{}.",
        "v{} available" => "доступна v{}",
        "found: {}" => "найдено: {}",
        "Could not write file: {e}" => "Не записать файл: {e}",
        "Could not write gui.json: {e}" => "Не записать gui.json: {e}",
        "Could not write runtime.json: {e}" => "Не записать runtime.json: {e}",
        "Could not apply routing: {e}" => "Не удалось применить маршрутизацию: {e}",
        "Not found: {}" => "Не найден {}",
        "Could not start xray: {e}" => "Не удалось запустить xray: {e}",
        "Update error: {e}" => "Ошибка обновления: {e}",
        "Server {n}" => "Сервер {n}",
        "rows: {}" => "строк: {}",
        "Downloading update…" => "Скачиваю обновление…",
        "Through VPN" => "Через VPN",
        "Bypass VPN" => "В обход VPN",
        "Everything else" => "Остальное",
        "Server" => "Сервер",
        "Closing the window minimizes Splitray to the tray. To exit completely, use Exit in the tray menu." => "Закрытие окна сворачивает Splitray в трей. Полный выход — «Выход» в меню иконки в трее.",
        _ => en,
    }
}
const EN_ABOUT_1: &str = "Splitray is a VPN client that doesn't leave a background tail behind. Most Windows VPN apps run the tunnel in a separate service: you can close the window, but the service keeps the connection and network settings alive. In Splitray the VPN is part of the app itself. Close the app or kill its process, and the tunnel, the virtual network adapter and the routes disappear with it. Nothing keeps running without you.";
const EN_ABOUT_2: &str = "The second advantage is flexibility: you can route only the apps and sites you choose through the VPN and leave everything else direct. One process does it all — no separate service and no leftovers in the system.";
const RU_ABOUT_1: &str = "Splitray — это VPN-клиент, который не оставляет после себя «фоновый хвост». В обычных VPN-программах для Windows VPN часто работает в отдельной службе: окно можно закрыть, а служба продолжит держать соединение и сетевые настройки. Здесь VPN — часть самого Splitray. Закрыли программу или завершили процесс — вместе с ней исчезают туннель, виртуальный сетевой адаптер и маршруты. Ничего не остаётся работать без вас.";
const RU_ABOUT_2: &str = "Второе преимущество — гибкость: через VPN можно пустить только нужные приложения и сайты, а остальное оставить напрямую. Всё это делает один процесс — без отдельной службы и без мусора в системе.";

pub fn about() -> (&'static str, &'static str) {
    match current_lang() {
        Lang::En => (EN_ABOUT_1, EN_ABOUT_2),
        Lang::Ru => (RU_ABOUT_1, RU_ABOUT_2),
    }
}