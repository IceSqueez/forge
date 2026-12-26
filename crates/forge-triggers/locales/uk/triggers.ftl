## Реєстр тригерів - заголовок / фільтри

triggers_breadcrumb_automation = Автоматизація
triggers_breadcrumb_triggers = Тригери
triggers_usage_used = Використовуються
triggers_usage_unused = Не використовуються
triggers_stat_instances = екземплярів
triggers_stat_used = використовується
triggers_stat_disabled = вимкнено
triggers_platform_clear = скинути

## Реєстр тригерів - список / порожні стани

triggers_empty_title = Власних тригерів ще немає
triggers_empty_hint = Створіть іменований тригер із власними налаштуваннями для повторного використання в кількох діях.
triggers_no_results_title = Нічого не знайдено
triggers_no_results_hint = Змініть або скиньте фільтри, щоб знайти тригери.
triggers_clear_filters = Скинути фільтри
triggers_col_name = НАЗВА
triggers_col_kind = ТИП
triggers_col_used = ВИКОРИСТАННЯ
triggers_col_on = УВІМК
triggers_override_badge =
    { $count ->
        [one] { $count } перевизначення
        [few] { $count } перевизначення
        [many] { $count } перевизначень
       *[other] { $count } перевизначень
    }
triggers_used_in_prefix = використовується в
triggers_row_unused = не використовується
triggers_empty_create_first = Створити перший тригер

## Реєстр тригерів - меню рядка

triggers_menu_rename = Перейменувати...
triggers_menu_template = Використати як шаблон
triggers_menu_delete = Видалити...
triggers_template_copy_name = { $name } копія

## Реєстр тригерів - деталі у бічній панелі

triggers_sheet_section_configuration = КОНФІГУРАЦІЯ
triggers_sheet_config_overridden = { $count } перевизначено
triggers_sheet_config_all_defaults = усе за замовчуванням
triggers_sheet_section_cooldown = ПЕРЕЗАРЯДКА
triggers_sheet_cooldown_caption = секунди · 0 = вимк
triggers_sheet_cooldown_value = перезарядка
triggers_sheet_cooldown_scope = Глобальна перезарядка
triggers_sheet_section_permission = ДОСТУП
triggers_sheet_permission_value = мінімальний щабель
triggers_sheet_permission_helper = Вищі щаблі проходять завжди. Якщо платформа не може виразити щабель, він підвищується - суворіше, ніколи не слабше.
triggers_permission_meaning_everyone = Проходить будь-хто в чаті, з бейджем чи без.
triggers_permission_meaning_twitch_subscriber = Twitch: бейдж підписника або засновника
triggers_permission_meaning_twitch_vip = Twitch: бейдж VIP
triggers_permission_meaning_twitch_moderator = Twitch: бейдж модератора
triggers_permission_meaning_twitch_broadcaster = Twitch: лише власник каналу
triggers_permission_meaning_youtube_subscriber = YouTube: спонсори каналу (звичайні підписники не враховуються)
triggers_permission_meaning_youtube_vip = YouTube: ролі VIP немає - проходять лише модератори та власник каналу
triggers_permission_meaning_youtube_moderator = YouTube: модератори каналу
triggers_permission_meaning_youtube_broadcaster = YouTube: лише власник каналу
triggers_permission_meaning_kick_subscriber = Kick: бейдж підписника або засновника
triggers_permission_meaning_kick_vip = Kick: бейдж VIP
triggers_permission_meaning_kick_moderator = Kick: бейдж модератора
triggers_permission_meaning_kick_broadcaster = Kick: лише власник каналу
triggers_sheet_section_used_in = ВИКОРИСТОВУЄТЬСЯ В
triggers_sheet_delete_btn = Видалити
triggers_sheet_save_btn = Зберегти
triggers_detail_loading = Завантаження тригера...
triggers_sheet_section_used_in_count = ВИКОРИСТОВУЄТЬСЯ В ({ $count })
triggers_sheet_used_in_empty_title = Ще не пов'язано з жодною дією.
triggers_sheet_used_in_empty_hint = Відкрийте дію та додайте цей тригер з вибору.

