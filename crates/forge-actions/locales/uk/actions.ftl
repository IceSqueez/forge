## Дії - заголовок сторінки / хлібні крихти

actions_breadcrumb_automation = Автоматизація
actions_breadcrumb_actions = Дії
actions_filter_all = Всі
actions_group_ungrouped = Без групи
actions_filter_chat = Чат
actions_filter_timers = Таймери
actions_filter_points = Поінти
actions_search_placeholder = Пошук дій...
actions_stat_actions = дій
actions_stat_enabled = увімкнено
actions_stat_disabled = вимкнено
actions_empty = Дій ще немає

## Дії - панель деталей

actions_detail_empty_title = Дію не обрано
actions_detail_empty_hint = Оберіть дію зі списку, щоб переглянути деталі.

## Дії - контекстне меню

actions_menu_rename = Перейменувати...
actions_menu_duplicate = Дублювати
actions_menu_enable = Увімкнути
actions_menu_disable = Вимкнути
actions_menu_delete = Видалити...

## Дії - модальне вікно нової дії

actions_modal_new_action_title = Нова дія
actions_modal_edit_action_title = Редагувати дію
actions_modal_section_name = НАЗВА
actions_modal_section_group = ГРУПА
actions_modal_section_queue = ЧЕРГА
actions_modal_section_description = ОПИС
actions_modal_section_behavior = ПОВЕДІНКА
actions_modal_enabled_label = Увімкнено
actions_modal_enabled_desc = Дія виконується, коли спрацьовує тригер.
actions_modal_concurrent_label = Обходити ліміт черги
actions_modal_concurrent_desc = Запускається одразу, ніби черга дозволяє паралельні запуски. Кроки самої дії все одно йдуть по черзі.
actions_modal_bypass_label = Обходити паузу черги
actions_modal_bypass_desc = Завжди виконувати, навіть якщо черга на паузі.
actions_modal_random_pick_label = Випадковий вибір
actions_modal_random_pick_desc = Виконувати ОДИН випадковий крок замість усіх.
actions_modal_create_btn = Створити дію
actions_modal_save_btn = Зберегти зміни
actions_modal_cancel_btn = Скасувати

## Дії - модальне вікно кроку

actions_sub_no_config = Цей крок не має налаштувань.
actions_sub_select_placeholder = Оберіть...
actions_sub_select_empty = Немає доступних варіантів

## Редактор дій - хлібні крихти / дерево / деталі

