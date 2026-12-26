## Boot - splash and data-open failure screens

boot_starting = Запуск...
boot_finishing_restore = Завершення відновлення...
boot_upgrade_title = Потрібне оновлення
boot_upgrade_body = Ваші дані forge використовують схему версії { $found }, новішу за версію цієї збірки { $expected }. Оновіть forge до останнього випуску, щоб відкрити їх.
boot_upgrade_reassure = Ваші дані у безпеці й недоторкані.
boot_retry = Повторити
boot_failure_title = Не вдалося відкрити ваші дані
boot_failure_cause = Папка даних недоступна або базу даних утримує інша програма. Перевірте диск, закрийте все, що використовує папку даних forge, і повторіть спробу.
boot_failure_details = Подробиці:
boot_failure_reassure = Ваші дані у безпеці. Якщо це повторюється, повідомте про проблему.
boot_pre_baseline_title = Спершу відкрийте дані в ранішій версії
boot_pre_baseline_body = Цю теку даних востаннє використовував forge старіший за { $release } (версія схеми бази { $found }). Відкрийте її один раз у forge { $release }, а потім запустіть цю версію знову.
boot_pre_baseline_reassure = Нічого не змінено. Ваші дані недоторкані.
boot_pre_baseline_open_folder = Відкрити теку даних
boot_pre_baseline_quit = Вийти

## Загальні дії, спільні для всіх екранів

common_cancel = Скасувати
common_copy = Копіювати

## Навігація - назви екранів (хлібні крихти + бічна панель)

nav_script_editor = Скрипти

## Навігація - заголовки секцій бічної панелі

nav_section_audience = АУДИТОРІЯ
nav_section_automation = АВТОМАТИЗАЦІЯ

## Навігація - підписи пунктів бічної панелі

nav_item_home = Головна
nav_item_chat = Чат
nav_item_actions = Дії
nav_item_triggers = Тригери
nav_item_queues = Черги
nav_item_event_feed = Стрічка подій
nav_item_globals = Глобальні змінні
nav_item_soundboard = Звукова панель
nav_item_tts = Синтез мовлення
nav_item_overlays = Оверлеї
nav_item_ws_server = WebSocket-сервер
nav_item_settings = Налаштування

## Головна - картка втрат подій і значок у підвалі

event_loss_footer_badge = { $count } втрачено
footer_connected = { $connected }/{ $total } підключено
footer_uptime = працює { $uptime }
event_loss_tooltip_title = Події, втрачені від запуску
event_loss_tooltip_row = { $consumer } ({ $tier }) - { $detail }
stay_awake_footer_label = Без сну

## Налаштування → панель зовнішнього вигляду

settings_appearance_theme_label = Тема
settings_theme_active = АКТИВНА
settings_appearance_density_label = Щільність інтерфейсу
settings_appearance_density_subtitle = Скільки простору отримує інтерфейс - застосовується миттєво
settings_appearance_density_compact = Компактна
settings_appearance_density_compact_hint = Щільніше розташування, більше рядків на екрані
settings_appearance_density_cozy = Затишна
settings_appearance_density_cozy_hint = Збалансовані відступи (типово)
settings_appearance_density_spacious = Простора
settings_appearance_density_spacious_hint = Більше повітря між елементами
settings_theme_persist_failed = Не вдалося зберегти тему
settings_density_persist_failed = Не вдалося зберегти щільність інтерфейсу
settings_appearance_scale_label = Масштаб інтерфейсу
settings_appearance_scale_hint = Збільшує або зменшує текст і елементи керування на цьому комп'ютері - застосовується одразу
settings_appearance_scale_reset = Скинути до 100%
settings_check_updates_failed = Не вдалося відкрити сторінку релізів
settings_appearance_fonts_label = Шрифти
settings_appearance_theme_hint = Який вигляд матиме Forge
settings_appearance_accent_label = Колір акценту
settings_appearance_accent_hint = Основне підсвічування в усьому інтерфейсі
settings_accent_persist_failed = Не вдалося зберегти колір акценту
settings_titlebar_label = Вбудований заголовок вікна
settings_titlebar_hint_live = forge малює власний заголовок і кнопки керування вікном. Вимкніть, щоб використовувати системний заголовок
settings_titlebar_hint_restart = forge малює власний заголовок і кнопки керування вікном. Застосовується після перезапуску
settings_titlebar_restart_pending = Перезапустіть forge, щоб змінити заголовок вікна
settings_titlebar_persist_failed = Не вдалося зберегти налаштування заголовка вікна
settings_appearance_font_interface = ІНТЕРФЕЙС
settings_appearance_font_monospace = МОНОШИРИННИЙ
settings_appearance_font_search = Пошук встановлених шрифтів
settings_appearance_font_default_body = Типовий (Inter)
settings_appearance_font_default_mono = Типовий (JetBrains Mono)
settings_appearance_font_persist_failed = Не вдалося зберегти шрифт
settings_theme_desc_violet_dark = Фіолетова · темна
settings_theme_desc_storm = Шторм
settings_theme_desc_light_mode = Світлий режим

## Налаштування → панель мови

settings_language_subtitle = Оберіть, якою мовою Forge говоритиме з вами
settings_region_region = Регіон
settings_region_date_format = Формат дати
settings_region_time_format = Формат часу
settings_region_first_day = Перший день тижня
settings_region_default = Як у регіоні ({ $value })
settings_region_persist_failed = Не вдалося зберегти налаштування регіону
message_catalog_conflict = Частину вбудованих текстів не вдалося завантажити: { $problems }

## Налаштування → бічна навігація

settings_page_title = Налаштування
settings_nav_group_preferences = ПЕРЕВАГИ
settings_nav_group_engine = РУШІЙ
settings_nav_group_about = ПРО ПРОГРАМУ
settings_nav_appearance = Зовнішній вигляд
settings_nav_general = Загальні
settings_stay_awake_label = Не засинати, поки forge працює
settings_stay_awake_hint = Екран і система не переходять у сон, поки forge працює
settings_stay_awake_persist_failed = Не вдалося застосувати налаштування «Не засинати»
settings_nav_language_region = Мова та регіон
settings_nav_shortcuts = Скорочення
settings_nav_notifications = Сповіщення
settings_notifications_subtitle = Про що Forge вам повідомляє
settings_notifications_action_failure_label = Показувати системні сповіщення про помилки
settings_notifications_action_failure_hint = Сповіщення ОС, коли дія не виконалася
settings_notifications_connection_loss_label = Сигнал при розриві з'єднання
settings_notifications_connection_loss_hint = Системний звук, коли платформа чи застосунок втрачає з'єднання
settings_notifications_scheduled_backup_failure_label = Сповіщати, коли запланована копія не вдалася
settings_notifications_scheduled_backup_failure_hint = Сповіщення ОС при першій невдачі запланованої резервної копії
settings_notifications_persist_failed = Не вдалося зберегти налаштування сповіщень
settings_persist_failed = Не вдалося зберегти налаштування. Після перезапуску повернеться попереднє значення.
settings_nav_audio = Аудіо

## Налаштування → панель діагностики

settings_diagnostics_section_title = Журнали та діагностика
settings_diagnostics_subtitle = Стеж за журналами Forge та експортуй їх для підтримки
settings_diagnostics_open_log_dir = Відкрити теку журналів
settings_diagnostics_export_bundle = Експортувати діагностичний пакет
settings_diagnostics_clear_logs = Очистити журнали
settings_diagnostics_tail_empty = Записів журналу ще немає.
settings_diagnostics_tail_paused = Нові рядки призупинено, поки виділено текст. Клацніть у журналі, щоб продовжити.
settings_diagnostics_clear_confirm_title = Очистити журнали?
settings_diagnostics_clear_confirm_body = Архівні файли журналів буде видалено, а сьогоднішній - очищено. Це незворотно.
settings_diagnostics_clear_confirm_action = Очистити журнали
settings_diagnostics_cleared = Журнали очищено
settings_diagnostics_clear_failed = Не вдалося очистити журнали: { $error }
settings_diagnostics_exported = Діагностичний пакет збережено до { $path }
settings_diagnostics_export_failed = Не вдалося експортувати діагностичний пакет: { $error }
settings_diagnostics_export_filter_text = Текст
settings_diagnostics_level_label = Рівень журналювання
settings_diagnostics_level_hint = Застосовується одразу, без перезапуску. Debug і trace швидко нарощують журнал на активному стрімі.
settings_diagnostics_level_env_locked = Цим запуском керує змінна середовища RUST_LOG, тож рівень тут змінити не можна.
settings_diagnostics_level_env_hatch = До завантаження налаштувань журналювання йде на типовому рівні, тож перші миті запуску ніколи не потраплять у журнал на підвищеному рівні. Щоб зловити помилку старту, запусти Forge зі змінною середовища RUST_LOG=debug (або trace).
settings_diagnostics_level_targets = Відтворення на trace лишиться читабельним, якщо підняти рівень одному компоненту, а не всьому: RUST_LOG=info,forge::event=debug для ланцюжка подій, forge::trigger=debug щоб побачити, чому тригер спрацював або ні, forge::command=trace для повного рядка команди разом з тим, що набрали глядачі.
settings_diagnostics_level_apply_failed = Не вдалося перемкнути рівень журналювання для цього запуску.
settings_diagnostics_export_preview_title = Прочитай це перед експортом
settings_diagnostics_export_preview_lead = Цей файл створено, щоб прикріпити його до публічного issue. Відкрий і прочитай його, перш ніж десь публікувати.
settings_diagnostics_export_preview_confirm = Обрати файл і експортувати
settings_diagnostics_level_trace = Trace
settings_diagnostics_level_debug = Debug
settings_diagnostics_level_info = Info
settings_diagnostics_level_warn = Warn
settings_diagnostics_level_error = Error