## Реєстр тригерів - діалог підтвердження вимкнення

triggers_confirm_disable_title = Вимкнути цей тригер?
triggers_confirm_disable_body = Вимкнення цього тригера призупинить його для { $count } дій. Продовжити?
triggers_confirm_disable_dismiss = Скасувати
triggers_confirm_disable_accept = Все одно вимкнути

## Реєстр тригерів - діалог підтвердження видалення

triggers_confirm_delete_title = Видалити тригер?
triggers_confirm_delete_body = Це назавжди видалить екземпляр тригера.

## Списки дій і тригерів - масовий вибір

bulk_disable_triggers_title = { $count ->
    [one] Вимкнути { $count } тригер?
    [few] Вимкнути { $count } тригери?
    [many] Вимкнути { $count } тригерів?
   *[other] Вимкнути { $count } тригерів?
}
bulk_disable_triggers_body = Вибраних тригерів, які використовують дії: { $count }. Вимкнення призупинить їх для цих дій. Продовжити?
bulk_delete_triggers_title = { $count ->
    [one] Видалити { $count } тригер?
    [few] Видалити { $count } тригери?
    [many] Видалити { $count } тригерів?
   *[other] Видалити { $count } тригерів?
}
bulk_delete_triggers_body = Це назавжди видалить вибрані екземпляри тригерів.
bulk_delete_triggers_body_kept = Це назавжди видалить вибрані екземпляри тригерів. Тригерів, які використовують дії, буде збережено: { $kept }.
bulk_delete_triggers_blocked = Приберіть ці тригери з усіх дій перед видаленням.
bulk_deleted_triggers_toast = { $count ->
    [one] Видалено { $count } тригер
    [few] Видалено { $count } тригери
    [many] Видалено { $count } тригерів
   *[other] Видалено { $count } тригерів
}

## Реєстр тригерів - сповіщення про скасування видалення

triggers_toast_deleted = Видалено '{ $name }'

## Форма створення тригера - вибір типу

triggers_create_type_count = типів тригерів: { $count }
triggers_create_search_types = Пошук серед { $count } типів тригерів...
triggers_create_footer_hint = Оберіть джерело подій - налаштуйте далі

## Triggers registry - error messages

triggers_delete_reference_block = Вилучіть цей тригер з усіх дій перед видаленням.

## Common - row actions

common_duplicate = Дублювати

## MIDI - breadcrumb + header

midi_header_summary = { $devices ->
    [one] { $devices } пристрій
    [few] { $devices } пристрої
   *[other] { $devices } пристроїв
    } · { $mappings ->
    [one] { $mappings } зіставлення
    [few] { $mappings } зіставлення
   *[other] { $mappings } зіставлень
    }

## MIDI - hero

midi_hero_blurb = Прив'язуй ноти, контрольні зміни та фейдери з будь-якого MIDI-контролера до дій Forge.
midi_hero_enabled = Увімкнено
midi_hero_disabled = Вимкнено
midi_toggle_failed = Не вдалося змінити стан входу MIDI

## MIDI - devices

midi_section_devices = Пристрої
midi_device_port = вхід · порт { $index }
midi_device_offline = офлайн
midi_device_maps = { $count } зіставлень
midi_devices_empty = MIDI-пристроїв ще не виявлено
midi_devices_load_failed = Не вдалося завантажити запам'ятовані MIDI-пристрої, тому нові не додаються, щоб зберегти список: { $reason }
midi_rescan_ports = Пересканувати порти

## MIDI - input monitor

midi_section_monitor = Монітор входу
midi_monitor_empty = Очікування MIDI-сигналу...
midi_monitor_disabled = Вхід MIDI вимкнено - увімкни його вище, щоб бачити сигнали

## MIDI - mappings

midi_section_mappings = Зіставлення
midi_bindings_count = { $count ->
    [one] { $count } прив'язка
    [few] { $count } прив'язки
   *[other] { $count } прив'язок
    }
