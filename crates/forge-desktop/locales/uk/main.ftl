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

## Панель OBS

## Екран сервера

server_not_running = Не запущено
server_btn_restart = Перезапуск
server_btn_restarting = Перезапуск...
server_btn_regenerate = Оновити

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

option_hint_visible = видиме
option_hint_loaded = завантажено
option_hint_active = активне
option_hint_locked = заблоковано

## Widget - chat row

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

## Hotkeys - bindings

hotkeys_capture_prompt = Натисни комбінацію клавіш...

## Overlays - toasts + delete

overlays_icon_importing = Імпортую зображення до бібліотеки...
config_form_choice_any = Будь-яке
config_form_choice_custom = використати введене

## Оверлеї - привʼязка до події

nav_item_integrations = Інтеграції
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
integration_disable_reason = інтеграцію вимкнено

## Shell - leaving a screen with unsaved changes
shell_unsaved_leave_title = Піти з незбереженими змінами?
shell_unsaved_leave_body = На цьому екрані є правки, які так і не збережено. Збережіть їх перед виходом, відкиньте або залишіться й редагуйте далі.
shell_unsaved_leave_cancel = Редагувати далі
shell_unsaved_leave_save = Зберегти й вийти
shell_unsaved_leave_discard = Відкинути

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

settings_storage_limits_loading = Завантаження лімітів сховища...
settings_diagnostics_level_loading = Завантаження рівня журналу...
