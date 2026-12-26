## Головна - секція привітання
pack_export_title = Експорт пакета
pack_export_subtitle = Поділіться діями разом з усім, що їм потрібно
pack_export_search_placeholder = Фільтр дій
pack_export_actions_label = Дії
pack_export_selected_count = Вибрано: { $count }
pack_export_writing = Записую файл пакета...
pack_export_loading = Завантаження дій...
pack_export_load_failed = Не вдалося завантажити дії: { $error }
pack_export_no_actions = Поки що немає дій для експорту
pack_export_no_matches = Жодна дія не відповідає фільтру
pack_export_name_label = Назва
pack_export_name_placeholder = Назва пакета
pack_export_name_required = Обов'язково
pack_export_author_label = Автор
pack_export_author_placeholder = Необов'язково
pack_export_description_label = Опис
pack_export_description_placeholder = Необов'язково
pack_export_summary_label = Вміст пакета
pack_export_summary_empty = Виберіть хоча б одну дію
pack_export_summary_resolving = Збираємо залежності...
pack_export_summary_failed = Не вдалося зібрати залежності: { $error }
pack_export_kind_actions = Дії
pack_export_kind_triggers = Тригери
pack_export_kind_queues = Черги
pack_export_kind_scripts = Скрипти
pack_export_kind_globals = Глобальні змінні
pack_export_kind_clips = Звукові кліпи
pack_export_kind_overlays = Оверлеї
pack_export_kind_media = Медіафайли
pack_export_integrations_label = Потрібні інтеграції
pack_export_integrations_none = Немає
pack_export_unresolved = Посилань на відсутні елементи: { $count }
pack_export_names_not_followed = Назви всередині скриптів і текстових полів не відстежуються, тож пакет може не містити того, на що вони посилаються
pack_export_confirm_btn = Експортувати
pack_export_dialog_filter = Пакети forge
pack_export_done = Пакет збережено до { $path }
pack_export_failed = Не вдалося експортувати пакет: { $error }
pack_import_title = Імпорт пакета
pack_import_subtitle = Перегляньте, що додасть пакет, перш ніж щось буде записано
pack_import_apply_to_all = Застосувати до всіх
pack_import_items_label = Вміст пакета
pack_import_item_count = Елементів: { $count }
pack_import_empty = У цьому пакеті немає елементів
pack_import_pack_label = Пакет
pack_import_author = автор: { $author }
pack_import_author_unknown = Автора не вказано
pack_import_conflict_none = новий
pack_import_conflict_id = той самий id
pack_import_conflict_name = та сама назва
pack_import_conflict_archived = в архіві
pack_import_resolution_skip = Пропустити
pack_import_resolution_replace = Замінити
pack_import_resolution_keep_both = Залишити обидва
pack_import_warnings_label = Попередження
pack_import_warning_integration = Потрібна інтеграція { $integration }, якої немає в цьому forge
pack_import_warning_unknown_kind = Використовує «{ $kind }», якого цей forge не знає
pack_import_warning_unresolved = Посилається на { $namespace } «{ $value }», якого немає в пакеті
pack_import_warning_external = Посилається на { $namespace } «{ $value }» поза пакетом
pack_import_warning_clip_silent = Звуковий кліп «{ $clip }» не містить звукового файлу
pack_import_runs_code_notice = Пакет містить вміст, що виконує код, надсилає дані назовні або діє від імені ваших акаунтів. Перегляньте його перед імпортом:
pack_import_runs_script = Скрипт «{ $name }»
pack_import_runs_http = HTTP-крок у дії «{ $action }»
pack_import_runs_script_step = Крок скрипту в дії «{ $action }»
pack_import_runs_step = Крок «{ $step }» у дії «{ $action }»
pack_import_runs_overlay = Оверлей «{ $overlay }»: { $file }
pack_import_limit_names = Назви всередині скриптів і текстових полів не відстежуються, тож вони можуть посилатися на те, чого в пакеті немає
pack_import_snapshot_note = Деякі елементи замінять наявні, тому спершу буде створено страхувальну резервну копію ваших даних
pack_import_confirm_btn = Імпортувати
pack_import_applying = Імпорт...
pack_import_done = Пакет імпортовано: записано { $written }, пропущено { $skipped }
pack_import_done_restart = Пакет імпортовано: записано { $written }, пропущено { $skipped }. Перезапустіть forge, щоб застосувати решту
pack_import_reveal_snapshot = Показати копію
pack_import_stale = Дані forge змінилися після побудови перегляду. Перегляньте оновлений список та імпортуйте ще раз
pack_import_failed = Нічого не імпортовано: { $error }
pack_import_rollback_incomplete = Імпорт не вдався, і його не вдалося повністю скасувати: { $error }. Відновіть страхувальну резервну копію з { $folder }
pack_import_rollback_incomplete_no_snapshot = Імпорт не вдався, і його не вдалося повністю скасувати: { $error }
setup_export_title = Експорт конфігурації
setup_export_subtitle = Перенесіть свою конфігурацію на інший комп'ютер
setup_export_carries = Файл конфігурації містить усе, що ви налаштували: дії, тригери, черги, скрипти, глобальні змінні, звукові кліпи, оверлеї, медіа, параметри мовлення, голосові псевдоніми, гарячі клавіші та налаштування.
setup_export_never_logins = Він ніколи не містить входів. Підключіть облікові записи знову на новому комп'ютері.
setup_export_never_history = Він ніколи не містить історії: події, запуски, чат, глядачі, донати й бани лишаються тут.
setup_export_never_machine = Він ніколи не містить налаштувань цього комп'ютера: аудіопристроїв, тек, розташування вікна, мережевого сервера та довіри HTTP. Задайте їх знову на новому комп'ютері.
setup_export_continue = Вибрати файл...
setup_export_dialog_filter = Конфігурації forge
setup_export_done = Конфігурацію збережено до { $path }
setup_export_failed = Не вдалося експортувати конфігурацію: { $error }
setup_confirm_title = Імпортувати цю конфігурацію?
setup_confirm_subtitle = Поточну конфігурацію буде замінено конфігурацією з файлу
setup_confirm_part_voice_aliases = Голосові псевдоніми
setup_confirm_part_filter_rules = Правила фільтрів мовлення
setup_confirm_part_clip_hotkeys = Гарячі клавіші кліпів
setup_confirm_part_settings = Налаштування
setup_confirm_replaces = УСЮ поточну конфігурацію буде замінено. Те, чого немає у файлі, буде видалено.
setup_confirm_keeps = Входи, історія та налаштування цього комп'ютера лишаються без змін.
setup_confirm_snapshot = Спершу буде створено страхувальну резервну копію поточних даних.
setup_confirm_runs_code_notice = Конфігурація містить вміст, що виконує код від імені ваших підключених акаунтів. Перегляньте його перед імпортом:
setup_confirm_btn = Замінити конфігурацію
setup_confirm_btn_busy = Імпорт...
setup_import_failed = Нічого не змінено: { $error }
setup_import_done = Конфігурацію імпортовано
setup_import_done_restart = Конфігурацію імпортовано. Перезапустіть forge, щоб застосувати все
setup_import_restart = Перезапустити
setup_import_cleanup_failed = Конфігурацію імпортовано, але { $count } залишкових файлів не вдалося видалити. Подробиці в журналі
setup_import_settings_skipped = Не імпортовано налаштувань: { $count } (невідомих: { $undeclared }, локальних для цього пристрою: { $machine_local }, з нечитабельним значенням: { $undecodable }). Подробиці в журналі
setup_import_rollback_incomplete = Імпорт конфігурації не вдався, і його не вдалося повністю скасувати: { $error }. Відновіть страхувальну резервну копію { $snapshot }
home_import_dialog_filter = Файли forge
common_import_failed = Не вдалося імпортувати: { $error }

