widget_save_saving = Збереження...

widget_save_all_saved = Усі зміни збережено

widget_save_unsaved = Незбережені зміни

widget_save_failed = Помилка збереження: { $error }

fmt_uptime_hours_minutes = { $hours } год { $minutes } хв

fmt_uptime_minutes_seconds = { $minutes } хв { $seconds } с

fmt_uptime_hours = { $hours } год

fmt_uptime_minutes = { $minutes } хв

fmt_uptime_seconds = { $seconds } с

fmt_time_left_minutes = { $count } хв

fmt_time_left_hours = { $count } год

fmt_time_left_days = { $count } д

fmt_relative_never = ніколи

fmt_relative_seconds = { $count ->
    [one] { $count } с тому
    [few] { $count } с тому
    [many] { $count } с тому
   *[other] { $count } с тому
}

fmt_relative_minutes = { $count ->
    [one] { $count } хв тому
    [few] { $count } хв тому
    [many] { $count } хв тому
   *[other] { $count } хв тому
}

fmt_relative_hours = { $count ->
    [one] { $count } год тому
    [few] { $count } год тому
    [many] { $count } год тому
   *[other] { $count } год тому
}

fmt_relative_days = { $count ->
    [one] { $count } д тому
    [few] { $count } д тому
    [many] { $count } д тому
   *[other] { $count } д тому
}

widget_field_retry = Повторити

widget_toggle_on = Увімк.

widget_toggle_off = Вимк.

widget_field_range = Дозволено: { $min }-{ $max }

widget_field_range_open = Дозволено: { $min } або більше

widget_grid_picker_all = Всі

widget_grid_picker_no_match = Нічого не знайдено за «{ $query }»

widget_grid_picker_match_one = 1 збіг за «{ $query }»

widget_grid_picker_match_many =
    { $total ->
        [one] { $total } збіг
        [few] { $total } збіги
       *[other] { $total } збігів
    } за «{ $query }»

fmt_clock_24_hour = 24-годинний

fmt_clock_12_hour = 12-годинний

fmt_weekday_monday = Понеділок

fmt_weekday_sunday = Неділя

fmt_weekday_saturday = Субота

region_name_ua = Україна

region_name_us = Сполучені Штати

region_name_gb = Велика Британія

region_name_ca = Канада

region_name_pl = Польща

region_name_de = Німеччина

region_name_fr = Франція

region_name_es = Іспанія

region_name_it = Італія

region_name_cz = Чехія

region_name_kz = Казахстан

region_name_au = Австралія


widget_grid_picker_badge_off = вимк.

fmt_bytes_b = { $value } Б

fmt_bytes_kib = { $value } КіБ

fmt_bytes_mib = { $value } МіБ

fmt_bytes_gib = { $value } ГіБ

fmt_duration_seconds = { $count } с

fmt_duration_minutes = { $count } хв

fmt_duration_hours = { $count } год

fmt_duration_days = { $count ->
    [one] { $count } день
    [few] { $count } дні
    [many] { $count } днів
   *[other] { $count } дня
}

fmt_duration_weeks = { $count ->
    [one] { $count } тиждень
    [few] { $count } тижні
    [many] { $count } тижнів
   *[other] { $count } тижня
}

duration_permanent = Назавжди

duration_other = Інша тривалість...

duration_amount_placeholder = Кількість

duration_unit_minutes = хв

duration_unit_hours = год

duration_unit_days = дн

duration_apply = Таймаут { $duration }

duration_apply_empty = Вкажіть тривалість