## Налаштування → панель версії

settings_about_title = Про програму
settings_about_system_title = Інформація про систему
settings_about_system_hint = Вставте це у звіт про помилку. Тут ніколи немає імен комп'ютера чи користувача, шляхів або мережевих адрес.
settings_about_collecting = Збираємо інформацію про систему...
settings_about_unknown = невідомо
settings_about_field_forge = forge
settings_about_field_build = Збірка
settings_about_field_os = ОС
settings_about_field_kernel = Ядро
settings_about_field_cpu = Процесор
settings_about_field_memory = Пам'ять
settings_about_field_gpu = Відеокарта
settings_about_field_gpu_backend = Графічний бекенд
settings_about_field_displays = Дисплеї
settings_about_field_audio_outputs = Аудіовиходи
settings_about_field_data_dir = Розмір теки даних
settings_about_value_build_dev = розробка
settings_about_value_build_release = реліз
settings_about_value_build_release_install = реліз, { $install }
settings_about_value_install_mac_bundle = застосунок macOS
settings_about_value_install_windows_user = інсталятор Windows (для користувача)
settings_about_value_install_windows_portable = портативна версія Windows
settings_about_value_install_appimage = AppImage
settings_about_value_install_development = збірка для розробки
settings_about_value_install_unsupported = непідтримувана платформа
settings_about_value_install_unknown = невідоме розташування
settings_about_value_install_mac_translocated = застосунок macOS (перенесений системою)
settings_about_value_install_read_only = розташування лише для читання
settings_about_value_install_windows_machine = інсталятор Windows (для всіх користувачів)
settings_about_value_install_system_package = системний пакет
settings_about_value_cpu_cores = { $model }, логічних ядер: { $count }
settings_about_value_displays_scaled = { $displays } (масштаб вікна { $scale })
settings_about_value_audio_none = немає
settings_about_value_audio_devices = { $count ->
    [one] { $count } пристрій; forge використовує: { $speech }
    [few] { $count } пристрої; forge використовує: { $speech }
    [many] { $count } пристроїв; forge використовує: { $speech }
   *[other] { $count } пристроїв; forge використовує: { $speech }
}
settings_about_value_system_default = системний типовий
settings_about_value_system_default_device = системний типовий ({ $device })
settings_about_value_chosen_missing = { $fallback } - вибраний пристрій не під'єднано
settings_about_report_problem = Повідомити про проблему
settings_version_license = Відкритий код · MIT OR Apache-2.0
settings_version_check_updates = Перевірити оновлення
settings_version_checking = Перевірка оновлень...
settings_version_up_to_date = У вас остання версія forge - перевірено о { $time }
settings_version_update_found = Знайдено оновлення - v{ $version }
settings_version_update_downloading = Знайдено оновлення - v{ $version }, завантажується
settings_version_update_progress = Завантаження v{ $version } - { $amount }
settings_version_check_failed = Не вдалося перевірити оновлення
settings_version_open_releases = Відкрити сторінку релізів

## Сповіщення про оновлення

app_menu_quit = Вийти з forge

## Налаштування → панель сховища

settings_storage_section_title = Сховище та резервні копії
settings_storage_db_path_label = База даних
settings_storage_backup_label = Резервна копія
settings_storage_backup_btn = Резервна копія зараз
settings_storage_backup_hint = Зберігає всю теку даних - базу, ключ облікових даних, медіа, оверлеї, голоси й ресурси - одним файлом, зашифрованим паролем, у теці резервних копій.
settings_storage_backup_btn_busy = Створюю копію...
common_reveal_in_folder = Показати
settings_storage_restore_btn = Відновити...
settings_storage_restore_btn_busy = Підготовка...
settings_storage_backup_scheduled_hint = Одразу створює заплановану копію з її вмістом і ключем пароля розкладу - пароль не запитується.
restore_boot_applied = Копію відновлено. Попередні дані збережено в { $path }
restore_boot_rolled_back = Відновлення не застосовано, дані залишилися без змін: { $reason }
restore_boot_deferred = Відновлення ще очікує і не було застосоване: { $reason }
restore_rollback_interrupted = його було перервано
restore_rollback_staging_missing = підготовлені файли копії зникли
restore_rollback_marker_unreadable = його службовий файл не вдалося прочитати
restore_deferral_update = спершу встановлюється оновлення. Відновлення застосується під час одного з наступних запусків.
restore_deferral_instance_lock = можливо, запущено ще один forge. Закрийте всі вікна forge і запустіть його знову.
credentials_key_loss_toast =
    { $count ->
        [one] Ключ облікових даних зник - { $count } збережений вхід неможливо прочитати. Увійдіть знову на екранах платформ.
        [few] Ключ облікових даних зник - { $count } збережені входи неможливо прочитати. Увійдіть знову на екранах платформ.
        [many] Ключ облікових даних зник - { $count } збережених входів неможливо прочитати. Увійдіть знову на екранах платформ.
       *[other] Ключ облікових даних зник - { $count } збережених входів неможливо прочитати. Увійдіть знову на екранах платформ.
    }
settings_storage_per_viewer_limit_label = Історія чату на глядача
settings_storage_per_viewer_limit_hint = Скільки останніх повідомлень кожного глядача зберігати в базі даних.
settings_storage_per_viewer_limit_custom = Своє
settings_storage_per_viewer_limit_unlimited = Без ліміту
settings_storage_per_viewer_limit_unlimited_hint = { $days ->
    [one] Без ліміту кількості - повідомлення, старші за { $days } день, однаково видаляються.
    [few] Без ліміту кількості - повідомлення, старші за { $days } дні, однаково видаляються.
   *[other] Без ліміту кількості - повідомлення, старші за { $days } днів, однаково видаляються.
}
settings_storage_display_limit_label = Показувати при відкритті чату
settings_storage_display_limit_hint = Скільки останніх повідомлень показує чат; старіші зникають. Діє після перезапуску.
settings_storage_retention_label = Зберігання журналу подій
settings_storage_retention_hint = Скільки днів зберігати журнал подій у базі даних - від { $min } до { $max }.
settings_storage_history_retention_label = Зберігання історії дій
settings_storage_history_retention_hint = Скільки днів зберігати історію запусків дій у базі даних - від { $min } до { $max }.
settings_storage_platform_data_notice = { $days ->
    [one] Дані з Twitch, YouTube і Kick зберігаються щонайбільше { $days } день, незалежно від лімітів вище.
    [few] Дані з Twitch, YouTube і Kick зберігаються щонайбільше { $days } дні, незалежно від лімітів вище.
   *[other] Дані з Twitch, YouTube і Kick зберігаються щонайбільше { $days } днів, незалежно від лімітів вище.
}

## Налаштування → панель черг

## Налаштування → панель гарячих клавіш (ярлики)

