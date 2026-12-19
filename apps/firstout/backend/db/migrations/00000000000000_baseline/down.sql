-- The release never downgrades a database (ADR P-020). Undoing the baseline would drop every
-- table, so it refuses. To start over locally, drop and recreate the scratch database.
DO $$ BEGIN RAISE EXCEPTION 'The Firstout baseline cannot be reverted; drop the scratch database instead'; END $$;
