UPDATE sources
SET adapter_config_json = json_remove(
    json_set(adapter_config_json, '$.product_filter.feed_category',
             json_extract(adapter_config_json, '$.product_filter.tag_selector')),
    '$.product_filter.tag_selector')
WHERE adapter = 'rss_atom'
  AND json_type(adapter_config_json, '$.product_filter.tag_selector') = 'text';
