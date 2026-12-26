## Overlays - registry

overlays_breadcrumb_overlays = Оверлеї
overlays_header_summary = { $enabled }/{ $total } активних - віддається на :{ $port }
overlays_header_summary_stopped = { $enabled }/{ $total } активних - сервер зупинено
overlays_pane_title = Оверлеї
overlays_pane_loading = Завантаження оверлеїв...
overlays_pane_empty = Оверлеїв ще немає.
overlays_add_overlay = Новий оверлей
overlays_menu_rename = Перейменувати...
overlays_menu_copy_url = Копіювати URL
overlays_type_unavailable = Недоступний тип
overlays_type_unavailable_notice = Цей оверлей має тип { $kind }, якого немає в цій збірці. Запис лишається незмінним.

## Overlays - selection + URL

overlays_url_copy = Копіювати
overlays_url_not_served = Сервер зупинено, тому адреси в цього оверлея поки немає.
overlays_stage_select = Виберіть оверлей, щоб працювати з ним.
overlays_stage_empty = Створіть оверлей, щоб отримати адресу для браузерного джерела OBS.

## Overlays - add / rename form

overlays_form_title_create = Новий оверлей
overlays_form_title_rename = Перейменувати оверлей
overlays_form_subtitle_create = Адресу для OBS буде створено з цієї назви один раз, і надалі вона не змінюється.
overlays_form_subtitle_rename = Змінюється лише видима назва - адреса у ваших сценах OBS лишається тією самою.
overlays_form_name_label = Назва
overlays_form_name_placeholder = Сповіщення про підписки
overlays_form_type_label = Тип оверлея
overlays_form_type_locked = Тип оверлея фіксується в момент створення.
overlays_form_create = Створити оверлей
overlays_form_save = Зберегти назву

## Overlays - toasts + delete

overlays_test_delivered = { $count ->
    [one] Зразок доставлено в { $count } браузерне джерело
    [few] Зразок доставлено в { $count } браузерні джерела
    [many] Зразок доставлено в { $count } браузерних джерел
   *[other] Зразок доставлено в { $count } браузерних джерел
}
overlays_test_preview_only = { $count ->
    [one] Підключена лише вкладка перегляду - відкрийте URL оверлея в OBS, щоб побачити його там
    [few] Підключено лише { $count } вкладки перегляду - відкрийте URL оверлея в OBS, щоб побачити його там
    [many] Підключено лише { $count } вкладок перегляду - відкрийте URL оверлея в OBS, щоб побачити його там
   *[other] Підключено лише { $count } вкладок перегляду - відкрийте URL оверлея в OBS, щоб побачити його там
}
overlays_toast_created = Оверлей створено
overlays_toast_renamed = Оверлей перейменовано
overlays_toast_deleted = Оверлей видалено
overlays_toast_missing = Цього оверлея вже немає у сховищі.
overlays_toast_unknown_type = У цій збірці немає такого типу оверлея.
overlays_toast_token_shaped_name = Ця назва схожа на токен оверлеїв. Оберіть іншу назву.
overlays_toast_url_unavailable = Сервер зупинено, тому копіювати нічого.
overlays_toast_build_failed_pages =
    { $count ->
        [one] Не вдалося перебудувати { $count } сторінку оверлея - браузерне джерело може показувати стару версію. Подробиці в журналі.
        [few] Не вдалося перебудувати { $count } сторінки оверлеїв - браузерні джерела можуть показувати стару версію. Подробиці в журналі.
        [many] Не вдалося перебудувати { $count } сторінок оверлеїв - браузерні джерела можуть показувати стару версію. Подробиці в журналі.
       *[other] Не вдалося перебудувати { $count } сторінки оверлеїв - браузерні джерела можуть показувати стару версію. Подробиці в журналі.
    }
