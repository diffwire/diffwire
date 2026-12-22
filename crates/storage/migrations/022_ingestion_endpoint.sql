-- The address a receipt was read from. The fingerprint also covers the parsing settings, so it
-- cannot tell changed settings from another address.
ALTER TABLE ingestion ADD COLUMN endpoint TEXT;