## Налаштування → панель діагностики
settings_diagnostics_export_preview_includes = У ньому є версія Forge, твоя ОС і архітектура, які інтеграції встановлено та чи вони підключені, твої налаштування, останні { $runs } запусків дій і сам журнал.
settings_diagnostics_export_preview_excludes = У ньому немає токенів і ключів доступу, назв акаунтів і каналів, адрес та шляхів до файлів, а також повідомлень з чату. Приховані значення виглядають як { $stamp } - це навмисно, а не обрізане читання.
settings_diagnostics_export_preview_lengths = Налаштування та запуски дій несуть довжини і типи замість значень, тож із них неможливо відновити те, що було набрано.
settings_diagnostics_export_preview_script = { $count } рядків у цьому файлі написав крок журналювання у твоїх власних діях і скриптах. Forge не обирав цей текст - він винесений в окремий розділ, щоб ти міг його прочитати.
settings_diagnostics_export_preview_script_none = У цьому файлі немає рядків від кроку журналювання з твоїх власних дій і скриптів.
settings_diagnostics_export_preview_trace = Журналювання йшло на рівні trace: у цьому файлі є { $count } повних рядків команд разом з усім, що глядачі набрали як аргументи до твоїх команд. Прочитай їх перед публікацією.
settings_diagnostics_export_preview_trace_none = Рівень журналювання - trace. Жодна команда ще не збіглася, але на trace кожна збіжна команда потрапляє в журнал повністю, разом з усім, що глядачі набирають як аргументи.
settings_diagnostics_export_preview_size = Приблизно { $size } КБ.
settings_diagnostics_export_preview_elided = { $size } КБ старіших рядків журналу не вмістилися в обмеження розміру і не потрапили у файл; збережено найновіші рядки.