settings_shortcuts_subtitle = Ці скорочення працюють лише тоді, коли вікно forge у фокусі. Системні комбінації - у розділі «Хоткеї».
settings_shortcuts_unbound = Не призначено
settings_shortcuts_load_failed = Не вдалося завантажити збережені скорочення, тому редагування вимкнено, щоб їх зберегти: { $reason }
settings_shortcuts_capture_prompt = Натисніть скорочення... Esc для скасування
settings_shortcuts_rebind = Змінити
settings_shortcuts_reset = Скинути
settings_shortcuts_reset_all = Скинути все до типових
settings_shortcuts_fixed_section = Незмінні клавіші
settings_shortcuts_fixed_enter = Підтвердити форму чи діалог
settings_shortcuts_fixed_escape = Закрити модальне вікно чи скасувати захоплення
settings_shortcuts_fixed_note = Ці клавіші вбудовані, їх не можна перепризначити.
settings_hold_ceiling_section = Глобальні гарячі клавіші
settings_hold_ceiling_label = Закривати зависле утримання через
settings_hold_ceiling_placeholder = секунди
settings_hold_ceiling_unit = секунд
settings_hold_ceiling_off = Ніколи не закривати автоматично
settings_hold_ceiling_hint = Якщо система проковтне відпускання клавіші, утримання відпустить себе саме через цей час. Вимкнено - утримання лишається відкритим до справжнього відпускання.
settings_hold_ceiling_invalid = Введи ціле число секунд від { $min } до { $max }.
settings_shortcuts_error_needs_modifier = Поєднайте клавішу з Ctrl, Alt чи Meta або оберіть F-клавішу - звичайні клавіші заважали б набору тексту.
settings_shortcuts_conflict_title = Скорочення вже призначено
settings_shortcuts_conflict_body = { $chord } зараз призначено дії «{ $owner }». Перепризначити? Попереднє скорочення стане непризначеним.
settings_shortcuts_conflict_steal = Перепризначити

## Налаштування → панель WebSocket

settings_ws_title = WebSocket-сервер
settings_ws_subtitle = Налаштуйте підключення оверлеїв та сторонніх інструментів до Forge.
settings_ws_enable_label = Увімкнути сервер
settings_ws_enable_description = Запускається під час старту застосунку, хостить оверлеї, приймає WS-клієнти
settings_ws_bind_section_title = Адреса прив'язки
settings_ws_bind_section_subtitle = Інтерфейс, який слухає сервер
settings_ws_bind_localhost_title = Тільки локальний хост
settings_ws_bind_localhost_description = Підключатися можуть лише застосунки на цьому компʼютері. Browser sources в OBS та локальні плагіни Stream Deck працюють як зазвичай. Безпечний типовий варіант.
settings_ws_bind_lan_title = Усі інтерфейси (LAN)
settings_ws_bind_lan_description = Дозволяє іншим пристроям у вашій мережі (телефон, планшет, другий ПК) підключатися до Forge. Відкриває сервер для будь-кого в тій самій Wi-Fi чи LAN.
settings_ws_badge_recommended = Рекомендовано
settings_ws_badge_requires_confirmation = Потребує підтвердження
settings_ws_origins_section_title = Додаткові дозволені походження
settings_ws_origins_subtitle = По одному в рядку. Сторінка, яку роздає сам Forge, приймається автоматично, зокрема браузерне джерело, спрямоване на IP вашого компʼютера. Потрібно лише для сторінки з іншого джерела - з іншого хоста або за доменним іменем, що веде до Forge через проксі. Без збігу WebSocket-підключення відхиляється.
settings_ws_origins_unreadable = Збережений список додаткових дозволених джерел не читається, тому сервер приймає лише сторінки, які роздає сам. Редагування заблоковано, щоб не перезаписати збережений список.
settings_ws_load_failed = Не вдалося завантажити налаштування WebSocket-сервера: { $reason }
settings_ws_origins_placeholder = http://192.168.1.5:8081
settings_ws_origins_apply_btn = Застосувати
settings_ws_origins_invalid = Некоректне походження (схема + хост, порт необовʼязковий):
settings_ws_port_section_title = Порт
settings_ws_port_subtitle = За замовчуванням 8081 · діапазон 1024-65535
settings_ws_token_section_title = Bearer-токен
settings_ws_token_clients_send = Клієнти передають його в
settings_ws_auth_section_title = Автентифікація
settings_ws_auth_section_subtitle = Які клієнти мають автентифікуватися
settings_ws_auth_require_ws_label = Вимагати токен для WebSocket-клієнтів
settings_ws_auth_require_ws_sublabel = Bearer-токен потрібен і клієнтам лише для читання. На LAN-адресі діє завжди, навіть якщо вимкнено
settings_ws_auth_require_http_label = Вимагати токен для HTTP-файлів оверлеїв
settings_ws_auth_require_http_sublabel = URL оверлеїв містять токен оверлеїв першим сегментом шляху: /overlays/<token>/...
settings_ws_overlay_token_title = Токен оверлеїв
settings_ws_overlay_token_subtitle = Лише читання - дозволяє браузерному джерелу завантажувати файли оверлеїв, і нічого більше
settings_ws_overlay_token_regen_title = Оновити токен оверлеїв?
settings_ws_overlay_token_regen_message = Зміниться кожна URL оверлею, а старі одразу перестануть завантажуватися. Скопіюйте кожну URL оверлею заново в її браузерне джерело в OBS.
settings_ws_overlay_token_restore_failed = Не вдалося оновити токен, а попередній токен оверлеїв відновити не вдалося. Тепер активний новий токен - скопіюйте кожну URL оверлею заново в її браузерне джерело в OBS.
settings_ws_auth_cors_label = Дозволити CORS з будь-якого походження
settings_ws_auth_cors_sublabel = Вимкніть, щоб обмежити лише браузерними джерелами оверлею
settings_ws_overlay_section_title = Коренева тека оверлею
settings_ws_overlay_folder_prefix = Тека доступна за адресою
settings_ws_browse_btn = Огляд
settings_ws_lan_modal_title = Відкрити Forge для вашої мережі?
settings_ws_lan_phrase = відкрити для LAN
settings_ws_lan_modal_explanation = Ви перемикаєтеся з 127.0.0.1 (тільки локальний хост) на 0.0.0.0 (всі мережеві інтерфейси). Інші пристрої у вашій локальній мережі - та всі в тій самій Wi-Fi - матимуть доступ до сервера Forge.
settings_ws_lan_modal_confirm_label = Відкрити для LAN
settings_ws_lan_bullet_phone = Телефон / планшет / другий ПК зможуть підключатися до оверлеїв та WS API
settings_ws_lan_bullet_token_warning = Будь-хто у вашій мережі може читати всі події та надсилати повідомлення в чат, якщо знає ваш bearer-токен
settings_ws_lan_bullet_public_wifi = Якщо ви у публічній Wi-Fi (кафе, конференція, готель) - не вмикайте це
settings_ws_lan_bullet_firewall = Ваш брандмауер також повинен дозволяти налаштований порт

## Дії - нижній рядок

## Дії - підказка ESC

## Дії - секції конфігурації кроку

## Дії - вибір тригера (бічна панель)

## Дії - назви категорій тригерів (заголовки секцій)

## Дії - підписи типів тригерів

## Дії - опис типів тригерів

## Редактор дій - хлібні крихти / дерево / деталі

actions_var_picker_open = Змінна
actions_var_picker_search = Пошук змінних
actions_var_picker_empty = На цьому кроці немає доступних змінних
actions_var_picker_no_format = Без формату

## Редактор дій - історія запусків

action_editor_run_history_outcome_failed = Помилка

## Редактор дій - вибір підпункту / тригера

picker_favorites = Обране
picker_favorites_empty = Позначте зірочкою, щоб закріпити тут для швидкого доступу

## Редактор дій - назви типів кроків

action_editor_kind_sub_action = Крок

## Реєстр тригерів - заголовок / фільтри

triggers_search_placeholder = Пошук тригерів...
triggers_filter_hotkey = Гарячі клавіші

## Реєстр тригерів - діалог перейменування

## Списки дій і тригерів - масовий вибір

bulk_selected_count = Вибрано: { $count }
bulk_enable_selected = Увімкнути вибрані: { $count }
bulk_disable_selected = Вимкнути вибрані: { $count }
bulk_delete_selected = Видалити вибрані: { $count }
bulk_clear = Очистити

## Налаштування → панель скриптів

