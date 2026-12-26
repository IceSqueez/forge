server_breadcrumb_server = WebSocket server
server_status_listening = Listening · { $clients ->
    [one] { $clients } client
   *[other] { $clients } clients
  }
server_status_stopped = Stopped
server_console_disabled_hint = Server is switched off
server_unavailable_banner = The server could not start: { $reason }. Enabling it will not help until this is fixed; check the log and restart forge.
server_console_disabled_hint_link = Enable in Settings -> WebSocket
server_bind_address = BIND ADDRESS
server_bind_address_loading = Reading address...
server_bearer_token = BEARER TOKEN
server_stat_clients = CLIENTS
server_stat_clients_sub = +{ $count } last { $minutes } min
server_stat_events_rate = EVENTS / SEC
server_stat_events_sub = { $seconds }s avg
server_stat_http = HTTP REQUESTS
server_stat_http_sub = overlays served
server_stat_bandwidth = BANDWIDTH
server_stat_bandwidth_value = { $rate } KB/s
server_client_already_gone = That client had already disconnected.
server_stat_bandwidth_sub = ↑ out
server_clients_header = Connected clients
server_clients_empty = No clients connected
server_col_client = CLIENT
server_col_subscriptions = SUBSCRIPTIONS
server_col_evs = EV/S
server_col_uptime = UPTIME
server_overlay_files_empty = No overlay files found
server_overlay_dir_files = { $count ->
    [one] { $count } file
   *[other] { $count } files
  }
server_disconnect_confirm_hint = Client at { $info } will be disconnected from the WebSocket server. Other clients are not affected.
server_disconnect_tooltip = Disconnect this client
server_token_regen_title = Regenerate the bearer token?
server_token_regen_message = Every connected client using the current token is cut off at once and must be set up with the new one. This cannot be undone.
server_token_regenerate_failed = Could not regenerate the bearer token. The old token is still active.
server_token_load_failed = Could not read the bearer token.
server_regen_warning_title = Regenerating disconnects all clients
server_throughput_title = Throughput
server_throughput_meta = last { $seconds }s · max { $max } ev/s
server_overlay_host_title = Overlay host
server_overlay_browser_source_url = BROWSER SOURCE URL
server_open_overlay_folder = Open the overlay folder
server_open_overlay_folder_failed = Could not open the overlay folder
server_clients_live = live
server_footer_totals = Total sent: { $sent } · Total events: { $events }
server_footer_health_ok = Healthy
server_footer_health_degraded = Degraded ({ $dropped } dropped)
server_footer_endpoint_accepting = WebSocket :{ $port } · accepting connections
server_footer_endpoint_stopped = WebSocket · not running
server_disconnect_confirm_title = Disconnect client?
server_disconnect_esc_hint = to cancel
server_btn_disconnect = Disconnect
server_refresh_overlay_files = Refresh file list