overlays_toast_build_failed_pass = Не вдалося перебудувати сторінки оверлеїв: { $reason }
overlays_toast_speech_failed = { $overlay } показано без мовлення: { $error }. Оберіть встановлений голос у полі Голос.
overlays_confirm_delete_title = Видалити оверлей?
overlays_confirm_delete_body = Будь-яке браузерне джерело OBS, що вказує на цей оверлей, перестане завантажуватися. Це не можна скасувати.
overlays_confirm_delete_body_feeds = { overlays_confirm_delete_body } { $count ->
    [one] До нього надсилає { $count } дія.
    [few] До нього надсилають { $count } дії.
    [many] До нього надсилають { $count } дій.
   *[other] До нього надсилають { $count } дій.
}
overlays_mode_design = Дизайн
overlays_mode_code = Код
overlays_code_placeholder = Цей файл ще не записано.
overlays_code_loading = Читаємо файл із теки оверлея...
overlays_code_meta = рядків: { $lines } - { $state }
overlays_code_state_saved = збережено
overlays_code_state_unsaved = не збережено
overlays_code_state_saving = зберігаємо
overlays_code_save = Зберегти
overlays_code_revert = Повернути
overlays_code_restore = Відновити
overlays_code_hint_generated = forge пише { $file } за вас. Збережіть правку - і файл стане вашим: його перестане перегенеровувати, а контролі дизайну, яким потрібна згенерована розмітка чи стилі, більше до нього не дійдуть.
overlays_code_hint_owned = Файл { $file } тепер ваш. forge його не переписує, тож контролі дизайну, яким потрібна згенерована розмітка чи стилі, більше до нього не доходять.
overlays_code_hint_missing = Запис вважає { $file } вашим, але файла немає в теці оверлея. Поверніть його, щоб forge записав файл знову.
overlays_code_footer_reload = Збереження перезавантажує кожне браузерне джерело із цим оверлеєм. Віддається за адресою
overlays_code_schema_notice = Тип цього оверлея змінився в новішій збірці. Ваші файли лишилися точно такими, як ви їх написали: { $files }. Конфігурація й далі доходить до тих прив'язок, які ви в них лишили.
overlays_code_revert_title = Повернути цей файл?
overlays_code_revert_body = forge запише постачену версію поверх вашої копії, і браузерні джерела перезавантажаться на неї. Ваші правки зникнуть.
overlays_code_revert_confirm = Повернути файл
overlays_code_discard_title = Відкинути незбережені правки?
overlays_code_discard_body = У цьому файлі є правки, які так і не збережено. Продовжити й втратити їх або лишитися та редагувати далі.
overlays_code_discard_confirm = Відкинути
overlays_code_discard_cancel = Редагувати далі
overlays_preview_label = Живий перегляд - { $width }x{ $height }
overlays_preview_scale_true = Реальний масштаб
overlays_preview_scale_zoom = Збільшено
overlays_preview_open = Відкрити в браузері
overlays_preview_open_failed = forge не зміг відкрити сторінку цього оверлея у браузері.
overlays_preview_browser_counts = Вкладка перегляду все одно отримує зразок, але вона не рахується як браузерне джерело.
overlays_preview_canvas_note = прозоро - браузерне джерело OBS
overlays_preview_approximate = Приблизний стандартний вигляд. Оверлеї з власним кодом тут виглядають інакше: справжній вигляд є лише у браузерному джерелі OBS. Перевіряйте через "Відкрити в браузері" або в OBS.
overlays_preview_unavailable = У цій збірці немає типу оверлея для цього запису, тож переглядати нічого.
overlays_preview_audio_silent = Нічого не малює в OBS - лише відтворює звук.
overlays_preview_audio_needs_source = Додайте його як браузерне джерело OBS - звичайна вкладка блокує автовідтворення.
overlays_test_send = Перегляд зі зразком
overlays_test_send_hint = Малює зразковий текст, а не справжню подію, у перегляді та на підключених сторінках - без черги, звуку й озвучення.
overlays_test_sending = Готуємо зразок для прив'язаної події...
overlays_test_undelivered = Сервер зупинено, тому жодне браузерне джерело не отримало цей зразок. Перегляд вище відпрацював локально.
overlays_test_no_browser_source = Сервер працює, але до цього оверлея не підключене жодне браузерне джерело. Перевірте URL оверлея в OBS і оновіть джерело.
overlays_bindings_heading = Прив'язки даних
overlays_bindings_intro = Позначте елемент { $marker }, і { $call } запише в нього текст. Колбек content отримує поля нижче за назвою - передайте кожне в { $writer }, щоб заповнити його елемент.
overlays_bindings_api_heading = API сторінки
overlays_bindings_fn_ready = Виконується один раз після завантаження сторінки, з налаштуваннями цього оверлея.
overlays_bindings_fn_content = Виконується на кожну доставку з полями вмісту. durationMs задано лише тоді, коли доставка змінює тривалість.
overlays_bindings_fn_set = Записує текст у кожен елемент, чий data-bind дорівнює name.
overlays_bindings_fn_show = Показує елементи, що відповідають target. З ms ховає їх знову через ms або після завершення мовлення, якщо воно довше.
overlays_bindings_fn_sound = Відтворює файл із теки цього оверлея.
overlays_bindings_fn_remove = Виконується, коли модератор прибирає вміст чату, з платформою, обсягом (message, user або platform) та ідентифікатором повідомлення чи користувача.
overlays_bindings_fn_avatar = Виконується, коли фото профілю глядача надходить уже після показу його повідомлення, з платформою, ідентифікатором користувача та https-адресою зображення.
overlays_bindings_content_heading = Поля вмісту
overlays_bindings_content_empty = Цей вигляд не оголошує полів вмісту. Колбек content однаково виконується на кожну доставку.
overlays_bindings_runtime_heading = Застосовує forge
overlays_bindings_runtime_main_text_color = Колір основного тексту
overlays_bindings_runtime_text_color = Колір додаткового тексту
overlays_bindings_runtime_border_color = Колір рамки й оздоблення
overlays_bindings_runtime_font = Шрифт
overlays_bindings_runtime_text_size = Розмір тексту в px, без одиниці
overlays_bindings_runtime_position = Позиція: top або bottom
overlays_bindings_config_heading = Налаштування вигляду
overlays_bindings_config_empty = Цей вигляд не має власних налаштувань.
overlays_bindings_look_unavailable = У цій збірці немає типу оверлея для цього запису.
overlays_bindings_field_headline = Заголовок
overlays_bindings_field_subline = Підрядок
overlays_bindings_field_author = Автор
overlays_bindings_field_author_color = Колір імені
overlays_bindings_field_badges = Значки
overlays_bindings_field_message = Повідомлення
overlays_bindings_field_label = Підпис
overlays_bindings_field_value = Поточне значення
overlays_bindings_field_target = Ціль
overlays_bindings_field_placeholder = Текст-заглушка
overlays_bindings_field_icon = Іконка
overlays_bindings_field_slot = Слот
overlays_bindings_field_platform = Платформа
overlays_bindings_field_message_id = Ідентифікатор повідомлення
overlays_bindings_field_user_id = Ідентифікатор користувача
overlays_bindings_field_event = Подія стриму
overlays_bindings_field_avatar = Аватар
overlays_panel_section_content = Вміст
overlays_panel_section_preview_sample = Зразок для перегляду
overlays_panel_section_opening_content = Доки дія не надішле
overlays_panel_section_text = Текст
overlays_panel_section_card = Картка
overlays_panel_section_placement = Розміщення
overlays_panel_section_motion = Рух
overlays_panel_section_chat = Чат
overlays_panel_section_timing = Час показу
overlays_source_width = Ширина
overlays_source_height = Висота
overlays_source_size_hint = Пікселі. Задайте браузерному джерелу OBS саме такий розмір.
overlays_source_margin_top = Відступ згори
overlays_source_margin_right = Відступ справа
overlays_source_margin_bottom = Відступ знизу
overlays_source_margin_left = Відступ зліва
overlays_source_margin_hint = Місце для анімації, у відсотках від рамки. Вміст лишається всередині відступів; рух може їх використовувати.
overlays_obs_title = Браузерне джерело OBS
overlays_obs_url = URL
overlays_obs_width = Ширина
overlays_obs_height = Висота
overlays_obs_shutdown = Вимикати джерело, коли не видно
overlays_obs_refresh = Оновлювати браузер, коли сцена стає активною
overlays_obs_custom_css = Власний CSS
overlays_obs_custom_css_value = Типовий OBS
overlays_obs_audio = Керувати звуком через OBS
overlays_obs_on = Увімк.
overlays_obs_off = Вимк.
overlays_panel_section_look = Вигляд
overlays_panel_section_audio = Звук
overlays_panel_section_receiver = Приймач
overlays_look_hint = Зміна вигляду зберігає всі налаштування, спільні для обох виглядів.
overlays_base_sound = Звук
overlays_base_speech = Текст для озвучення
overlays_base_speech_hint = Читається вголос, коли з'являється показ. Тут працюють змінні події, як-от %message%.
overlays_base_voice = Голос
overlays_base_voice_hint = Встановлений голос рушія; Типовий голос - псевдонім глядача або типовий голос.
overlays_voice_default = Типовий голос
overlays_voice_not_installed = { $voice } - не встановлено
overlays_base_duration = Тривалість
overlays_base_duration_hint = Залишається на екрані стільки часу або до кінця озвучення, якщо воно довше.
overlays_display_draws_nothing = Нічого не показує на екрані - лише відтворює свій звук і озвучення.
overlays_display_replace = Залишається на екрані, доки наступне оновлення не замінить його.
overlays_display_append = Кожне оновлення додається до того, що вже на екрані.
overlays_display_own_hide = Власний overlay.js ховає показ за своїм таймером, тож тривалість і утримання на час озвучення можуть не діяти.
overlays_motion_entrance = Поява
overlays_motion_text = Текст
overlays_motion_on_screen = На екрані
overlays_motion_exit = Зникнення
overlays_motion_total = Увесь показ
overlays_motion_ms = { $value } мс
overlays_motion_secs = { $value } с
overlays_motion_unit_letter = по літерах
overlays_motion_unit_word = по словах
overlays_motion_text_by = { $effect } { $unit }
overlays_motion_text_staggered = { $effect } { $unit }, крок { $stagger }
overlays_motion_replay = Програти зразок у браузері
overlays_motion_field_entrance = Поява
overlays_motion_field_entrance_ms = Тривалість появи
overlays_motion_field_text_effect = Ефект тексту
overlays_motion_field_text_effect_hint = Грає на тексті під час появи.
overlays_motion_field_text_unit = Ефект тексту по
overlays_motion_field_stagger_custom = Власний крок тексту
overlays_motion_field_stagger = Крок тексту
overlays_motion_field_exit = Зникнення
overlays_motion_field_exit_ms = Тривалість зникнення
overlays_motion_field_exit_hint = Грає після завершення тривалості; наступний показ чекає на нього.
overlays_motion_field_intensity = Інтенсивність руху
overlays_motion_reveal_target_missing = Ваш { $file } не має елемента з id "{ $target }" - цей пресет не відтвориться.
overlays_motion_text_targets_missing = Ваш { $file } не має тексту з data-bind - ефект тексту не відтвориться.
overlays_motion_reveal_call_missing = Ваш { $file } ніколи не викликає forge.show - пресети не відтворяться.
overlays_motion_retired_rules = Ваш { $file } досі стилізує data-animation - ці правила більше не діють.
overlays_queue_label = Черга показів
overlays_queue_waiting = У черзі: { $count }
overlays_queue_clear = Очистити чергу
overlays_show_fire = Повний тестовий показ
overlays_show_fire_hint = Ставить у чергу зразковий показ зі звуком і озвученням, як це зробила б дія.
overlays_show_fire_hint_arrival = Надсилає зразковий вміст зі звуком і озвученням, як це зробила б дія.
overlays_show_fire_hint_latest = Показує зразкові значення 5 секунд, потім оверлей повертається до поточного значення.
overlays_latest_section = Поточне значення
overlays_latest_from = з { $platform }
overlays_latest_empty = Поки нічого
overlays_latest_empty_hint = Оверлей показує заглушку, доки не надійде значення.
overlays_latest_reset = Скинути
overlays_latest_resetting = Скидання...
overlays_latest_reset_hint = Очищає цей слот для всіх платформ. Оверлей показує заглушку до наступного значення.
overlays_latest_confirm_title = Скинути останнє значення?
overlays_latest_confirm_body = Збережене значення буде видалено для всіх платформ, і кожен оверлей цього слота покаже заглушку. Це не можна скасувати.
latest_platform_all = Усі платформи
overlays_show_sending = Надсилаємо показ...
overlays_show_delivered = { $count ->
    [one] Показ надіслано в { $count } браузерне джерело
    [few] Показ надіслано в { $count } браузерні джерела
    [many] Показ надіслано в { $count } браузерних джерел
   *[other] Показ надіслано в { $count } браузерних джерел
}
overlays_show_preview_only = { $count ->
    [one] Показ надіслано, але підключена лише { $count } вкладка перегляду
    [few] Показ надіслано, але підключені лише { $count } вкладки перегляду
    [many] Показ надіслано, але підключено лише { $count } вкладок перегляду
   *[other] Показ надіслано, але підключено лише { $count } вкладок перегляду
}
overlays_show_no_page = Показ надіслано, але жодна сторінка не підключена - нічого не видно й не чутно.
overlays_show_withheld = Не надіслано - фільтри чату приховують це повідомлення.
overlays_show_ended = Показ завершився.
overlays_show_cleared = Показ прибрано з черги до того, як він відбувся.
overlays_show_withdrawn = Показ відкликано до того, як він відбувся.
overlays_receiver_toggle = Приймає TTS і звуки саундборду forge
overlays_receiver_hint_on = Тут звучать озвучення й саундборд, спрямовані на оверлей. Увімкнення на іншому оверлеї вимикає його тут.
overlays_receiver_hint_off = Увімкнення надсилає сюди озвучення й саундборд forge і перемикає Налаштування - Аудіо - Маршрутизація на оверлей. Звук приймає лише один оверлей.
overlays_receiver_save_failed = Не вдалося зберегти приймач звуку: { $reason }
overlays_panel_unavailable = У цій збірці немає типу оверлея для цього запису, тож налаштовувати нічого.
overlays_panel_choice_empty = Немає доступних варіантів.
overlays_sound_none = Без звуку
overlays_sound_custom_file = Власний файл: { $name }
overlays_sound_adopting = Копіюю звук до бібліотеки...
overlays_sound_issue_unknown_clip = Обраного звуку вже немає у звуковій панелі, тож цей оверлей нічого не програє.
overlays_sound_issue_outside_library = Обраний звук ще не скопійовано до бібліотеки, тож цей оверлей нічого не програє. Відкрий Звукову панель і додай його до бібліотеки.
overlays_sound_issue_bytes_missing = Копія обраного звуку зникла з бібліотеки, тож цей оверлей нічого не програє.
overlays_sound_issue_kind_mismatch = Обраний звук збережено як { $format }, а це не аудіо, тож цей оверлей нічого не програє.
overlays_sound_issue_lookup_failed = forge не зміг прочитати те, на що вказує це поле: { $reason }
overlays_icon_issue_unknown_glyph = Обраної іконки немає в наборі цієї збірки, тож цей оверлей не покаже іконку.
overlays_icon_issue_unknown_image = Обраного зображення вже немає в бібліотеці, тож цей оверлей не покаже іконку.
overlays_icon_issue_bytes_missing = Копія обраного зображення зникла з бібліотеки, тож цей оверлей не покаже іконку.
overlays_icon_issue_kind_mismatch = Обране зображення збережено як { $format }, а це не зображення, тож цей оверлей не покаже іконку.
overlays_main_text_color = Колір основного тексту
overlays_text_color = Колір додаткового тексту
overlays_border_color = Колір рамки
overlays_alert_background_color = Колір тла
overlays_alert_background_color_hint = Перший колір - типовий.
overlays_alert_background_opacity = Непрозорість тла
overlays_alert_image = Зображення
overlays_alert_image_hint = PNG, GIF, WebP або SVG із медіатеки. Анімований GIF відтворюється з першого кадру під час кожного сповіщення.
overlays_alert_image_position = Розташування зображення
overlays_alert_image_height = Висота зображення
overlays_alert_card_min_width = Мін. ширина картки
overlays_alert_card_min_height = Мін. висота картки
overlays_alert_card_size_hint = Пікселі браузерного джерела, не більше за джерело без полів. 0 - без обмеження: для мінімуму картка за розміром вмісту, для максимуму росте до розміру джерела.
overlays_alert_card_max_width = Макс. ширина картки
overlays_alert_card_max_height = Макс. висота картки
overlays_alert_text_overflow = Переповнення тексту
overlays_alert_text_overflow_hint = Текст, що не вміщується в картку, або переноситься на нові рядки, або обрізається трикрапкою в один рядок.
overlays_content_headline_hint = Зразковий текст для «Перегляд зі зразком» і «Повний тестовий показ». Справжній показ містить лише те, що надсилає крок «Надіслати в оверлей»; порожній заголовок у кроці лишається порожнім.
overlays_content_headline_kept_hint = Видно після підключення, доки крок «Надіслати в оверлей» не надішле свій, і використовується в «Перегляд зі зразком» і «Повний тестовий показ». Порожній заголовок у кроці лишається порожнім.
overlays_content_subline_hint = Зразковий текст для «Перегляд зі зразком» і «Повний тестовий показ». Справжній показ містить лише те, що надсилає крок «Надіслати в оверлей»; порожній підрядок у кроці лишається порожнім.
overlays_content_subline_kept_hint = Видно після підключення, доки крок «Надіслати в оверлей» не надішле свій, і використовується в «Перегляд зі зразком» і «Повний тестовий показ». Порожній підрядок у кроці лишається порожнім.
overlays_content_default_placeholder = Без зразкового тексту
overlays_chat_row_limit = Скільки повідомлень тримати
overlays_chat_row_limit_hint = Найстаріше повідомлення зникає, щойно на екрані стільки повідомлень.
overlays_chat_row_width = Ширина рядка
overlays_chat_row_width_hint = На всю ширину розтягує фон кожного повідомлення на весь оверлей. За повідомленням робить фон лише таким широким, як саме повідомлення; довгі повідомлення все одно переносяться.
overlays_chat_hide_rows = Ховати повідомлення
overlays_chat_hide_rows_hint = Кожне повідомлення згасає через заданий час після появи.
overlays_chat_hide_rows_after = Ховати через
overlays_chat_hide_commands = Ховати команди
overlays_chat_hide_commands_hint = Повідомлення, що починаються з префікса команд, не показуються.
overlays_chat_command_prefix = Префікс команд
overlays_chat_hidden_accounts = Приховані акаунти
overlays_chat_hidden_accounts_hint = Логіни, чиї повідомлення не показуються, через кому. Регістр не важливий.
overlays_chat_show_avatars = Показувати аватари
overlays_chat_show_avatars_hint = Кожне повідомлення показує фото профілю глядача перед ім'ям. Фото, якого forge ще не отримав, з'являється за мить після повідомлення.
overlays_chat_twitch_icon = Іконка Twitch
overlays_chat_youtube_icon = Іконка YouTube
overlays_chat_kick_icon = Іконка Kick
overlays_chat_platform_icon_hint = Зображення з медіатеки перед ім'ям у повідомленнях із цієї платформи. Без нього нічого не показується.
overlays_chat_third_party_emotes = Сторонні емоути
overlays_chat_third_party_emotes_hint = Повідомлення з Twitch показують емоути 7TV, BetterTTV і FrankerFaceZ вашого каналу як зображення. Емоути Twitch завжди показуються як зображення.
overlays_image_issue_unknown_image = Вибраного зображення більше немає в медіатеці, тому цей оверлей показується без зображення.
overlays_image_issue_bytes_missing = Копії вибраного зображення в медіатеці більше немає, тому цей оверлей показується без зображення.
overlays_image_issue_kind_mismatch = Вибраний файл збережено як { $format }, це не зображення, тому цей оверлей показується без зображення.
overlays_frame_label_side = Бік підпису
overlays_frame_label_offset_x = Зсув підпису вправо
overlays_frame_label_offset_x_hint = У пікселях. Від'ємне значення зсуває ліворуч.
overlays_frame_label_offset_y = Зсув підпису вниз
overlays_frame_label_offset_y_hint = У пікселях. Від'ємне значення зсуває вгору.
overlays_accent_add = Додати колір
overlays_accent_remove = Прибрати цей колір зі списку
overlays_accent_remove_title = Прибрати цей колір?
overlays_accent_remove_body = { $overlays ->
    [1] Цей колір використовується в { $overlays } оверлеї. Якщо його прибрати, цей оверлей перейде на типовий колір.
    [one] Цей колір використовується в { $overlays } оверлеї. Якщо його прибрати, вони перейдуть на типовий колір.
    [few] Цей колір використовується в { $overlays } оверлеях. Якщо його прибрати, вони перейдуть на типовий колір.
    [many] Цей колір використовується в { $overlays } оверлеях. Якщо його прибрати, вони перейдуть на типовий колір.
   *[other] Цей колір використовується в { $overlays } оверлеях. Якщо його прибрати, вони перейдуть на типовий колір.
}
overlays_accent_remove_fields = { $fields ->
    [one] Він вибраний в { $fields } полі кольору.
    [few] Він вибраний у { $fields } полях кольору.
    [many] Він вибраний у { $fields } полях кольору.
   *[other] Він вибраний у { $fields } полях кольору.
}
overlays_accent_remove_confirm = Прибрати колір
overlays_accent_remove_failed = Не вдалося прибрати колір, нічого не змінено: { $reason }
overlays_accent_remove_stranded = Не вдалося прибрати колір, і деякі оверлеї могли його втратити: { $reason }
overlays_accent_malformed = Потрібно шість шістнадцяткових цифр після #, наприклад #ff8800.
overlays_accent_save_failed = Не вдалося зберегти список кольорів: { $reason }
overlays_panel_override_notice = Ці файли тепер ваші, тож вони ніколи не перегенеровуються: { $files }. Зміни дизайну, яким потрібна згенерована розмітка чи стилі, більше до них не доходять.