settings_scripting_title = Скрипти та HTTP
settings_scripting_engine_section = Ліміти рушія
settings_scripting_op_limit_label = Ліміт операцій
settings_scripting_op_limit_hint = Діапазон 1 000 - 10 000 000 (за замовчуванням 100 000)
settings_scripting_engine_timeout_label = Тайм-аут (мс)
settings_scripting_engine_timeout_hint = Діапазон 50 - 10 000 (за замовчуванням 500)
settings_scripting_http_section = HTTP-пісочниця
settings_scripting_allowed_domains_label = Дозволені домени
settings_scripting_allowed_domains_hint = Запити до незареєстрованих доменів блокуються. Маски: *.example.com
settings_scripting_domain_invalid = Введіть ім'я хоста, наприклад api.example.com або *.example.com
settings_scripting_domains_placeholder = наприклад: api.example.com
settings_scripting_max_calls_label = Максимум запитів на скрипт
settings_scripting_max_calls_hint = Діапазон 1 - 100 (за замовчуванням 10)
settings_scripting_http_timeout_label = Тайм-аут запиту (мс)
settings_scripting_http_timeout_hint = Діапазон 100 - 30 000 (за замовчуванням 5 000)
settings_scripting_max_response_label = Максимальний розмір відповіді (КіБ)
settings_scripting_max_response_hint = Діапазон 1 - 10 240 (за замовчуванням 1 024 КіБ = 1 МіБ)
settings_scripting_allow_local_label = Дозволити localhost / приватні IP
settings_scripting_allow_local_description = Вимикає захист від SSRF. Вмикайте лише для локальної розробки.
settings_scripting_core_allow_local_label = Дозволити localhost / приватні IP
settings_scripting_core_allow_local_description = Вимикає захист від SSRF для дії HTTP-запиту. Вмикайте лише для локальної розробки.
settings_scripting_ssrf_warning = УВАГА - вимикає захист від SSRF. Вмикайте лише для локальної розробки.
settings_scripting_http_action_section = HTTP-дія
settings_scripting_range_error = Дозволено: { $min } - { $max }
settings_scripting_persist_failed = Не вдалося зберегти налаштування скриптів та HTTP. Після перезапуску повернеться попереднє значення.
settings_scripting_domains_load_failed = Не вдалося завантажити дозволені домени: { $reason }
settings_scripting_domains_save_failed = Не вдалося зберегти дозволені домени: { $reason }

## Actions modals - placeholder literals

actions_name_placeholder = Моя автоматизація

## TTS Filters - налаштування конвеєра

## Голосові аліаси - підтвердження видалення

tts_aliases_viewer_taken = Цей глядач уже має голосовий псевдонім - редагуйте його.
common_delete = Видалити
common_undo = Відмінити

## Голосові аліаси - попереднє прослуховування

## Звукова панель - заголовок / модальне вікно

soundboard_error_source_missing = Вихідний файл для { $name } зник.
soundboard_error_clip_gone = Цього звуку вже немає у звуковій панелі.
soundboard_import_unsupported = { $file } - не той формат звуку, який forge вміє програвати.
soundboard_import_type_mismatch = { $file } має розширення { $named }, але вміст файлу - { $detected }.
soundboard_import_too_large = { $file } важить { $size }, а ліміт для звуків - { $limit }.

## Звукова панель - помилка завантаження пристроїв

## Звукова панель - помилка аудіоплеєра

## Звукова панель - зворотний зв'язок

## Черги - описи вбудованих черг

## TTS рушії - запасний підпис невідомого рушія

## Огляд платформ

## Платформи - чіпи можливостей

## Панель Twitch

twitch_reauth_btn = Повторна авторизація

## Панель OBS

## OAuth / локальний callback-потік

oauth_connect_explainer_prefix = Forge використовує
oauth_connect_explainer_emphasis = { " " }OAuth 2.0 Authorization Code з PKCE
oauth_connect_explainer_suffix = . Ваш браузер відкриває { $name }, а відповідь повертається на локальну loopback-адресу - жоден секрет ніколи не зберігається.
oauth_status_authorizing = Авторизація
oauth_status_authorized = Авторизовано
oauth_step_open_title = Відкрийте { $name } у браузері
oauth_step_approve_title = Надайте доступ на платформі
oauth_step_approve_caption = Forge очікує код авторизації на loopback-перенаправленні.
oauth_step_exchange_title = Обмін коду на токен (+ verifier)
oauth_step_exchange_caption = PKCE code_verifier підтверджує запит; токени зберігаються зашифрованими на цьому пристрої.
oauth_step_connected_title = Підключено
oauth_progress_launching = Запуск браузера...
oauth_progress_waiting = Очікування підтвердження на { $name }...
oauth_progress_subline = loopback :{ $port } · scopes: { $scopes }
oauth_done_authorized = Авторизовано - завершуємо...
oauth_footer_choose_different = Обрати іншу платформу
oauth_footer_signin = Увійти через { $name }
oauth_btn_retry = Повторити
oauth_btn_cancel = Скасувати
oauth_failed_title = Авторизація не вдалася
oauth_kick_hybrid_title = Гібридний транспорт чату
youtube_consent_prefix = Підключаючи YouTube, ти погоджуєшся з{ " " }
youtube_consent_terms_link = Умовами використання YouTube
youtube_consent_joiner = { " " }і{ " " }
youtube_consent_privacy_link = Політикою конфіденційності forge
youtube_consent_suffix = .

## Потік Twitch device code

twitch_device_explainer_prefix = Twitch використовує
twitch_device_explainer_emphasis = { " " }OAuth 2.0 Device Code
twitch_device_explainer_suffix = { " " }grant. Відкрийте посилання, введіть код, і Forge автоматично визначить, коли ви завершите - жоден секрет ніколи не зберігається.
twitch_device_open_title = Відкрийте цей URL у будь-якому браузері
twitch_device_open_btn = Відкрити
twitch_device_enter_title = Введіть цей код на сторінці
twitch_device_copy = Копіювати
twitch_device_copied = Скопійовано
twitch_device_expires_in = Спливає через
twitch_device_get_new_code = Отримати новий код
twitch_device_waiting = Очікування підтвердження на { $name }...
twitch_device_requesting = Запитуємо код у { $name }...
twitch_device_polling_subline = опитування кожні { $interval }с · scopes: { $scopes }
twitch_device_requesting_subline = scopes: { $scopes }
twitch_device_do_later = Зроблю це пізніше
twitch_device_expired_title = Цей код сплив, перш ніж ви завершили
twitch_device_denied_title = Авторизацію відхилено
twitch_device_failed_title = Не вдалося почати авторизацію
twitch_device_denied_detail = Ви відмовили в доступі на Twitch. Повторіть, щоб отримати новий код.
twitch_device_unsafe_link = Twitch повернув посилання для входу, що не є захищеною https-адресою, тому його не відкрито. Повторіть, щоб отримати новий код.

## Екран сервера

server_not_running = Не запущено
server_btn_restart = Перезапуск
server_btn_restarting = Перезапуск...
server_btn_regenerate = Оновити

## Загальні бейджі статусу (використовуються на сторінках деталей платформ)

common_status_not_connected = Не підключено
common_status_connected = Підключено

## Деталі платформи YouTube

twitch_description = Чат, підписки, біти, рейди, нагороди каналу та EventSub.
youtube_description = Живий чат, супер-чати, членство в каналі, підписники.

## Деталі платформи Kick

kick_description = Чат, підписки, хости - гібрид: офіційний OAuth API для відправки, Pusher WS спільноти для отримання. Не афілійовано з Kick.com.

## Деталі VTube Studio

## Огляд стрим-додатків

## Редактор скриптів - сторінка / панель інструментів

script_editor_breadcrumb_automation = Автоматизація
script_editor_discard_title = Відхилити незбережені зміни?
script_editor_discard_body = У цьому скрипті є незбережені зміни. Продовжити й втратити їх або залишитися для редагування.
script_editor_discard_confirm = Відхилити
script_editor_discard_cancel = Продовжити редагування
script_editor_discard_esc_hint = щоб продовжити редагування

## Редактор скриптів - модальне вікно запуску

script_editor_health = { $ok }/{ $total } справні

## Action telemetry - stat column headers

## Action editor - validation errors

## Integration detail - OBS / quick-action

