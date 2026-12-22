-- Existing databases that already have sources skip first-run onboarding.
INSERT INTO app_meta(key, value)
SELECT 'onboarding_complete', 'true'
WHERE EXISTS (SELECT 1 FROM sources)
ON CONFLICT(key) DO NOTHING;