midi_value_any = будь-яке
midi_unassigned = Не призначено - натисни, щоб обрати дію
midi_mappings_empty = Зіставлень MIDI ще немає
midi_mappings_empty_device = Для цього пристрою зіставлень ще немає
midi_mapping_any_device = усі пристрої
midi_menu_edit = Редагувати зіставлення...
midi_add_learn = Навчання MIDI
midi_add_learn_kbd = слухати
midi_learn_prompt = Поворуши регулятором або натисни клавішу...
midi_learn_input_disabled = Вхід MIDI вимкнено - увімкни його вище, щоб захопити сигнал
midi_toast_error = MIDI: { $message }

## MIDI - вікно зіставлення

midi_modal_title_add = Призначити зіставлення MIDI
midi_modal_title_edit = Редагувати зіставлення MIDI
midi_modal_subtitle_captured = Сигнал захоплено - обери, що він має робити
midi_modal_section_signal = Сигнал
midi_modal_section_action = Дія для запуску
midi_modal_input = ВХІД
midi_modal_listening = слухаю...
midi_modal_type = ТИП
midi_modal_channel = КАНАЛ
midi_modal_channel_any = будь-який
midi_modal_device = ПРИСТРІЙ
midi_modal_device_any = Будь-який пристрій
midi_modal_relearn = Перенавчити
midi_modal_input_disabled = Вхід MIDI вимкнено - перенавчання недоступне, доки ти його не увімкнеш.
midi_modal_filter_actions = Фільтр дій...
midi_modal_actions_loading = Завантаження дій...
midi_modal_actions_empty = Жодна дія не відповідає фільтру
midi_modal_actions_none = Дій ще немає - спершу створи хоча б одну
midi_modal_hint_ready = Готово до збереження
midi_modal_hint_pick_action = Обери дію, щоб продовжити
midi_modal_add_mapping = Додати зіставлення
midi_modal_save_changes = Зберегти зміни

## MIDI - footer

midi_footer_left = { $devices ->
    [one] { $devices } пристрій підключено
    [few] { $devices } пристрої підключено
   *[other] { $devices } пристроїв підключено
    } · { $mappings ->
    [one] { $mappings } активне зіставлення
    [few] { $mappings } активні зіставлення
   *[other] { $mappings } активних зіставлень
    }
midi_engine_running = Рушій MIDI працює
midi_engine_stopped = Рушій MIDI зупинено

## Hotkeys - hero

hotkeys_hero_title = Гарячі клавіші
hotkeys_hero_blurb = Загальносистемні комбінації клавіш, які запускають дії, навіть коли Forge працює у фоні.
hotkeys_hero_enabled = Увімкнено
hotkeys_hero_disabled = Вимкнено
hotkeys_header_summary = { $count } активних · глобально
hotkeys_toggle_failed = Не вдалося змінити стан рушія гарячих клавіш
hotkeys_toggle_binding_failed = Не вдалося змінити стан прив'язки
hotkeys_toast_error = Операція з гарячою клавішею не вдалася: { $message }
hotkeys_toast_enable_partial = { $count } комбінацій не вдалося перереєструвати в системі

## Hotkeys - stats

hotkeys_stat_bindings = Прив'язки
hotkeys_stat_bindings_hint = { $count } увімкнено
hotkeys_stat_global = Глобальні
hotkeys_stat_global_hint = на рівні ОС
hotkeys_stat_conflicts = Конфлікти
hotkeys_stat_conflicts_none = без збігів
hotkeys_stat_conflicts_hint = від запуску
hotkeys_stat_last_fired = Остання спрацювала
hotkeys_stat_last_fired_none = ще нічого

## Hotkeys - bindings