builtin_disconnect_confirm_hint = Вас буде відключено, і потрібно буде підключитися повторно вручну. Живі події від цієї інтеграції перестануть надходити до цього моменту.
integration_sign_out_age_out_hint = { $days ->
    [one] Вихід відкликає доступ forge до { $name }. Уже збережені для нього дані видаляються через { $days } день, як і всі дані платформ. Живі події від { $name } перестануть надходити.
    [few] Вихід відкликає доступ forge до { $name }. Уже збережені для нього дані видаляються через { $days } дні, як і всі дані платформ. Живі події від { $name } перестануть надходити.
   *[other] Вихід відкликає доступ forge до { $name }. Уже збережені для нього дані видаляються через { $days } днів, як і всі дані платформ. Живі події від { $name } перестануть надходити.
}
integration_sign_out_erase_hint = Вихід відкликає доступ forge до { $name } і видаляє збережені для нього повідомлення чату, глядачів, бани та події. Це незворотно. Живі події від { $name } перестануть надходити.
integration_disconnect_title = Відключити інтеграцію
integration_settings_coming_soon = Налаштування зʼявляться згодом
integration_control_failed = Команда керування не виконалася
integration_sign_out_failed = Не вдалося вийти з { $name }: збережені облікові дані не вдалося видалити
integration_sign_out_still_connected = Вихід із { $name } виконано, але поточне підключення не вдалося закрити. Перезапустіть forge, якщо воно залишиться активним.
integration_sign_out_data_erasure_pending = Вихід із { $name } виконано, але збережені для нього дані поки не вдалося видалити. forge спробує ще раз під час наступного запуску.
integration_signing_out = Вихід...
integration_quick_action_failed = Швидка дія не виконалася
integration_row_action_failed = Не вдалося виконати дію рядка: { $error }
integration_open_url_failed = Не вдалося відкрити посилання в браузері
integration_quick_action_na = Н/Д
integration_quick_action_not_live = Недоступно в поточному стані
integration_status_authenticated = Автентифіковано
integration_token_expires_in = термін токена спливає через { $time }
integration_viewers_delta = { $delta } за останні { $window }
integration_qa_filter_placeholder = Фільтрувати дії...
integration_qa_no_matches = Немає дій за фільтром
integration_quick_action_ran = Виконано "{ $label }"
integration_run_history = Історія запусків
integration_run_history_failed = Не вдалося завантажити історію запусків
integration_qa_modal_subtitle = Перевірте це, не створюючи дію
integration_qa_modal_confirm_body = Виконати "{ $label }" зараз із поточним станом каналу?
integration_qa_modal_footer_immediate = Виконується одразу - дію не створено
integration_qa_modal_footer_destructive = Це одразу впливає на ваш живий канал
integration_qa_modal_run = Виконати
integration_qa_modal_confirm = Підтвердити
integration_qa_field_loading = Завантаження варіантів...
integration_qa_field_select = Оберіть...
integration_qa_field_empty = Зараз немає з чого вибирати
integration_qa_field_awaits_parent = Спершу оберіть поле вище
option_hint_visible = видиме
option_hint_loaded = завантажено
option_hint_active = активне
option_hint_locked = заблоковано
collection_modal_subtitle = Зміни застосовуються одразу - без створення дії
collection_form_creating = Новий елемент
collection_form_editing = Редагування "{ $title }"
collection_form_footer = Зберігається безпосередньо в інтеграції
collection_new = Створити
collection_save = Зберегти
collection_close = Закрити
collection_loading = Завантаження...
collection_empty = Тут поки нічого немає
collection_read_only = ЛИШЕ ЧИТАННЯ
collection_count = Елементів: { $count }
collection_count_of = Використано { $count } з { $capacity }
collection_count_full = Ліміт вичерпано - { $capacity } з { $capacity }
collection_count_unknown = -
collection_saved = Збережено "{ $title }"
collection_deleted = Видалено "{ $title }"
collection_delete_title = Видалити елемент?
collection_delete_body = Його буде остаточно видалено з інтеграції.
collection_delete_confirm = Видалити
collection_field_unsupported = Це поле не можна редагувати тут
collection_field_max_chars = До { $max } символів
collection_failure_not_connected = Немає з'єднання - спершу підключіть інтеграцію
collection_failure_unauthorized = Авторизація застаріла - увійдіть знову
collection_failure_not_owned = Створено поза forge - тут його змінити не можна
collection_failure_capacity = Ліміт вичерпано - спершу видаліть елемент
collection_failure_not_eligible = Цей канал не відповідає вимогам для цієї функції - нагороди за бали каналу Twitch доступні лише партнерам і компаньйонам (Affiliate / Partner)
collection_failure_rate_limited = Забагато запитів - спробуйте трохи згодом
collection_failure_transport = Помилка з'єднання - спробуйте ще раз
integration_state_connecting_title = Підключення...
integration_state_connecting_detail = Встановлення сеансу з цією інтеграцією.
integration_state_reconnecting_title = Повторне підключення...
integration_state_reconnecting_detail = Сеанс розірвано; forge відновлює його.
integration_state_disconnected_detail = Натисніть «Підключитися» вгорі, щоб зв'язати цю інтеграцію.
integration_reauth_title = { $name } потребує повторного входу
integration_credential_rejected_title = { $name } відхиляє збережені облікові дані
integration_reauth_detail = Збережений вхід більше не дійсний. Увійдіть знову, щоб відновити підключення.
integration_reauth_btn = Увійти знову
integration_credential_update_btn = Оновити облікові дані

## OAuth / authentication errors

auth_error_credentials_missing_twitch = Інтеграцію Twitch не налаштовано. Встановіть FORGE_TWITCH_CLIENT_ID із client_id вашого зареєстрованого додатка та перезапустіть.
auth_error_credentials_missing_youtube = Облікові дані OAuth для YouTube не налаштовані
auth_error_credentials_missing_kick = Інтеграцію Kick не налаштовано. Встановіть FORGE_KICK_CLIENT_ID та FORGE_KICK_CLIENT_SECRET із облікових даних вашого зареєстрованого додатка та перезапустіть.

## Widget - chat row

## Widget - builtin header actions

widget_header_action_reconnect = Підключитися
widget_header_action_refresh_token = Оновити токен
widget_header_action_disconnect = Відключитися
widget_header_action_settings = Налаштування

## Widget - builtin content

widget_builtin_stream_health = ЯКІСТЬ СТРІМУ
widget_builtin_active_badge = АКТИВНО
widget_builtin_live_badge = НАЖИВО
widget_builtin_active_count = { $count } активних
widget_builtin_event_count =
    { $count ->
        [one] { $count } подія
        [few] { $count } події
       *[other] { $count } подій
    }
widget_builtin_chip_grid_empty = Поки немає елементів

## Widget - server file list

## Widget - server confirm modal

widget_confirm_type_prefix = Введіть
widget_confirm_type_suffix = для підтвердження:
widget_confirm_esc_to_cancel = щоб скасувати

## Widget - date time picker

## Widget - save indicator

## Widget - server bearer token

## Widget - server bind card

## Widget - picker modal

widget_picker_search_placeholder = Пошук...
widget_picker_no_results = Нічого не знайдено.

## Widget - output device picker

widget_device_default_suffix = (за замовчуванням)
widget_device_default_label = { $name } { widget_device_default_suffix }
widget_device_test = Тест

## Widget - quick actions panel

widget_quick_actions_title = Швидкі дії

## Widget - console (script output)

## Settings - audio output

settings_audio_scanning = Сканування пристроїв...
settings_audio_title = Вивід
settings_audio_output_devices = Пристрій виводу
settings_audio_test_playing = Відтворення...
settings_audio_test_error = Помилка тестового тону: { $error }
settings_audio_persist_error = Не вдалося зберегти вибір пристрою: { $error }

## Settings - маршрутизація аудіо

settings_audio_routing_title = Маршрутизація
settings_audio_routing_loading = Читання налаштувань маршрутизації
settings_audio_routing_speech_label = Мовлення відтворюється на
settings_audio_routing_speech_hint = Де чути синтезоване мовлення.
settings_audio_routing_clips_label = Звукові кліпи відтворюються на
settings_audio_routing_clips_hint = Де чути кліпи саундборду.
settings_audio_route_local = Локальний пристрій
settings_audio_route_overlay = Аудіооверлей
settings_audio_route_both = Обидва
settings_audio_routing_destination = Аудіооверлей
settings_audio_routing_destination_none = Немає
settings_audio_routing_no_overlays = Спочатку створи оверлей на екрані оверлеїв.
settings_audio_routing_test = Тест на оверлеї
settings_audio_routing_testing = Відтворення
settings_audio_routing_test_error = Тест оверлея не вдався: { $error }
settings_audio_routing_persist_error = Не вдалося зберегти маршрутизацію: { $error }
settings_audio_routing_in_effect = Зараз діє
settings_audio_routing_in_effect_fallback = { $route } - { $reason }
settings_audio_routing_fallback_unchosen = не вибрано аудіооверлей
settings_audio_routing_fallback_server_off = сервер, який передає звук оверлея, не запущено
settings_audio_routing_fallback_unreadable = не вдалося знайти вибраний аудіооверлей
settings_audio_routing_fallback_missing = вибраного аудіооверлея більше не існує
settings_audio_routing_pages_none = Жодної сторінки не підключено
settings_audio_routing_pages_connected =
    { $count ->
        [one] Підключено { $count } сторінку
        [few] Підключено { $count } сторінки
        [many] Підключено { $count } сторінок
       *[other] Підключено { $count } сторінок
    }
settings_audio_routing_pages_duplicate =
    { $count ->
        [one] Кожна підключена сторінка відтворює той самий звук, тож кліп буде чути { $count } раз у трансляції.
        [few] Кожна підключена сторінка відтворює той самий звук, тож кліп буде чути { $count } рази в трансляції.
        [many] Кожна підключена сторінка відтворює той самий звук, тож кліп буде чути { $count } разів у трансляції.
       *[other] Кожна підключена сторінка відтворює той самий звук, тож кліп буде чути { $count } разів у трансляції.
    }

## Settings - voice gate

