server_breadcrumb_server = WebSocket-сервер
server_status_listening = Слухає · { $clients ->
    [one] { $clients } клієнт
    [few] { $clients } клієнти
    [many] { $clients } клієнтів
   *[other] { $clients } клієнтів
  }
server_status_stopped = Зупинено
server_console_disabled_hint = Сервер вимкнено
server_unavailable_banner = Сервер не вдалося запустити: { $reason }. Увімкнення не допоможе, доки це не виправлено; перевір лог і перезапусти forge.
server_console_disabled_hint_link = Увімкнути в Налаштуваннях -> WebSocket
server_bind_address = АДРЕСА ПРИВ'ЯЗКИ
server_bind_address_loading = Читаємо адресу...
server_bearer_token = BEARER-ТОКЕН
server_stat_clients = КЛІЄНТИ
server_stat_clients_sub = +{ $count } за { $minutes } хв
server_stat_events_rate = ПОДІЙ / С
server_stat_events_sub = сер. за { $seconds }с
server_stat_http = HTTP-ЗАПИТИ
server_stat_http_sub = оверлеїв віддано
server_stat_bandwidth = ПРОПУСКНА ЗДАТНІСТЬ
server_stat_bandwidth_value = { $rate } КБ/с
server_client_already_gone = Цей клієнт уже відключився.
server_stat_bandwidth_sub = ↑ назовні
server_clients_header = Підключені клієнти
server_clients_empty = Немає підключених клієнтів
server_col_client = КЛІЄНТ
server_col_subscriptions = ПІДПИСКИ
server_col_evs = ПОД/С
server_col_uptime = АПТАЙМ
server_overlay_files_empty = Файли оверлею не знайдено
server_overlay_dir_files = { $count ->
    [one] { $count } файл
    [few] { $count } файли
    [many] { $count } файлів
   *[other] { $count } файлів
  }
server_disconnect_confirm_hint = Клієнта { $info } буде відключено від WebSocket-сервера. Інші клієнти не постраждають.
server_disconnect_tooltip = Відключити цього клієнта
server_token_regen_title = Створити новий токен доступу?
server_token_regen_message = Усі клієнти з поточним токеном одразу втратять доступ, і їх доведеться налаштувати заново. Цю дію не можна скасувати.
server_token_regenerate_failed = Не вдалося створити новий токен. Старий токен і далі чинний.
server_token_load_failed = Не вдалося прочитати токен доступу.
server_regen_warning_title = Оновлення відключить усіх клієнтів
server_throughput_title = Пропускна здатність
server_throughput_meta = останні { $seconds }с · макс { $max } под/с
server_overlay_host_title = Хостинг оверлеїв
server_overlay_browser_source_url = URL ДЛЯ БРАУЗЕРНОГО ДЖЕРЕЛА
server_open_overlay_folder = Відкрити теку оверлеїв
server_open_overlay_folder_failed = Не вдалося відкрити теку оверлеїв
server_clients_live = наживо
server_footer_totals = Надіслано всього: { $sent } · Подій всього: { $events }
server_footer_health_ok = Справно
server_footer_health_degraded = Погіршено (втрачено { $dropped })
server_footer_endpoint_accepting = WebSocket :{ $port } · приймає підключення
server_footer_endpoint_stopped = WebSocket · не запущено
server_disconnect_confirm_title = Відключити клієнта?
server_disconnect_esc_hint = щоб скасувати
server_btn_disconnect = Відключити
server_refresh_overlay_files = Оновити список файлів