action_editor_loading = Завантаження дії...
action_editor_no_description = Без опису
action_editor_test_run = Тестовий запуск
action_editor_duplicate = Дублювати
action_editor_export = Експортувати як пакет...
action_editor_edit = Редагувати
action_editor_menu_delete = Видалити дію
action_editor_add_trigger = Додати тригер
action_editor_add_step = Додати крок
action_editor_health_unknown_var = Використовує %{ $name }%, якої не надає жоден тригер і не створює жоден попередній крок
action_editor_health_produced_later = Використовує %{ $name }%, але її створює лише пізніший крок
action_editor_health_isolated_sibling = Використовує %{ $name }%, яку створює сусідній крок, що виконується ізольовано й не ділиться нею
action_editor_health_some_triggers = Використовує %{ $name }%, яку надають лише деякі тригери цієї дії
action_editor_health_unverifiable_var = Використовує %{ $name }%, якої не оголошує жоден тригер; один із тригерів цієї дії не оголошує своїх змінних, тож це неможливо перевірити
action_editor_health_last_run_failed = Останній запуск завершився помилкою: { $message }
action_editor_health_disabled = Інтеграцію вимкнено
action_editor_health_integration_disabled = { $name } вимкнено
action_editor_step_disabled_prefix = { $name } вимкнено - цей крок завершується з причиною{" "}
action_editor_health_failed = Інтеграція не запустилася
action_editor_health_integration_failed = { $name } не вдалося запустити
action_editor_health_date_format_not_datetime = Крок форматує %{ $name }% як дату, але ця змінна не є датою й часом, тому шаблон ігнорується і значення показується як є
action_editor_health_invalid_date_pattern = Шаблон дати в %{ $name }:{ $pattern }% недійсний: { $reason }
action_editor_health_invalid_step_config = Налаштування кроку недійсні: { $message }
action_editor_health_undecodable_step = Вкладений крок { $position } неможливо прочитати; він зберігається без змін і пропускається під час запуску дії
action_editor_step_failed_notice = { $name } не вдалося запустити - цей крок завершуватиметься помилкою, доки інтеграція не запрацює
action_editor_health_ok = Все гаразд: усі посилання резолвляться, останній запуск успішний
action_editor_health_warn = Статичне попередження
action_editor_health_error = Помилка
action_editor_overlay_order_warning = Рядки оверлею можуть надійти не за порядком
action_editor_overlay_order_warning_hint = Ця дія надсилає вміст в оверлей, чутливий до порядку, а її запуски можуть перекриватися: черга виконує кілька дій одночасно або дія обходить ліміт черги. Черга з паралельністю 1 і дія, що дотримується ліміту черги, зберігають порядок.
action_editor_branch_modal_hint = Редагуйте цю гілку у списку кроків нижче
action_editor_branch_empty = Кроків ще немає · натисніть «Додати крок», щоб почати
action_editor_no_steps = Ця дія ще не має кроків
action_editor_breadcrumb_steps = Кроки
action_editor_branch_then = Якщо так
action_editor_branch_else = Інакше
action_editor_branch_body = Тіло
action_editor_branch_default = За замовчуванням
action_editor_branch_fallback = Гілка
action_editor_branch_case = Випадок { $number }
action_editor_branch_chain = Ланцюг
action_editor_add_case = Додати випадок
action_editor_case_multi = багатозначне зіставлення (лише читання)
action_editor_case_match_placeholder = значення зіставлення
action_editor_branch_cap = Досягнуто межі вкладеності · глибше вкладати не можна
action_editor_no_triggers = Тригерів немає · натисніть «Додати тригер», щоб почати
action_editor_section_triggers_count = ТРИГЕРИ · { $count }
action_editor_sub_actions_count = { $count ->
    [one] { $count } крок
    [few] { $count } кроки
   *[other] { $count } кроків
}
actions_sub_file_browse = Огляд
actions_sub_files_root_label = Тека файлів
actions_sub_files_root_hint = Кроки з файлами приймають лише шляхи відносно цієї теки - абсолютні шляхи та ".." відхиляються.
actions_sub_files_root_open = Відкрити теку
actions_sub_files_root_create_failed = Не вдалося створити теку файлів: { $reason }
actions_sub_datetime_pick = Обрати
actions_sub_datetime_now = Зараз
actions_sub_datetime_set = Встановити
action_editor_sub_count = { $count ->
    [one] { $count } крок
    [few] { $count } кроки
   *[other] { $count } кроків
}
action_editor_enabled = Увімкнено
action_editor_disabled = Вимкнено

## Редактор дій - статистика виконання

action_stat_last_fired = ОСТАННІЙ ЗАПУСК
action_stat_runs_today = ЗАПУСКІВ · СЬОГОДНІ
action_stat_avg_time = СЕР. ЧАС
action_stat_errors_7d = ПОМИЛОК · 7д
action_stat_avg_ms = { $count } мс
action_stat_avg_none = -
action_stat_execution = ВИКОНАННЯ

## Редактор дій - історія запусків

action_editor_run_history = Історія запусків...

## Редактор дій - меню кроку