hotkeys_section_bindings = Прив'язки
hotkeys_section_hint = подвійний клік по комбінації, щоб перепризначити
hotkeys_unassigned = Не призначено - обери дію
hotkeys_scope_global = Глобальна
hotkeys_scope_app = Застосунок
hotkeys_scope_unregistered = Не зареєстровано
hotkeys_menu_edit = Редагувати...
hotkeys_menu_edit_press = Редагувати натискання...
hotkeys_menu_edit_release = Редагувати відпускання...
hotkeys_menu_add_press = Додати натискання...
hotkeys_menu_add_release = Додати відпускання...
hotkeys_menu_remove_press = Прибрати натискання
hotkeys_menu_remove_release = Прибрати відпускання
hotkeys_badge_hold = УТРИМАННЯ
hotkeys_badge_release_edge = ВІДПУСКАННЯ
hotkeys_row_stop = стоп: { $action }
hotkeys_row_stop_unassigned = стоп: не призначено
hotkeys_menu_unbind = Відв'язати
hotkeys_menu_reset_default = Скинути до типової
hotkeys_add_binding = Додати гарячу клавішу
hotkeys_add_binding_kbd = захопити

## Hotkeys - conflict

hotkeys_confirm_delete_title = Видалити гарячу клавішу?
hotkeys_confirm_delete_body = { $action } більше не запускатиметься цією комбінацією. Це не можна скасувати.
hotkeys_confirm_delete_body_unassigned = Ця комбінація не пов'язана з жодною дією. Це не можна скасувати.
hotkeys_confirm_delete_body_pair = Буде видалено обидві половини цієї комбінації - і натискання, і відпускання. Це не можна скасувати.
hotkeys_confirm_delete_press_half = Буде видалено лише половину натискання; половина відпускання лишить комбінацію зареєстрованою.
hotkeys_confirm_delete_release_half = Буде видалено лише половину відпускання, тож утримання починатиметься, але не спинятиметься.

## Hotkeys - modal

hotkeys_modal_title_add = Прив'язати гарячу клавішу
hotkeys_modal_title_edit = Редагувати гарячу клавішу
hotkeys_app_modal_subtitle = Скорочення в застосунку
hotkeys_modal_subtitle_captured = Захоплена комбінація
hotkeys_modal_section_action = Дія
hotkeys_modal_section_edge = Спрацьовує на
hotkeys_modal_edge_press = Натискання
hotkeys_modal_edge_release = Відпускання
hotkeys_modal_edge_locked_press = Половину натискання для цієї комбінації вже прив'язано.
hotkeys_modal_edge_locked_release = Половину відпускання для цієї комбінації вже прив'язано.
hotkeys_modal_edge_queue_hint = Розведи половини по різних чергах - повільна дія натискання блокує відпускання в спільній послідовній черзі.
hotkeys_modal_filter_actions = Фільтр дій...
hotkeys_modal_actions_loading = Завантаження дій...
hotkeys_modal_actions_empty = Жодна дія не відповідає фільтру
hotkeys_modal_actions_none = Дій ще немає - спершу створи хоча б одну
hotkeys_modal_hint_ready = Готово до збереження
hotkeys_modal_hint_pick_action = Обери дію, щоб продовжити
hotkeys_modal_add_binding = Додати гарячу клавішу
hotkeys_modal_save_changes = Зберегти зміни

## Hotkeys - footer

hotkeys_footer_bindings = { $count } прив'язок
hotkeys_footer_listening = глобальний слухач активний
hotkeys_footer_stopped = глобальний слухач зупинено
hotkeys_footer_no_conflicts = Немає конфліктів
hotkeys_footer_conflicts = { $count } конфліктів
hotkeys_footer_hold_closed = утримання примусово закрито { $when }

## Step and trigger names and descriptions

triggers_release_persist_failed = Не вдалося зберегти останні зміни тригера "{ $name }".

## Shared load notice

triggers_loading = Завантаження тригерів...
midi_signal_note_on = Нота ввімк.
midi_signal_note_off = Нота вимк.
midi_signal_control_change = CC
midi_signal_program_change = Зміна програми
midi_signal_pitch_bend = Зсув висоти
midi_signal_pitch_short = Висота
midi_signal_program_short = PC
