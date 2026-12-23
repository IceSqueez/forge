msg-core-unknown_action = Дії { $action } не існує
msg-core-storage_failed = Не вдалося прочитати або зберегти дані
msg-core-condition_failed = Не вдалося обчислити умову
msg-core-action_disabled = Дію вимкнено
msg-core-nested_steps_unavailable = Вкладені кроки не можуть виконуватися у швидкій дії
msg-core-run_depth_exceeded = Не запущено: подія-тригер глибша за { $limit } запусків дій (цикл між діями?)
msg-core-action_stopped = Зупинено
msg-core-unknown_step_kind = Невідомий тип кроку: { $kind }
msg-core-step_disabled = Крок вимкнено
msg-core-condition_not_met = Умову не виконано
msg-core-condition_any_donation_service = будь-який сервіс донатів
msg-core-condition_any_event = будь-яка подія
msg-core-condition_timer_live_only = лише під час ефіру
msg-core-condition_donation_service = сервіс = { $service }
msg-core-condition_event = подія = { $event }
msg-core-condition_timer_every = кожні { $minutes } хв
msg-core-condition_timer_min_messages = ≥{ $count } { $count ->
    [one] повідомлення
    [few] повідомлення
    [many] повідомлень
   *[other] повідомлення
}
msg-core-script_input_missing = вхідного параметра скрипта { $name } немає
msg-core-script_input_mismatch = вхідний параметр скрипта { $name } має бути типу { $expected }, а отримано { $actual }
