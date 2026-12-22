-- Only upgrade official subscriptions still using the previous endpoint.
CREATE TEMP TABLE tag_upgrades AS
SELECT id FROM sources
WHERE origin='bundled' AND official=1 AND adapter='github_releases'
  AND fetch_url='https://api.github.com/repos/' || json_extract(adapter_config_json,'$.repo') || '/releases'
  AND json_extract(adapter_config_json,'$.selectors') IS NULL
  AND json_extract(adapter_config_json,'$.product_filter.include_keywords')='[]'
  AND json_extract(adapter_config_json,'$.product_filter.tag_selector') IS NULL
  AND json_extract(adapter_config_json,'$.product_filter.heading_regex') IS NULL
  AND json_extract(adapter_config_json,'$.product_filter.feed_category') IS NULL
  AND json_extract(adapter_config_json,'$.product_filter.tag_regex') IS NULL
  AND ((id='orca' AND json_extract(adapter_config_json,'$.repo')='stablyai/orca'
        AND json_extract(adapter_config_json,'$.product_filter.exclude_keywords')='["android-"]')
    OR (id='cline' AND json_extract(adapter_config_json,'$.repo')='cline/cline'
        AND json_extract(adapter_config_json,'$.product_filter.exclude_keywords')='["sdk/"]'));

UPDATE sources SET
    adapter_config_json=json_set(adapter_config_json,
        '$.product_filter.exclude_keywords',json('[]'),
        '$.product_filter.tag_regex','^v(?P<version>[0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.+-]+)?)$')
WHERE id IN (SELECT id FROM tag_upgrades);

DELETE FROM releases WHERE source_id IN (SELECT id FROM tag_upgrades)
  AND ((source_id='orca' AND lower(version) GLOB 'mobile-ios-symbols-v[0-9]*')
    OR (source_id='cline' AND (version GLOB 'desktop-v[0-9]*' OR version GLOB 'cli-v[0-9]*')));
DROP TABLE tag_upgrades;
