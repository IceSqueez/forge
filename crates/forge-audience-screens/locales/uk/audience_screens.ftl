## Навігація - назви екранів (хлібні крихти + бічна панель)

nav_home = Головна
nav_event_feed = Стрічка подій

## Головна - секція привітання

home_hero_tagline = Відкрита автоматизація стрімів, створена для стрімерів
home_hero_import = Імпортувати
home_hero_export = Експортувати
home_export_full = Повна резервна копія
home_export_pack = Пакет...
home_export_setup = Конфігурація...
home_hero_new_action = Нова дія

## Головна - картки швидкого переходу

home_card_audience_section = АУДИТОРІЯ
home_card_audience_title = Чат
home_card_audience_stat_label = глядачів зараз
home_card_audience_hint = Спілкуйтеся з аудиторією та бачте, хто дивиться
home_card_automation_section = АВТОМАТИЗАЦІЯ
home_card_automation_title = Дії
home_card_automation_hint = Налаштовуйте тригери, команди та таймери
home_card_connections_section = ПІДКЛЮЧЕННЯ
home_card_connections_title = Підключення
home_card_connections_stat_label = підключено
home_card_connections_hint = Керуйте платформами, застосунками та модулями

## Головна - картка здоров'я стріму

home_health_title = Стан стріму
home_health_live = ЖИВИЙ
home_health_live_for = ЖИВИЙ { $duration }
home_health_offline = офлайн
home_health_refresh_hint = остання хвилина · автооновлення
home_health_throughput_label = ПРОПУСКНА ЗДАТНІСТЬ · под/с
home_health_bitrate_label = БІТРЕЙТ · OBS
home_health_dropped_label = ВТРАЧЕНІ · OBS
home_health_fps_label = FPS
home_health_cpu_label = CPU

## Головна - картка втрат подій і значок у підвалі

event_loss_title = Втрати подій
event_loss_scope_hint = від запуску · скидається після перезапуску
event_loss_none = Від запуску жодної події не втрачено
event_loss_tier_critical = без втрат
event_loss_tier_observer = відображення
event_loss_part_priority = { $count ->
    [one] { $count } пріоритетна відкинута
    [few] { $count } пріоритетні відкинуто
    [many] { $count } пріоритетних відкинуто
   *[other] { $count } пріоритетних відкинуто
}
event_loss_part_bulk = { $count ->
    [one] { $count } масова відкинута
    [few] { $count } масові відкинуто
    [many] { $count } масових відкинуто
   *[other] { $count } масових відкинуто
}
event_loss_part_skipped = { $count ->
    [one] { $count } пропущена
    [few] { $count } пропущені
    [many] { $count } пропущених
   *[other] { $count } пропущених
}
event_loss_part_unwritten = { $count ->
    [one] { $count } не збережена
    [few] { $count } не збережені
    [many] { $count } не збережених
   *[other] { $count } не збережених
}
event_loss_consumer_trigger_evaluator = Перевірка тригерів
event_loss_consumer_event_log = Журнал подій
event_loss_consumer_chat_history = Історія чату
event_loss_consumer_chat_send_router = Надсилання в чат
event_loss_consumer_follow_knowledge = Статуси фолову
event_loss_consumer_viewer_tracker = Облік глядачів
event_loss_consumer_latest_values = Останні значення
event_loss_consumer_latest_overlays = Оверлеї останніх значень
event_loss_consumer_run_history = Історія запусків
event_loss_consumer_event_trail = Слід подій
event_loss_consumer_observer = Інші вікна
event_loss_consumer_ui_events = Вікна застосунку
event_loss_consumer_ui_chat_feed = Стрічка чату
event_loss_consumer_ui_chat_display = Показ стрічки чату
event_loss_consumer_platform_event_relay = Події { $platform }

## Головна - смуга підключень

home_connections_title = Інтеграції

## Головна - статуси підключень

home_conn_connected = підключено
home_conn_offline = офлайн

## Головна - картка останніх подій

home_events_title = Останні події
home_events_empty = Подій ще немає

## Головна - картка швидкого огляду

home_glance_title = Огляд
home_glance_actions = Дії
home_glance_commands = Команди
home_glance_fired = Спрацювань у сесії
home_glance_globals = Глобальні змінні

## Головна - підпис поряд із великим лічильником

home_card_automation_stat_label = дій · { $fired } спрацювань сьогодні

## Головна - зведення активних / відключених

home_connections_summary = { $active } активних · { $disconnected } відключено

## Живий чат - заголовок / фільтри