settings_voice_gate_title = Голосовий гейт
settings_voice_gate_enable_label = Утримувати озвучення, поки ти говориш
settings_voice_gate_enable_hint = Призупиняє чергу озвучення, щойно мікрофон вловлює звук вище порогу.
settings_voice_gate_input_devices = Пристрій вводу
settings_voice_gate_scanning = Сканування пристроїв...
settings_voice_gate_threshold_label = Поріг
settings_voice_gate_threshold_hint = Піковий рівень входу, який вважається мовленням. Індикатор показує поточний рівень.
settings_voice_gate_hold_label = Утримання
settings_voice_gate_hold_hint = Скільки черга лишається утриманою після завершення мовлення, у мілісекундах.
settings_voice_gate_hold_placeholder = 800
settings_voice_gate_hold_range = Дозволено: { $min }-{ $max } мс
settings_voice_gate_state_off = Вимкнено
settings_voice_gate_state_inactive = Слухає - мовлення не виявлено
settings_voice_gate_state_active = Виявлено мовлення - чергу утримано
settings_voice_gate_state_unavailable = Мікрофон недоступний: { $error }
settings_voice_gate_retry = Повторити
settings_voice_gate_persist_error = Не вдалося зберегти налаштування голосового гейта: { $error }

## Widget - layout chrome

## Widget - volume slider

## Locale-aware formatting - month abbreviations (uk, genitive short form for date display)

## Locale-aware formatting - relative time (uk four-form plural: one/few/many/other)

## Storage error screen

## Недоступна інтеграція

obs_connect_title = OBS Studio
obs_connect_subtitle = Підключіться, щоб керувати сценами, джерелами, звуком, фільтрами та записом
obs_connect_guide_title = Перед початком
obs_connect_guide_intro = В OBS Studio увімкніть вбудований сервер WebSocket, а потім перенесіть налаштування сюди.
obs_connect_step_menu_prefix = В OBS:
obs_connect_step_menu_path = Tools → WebSocket Server Settings
obs_connect_step_enable_prefix = Позначте
obs_connect_step_enable_option = Enable WebSocket server
obs_connect_step_port_prefix = Занотуйте
obs_connect_step_port_field = порт
obs_connect_step_port_default_prefix = (типово
connect_step_port_default_value = { $port })
obs_connect_step_reveal_prefix = Натисніть
obs_connect_step_reveal_button = Show Connect Info
obs_connect_step_reveal_suffix = для показу пароля
obs_connect_settings_title = Налаштування підключення
obs_connect_field_host = ХОСТ
obs_connect_field_port = ПОРТ
obs_connect_field_password = ПАРОЛЬ
obs_connect_password_note = зберігається зашифровано
obs_connect_auto_reconnect_label = Автоматичне перепідключення
obs_connect_auto_reconnect_hint = Повтори з експоненційною затримкою
obs_connect_on_launch_label = Підключатися під час запуску
obs_connect_on_launch_hint = Починати підключення разом із запуском Forge
obs_connect_btn_test = Перевірити підключення
obs_connect_btn_connect = Підключити
obs_connect_btn_save_reconnect = Зберегти та перепідключитися
obs_connect_testing = Перевірка підключення
obs_connect_connecting = Підключення
obs_connect_test_successful = Перевірка успішна
obs_connect_test_detail = obs-websocket v{ $version } · сцен: { $scenes } · RTT { $rtt } мс
obs_connect_test_failed = Перевірка не вдалася
obs_connect_failed = Не вдалося підключитися
obs_connect_error_title = Хибні налаштування
obs_connect_error_unreachable = На цьому хості та порту ніхто не відповів. Чи запущено OBS з увімкненим WebSocket-сервером?
obs_connect_error_auth = OBS відхилив пароль
obs_connect_error_timeout = OBS не відповів вчасно
obs_connect_error_unknown = OBS перервав спробу підключення
obs_connect_error_invalid_port = Порт має бути числом від 1 до 65535
obs_connect_settings_save_failed = Не вдалося зберегти налаштування підключення OBS

