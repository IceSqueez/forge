queues_breadcrumb_automation = Автоматизація
queues_breadcrumb_queues = Черги
queues_pause_all_btn = Пауза всіх
queues_new_queue_btn = Нова черга
queues_subtitle = Керуйте чергами дій, їхньою паралельністю та станом паузи
queues_stat_queues = черг
queues_stat_running = активні
queues_stat_paused = на паузі
queues_empty = Черг не налаштовано.
queues_loading = Завантаження черг...
queues_search_placeholder = Пошук черг...
queues_no_filter_match = Жодна черга не відповідає активному фільтру.
queues_filter_all = Усі
queues_filter_running = Активні
queues_filter_paused = На паузі
queues_filter_parallel = Паралельна
queues_filter_sequential = Послідовна
queues_configure_btn = Налаштувати
queues_drain_btn = Спустошити
queues_pause_btn = Пауза
queues_hold_btn = Утримати
queues_free_btn = Звільнити
queues_mode_pause_tooltip = Зупинити обробку та пропускати всі нові дії
queues_mode_drain_tooltip = Продовжувати обробку накопиченого, пропускати всі нові дії
queues_mode_hold_tooltip = Зупинити обробку, але й далі приймати нові дії в чергу
queues_mode_active_tooltip = Повернути до виконання
queues_free_tooltip = Прибрати все, що чекає - дія, яка вже виконується, завершиться, а режим лишиться той самий
queues_free_feedback = { $count ->
    [0] У черзі «{ $name }» нічого не чекало.
    [one] Прибрано { $count } дію з очікування в черзі «{ $name }».
    [few] Прибрано { $count } дії з очікування в черзі «{ $name }».
    [many] Прибрано { $count } дій з очікування в черзі «{ $name }».
   *[other] Прибрано { $count } дій з очікування в черзі «{ $name }».
}
queues_free_failed = Не вдалося звільнити чергу: { $error }
queues_free_confirm_title = Прибрати дії з очікування
queues_free_confirm_body = Усе, що чекає в цій черзі, буде прибрано. Дія, що виконується, завершиться. Це не можна скасувати.
queues_mode_change_failed = Не вдалося змінити режим черги: { $error }
queues_pause_all_failed = Не вдалося поставити на паузу всі черги: { $error }
queues_delete_failed = Не вдалося видалити чергу: { $error }
queues_load_failed = Не вдалося завантажити черги: { $error }
queues_mode_running_caption = Виконується - дії обробляються щойно надходять
queues_mode_drain_caption = Спустошення - накопичене завершується, нові дії пропускаються
queues_mode_hold_caption = Утримано - обробку зупинено, нові дії далі стають у чергу
queues_mode_pause_caption = Пауза - обробку зупинено, нові дії пропускаються
queues_strip_counts = { $pending } в очікуванні · { $in_flight } виконується
queues_overflow_badge = { $count } пропущено понад ліміт { $cap }
queues_menu_configure = Налаштувати...
queues_menu_pause = Пауза
queues_menu_resume = Продовжити
queues_menu_free = Звільнити чергу
queues_menu_delete = Видалити...
queues_delete_confirm_title = Видалити чергу
queues_delete_confirm_body = Дії з цієї черги перейдуть до черги { $default }. Це не можна скасувати.
queues_create_title = Нова черга
queues_create_name_label = Назва
queues_create_name_placeholder = Назва черги (обовʼязково)
queues_create_desc_label = Опис
queues_create_desc_placeholder = Для чого ця черга
queues_create_desc_optional = (необовʼязково)
queues_concurrency_label = Паралельність
queues_concurrency_serial = Послідовна - лише одна дія за раз
queues_concurrency_parallel = Паралельно - до { $count } дій одночасно
queues_create_btn = Створити чергу
queues_create_cancel = Скасувати
queues_edit_btn = Зберегти зміни
queues_edit_title = Налаштування { $name }
queues_create_subtitle = Як дії виконуються в цій черзі
queues_create_kbd_hint = Esc - скасувати
queues_metric_concurrency = ПАРАЛЕЛІЗМ
queues_metric_pending = ОЧІКУЮТЬ
queues_metric_actions = ДІЇ
queues_metric_assigned = призначено
queues_metric_serial = послідовно
queues_metric_parallel = паралельно
queues_metric_in_flight = виконується
queues_metric_idle = очікування
queues_metric_held = заблоковано
queues_running_now_header = ВИКОНУЄТЬСЯ ЗАРАЗ
queues_no_actions_running = Дій не виконується
queues_running_count = { $count } дій виконується
queues_running_for = виконується { $elapsed }
queues_elapsed_ms = { $ms } мс
queues_status_paused = ПАУЗА
queues_status_running = ВИКОНУЄТЬСЯ
queues_status_draining = СПУСТОШЕННЯ
queues_status_held = УТРИМАНО
queues_not_live_badge = НЕ В РОБОТІ · ЗАСТОСУВАТИ
queues_not_live_tooltip = Планувальник не працює з останніми налаштуваннями цієї черги. Натисни, щоб застосувати їх зараз.
queues_apply_live_done = Налаштування черги застосовано наживо.
queues_apply_live_failed = Не вдалося застосувати чергу наживо ({ $error }). Перезапусти forge, щоб підхопити зміну.
queues_apply_live_missing = черги більше не існує
queues_apply_live_not_found = планувальник не знає цієї черги
queues_overflow_more = +{ $count } ще
queues_scheduled_title = Заплановано
queues_scheduled_blurb = Запуски дій, відкладені кроком «Schedule Action» або скриптом
queues_scheduled_count = { $count } в очікуванні
queues_scheduled_loading = Завантаження запланованих запусків...
queues_scheduled_empty = Нічого не заплановано - додайте до дії крок «Schedule Action»
queues_scheduled_load_failed = Не вдалося завантажити заплановані запуски: { $error }
queues_scheduled_due_now = час настав
queues_scheduled_due_in = через { $span }
queues_scheduled_waiting_for_queue = чекає на свою чергу
queues_scheduled_from = від
queues_scheduled_from_removed = від видаленої дії
queues_scheduled_from_unknown = заплановано поза запуском дії
queues_scheduled_run_now = Запустити зараз
queues_scheduled_cancel = Скасувати
queues_scheduled_run_now_started = «{ $name }» запущено зараз.
queues_scheduled_run_now_refused = «{ $name }» не запустилася: { $reason }
queues_scheduled_run_now_failed = Не вдалося запустити зараз: { $error }
queues_scheduled_cancel_failed = Не вдалося скасувати запланований запуск: { $error }
queues_save_failed = Не вдалося зберегти чергу: { $error }
queues_scheduled_not_pending = Цей запуск уже відбувся або скасований.
queues_scheduled_recent = НЕЩОДАВНІ ({ $count })
queues_scheduled_outcome_ran = ЗАПУЩЕНО
queues_scheduled_outcome_cancelled = СКАСОВАНО
queues_scheduled_outcome_skipped = ПРОПУЩЕНО
queues_scheduled_outcome_failed = ПОМИЛКА
queues_scheduled_reason_missed = Пропущено - forge не працював у призначений час
queues_scheduled_reason_missed_by = Пропущено на { $span } - forge не працював у призначений час
queues_scheduled_reason_superseded = Замінено новішим запуском з тим самим ключем
queues_scheduled_reason_cancelled = Скасовано до настання часу
queues_scheduled_reason_action_removed = Дію було видалено
queues_scheduled_reason_action_disabled = Дію було вимкнено
queues_scheduled_reason_action_not_found = Дії більше не існує
queues_scheduled_reason_actions_unavailable = Не вдалося прочитати дії
queues_scheduled_reason_queues_closed = Черги зупинялися
queues_scheduled_reason_unreadable = Не вдалося прочитати збережений запуск
queues_scheduled_reason_queue_paused = Її черга була на паузі
queues_scheduled_reason_queue_draining = Її черга спустошувалася
queues_scheduled_reason_queue_overflow = Її черга була переповнена
queues_scheduled_reason_queue_deleted = Її чергу було видалено
queues_scheduled_reason_engine_stopped = forge зупинився до запуску
queues_scheduled_reason_queue_not_found = Її черги більше не існує
scheduled_span_minutes = { $minutes } хв
scheduled_span_hours = { $hours } год { $minutes } хв
scheduled_span_days = { $days } д { $hours } год
globals_breadcrumb_automation = Автоматизація
globals_breadcrumb_globals = Глобальні
globals_filter_all = Всі
globals_filter_persisted = Збережені
globals_filter_session = Сесійні
globals_search_placeholder = Шукати змінні...
globals_loading = Завантаження...
globals_deleted_toast = Видалено '{ $name }'
globals_stat_total = усього
globals_stat_persisted = збережено
globals_stat_in_memory = у пам'яті
globals_empty_caption = Немає змінних за цим фільтром.
globals_empty_none = Змінних ще немає. Створіть першу через Нова змінна.
globals_col_modified = ЗМІНЕНО
globals_col_reads_writes = ЧИТАНЬ · ЗАПИСІВ
globals_col_persist = ЗБЕРІГАТИ
globals_col_actions = ДІЇ
globals_rename_taken = Назву '{ $name }' вже зайнято
globals_menu_rename = Перейменувати
globals_menu_persist = Зберігати
globals_menu_session_only = Лише сесія
globals_toast_error = Глобальні змінні: { $message }
globals_export_done = Глобальні змінні експортовано до { $path }
globals_export_failed = Не вдалося експортувати глобальні змінні: { $error }
globals_editor_title_create = Нова змінна
globals_editor_title_edit = Редагувати змінну
globals_editor_section_name = НАЗВА
globals_editor_section_type = ТИП
globals_editor_type_locked_hint = Тип фіксується після створення і тут не змінюється
globals_editor_section_persistence = ЗБЕРЕЖЕННЯ
globals_editor_section_value = ЗНАЧЕННЯ
globals_editor_persist_label = Зберігати після перезапуску
globals_editor_persist_desc = Збережені глобальні виживають після закриття; сесійні скидаються при запуску
globals_editor_cancel = Скасувати
globals_editor_save = Зберегти
globals_editor_saving = Збереження...
globals_editor_name_placeholder = my_variable
globals_error_invalid_int = Некоректне ціле число
globals_error_invalid_float = Некоректне число з рухомою комою
globals_error_invalid_datetime = Некоректна дата й час ISO 8601 (напр. 2026-05-18T14:23:00Z)
globals_error_invalid_json_array = Некоректний масив JSON
globals_error_invalid_json_object = Некоректний об'єкт JSON
globals_error_name_required = Потрібно вказати назву
globals_error_name_too_long = Назва має містити не більше { $limit } символів
globals_error_name_taken = Глобальна змінна з такою назвою вже існує
globals_delete_confirm_title = Видалити глобальну змінну
globals_delete_confirm_body = Це назавжди видалить змінну та її значення.
globals_inspect_subtitle_items = { $kind } · { $count } елем. · лише читання
globals_inspect_subtitle_keys = { $kind } · { $count } ключів · лише читання
globals_inspect_snapshot = Знімок поточного значення · оновлюється при наступному читанні
globals_inspect_close = Закрити
globals_inspect_edit = Редагувати значення
script_editor_edited_prefix = змінено
script_editor_run = Тестовий запуск
script_editor_save = Зберегти
script_editor_format = Форматувати
script_editor_api_docs = Документація API
script_editor_debug = Відлагодження
script_editor_output_header = Виведення
script_editor_api_reference = Довідка API
script_editor_search_placeholder = Пошук скриптів...
script_editor_new_script = Новий скрипт
script_editor_no_scripts = Скриптів ще немає
script_editor_group_action = Скрипти дій
script_editor_group_standalone = Окремі
script_editor_manual_run = ручний запуск
script_editor_rename_action = Перейменувати
script_editor_enable_action = Увімкнути
script_editor_disable_action = Вимкнути
script_editor_delete_action = Видалити
script_editor_running = Виконується...
script_editor_run_modal_cancel = Скасувати
script_editor_save_blocked = Збереження заблоковано - спершу виправте синтаксичні помилки
script_console_run_stats = виконано за { $duration } мс · помилок: { $errors }
script_console_load_failed = Не вдалося завантажити скрипти: { $error }
script_console_open_failed = Не вдалося відкрити скрипт: { $error }
script_console_create_failed = Не вдалося створити скрипт: { $error }
script_console_update_failed = Не вдалося оновити скрипт: { $error }
script_console_missing = Цього скрипта більше немає
script_console_saved = Скрипт збережено
script_console_reload_failed = Не вдалося застосувати зміни наживо: { $error }
script_console_syntax_error = Синтаксична помилка: { $error }
script_console_save_failed = Не вдалося зберегти: { $error }
script_console_running = Запуск { $name }
script_console_running_with_inputs = Запуск { $name } із вхідними даними
script_console_returned = Результат: { $value }
script_console_no_value = (без значення)
script_console_run_failed = Помилка запуску: { $error }
script_console_name_taken = Назва "{ $name }" уже зайнята
script_input_invalid = `{ $name }`: { $reason }
script_input_must_be_shape = `{ $name }` має бути { $shape }, наприклад `{ $example }`
script_input_shape_array = масивом JSON
script_input_shape_object = об'єктом JSON
script_input_must_be_integer = `{ $name }` має бути цілим числом
script_input_must_be_float = `{ $name }` має бути числом
script_input_must_be_bool = `{ $name }` має бути `true` або `false`
script_input_must_be_datetime = `{ $name }` має бути часовою позначкою RFC3339, наприклад `{ $example }`
script_editor_sandbox_label = Пісочниця:
script_editor_timeout_ms = Тайм-аут: { $ms } мс
script_editor_sandbox_enabled = увімкнено
script_editor_problems_tab = Проблеми
script_editor_console_cleared = Консоль очищено.
script_editor_no_problems = Проблем немає.
script_editor_inert_annotation = Ця анотація більше нічого не оголошує - входи редагуються на панелі СИГНАТУРА.
script_editor_type_check_passed = Перевірку типів пройдено
script_editor_type_check_failed = Перевірку типів не пройдено
script_editor_run_modal_title = Запустити { $name }
script_editor_run_input_placeholder = Введіть значення { $label }...
script_editor_run_input_placeholder_example = Введіть значення { $label }, напр. { $example }
widget_confirm_delete_title = Видалити { $kind }?
widget_confirm_delete_kind_script = скрипт
script_editor_api_no_matches = Збігів не знайдено
script_editor_api_search_placeholder = Пошук модулів...
script_editor_details_heading = ДЕТАЛІ
script_editor_signature_heading = СИГНАТУРА
script_editor_details_type = Тип
script_editor_details_linked = Пов'язано з
script_editor_type_action = Скрипти дій
script_editor_type_standalone = Окремі
script_editor_open_action = Відкрити дію
script_editor_details_lines = Рядки
script_editor_details_edited = Змінено
script_editor_details_returns = повертає
script_editor_signature_add_input = Додати вхід
script_editor_signature_no_inputs = Вхідних параметрів немає
script_editor_signature_no_return = не оголошено
script_editor_input_name_empty = Назва входу не може бути порожньою
script_editor_input_name_invalid = «{ $name }» не є коректним ідентифікатором
script_editor_input_name_reserved = «{ $name }» зарезервовано рушієм
script_editor_input_name_duplicate = «{ $name }» вже оголошено
script_editor_run_stats_heading = СТАТИСТИКА
script_editor_stat_runs = ЗАПУСКИ
script_editor_stat_avg = СЕРЕДНЄ
script_editor_stat_runs_value = { $n } сьогодні
script_editor_stat_avg_value = { $n } мс
script_editor_delete_checking = Перевіряємо, які дії використовують цей скрипт...
script_editor_delete_unused = Жодна дія не використовує цей скрипт. Він переміститься в архів, а видалення можна скасувати одразу після нього.
script_editor_delete_used_by = { $count ->
    [one] Його використовує { $count } дія: { $names }.
    [few] Його використовують { $count } дії: { $names }.
    [many] Його використовують { $count } дій: { $names }.
   *[other] Його використовують { $count } дій: { $names }.
}
script_editor_delete_maybe_used_by = { $count ->
    [one] { $count } дія може вибирати його через змінну: { $names }.
    [few] { $count } дії можуть вибирати його через змінну: { $names }.
    [many] { $count } дій можуть вибирати його через змінну: { $names }.
   *[other] { $count } дій можуть вибирати його через змінну: { $names }.
}
script_editor_delete_archive_note = Їхні кроки не працюватимуть, доки скрипт не буде відновлено. Видалення можна скасувати одразу після нього.
script_editor_deleted_toast = Видалено '{ $name }'
script_editor_delete_failed = Не вдалося видалити скрипт: { $error }
script_editor_telemetry_failed = Не вдалося завантажити статистику запусків скрипта: { $error }
script_editor_restore_failed = Не вдалося відновити скрипт: { $error }
script_editor_rename_title = Перейменувати скрипт?
script_editor_rename_updates_none = Жодна дія не називає цей скрипт напряму.
script_editor_rename_updates = { $count ->
    [one] { $count } дію буде оновлено на нову назву: { $names }.
    [few] { $count } дії буде оновлено на нову назву: { $names }.
    [many] { $count } дій буде оновлено на нову назву: { $names }.
   *[other] { $count } дій буде оновлено на нову назву: { $names }.
}
script_editor_rename_templated = { $count ->
    [one] Перевірте вручну { $count } дію - вона вибирає скрипт через змінну й не буде оновлена: { $names }.
    [few] Перевірте вручну { $count } дії - вони вибирають скрипт через змінну й не будуть оновлені: { $names }.
    [many] Перевірте вручну { $count } дій - вони вибирають скрипт через змінну й не будуть оновлені: { $names }.
   *[other] Перевірте вручну { $count } дій - вони вибирають скрипт через змінну й не будуть оновлені: { $names }.
}
script_editor_renamed_toast = { $count ->
    [one] Перейменовано на '{ $name }' - оновлено { $count } дію
    [few] Перейменовано на '{ $name }' - оновлено { $count } дії
    [many] Перейменовано на '{ $name }' - оновлено { $count } дій
   *[other] Перейменовано на '{ $name }' - оновлено { $count } дій
}
script_editor_rename_check_toast = { $count ->
    [one] Перевірте { $count } дію, що вибирає скрипт через змінну: { $names }
    [few] Перевірте { $count } дії, що вибирають скрипт через змінну: { $names }
    [many] Перевірте { $count } дій, що вибирають скрипт через змінну: { $names }
   *[other] Перевірте { $count } дій, що вибирають скрипт через змінну: { $names }
}
script_editor_rename_failed = Не вдалося перейменувати скрипт: { $error }
script_editor_loading = Завантаження скриптів...