chat_breadcrumb_audience = Аудиторія
chat_breadcrumb_chat = Чат
chat_filter_all = Всі
chat_filter_events = Лише події
chat_filter_hide_bots = Сховати ботів
chat_viewers_unit = глядачів
chat_no_filter_matches = Жодне повідомлення не відповідає цим фільтрам.
chat_send_placeholder_connected = Надіслати в чат...
chat_send_placeholder_to = Надіслати в чат {$platform}...
chat_send_placeholder_offline = Жодна чат-платформа не підключена
chat_send_not_delivered = Не надіслано в { $platform }: { $error }
chat_send_unconfirmed = { $platform } не підтвердив повідомлення - можливо, його надіслано, перевір чат перед повторним надсиланням
chat_send_no_platform_enabled = Жодна чат-платформа не увімкнена
chat_send_no_platform_connected = Жодна увімкнена чат-платформа не підключена
chat_send_too_long = Повідомлення задовге: { $count } з { $limit } символів
chat_send_unavailable = Надсилання в чат недоступне
chat_search_placeholder = Пошук повідомлень...
chat_new_message = 1 нове повідомлення
chat_new_messages = { $count ->
    [one] { $count } нове повідомлення
    [few] { $count } нових повідомлення
    [many] { $count } нових повідомлень
   *[other] { $count } нових повідомлень
}
chat_gap_messages = { $count ->
    [one] Тут пропущено { $count } повідомлення
    [few] Тут пропущено { $count } повідомлення
    [many] Тут пропущено { $count } повідомлень
   *[other] Тут пропущено { $count } повідомлень
}
chat_gap_events = { $count ->
    [one] Тут пропущено { $count } подію - серед них могли бути повідомлення
    [few] Тут пропущено { $count } події - серед них могли бути повідомлення
    [many] Тут пропущено { $count } подій - серед них могли бути повідомлення
   *[other] Тут пропущено { $count } подій - серед них могли бути повідомлення
}
chat_gap_both = Тут пропущено повідомлень: { $messages }, інших подій: { $events }
chat_viewers_title = Глядачі

## Живий чат - бічна панель глядачів

chat_drawer_search_placeholder = Шукати глядачів...
chat_drawer_active_count = { $total } активних · { $shown } показано
chat_drawer_section_active = ЗАРАЗ АКТИВНІ · { $count }
chat_drawer_no_matches = Жоден учасник чату не відповідає пошуку
chat_drawer_click_hint = Натисніть на ім'я в чаті, щоб побачити деталі
chat_drawer_last_seen = Востаннє { $when }
chat_drawer_shoutout = Shoutout
chat_drawer_whisper = Whisper
chat_drawer_whisper_title = Шепіт для { $recipient }
chat_drawer_whisper_placeholder = Введіть повідомлення...
chat_drawer_whisper_send = Надіслати
chat_drawer_whisper_cancel = Скасувати
chat_drawer_set_tts_voice = Встановити голос TTS...
chat_drawer_block_tts = Заблокувати TTS
chat_stat_messages = ПОВІДОМЛЕННЯ
chat_stat_messages_window = { $days ->
    [one] Повідомлень за останній день
    [few] Повідомлень за останні { $days } дні
   *[other] Повідомлень за останні { $days } днів
}
chat_stat_sub = ПІДПИСКА
chat_stat_sub_yes = Так
chat_stat_follow = ФОЛОУ
chat_follow_not_following = Не фоловить
chat_follow_hidden = Приховано
chat_drawer_history_loading = Завантаження повідомлень...
chat_drawer_history_empty = Немає збережених повідомлень
chat_drawer_history_failed = Не вдалося завантажити історію повідомлень
chat_drawer_history_older_failed = Не вдалося завантажити старіші повідомлення
chat_drawer_history_retry = Повторити
chat_drawer_shoutout_sent = Shoutout надіслано
chat_drawer_shoutout_failed = Помилка shoutout: { $error }
chat_drawer_whisper_sent = Шепіт надіслано
chat_drawer_whisper_failed = Помилка шепоту: { $error }
chat_drawer_timeout_failed = Помилка таймауту: { $error }
chat_drawer_ban_sent = Глядача забанено
chat_drawer_ban_failed = Помилка бану: { $error }
chat_drawer_block_tts_sent = Глядача заблоковано в TTS
chat_drawer_block_tts_failed = Помилка блокування TTS: { $error }
chat_drawer_tts_voice_saved = Голос TTS збережено
chat_drawer_tts_voice_failed = Не вдалося встановити голос TTS: { $error }
chat_ctx_ban = Бан
chat_timeout_or_ban = Таймаут або бан...
chat_timeout_sent = Глядачу дано таймаут на { $duration }
chat_timeout_limit_platform = { $platform } дозволяє до { $limit }
chat_timeout_limit_forge = forge дозволяє до { $limit }
chat_ban_confirm_title = Забанити цього глядача?
chat_ban_confirm_message = { $name } отримає бан на каналі. Зняти його можна пізніше на вкладці "Забанені".
chat_export_header = Журнал чату forge · експортовано { $when } · рядків: { $lines }
chat_export_done = Журнал чату збережено: { $file }
chat_export_failed = Не вдалося зберегти журнал чату: { $error }
chat_export_open_folder = Відкрити папку
chat_reply = Відповісти
chat_reply_title = Відповідь для @{ $recipient }
chat_reply_placeholder = Введіть відповідь...
chat_reply_sent = Відповідь надіслано
chat_reply_failed = Помилка відповіді: { $error }
chat_tab_feed = Стрічка
chat_tab_banned = Заблоковані
chat_banned_col_viewer = Глядач
chat_banned_col_reason = Причина
chat_banned_col_moderator = Модератор
chat_banned_col_banned = Бан
chat_banned_col_expires = Діє до
chat_banned_permanent = Назавжди
chat_banned_until = до { $time }
chat_restriction_banned = Бан
chat_restriction_banned_permanently = Заблоковано назавжди
chat_restriction_banned_permanently_as_recorded = Заблоковано назавжди - як записав forge
chat_restriction_timed_out_until = Тайм-аут до { $time }
chat_restriction_status_not_connected = { $platform } не підключено - значки бану й тайм-ауту з'являться після підключення
chat_restriction_status_missing_permission = { $platform } не надав дозволу читати бани - підключіться знову, щоб бачити значки бану й тайм-ауту
chat_banned_unban = Розбанити
chat_banned_unban_failed = Не вдалося розбанити: { $error }
chat_banned_outside_forge = Забанено поза forge - зніміть бан у YouTube Studio
chat_lift_timeout = Зняти таймаут
chat_lift_timeout_failed = Не вдалося зняти таймаут: { $error }
chat_timeout_removed = Таймаут знято
chat_viewer_unbanned = Глядача розбанено
chat_banned_loading = Завантаження банів...
chat_banned_empty = Активних банів немає
chat_banned_load_more = Завантажити ще
chat_banned_retry = Повторити
chat_banned_no_platform = Жодна підключена платформа не надає список банів
chat_banned_not_connected = Не підключено
chat_banned_missing_permission = Бракує дозволу - підключіться знову, щоб надати його
chat_banned_try_later = Не вдалося завантажити бани - спробуйте пізніше
chat_banned_seen_by_forge = Лише бани, які forge видав або побачив під час підключення - не повний список платформи
chat_banned_list_capped = Показано лише перші { $count } банів
chat_dispatch_cancelled = Дію скасовано до завершення