vtube_connect_title = VTube Studio
vtube_connect_subtitle = Підключіться, щоб керувати аватаром: вирази, гарячі клавіші та кинуті предмети
vtube_connect_guide_title = Перед початком
vtube_connect_guide_intro = VTube Studio має бути запущений з увімкненим API. Forge потрібно підтвердити як плагін усередині програми.
vtube_connect_step_open_prefix = У VTube Studio відкрийте
vtube_connect_step_open_path = Settings → API
vtube_connect_step_enable_prefix = Увімкніть
vtube_connect_step_enable_option = Start API (allow plugins)
vtube_connect_step_port_prefix = Занотуйте
vtube_connect_step_port_field = порт
vtube_connect_step_port_default_prefix = (типово
vtube_connect_step_approve_prefix = Натисніть
vtube_connect_step_approve_button = Connect
vtube_connect_step_approve_suffix = тут, а потім Allow у вікні VTube Studio
vtube_connect_settings_title = Налаштування підключення
vtube_connect_field_host = ХОСТ
vtube_connect_field_port = ПОРТ
vtube_connect_field_plugin = НАЗВА ПЛАГІНА
vtube_connect_auto_reconnect_label = Автоматичне перепідключення
vtube_connect_auto_reconnect_hint = Повтори з експоненційною затримкою
vtube_connect_on_launch_label = Підключатися під час запуску
vtube_connect_on_launch_hint = Починати підключення разом із запуском Forge
vtube_connect_idle_hint = Ще не підключено - запустіть VTube Studio, потім підключіться.
vtube_connect_awaiting_title = Очікування підтвердження у VTube Studio...
vtube_connect_awaiting_hint = натисніть "Allow" у вікні плагіна
vtube_connect_btn_test = Перевірити підключення
vtube_connect_btn_connect = Підключити
vtube_connect_testing = Перевірка підключення
vtube_connect_connecting = Підключення
vtube_connect_test_successful = Перевірка успішна
vtube_connect_test_detail = VTube Studio { $version } · RTT { $rtt } мс · { $auth }
vtube_connect_test_authorized = уже авторизовано
vtube_connect_test_unauthorized = потрібне підтвердження
vtube_connect_test_failed = Перевірка не вдалася
vtube_connect_failed = Не вдалося підключитися
vtube_connect_error_title = Хибні налаштування
vtube_connect_error_invalid_port = Порт має бути числом від 1 до 65535
vtube_connect_error_invalid_host = Хост має бути іменем хоста або IP-адресою, без схеми, шляху та пробілів
vtube_connect_error_unreachable = На цьому хості та порту ніхто не відповів. Чи запущено VTube Studio з увімкненим API?
vtube_connect_error_token_rejected = Збережений токен плагіна відхилено. Підтвердьте Forge ще раз.
vtube_connect_error_denied = Підтвердження відхилено у VTube Studio
vtube_connect_error_timeout = На вікно підтвердження не відповіли вчасно
vtube_connect_error_auth = Не вдалося автентифікувати плагін
vtube_connect_error_subscribe = Авторизовано, але не вдалося підписатися на події VTube Studio
vtube_connect_error_socket_closed = VTube Studio закрив з'єднання
vtube_connect_error_unresponsive = VTube Studio перестав відповідати на запити
vtube_connect_error_no_answer = VTube Studio не відповів вчасно. Чи увімкнено його API?
vtube_connect_error_unknown = VTube Studio перервав спробу підключення
vtube_connect_settings_save_failed = Не вдалося зберегти налаштування підключення VTube Studio
obs_settings_disconnect_hint = Сеанс WebSocket буде закрито. Перемикання сцен і джерел не працюватиме, доки ти не підключишся знову.

## Hotkeys - bindings

hotkeys_capture_prompt = Натисни комбінацію клавіш...

## Discord - breadcrumb + hero

discord_hero_title = Discord
discord_hero_blurb = Публікація в канали сервера через вхідні вебхуки. Кожна прив'язка - це одна кінцева точка каналу, куди може писати дія.
discord_hero_webhooks = { $count } вебхуків
discord_hero_webhooks_sub = налаштовано
discord_header_summary = { $webhooks } вебхуків · { $actions } дій
discord_toast_error = Операція з вебхуком не вдалася: { $message }
discord_toast_saved = Вебхук збережено
discord_toast_deleted = Вебхук видалено
discord_toast_name_taken = Вебхук з назвою { $name } уже існує
discord_toast_test_sent = Тестове повідомлення надіслано
discord_toast_test_failed = Тестова публікація не вдалася: { $message }
discord_test_content = Тестове повідомлення з forge.

## Discord - stats

discord_stat_latency = Затримка вебхука
discord_stat_latency_value = { $ms } мс
discord_stat_latency_hint = p50 · останні { $count }
discord_stat_no_sends = ще нічого не надіслано
discord_stat_budget = Ліміт запитів
discord_stat_budget_value = { $used } / { $total }
discord_stat_budget_hint = використано бюджету
discord_stat_budget_unknown = ще немає даних бюджету
discord_stat_send = Остання відправка
discord_stat_send_ok = Доставлено
discord_stat_send_failed = Помилка
discord_stat_send_none = Відправок ще не було
discord_stat_errors = Помилки
discord_stat_errors_hint = за останні 60 хв

## Discord - channel bindings

discord_section_bindings = Прив'язки каналів
discord_section_bindings_count = { $count } прив'язано
discord_bindings_empty = Жодного каналу ще не прив'язано.
discord_binding_no_actions = сюди не пише жодна дія
discord_binding_action_count = сюди пише дій: { $count }
discord_add_binding = Прив'язати канал
discord_menu_edit = Редагувати...
discord_menu_test = Тест

## Discord - recent posts

discord_section_posts = Останні публікації
discord_posts_empty = Ще нічого не опубліковано.
discord_posts_never = ніколи
discord_post_kind_embed = вкладення
discord_post_kind_message = повідомлення

## Discord - webhook modal

discord_modal_title_add = Прив'язати канал
discord_modal_title_edit = Редагувати прив'язку
discord_modal_subtitle = Адреси вебхуків зберігаються зашифрованими і ніколи не потрапляють у логи.
discord_modal_name_label = Назва
discord_modal_name_placeholder = go-live
discord_modal_name_locked = Дії посилаються на цей вебхук за назвою, тому перейменувати його тут не можна.
discord_modal_url_label = URL вебхука
discord_modal_url_placeholder = https://discord.com/api/webhooks/...
discord_modal_url_hint = Скопіюй його з налаштувань каналу - Інтеграції - Вебхуки.
discord_modal_url_invalid = Це не URL вебхука Discord.
discord_modal_test = Тестова публікація
discord_modal_testing = Публікація...
discord_modal_add = Прив'язати канал
discord_modal_save_changes = Зберегти зміни

## Discord - delete + footer

discord_confirm_delete_title = Видалити вебхук?
discord_confirm_delete_body = Кінцеву точку буде вилучено зі сховища. Це не можна скасувати.
discord_confirm_delete_body_linked = До цього вебхука пише дій: { $count } - вони почнуть завершуватися помилкою. Це не можна скасувати.
discord_footer_webhooks = { $count } вебхуків
discord_footer_linked = { $count } пов'язаних дій
discord_footer_healthy = Надсилання працює
discord_footer_failing = Остання відправка не вдалася
discord_footer_idle = Ще нічого не надіслано

## Overlays - toasts + delete

overlays_icon_importing = Імпортую зображення до бібліотеки...
config_form_choice_any = Будь-яке
config_form_choice_custom = використати введене

## Оверлеї - привʼязка до події

nav_item_integrations = Інтеграції
integrations_title = Інтеграції
integrations_subtitle = Увімкніть те, чим користуєтеся. Вимкнена інтеграція не запускається взагалі - жодних з'єднань, жодної фонової роботи. Входи й налаштування зберігаються.
integration_enabled_of_total = {" "}з { $total } увімкнено
integration_category_streaming = Стрімінг
integration_category_streaming_blurb = Чат і події з платформ, на яких ви стрімите
integration_category_donations = Донати
integration_category_donations_blurb = Підтримка від глядачів через донат-сервіси
integration_category_apps = Застосунки
integration_category_apps_blurb = Настільні застосунки, якими Forge керує через локальний WebSocket
integration_category_community = Спільнота
integration_category_community_blurb = Публікації для вашої спільноти поза стрімом
integration_category_audio = Аудіо
integration_category_audio_blurb = Мовлення і звук, вбудовані у Forge
integration_category_controls = Керування
integration_category_controls_blurb = Фізичні та системні входи, що запускають тригери
integration_category_tools = Інструменти
integration_category_tools_blurb = Браузерні джерела та локальний API, вбудовані у Forge
integration_category_on_count = { $on } з { $total } увімкнено
integration_twitch_description = Чат, EventSub, бали каналу, біти, рейди
integration_youtube_description = Живий чат, суперчати, спонсорства
integration_kick_description = Чат, підписки, події каналу
integration_donatello_description = Донати через API панелі Donatello
integration_monobank_description = Поповнення банки monobank
integration_obs_description = Сцени, джерела, аудіо, запис
integration_vtube_description = Гарячі клавіші моделі, вирази, предмети
integration_discord_description = Анонси початку стріму та дзеркала подій через вебхуки
integration_midi_description = Ноти, CC і фейдери з контролерів
integration_hotkey_description = Загальносистемні комбінації, навіть коли Forge приховано
integration_core_tts_description = Голоси, псевдоніми, черга мовлення
integration_core_soundboard_description = Кліпи з падів, гарячих клавіш, дій
integration_core_overlays_description = Браузерні джерела для сповіщень і віджетів
integration_core_server_description = Локальний API для оверлеїв та інструментів
integration_core_open = Відкрити
integration_core_always_on = Завжди увімкнено - частина Forge
integration_status_built_in = Вбудовано
integration_refs_none = Ще не використовується
integration_refs_actions = { $count ->
    [one] { $count } дія
    [few] { $count } дії
    [many] { $count } дій
   *[other] { $count } дії
}
integration_refs_triggers = { $count ->
    [one] { $count } тригер
    [few] { $count } тригери
    [many] { $count } тригерів
   *[other] { $count } тригера
}
integration_refs_used_by = використовують { $parts }
integration_connect_failed = Не вдалося підключити { $name }
integration_disconnect_failed = Не вдалося відключити { $name }
integration_connect = Підключити
integration_disconnect = Відключити
integration_settings_tooltip = Налаштування { $name }
integration_kick_disclaimer_short = Чат через неофіційний WebSocket - може зламатися
integration_kick_disclaimer = Чат читається через неофіційний WebSocket Kick і може перестати працювати без попередження.
integration_activity_discord = { $count ->
    [one] { $count } вебхук готовий
    [few] { $count } вебхуки готові
    [many] { $count } вебхуків готово
   *[other] { $count } вебхука готово
}
integration_activity_midi = { $count ->
    [one] { $count } пристрій
    [few] { $count } пристрої
    [many] { $count } пристроїв
   *[other] { $count } пристрою
}
integration_activity_hotkey = { $count ->
    [one] { $count } прив'язка
    [few] { $count } прив'язки
    [many] { $count } прив'язок
   *[other] { $count } прив'язки
}
integration_disable_title = Вимкнути { $name }?
integration_disable_subtitle = Зупиняє зараз. Вхід і налаштування зберігаються.
integration_disable_lead_prefix = { $name } використовують{" "}
integration_disable_lead_and = {" "}і{" "}
integration_disable_lead_suffix = . Поки інтеграцію вимкнено:
integration_disable_lead_unknown = forge не вдалося перевірити, що використовує { $name }. Поки інтеграцію вимкнено:
integration_disable_fails_prefix = Кроки { $name } завершуються помилкою{" "}
integration_disable_reason = інтеграцію вимкнено
integration_disable_fails_suffix = {" "}в історії запусків
integration_disable_triggers_inactive = Її тригери неактивні й не спрацюють
integration_disable_kept = Ваш вхід і налаштування залишаються - увімкніть знову будь-коли
integration_disable_used_by = Використовують
integration_disable_more = +{ $count } ще
integration_disable_confirm = Вимкнути { $name }
integration_disable_esc_hint = Esc - скасувати
integration_welcome_title = Ласкаво просимо до Forge
integration_welcome_lead = Увімкніть те, з чим ви стрімите. Усе вимкнене лишається вимкненим - без з'єднань і фонової роботи.
integration_welcome_lead_later = Змінити це можна будь-коли в Інтеграціях.
integration_welcome_nothing_on = Ще нічого не увімкнено
integration_welcome_some_on = Увімкнено { $count } - { $names }
integration_welcome_progress = { $on } / { $total }
integration_welcome_built_in = Синтез мовлення, Звукова панель, Оверлеї та WebSocket-сервер вбудовані - завжди доступні.
integration_welcome_off = Вимкнено - увімкніть, щоб налаштувати
integration_welcome_on = Увімкнено
integration_welcome_skip = Пропустити
integration_welcome_enter = Увійти до Forge
integration_welcome_turn_one_on = Увімкніть щось, щоб продовжити
donation_settings_title = Токен { $service }
donation_token_label = API-токен
donation_token_placeholder = Вставте токен сюди
donation_token_status_saved = Токен збережено
donation_token_status_missing = Токен не збережено
donation_token_status_unknown = Перевіряємо збережений токен
donation_token_hint_new = Скопіюйте токен зі свого акаунта { $service } і вставте сюди.
donation_token_hint_replace = Токен збережено. Вставте новий, щоб замінити його.
donation_token_page_link = Відкрити сторінку токена
donation_token_encrypted_note = Зберігається зашифровано на цьому комп'ютері
donation_token_check = Перевірити токен
donation_token_checking = Перевіряємо...
donation_token_save = Зберегти токен
donation_token_saving = Зберігаємо...
donation_token_remove = Видалити токен
donation_token_remove_title = Видалити токен?
donation_token_remove_body = Донати перестануть надходити, доки ви знову не вставите токен.
donation_token_remove_body_monobank = Донати перестануть надходити, а вибір банки скинеться, доки ви знову не вставите токен.
donation_token_works = Токен працює.
donation_token_works_as = Токен працює. Акаунт: { $name }
donation_token_saved = Токен збережено. Стежимо за донатами.
donation_token_saved_as = Токен збережено для { $name }. Стежимо за донатами.
donation_token_removed = Токен видалено.
donation_jar_label = Банка
donation_jar_hint = Завантажте свої банки й оберіть ту, що приймає донати.
donation_jar_loading = Завантажуємо банки...
donation_jar_load = Завантажити банки
donation_jar_loading_button = Завантаження...
donation_jar_save = Обрати цю банку
donation_jar_saved = Збережено. Стежимо за банкою { $jar }.
donation_jar_none = На цьому акаунті немає банок. Спершу створіть банку в застосунку monobank.
donation_jar_untitled = Банка без назви
donation_jar_goal = ціль { $goal }
donation_poll_label = Перевіряти нові донати кожні
donation_poll_hint = forge питає Donatello про нові донати кожні { $seconds } с.
donation_poll_seconds = { $seconds } с
donation_poll_minutes = { $minutes } хв
donation_token_problem_missing = Спершу вставте токен.
donation_token_problem_malformed = Це не схоже на токен. Скопіюйте його ще раз без зайвих символів.
donation_token_problem_rejected = { $service } не прийняв токен. Створіть новий і вставте сюди.
donation_token_problem_profile_incomplete = Профіль Donatello налаштовано не до кінця. Завершіть налаштування в панелі Donatello і спробуйте ще раз.
donation_token_problem_no_jar = Спершу оберіть банку.
donation_token_problem_jar_not_found = Цієї банки немає серед банок цього токена. Завантажте банки ще раз.
donation_token_problem_cooling_down = { $service } дозволяє один запит на хвилину. Спробуйте ще раз через { $seconds } с.
donation_token_problem_cooling_down_soon = { $service } просить зачекати. Спробуйте ще раз за хвилину.
donation_token_problem_unreachable = Не вдалося зв'язатися з { $service }. Перевірте з'єднання з інтернетом.
donation_token_problem_service_error = { $service } відповів помилкою (HTTP { $status }). Спробуйте пізніше.
donation_token_problem_unreadable = { $service } надіслав відповідь, яку forge не зміг прочитати. Спробуйте пізніше.
donation_token_problem_storage = Не вдалося зберегти токен на цьому комп'ютері.
donation_token_problem_local = Щось пішло не так усередині forge. Перезапустіть його і спробуйте ще раз.

## Shell - leaving a screen with unsaved changes
shell_unsaved_leave_title = Піти з незбереженими змінами?
shell_unsaved_leave_body = На цьому екрані є правки, які так і не збережено. Збережіть їх перед виходом, відкиньте або залишіться й редагуйте далі.
shell_unsaved_leave_cancel = Редагувати далі
shell_unsaved_leave_save = Зберегти й вийти
shell_unsaved_leave_discard = Відкинути

twitch_bot_section_title = Бот-акаунт
twitch_bot_header_signing_in = вхід
twitch_bot_header_reauth = потрібен вхід
twitch_bot_intro = Надсилайте повідомлення в чат від імені другого акаунта Twitch. Події, модерація та нагороди лишаються на акаунті стримера.
twitch_bot_connect_btn = Підключити бот-акаунт
twitch_bot_private_window_hint = Відкрийте посилання в приватному вікні браузера, де ви увійшли як бот, і введіть код. Не використовуйте вікно, де ви увійшли як стример.
twitch_bot_activation_link = Посилання
twitch_bot_activation_code = Код
twitch_bot_requesting = Запит коду для входу...
twitch_bot_waiting = Очікуємо підтвердження від бот-акаунта...
twitch_bot_try_again_btn = Спробувати ще раз
twitch_bot_disconnect_btn = Відключити
twitch_bot_disconnect_failed = Не вдалося відключити бота: { $error }
twitch_bot_reauth_detail = Бот-акаунту потрібно увійти знову.
twitch_bot_fallback_active = Доти типові повідомлення надсилаються від @{ $login }.
twitch_bot_reauth_btn = Увійти знову
twitch_bot_not_moderator_note = Бот не є модератором вашого каналу. Він потрібен для оголошень і шаутаутів, а не-модератори обмежені 20 повідомленнями за 30 секунд.
twitch_bot_make_moderator_btn = Зробити бота модератором
twitch_bot_sent_as_label = Надсилає
twitch_bot_sent_as_role_bot = бот-акаунт
twitch_bot_sent_as_role_streamer = акаунт стримера
twitch_bot_error_same_account = Це ваш акаунт стримера. Увійдіть як бот у приватному вікні.
twitch_bot_error_denied = Вхід бота відхилено на Twitch.
twitch_bot_error_expired = Термін дії коду минув. Спробуйте ще раз, щоб отримати новий код.
twitch_bot_error_failed = Не вдалося увійти як бот: { $error }
twitch_bot_mod_error_not_connected = Бот-акаунт не підключено.
twitch_bot_mod_error_streamer_reauth = Увійдіть в акаунт стримера знову, щоб дозволити зміну модераторів.
twitch_bot_mod_error_banned = Бота заблоковано у вашому каналі. Спершу розблокуйте його.
twitch_bot_mod_error_vip = Бот має статус VIP у вашому каналі. Спершу зніміть його.
twitch_bot_mod_error_refused = Twitch відмовив: { $reason }
twitch_bot_mod_error_unavailable = Не вдалося змінити модераторів: { $reason }

## Step and trigger names and descriptions

boot_warnings_toast =
    { $count ->
        [one] forge запустився з { $count } проблемою. Деякі функції можуть не працювати.
        [few] forge запустився з { $count } проблемами. Деякі функції можуть не працювати.
       *[other] forge запустився з { $count } проблемами. Деякі функції можуть не працювати.
    }
boot_warnings_open = Показати подробиці
boot_warnings_card_intro = Ці частини не запустилися під час останнього старту. Перезапустіть forge і надішліть діагностичний пакет, якщо проблема залишиться.
boot_warning_scripts = Не вдалося завантажити скрипти. Кроки зі скриптами не працюватимуть до наступного успішного запуску.
boot_warning_core_sub_actions = Вбудовані кроки дій не зареєстровано. Дії, які їх використовують, не спрацюють.
boot_warning_scheduled_run_sub_actions = Кроки запланованих запусків не зареєстровано.
boot_warning_donation_sub_actions = Кроки донатів не зареєстровано.
boot_warning_latest_value_sub_actions = Кроки останніх значень не зареєстровано.
boot_warning_core_triggers = Вбудовані тригери не зареєстровано. Дії, які на них покладаються, не спрацюють.
boot_warning_soundboard_sub_actions = Кроки саундборду не зареєстровано.
boot_warning_speech_sub_actions = Кроки мовлення недоступні. Дії з озвученням не спрацюють.
boot_warning_trigger_defaults = Не вдалося зберегти частину типових значень тригерів.
boot_warning_queues = Не вдалося завантажити черги. forge запустився без черг, тому дії в чергах не виконуватимуться.
boot_warning_overlay_types = Частину типів оверлеїв не зареєстровано.
boot_warning_bot_accounts = Не вдалося завантажити облікові записи ботів. Повідомлення ботів можуть озвучуватись або рахуватися як глядачі.
boot_warning_voice_gate = Не вдалося завантажити налаштування голосового шлюзу. Шлюз залишається вимкненим.
boot_warning_voice_aliases = Не вдалося завантажити голосові псевдоніми. Використовуються типові голоси.
boot_warning_server_bind_address = Сервер WebSocket не запущено: збережена адреса прив'язки не є коректною IP-адресою. Виправте її в Налаштування > WebSocket.
settings_language_persist_failed = Не вдалося зберегти мову

## Shared load notice

discord_bindings_loading = Завантаження вебхуків...
settings_storage_limits_loading = Завантаження лімітів сховища...
settings_diagnostics_level_loading = Завантаження рівня журналу...
