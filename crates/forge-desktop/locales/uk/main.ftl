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

## Налаштування → панель мови

message_catalog_conflict = Частину вбудованих текстів не вдалося завантажити: { $problems }

## Налаштування → бічна навігація

settings_persist_failed = Не вдалося зберегти налаштування. Після перезапуску повернеться попереднє значення.

## Сповіщення про оновлення

app_menu_quit = Вийти з forge

## Налаштування → панель сховища

common_reveal_in_folder = Показати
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

## Налаштування → панель черг

## Налаштування → панель гарячих клавіш (ярлики)

settings_shortcuts_unbound = Не призначено
settings_shortcuts_load_failed = Не вдалося завантажити збережені скорочення, тому редагування вимкнено, щоб їх зберегти: { $reason }
settings_shortcuts_error_needs_modifier = Поєднайте клавішу з Ctrl, Alt чи Meta або оберіть F-клавішу - звичайні клавіші заважали б набору тексту.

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

widget_confirm_esc_to_cancel = щоб скасувати

## Widget - date time picker

## Widget - save indicator

## Widget - server bearer token

## Widget - server bind card

## Widget - picker modal

widget_picker_search_placeholder = Пошук...
widget_picker_no_results = Нічого не знайдено.

## Widget - console (script output)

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