## Стрічка подій - заголовок / фільтри

event_feed_filter_all = Всі { $n }
event_feed_step_count = { $count ->
    [one] { $count } крок
    [few] { $count } кроки
   *[other] { $count } кроків
}
event_feed_filter_chat = Чат { $n }
event_feed_filter_subs = Підписки { $n }
event_feed_filter_bits = Бітси { $n }
event_feed_filter_timers = Таймери { $n }
event_feed_filter_obs = OBS { $n }
event_feed_filter_errors = Помилки { $n }
event_feed_export_success = Стрічку подій експортовано до { $path }
event_feed_export_failed = Не вдалося експортувати стрічку подій: { $error }
event_feed_replay_success = Подію відтворено
event_feed_replay_not_found = Цієї події вже немає в журналі подій, її не можна відтворити.
event_feed_replay_failed = Не вдалося відтворити подію: { $error }
event_feed_replay_badge = Повтор
event_feed_no_events = Подій ще немає - системна активність з'явиться тут в реальному часі.
event_feed_no_filter_match = Жодна подія не відповідає активному фільтру.
event_feed_inspector_title = Інспектор подій
event_feed_auto_scroll_on = Авто-прокрутка увімкнена
event_feed_auto_scroll_off = Авто-прокрутка вимкнена
event_feed_breadcrumb_automation = Автоматизація
event_feed_events_live_stream = подій · живий стрім
event_feed_status_live = Наживо
event_feed_status_paused = Пауза
event_feed_search_placeholder = Пошук подій...
event_feed_outcome_trigger = → тригер
event_feed_outcome_actions = { $count ->
    [one] → { $count } дія
    [few] → { $count } дії
   *[other] → { $count } дій
}
event_feed_outcome_no_match = немає збігу
event_feed_outcome_sent = надіслано
event_feed_outcome_not_sent = не надіслано
event_feed_outcome_unconfirmed = можливо, надіслано
event_feed_duration_ms = { $ms } мс

## Widget - event inspector

widget_event_replay = Відтворити цю подію
widget_event_payload_header = ДАНІ
widget_event_caused_header = ПРИЧИНА

## Live chat - event descriptors

chat_event_subscribed = підписався (Рівень { $tier })
chat_event_raided = рейдить з
chat_event_cheered = чірив
chat_event_viewers = { $viewers } глядачів
chat_event_super_chat = надіслав Super Chat ({ $amount })
chat_event_new_member = став учасником
chat_event_member_milestone = ювілей участі

## Shell - leaving a screen with unsaved changes

chat_send_as_me = Я
chat_send_as_bot = Бот
event_feed_sent_as = від @{ $login }

## Step and trigger names and descriptions

chat_row_sub_months = { $months } міс.
chat_row_cheer_bits = { $bits ->
    [one] { $bits } біт
    [few] { $bits } біти
    [many] { $bits } бітів
   *[other] { $bits } бітів
}
chat_composer_hint_mention = згадати
chat_composer_hint_trigger = запустити дію
viewer_step_shoutout = Шаут-аут { $name }
viewer_step_whisper = Шепіт { $name }
viewer_step_timeout = Тайм-аут { $name }
viewer_step_ban = Бан { $name }
viewer_step_unban = Розбан { $name }
viewer_step_reply = Відповідь { $name }

## Shared load notice

chat_drawer_message_count = { $count } пов.