action_editor_step_menu_edit = Редагувати крок...
action_editor_step_menu_duplicate = Дублювати
action_editor_step_menu_move_top = Перемістити вгору
action_editor_step_menu_move_bottom = Перемістити вниз
action_editor_step_menu_delete = Видалити крок
actions_step_disable = Вимкнути
actions_step_enable = Увімкнути
actions_step_continue_on_error = Продовжувати при помилці
actions_step_continue_on_error_hint = Виконувати наступні кроки, навіть якщо цей впаде
actions_step_subtitle = Крок {$index} з {$total} · налаштування
actions_step_advanced = ДОДАТКОВО
actions_step_condition_label = ВИКОНУВАТИ, ЛИШЕ ЯКЩО (умова)
actions_step_condition_hint = Залиште порожнім, щоб крок виконувався завжди

## Редактор дій - вибір підпункту / тригера

action_editor_this_action = цю дію
action_editor_recent_triggers = Нещодавні
action_editor_picker_add_sub_title = Додати крок
action_editor_picker_inserting_into = Вставлення у
action_editor_picker_sub_count = · { $count ->
    [one] { $count } крок
    [few] { $count } кроки
   *[other] { $count } кроків
}
action_editor_picker_footer_hint = Додається з розумними типовими значеннями - редагуйте на місці
action_editor_picker_search = Пошук серед { $count } кроків...
action_editor_picker_fires = Запускає
action_editor_picker_available_count = · { $count } доступно
action_editor_trigger_picker_footer_hint = Створює новий тригер обраного типу та прив'язує його

## Редактор дій - назви типів кроків

action_editor_option_missing = Не знайдено
action_editor_step_setting_on = увімк.
action_editor_step_setting_off = вимк.

## Списки дій і тригерів - масовий вибір

bulk_delete_actions_title = { $count ->
    [one] Видалити { $count } дію?
    [few] Видалити { $count } дії?
    [many] Видалити { $count } дій?
   *[other] Видалити { $count } дій?
}
bulk_delete_actions_body = Це видалить вибрані дії разом з усіма їхніми кроками й тригерами. Заплановані запуски цих дій також буде скасовано.
bulk_deleted_actions_toast = { $count ->
    [one] Видалено { $count } дію
    [few] Видалено { $count } дії
    [many] Видалено { $count } дій
   *[other] Видалено { $count } дій
}

## Actions modals - placeholder literals

actions_group_placeholder = Приклади
actions_description_placeholder = Відтворює звук, показує сповіщення...

## Actions - list states, toasts, delete confirm

actions_tree_loading = Завантаження дій...
actions_loading_queues = Завантаження черг...
actions_no_queue = Немає доступної черги
actions_toast_error = Дії: { $message }
actions_duplicate_name_suffix = (копія)
actions_rename_taken = Назву '{ $name }' вже зайнято
actions_deleted_toast = Видалено '{ $name }'
actions_step_removed_toast = Крок видалено
actions_trigger_unlinked_toast = Тригер відв'язано
actions_delete_title = Видалити дію?
actions_delete_body = Це видалить дію та всі її кроки й тригери.
actions_delete_body_with_note = Це видалить дію та всі її кроки й тригери. { $note }
actions_delete_scheduled_runs = { $count ->
    [one] Також буде скасовано { $count } її запланований запуск.
    [few] Також буде скасовано { $count } її заплановані запуски.
    [many] Також буде скасовано { $count } її запланованих запусків.
   *[other] Також буде скасовано { $count } її запланованих запусків.
}
actions_delete_scheduled_runs_unknown = Також буде скасовано всі її заплановані запуски, що очікують.

## Редактор скриптів - сторінка / панель інструментів

sub_action_condition_prefix = якщо

## Overlays - toasts + delete

actions_overlay_show_sound_own = Власний звук оверлея
actions_chat_target_every_platform = Усі підключені платформи
actions_overlay_show_media_helper = Якщо порожньо, діє налаштування самого оверлея.
actions_overlay_content_helper = Оверлей показує саме те, що надсилають ці поля - порожнє поле лишається порожнім.
actions_overlay_content_blank_warning = Усі поля тут порожні, тож цей крок нічого не покаже в оверлеї.

## Step and trigger names and descriptions

action_editor_options_load_failed = Деякі списки вибору не завантажилися і можуть бути неповними. Подробиці в журналі.
