WITH headers AS (
    SELECT * FROM jsonb_to_recordset($1)
        AS h(id uuid, prefix text, suffix text)
), prices AS (
    SELECT p.price_list_id, p.sku_id, p.unit_ex_vat, s.our_ref
    FROM headers h
    JOIN price_list_items p ON p.price_list_id = h.id AND p.team_id = $2
    JOIN skus s ON s.id = p.sku_id AND s.team_id = p.team_id
), costs AS (
    SELECT sku_id, sum(on_hand * unit_cost_zar) AS value, sum(on_hand) AS qty
    FROM location_stock
    WHERE team_id = $2 AND on_hand > 0 AND unit_cost_zar IS NOT NULL
      AND sku_id IN (SELECT sku_id FROM prices)
    GROUP BY sku_id
), refs AS MATERIALIZED (
    SELECT sku_id, to_json(our_ref)::text AS ref FROM prices GROUP BY sku_id, our_ref
), escaped AS MATERIALIZED (
    SELECT sku_id, CASE WHEN ref COLLATE "C" ~ '[^ -~]' THEN (
        -- to_json handled quotes and control characters. Python also escapes
        -- DEL and non-ASCII, using a UTF-16 surrogate pair above U+FFFF.
        SELECT string_agg(CASE
            WHEN cp < 127 THEN ch
            WHEN cp <= 65535 THEN chr(92) || 'u' || lpad(to_hex(cp), 4, '0')
            ELSE chr(92) || 'u' || to_hex(55296 + ((cp - 65536) >> 10))
              || chr(92) || 'u' || to_hex(56320 + ((cp - 65536) & 1023))
            END, '' ORDER BY pos)
        FROM unnest(string_to_array(ref, NULL)) WITH ORDINALITY AS chars(ch, pos)
        CROSS JOIN LATERAL (VALUES (ascii(ch))) AS codes(cp)
    ) ELSE ref END AS ref
    FROM refs
), lines AS (
    SELECT p.price_list_id, count(*) AS item_count,
        string_agg(
            '{"below_average_cost":' ||
            -- The positive cent price is below the half-up rounded average
            -- exactly when the weighted value reaches this half-cent boundary.
            coalesce(c.value >= (p.unit_ex_vat + 0.005) * c.qty, false)::text ||
            ',"our_ref":' || escaped.ref ||
            ',"sku_id":"' || p.sku_id::text ||
            '","unit_ex_vat":"' || trim_scale(p.unit_ex_vat)::text || '"}',
            ',' ORDER BY p.sku_id
        ) AS items
    FROM prices p JOIN escaped USING (sku_id) LEFT JOIN costs c USING (sku_id)
    GROUP BY p.price_list_id
)
SELECT h.id, coalesce(l.item_count, 0) AS item_count,
       encode(sha256(convert_to(h.prefix || coalesce(l.items, '') || h.suffix, 'UTF8')), 'hex') AS revision
FROM headers h LEFT JOIN lines l ON l.price_list_id = h.id