## Оверлеї - привʼязка до події

overlays_wire_open = Показати на подію...
overlays_wire_empty = До цього оверлея ще ніщо не надсилає.
overlays_wire_picker_title = Показати цей оверлей на подію
overlays_wire_picker_lead = для
overlays_wire_picker_count = { $count ->
    [one] { $count } подія
    [few] { $count } події
    [many] { $count } подій
   *[other] { $count } подій
}
overlays_wire_picker_search = Пошук подій
overlays_wire_picker_hint = Введіть текст для пошуку - стрілки для переходу - Enter для вибору
overlays_wire_scope_suggested = Рекомендовані
overlays_wire_confirm_title = Показувати { $overlay } на цю подію
overlays_wire_checking = Перевіряємо, що вже надсилає до цього оверлея...
overlays_wire_section_wording = У трансляції це читається як
overlays_wire_record_action = Дія
overlays_wire_record_trigger = Тригер
overlays_wire_wording_empty = Цей тип оверлея не має тексту, який можна заповнити.
overlays_wire_create = Створити
overlays_wire_back = Назад
overlays_wire_open_action = Відкрити дію
overlays_wire_already_body = Цей оверлей уже показується на цю подію. Відкрийте дію замість створення другої.
overlays_wire_refused_overlay = Цей тип оверлея не приймає привʼязку до події.
overlays_wire_toast_created = Оверлей привʼязано до події
overlays_wire_toast_already = Цей оверлей уже показується на цю подію.
overlays_wire_fires_on = Спрацьовує на { $triggers }
overlays_wire_fires_untriggered = Дії надсилають до цього оверлея, але жодна подія їх ще не запускає.
overlays_wire_action_disabled = вимкнено
overlays_wire_run = Запустити
overlays_run_linked = Запустити пов'язану дію
overlays_run_linked_hint_one = Запускає дію, що надсилає в цей оверлей, з тестовими значеннями її тригера.
overlays_run_linked_hint_several = У цей оверлей надсилають кілька дій - запусти одну зі списку під переглядом.
overlays_run_linked_hint_none = Жодна дія ще не надсилає в цей оверлей - скористайся "Показати на подію...", щоб під'єднати.
overlays_wire_overlay_off = Цей оверлей вимкнено, тож поки він вимкнений, нічого не показується.
overlays_wire_section_action = Дія
overlays_wire_mode_new = Нова дія
overlays_wire_mode_existing = Наявна дія
overlays_wire_field_name = Назва
overlays_wire_field_queue = Черга
overlays_wire_queue_hint = Без черги дія виконується в типовій черзі.
overlays_wire_queue_none = Без черги
overlays_wire_queue_none_hint = Виконується в типовій черзі
overlays_wire_queue_search = Пошук черг
overlays_wire_field_action = Дія
overlays_wire_existing_hint = Додає крок, що надсилає в цей оверлей, і тригер цієї події, якщо дія його ще не має.
overlays_wire_action_placeholder = Виберіть дію
overlays_wire_action_search = Пошук дій
overlays_wire_action_none = Дій ще немає
overlays_wire_pick_action = Виберіть дію, до якої додати цей оверлей.
overlays_wire_section_preview = Що зміниться
overlays_wire_record_step = Крок
overlays_wire_record_step_value = { $step } - { $overlay }
overlays_wire_record_action_new = { $name } (черга { $queue })
overlays_wire_tag_new = створити
overlays_wire_tag_added = додати
overlays_wire_tag_changed = оновити
overlays_wire_tag_kept = залишити
overlays_wire_refused_name = Назвіть нову дію.
overlays_wire_refused_action = Цієї дії більше не існує.
overlays_wire_refused_queue = Цієї черги більше не існує.

## Step and trigger names and descriptions

overlays_wire_refused_missing = Цього оверлея або події більше не існує.
