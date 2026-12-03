UPDATE action_history
SET context = json_set(context, '$.telemetry', json(json_extract(context, '$.telemetry')))
WHERE CASE
    WHEN NOT json_valid(context) THEN 0
    WHEN json_type(context, '$.telemetry') IS NOT 'text' THEN 0
    WHEN NOT json_valid(json_extract(context, '$.telemetry')) THEN 0
    ELSE json_type(json_extract(context, '$.telemetry')) = 'array'
END;