## Налаштування → панель версії
crash_notice = Минулого разу forge несподівано закрилася.
crash_notice_report = Повідомити
crash_notice_dismiss = Закрити
problem_report_title = Повідомити про проблему
problem_report_crash_title = Повідомити про збій
problem_report_lead = forge збереже діагностичний пакет у теку й відкриє в браузері нову задачу на GitHub із заповненими версією forge та відомостями про систему. Нічого не надсилається, доки ви самі не опублікуєте задачу.
problem_report_crash_lead = forge збереже подробиці збою та діагностичний пакет у теку й відкриє в браузері нову задачу на GitHub із заповненим описом збою. Нічого не надсилається, доки ви самі не опублікуєте задачу.
problem_report_files_note = Тека відкриється, коли ви продовжите, - перетягніть її файли в задачу. Про діагностичний пакет у ній:
problem_report_issue_note = Сторінка задачі відкриється з таким заповненим текстом:
problem_report_confirm = Зберегти файли й відкрити GitHub
problem_report_saved = Файли звіту збережено. Перетягніть їх із відкритої теки в задачу на GitHub.
problem_report_prepare_failed = Не вдалося підготувати звіт: { $error }
problem_report_save_failed = Не вдалося зберегти файли звіту: { $error }

## Сповіщення про оновлення
update_toast_available = Доступна forge { $version }
update_toast_open_action = Завантажити
update_toast_downloading = Завантаження forge { $version } - { $amount }
update_download_percent = { $percent }%
update_toast_ready = forge { $version } готова. Вона встановиться, коли ви закриєте програму.
update_toast_restart_action = Перезапустити й оновити
update_toast_preparing = Підготовка оновлення до forge { $version }...
update_toast_waiting_for_transfer = Очікування завершення резервної копії чи перенесення - forge { $version } встановиться після цього. Закрийте ще раз, щоб вийти без оновлення.
update_toast_restarting = Перезапуск для встановлення forge { $version }
update_toast_download_failed = Не вдалося завантажити forge { $version }.
update_toast_unverified = Не вдалося перевірити forge { $version }, тому її не встановлено.
update_toast_handoff_failed = Не вдалося підготувати forge { $version } до встановлення.
update_toast_retry_action = Повторити
system_notice_backup_failed_title = Запланована копія не вдалася
system_notice_backup_failed_body = forge не зміг записати заплановану копію: { $reason }.
system_notice_backup_failed_open = Відкрити налаштування
update_leftover_install = Інша копія forge встановлена для всіх користувачів. Видаліть її, щоб ваші дані використовувала лише одна копія.
update_leftover_open_action = Відкрити встановлені програми
update_report_updated = forge оновлено до { $version }
update_report_rolled_back = forge { $failed } { $reason }. Повернуто { $restored }.
update_report_rolled_back_data_restored = forge { $failed } { $reason }. Повернуто { $restored } і дані.
update_report_rolled_back_data_failed = forge { $failed } { $reason }. Повернуто { $restored }, дані не відновлено.
update_report_rollback_failed = forge { $failed } { $reason }, і повернути попередню версію не вдалося. Перевстановіть forge.
update_report_installer_still_lists = Windows може показувати { $failed } у встановлених програмах до наступного оновлення.
update_report_not_applied = forge { $version } не встановлено: { $reason }.
update_reason_crashed = аварійно закрилася під час запуску
update_reason_no_health_signal = не запустилася вчасно
update_reason_launch_failed = не запустилася
update_reason_parent_still_running = forge не закрилася вчасно
update_reason_installer_failed = інсталятор повідомив про помилку
update_reason_installer_timed_out = інсталятор не завершився вчасно
update_reason_malformed_payload = завантажене оновлення пошкоджене
update_reason_file_operation = не вдалося замінити файли forge
update_reason_interrupted = оновлення було перервано

## Налаштування → панель сховища
settings_storage_transfer_busy_hint = Триває інший експорт, імпорт або відновлення. Спершу завершіть або скасуйте його.
settings_storage_backup_done = Копію збережено: { $path }
settings_storage_backup_failed = Не вдалося створити копію: { $error }
settings_storage_passphrase_title = Шифрування копії
settings_storage_passphrase_subtitle = Пароль запитується для кожної копії окремо
settings_storage_passphrase_warning = forge ніколи не зберігає цей пароль. Якщо ви його забудете, ніхто не зможе його відновити, і ця копія стане непридатною.
settings_storage_passphrase_label = Пароль
settings_storage_passphrase_placeholder = Введіть пароль
settings_storage_passphrase_hint = Щонайменше { $min } символів
settings_storage_passphrase_too_short = Потрібно щонайменше { $min } символів
settings_storage_passphrase_confirm_label = Повторіть пароль
settings_storage_passphrase_confirm_placeholder = Введіть його ще раз
settings_storage_passphrase_mismatch = Паролі не збігаються
settings_storage_passphrase_confirm_btn = Створити копію
backup_schedule_label = Розклад резервних копій
backup_schedule_change_btn = Змінити пароль
backup_schedule_run_done = Резервну копію збережено в теці резервних копій
backup_schedule_status_off = Вимкнено - остання копія: { $last }
backup_schedule_status_paused = Призупинено, доки очікує відновлення
backup_schedule_status_running = Створюю копію...
backup_schedule_status_scheduled = Остання копія: { $last } - наступна о { $next }
backup_schedule_status_last = Остання копія: { $last }
backup_schedule_status_failing = { $attempts ->
    [one] Збій з { $since }: { $reason }
    [few] Збій з { $since }, спроб: { $attempts }: { $reason }
   *[other] Збій з { $since }, спроб: { $attempts }: { $reason }
}
backup_schedule_failure_destination_missing = теки резервних копій немає
backup_schedule_failure_destination_not_writable = до теки резервних копій не можна записати
backup_schedule_failure_disk_full = диск заповнено
backup_schedule_failure_inside_scope = тека резервних копій лежить у теці даних
backup_schedule_failure_key_missing = немає ключа пароля розкладу
backup_schedule_failure_key_unreadable = збережений ключ пароля розкладу пошкоджено, задайте пароль знову
backup_schedule_failure_key_outdated = ключ резервних копій має застарілий тип, оновіть його кнопкою «Оновити ключ» у налаштуваннях розкладу копій
backup_schedule_failure_snapshot_failed = не вдалося записати копію
backup_schedule_failure_state_not_saved = копію записано, але не вдалося зберегти її стан
backup_schedule_failure_interrupted = створення копії перервано
backup_schedule_storage_used_label = Зайняте місце
backup_schedule_storage_used_hint = Розмір на диску кожної частини теки даних.
backup_schedule_storage_used_unknown = -
backup_schedule_storage_used_database = База даних
backup_schedule_storage_used_media = Медіа
backup_schedule_storage_used_voices = Голоси
backup_schedule_storage_used_overlays = Файли оверлеїв
backup_schedule_storage_used_assets = Файли дій
backup_schedule_storage_used_logs = Журнали
backup_schedule_storage_used_backups = Резервні копії
backup_schedule_storage_used_destination = Тека резервних копій
backup_schedule_interval_label = Інтервал
backup_schedule_interval_hint = Хвилин між запланованими копіями, { $min }-{ $max }.
backup_schedule_keep_newest_label = Зберігання копій
backup_schedule_keep_newest_hint = Скільки найновіших запланованих копій зберігати, { $min }-{ $max }.
backup_schedule_keep_daily_label = Щоденні копії
backup_schedule_keep_daily_hint = Додатково зберігати по одній запланованій копії на день стільки днів, { $min }-{ $max }; 0 вимикає.
backup_schedule_range_error = Введіть ціле число від { $min } до { $max }
backup_schedule_unit_minutes = { $count ->
    [one] хвилина
    [few] хвилини
   *[other] хвилин
}
backup_schedule_unit_backups = { $count ->
    [one] копія
    [few] копії
   *[other] копій
}
backup_schedule_unit_days = { $count ->
    [one] день
    [few] дні
   *[other] днів
}
backup_schedule_contents_label = Вміст
backup_schedule_contents_hint = Невибрані частини не потрапляють у заплановані копії; під час відновлення вони лишаються такими, як на цьому комп'ютері.
backup_schedule_category_database = База даних і ключ облікових даних
backup_schedule_category_database_reason = завжди включено
backup_schedule_category_media = Медіа
backup_schedule_category_voices = Голоси
backup_schedule_category_overlays = Файли оверлеїв
backup_schedule_category_assets = Файли дій
backup_schedule_folder_label = Тека резервних копій
backup_schedule_folder_hint = Сюди записуються заплановані копії. Якщо теки немає, створюється лише тека за замовчуванням.
backup_schedule_folder_choose = Вибрати...
backup_schedule_folder_reset = За замовчуванням
backup_schedule_persist_failed_reason = Не вдалося зберегти налаштування розкладу копій: { $reason }
backup_schedule_load_failed = Не вдалося завантажити налаштування розкладу копій, тому редагування вимкнено, щоб їх зберегти: { $reason }
backup_schedule_key_failed = Не вдалося встановити пароль розкладу: { $error }
backup_schedule_setup_title = Захист запланованих копій
backup_schedule_setup_subtitle = Запитується один раз - далі заплановані копії створюються самі
backup_schedule_setup_warning = forge забуває цей пароль і зберігає лише заблокований ключ відновлення. Відновлення запланованої копії запитає його; якщо ви його забудете, ніхто не зможе відновити ці копії.
backup_schedule_setup_confirm_btn = Увімкнути розклад
backup_schedule_change_title = Зміна пароля розкладу
backup_schedule_change_subtitle = Нові заплановані копії використовуватимуть новий пароль
backup_schedule_change_warning = Копії, створені до цієї зміни, і далі відкриваються лише старим паролем. Зберігайте його, доки ці копії потрібні.
backup_schedule_change_confirm_btn = Змінити пароль
backup_schedule_change_current_label = Поточний пароль
backup_schedule_change_current_placeholder = Введіть поточний пароль
backup_schedule_change_new_label = Новий пароль
backup_schedule_change_wrong_current = Поточний пароль неправильний
backup_schedule_change_done = Пароль розкладу змінено
backup_schedule_renew_btn = Оновити ключ
backup_schedule_renew_notice = Оновіть ключ резервних копій. Копії за розкладом не створюватимуться, доки ви один раз не підтвердите пароль розкладу.
backup_schedule_renew_title = Оновлення ключа резервних копій
backup_schedule_renew_subtitle = Копії за розкладом тепер використовують надійніший тип ключа
backup_schedule_renew_warning = Пароль лишається тим самим. Попередні копії за розкладом і далі відкриваються ним.
backup_schedule_renew_confirm_btn = Оновити
backup_schedule_renew_done = Ключ резервних копій оновлено
safety_copies_label = Страхувальні копії
safety_copies_hint = Копії, які forge робить сам перед відновленням, імпортом пакета чи налаштувань і оновленням, щоб можна було повернутися назад.
safety_copies_mode_keep_newest = Зберігати найновіші
safety_copies_mode_delete_after_days = Видаляти через
safety_copies_mode_never = Ніколи не видаляти
safety_copies_unit_copies = { $count ->
    [one] копію
    [few] копії
   *[other] копій
}
safety_copies_unit_days = { $count ->
    [one] день
    [few] дні
   *[other] днів
}
safety_copies_usage_label = Збережені страхувальні копії
safety_copies_usage = { $count ->
    [one] { $count } копія - { $size }
    [few] { $count } копії - { $size }
   *[other] { $count } копій - { $size }
}
safety_copies_usage_unknown = -
safety_copies_clean_up_btn = Очистити зараз
safety_copies_clean_up_btn_busy = Очищую...
safety_copies_clean_up_confirm_title = Видалити всі страхувальні копії?
safety_copies_clean_up_confirm_body = Усі страхувальні копії в теці даних буде видалено, крім тих, що ще потрібні оновленню, яке триває, або незавершеному відновленню. Резервні копії не зачіпаються. Повернутися до стану перед попереднім відновленням, імпортом чи оновленням уже не вийде.
safety_copies_clean_up_confirm_action = Видалити страхувальні копії
safety_copies_saved = Налаштування страхувальних копій збережено
safety_copies_nothing_to_remove = Страхувальних копій для видалення немає - копії, що ще потрібні оновленню, яке триває, або незавершеному відновленню, зберігаються
safety_copies_freed = { $count ->
    [one] Видалено { $count } страхувальну копію - звільнено { $size }
    [few] Видалено { $count } страхувальні копії - звільнено { $size }
   *[other] Видалено { $count } страхувальних копій - звільнено { $size }
}
safety_copies_not_deleted = { $count ->
    [one] Не вдалося видалити страхувальну копію ({ $name }): { $reason }
    [few] Не вдалося видалити { $count } страхувальні копії, перша { $name }: { $reason }
   *[other] Не вдалося видалити { $count } страхувальних копій, перша { $name }: { $reason }
}
safety_copies_change_deferred = Налаштування збережено - триває резервне копіювання чи перенесення, тож страхувальні копії буде скорочено під час наступного запуску forge.
safety_copies_clean_up_deferred = Триває резервне копіювання чи відновлення - спробуйте ще раз, коли воно завершиться.
safety_copies_change_failed = Не вдалося застосувати налаштування страхувальних копій: { $error }
safety_copies_clean_up_failed = Не вдалося очистити страхувальні копії: { $error }
restore_dialog_filter = Резервні копії forge
restore_passphrase_title = Розблокування копії
restore_passphrase_subtitle = Введіть пароль, з яким створено цю копію
restore_passphrase_label = Пароль
restore_passphrase_placeholder = Пароль копії
restore_passphrase_hint = Нічого не зміниться, доки копію не розблоковано і ви не підтвердите відновлення.
restore_passphrase_submit = Розблокувати
restore_passphrase_submit_busy = Розблокування...
restore_confirm_title = Відновити цю копію?
restore_confirm_subtitle = Усі поточні дані буде замінено даними з копії
restore_confirm_created = Створено
restore_confirm_forge_version = Версія forge
restore_confirm_schema = Схема бази даних
restore_confirm_snapshot_kept = Поточні дані збережуться як знімок перед відновленням у теці резервних копій.
restore_confirm_closes = forge зараз закриється і сам запуститься знову, щоб завершити відновлення.
restore_confirm_relogin = Облікові записи можуть попросити увійти знову, якщо їхні входи оновлювалися після створення цієї копії.
restore_confirm_one_machine = Ніколи не використовуйте ті самі відновлені входи на двох комп'ютерах одночасно - це зламає ланцюжок входу на обох.
restore_confirm_btn = Відновити і перезапустити
restore_confirm_btn_busy = Планування...
restore_confirm_subtitle_scoped = Частини, що є в цій копії, буде замінено
restore_confirm_scope_replaced = Замінюється з копії: { $parts }
restore_confirm_scope_kept = Немає в цій копії, залишаються як є: { $parts }
restore_close_cancelled = Відновлення скасовано - поточні дані не змінено.
restore_close_yielded_to_update = Встановлюється оновлення, тому відновлення скасовано. Перезапустіть forge, щоб завершити оновлення, а потім відновіть копію.
restore_close_cancel_failed = Відновлення скасовано, але його файли не вдалося прибрати: { $error }
restore_problem_not_a_bundle = Цей файл не є резервною копією forge.
restore_problem_unknown_kind = Файл містить невідомий цій версії тип даних forge.
restore_problem_newer_format = Копію створено у форматі { $found }; ця версія forge читає формати до { $supported }. Спершу оновіть forge.
restore_problem_newer_schema = Копія містить схему бази даних { $found }; ця версія forge підтримує схеми до { $supported }. Спершу оновіть forge.
restore_problem_schema_too_old = База даних копії (стара схема { $found }) застара для відновлення; спершу відкрийте її у forge { $release }.
restore_problem_unrecognized_database = Базу даних цієї копії forge не може відкрити.
restore_problem_unknown_encryption = Копію зашифровано невідомим цій версії forge способом. Спершу оновіть forge.
restore_problem_passphrase_required = Ця копія зашифрована. Введіть її пароль, щоб відновити.
restore_problem_passphrase_too_short = Пароль має містити щонайменше { $min } символів.
restore_problem_wrong_passphrase = Неправильний пароль
restore_problem_damaged = Файл пошкоджений або неповний, його неможливо відновити.
restore_problem_missing_key = Копія містить входи, але не містить ключа для їх розшифрування, тож її неможливо відновити.
restore_problem_update_in_progress = Оновлення готове або встановлюється. Перезапустіть forge, щоб завершити оновлення, а потім відновіть копію.
restore_problem_already_pending = Відновлення вже очікує наступного запуску.
restore_problem_unavailable = Зараз неможливо запланувати відновлення. Спробуйте ще раз за мить.
restore_problem_failed = Щось пішло не так: { $error }
restore_problem_kind_mismatch = Тип файлу: { $found }; очікувався: { $expected }.
restore_problem_newer_documents = Файл використовує формат документів { $found }; ця версія forge читає формати до { $supported }. Спершу оновіть forge.
restore_problem_retired_documents = Цей файл експортовано старішою версією forge у форматі документів { $found }; ця версія forge читає лише формат { $supported }. Експортуйте його ще раз із поточної forge.
bundle_kind_full = повна резервна копія
bundle_kind_pack = пакет
bundle_kind_setup = налаштування
import_busy_pack_title = Читання пакета
import_busy_pack_detail = Перевірка пакета щодо ваших даних forge.
import_busy_setup_title = Читання налаштувань
import_busy_setup_detail = Розпакування налаштувань, щоб показати, що вони замінять.
import_busy_restore_title = Читання копії
import_busy_restore_detail = Перевірка резервної копії перед відновленням.
import_busy_already = Інший імпорт ще триває. Дочекайтеся його завершення й спробуйте ще раз.
transfer_busy_already = Ще триває інша резервна копія, експорт, імпорт або відновлення. Дочекайтеся завершення і спробуйте знову.
