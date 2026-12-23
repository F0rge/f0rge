-- One durable request to re-read the authoritative catalogue per business.
-- A newer commit replaces the token even if delivery of the old one is in flight.
CREATE TABLE public.storefront_catalogue_events (
    team_id uuid PRIMARY KEY REFERENCES public.teams(id) ON DELETE CASCADE,
    event_id uuid NOT NULL DEFAULT gen_random_uuid(),
    -- Preserve the full xid8 as text (Diesel has no native xid8 mapping).
    source_transaction text NOT NULL DEFAULT pg_current_xact_id()::text
);

CREATE POLICY organisation_isolation ON public.storefront_catalogue_events
    USING (team_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid)
    WITH CHECK (team_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);

-- A new installation activates all policies together. Already isolated databases
-- must never expose an unprotected table, including during a rolling release.
DO $$
BEGIN
    IF (SELECT relrowsecurity FROM pg_class WHERE oid = 'public.skus'::regclass) THEN
        ALTER TABLE public.storefront_catalogue_events ENABLE ROW LEVEL SECURITY;
        ALTER TABLE public.storefront_catalogue_events FORCE ROW LEVEL SECURITY;
    END IF;
END;
$$;

CREATE FUNCTION public.mark_storefront_catalogue_changed() RETURNS trigger
    LANGUAGE plpgsql SET search_path = pg_catalog
AS $$
DECLARE
    business uuid;
BEGIN
    IF TG_TABLE_NAME = 'teams' THEN
        business := NEW.id;
    ELSIF TG_OP = 'DELETE' THEN
        business := OLD.team_id;
    ELSE
        business := NEW.team_id;
    END IF;

    -- Defer taking the shared outbox row until business writes are complete.
    -- A bulk import or reservation move needs only one new token per transaction.
    INSERT INTO public.storefront_catalogue_events AS pending (team_id)
        SELECT id FROM public.teams WHERE id = business
        ON CONFLICT (team_id) DO UPDATE
        SET event_id = EXCLUDED.event_id, source_transaction = EXCLUDED.source_transaction
        WHERE pending.source_transaction <> EXCLUDED.source_transaction;
    RETURN NULL;
END;
$$;

-- Keep this list aligned with published_products. The existing reservation
-- trigger updates stock_reservation_changes for inserts, moves and releases.
-- Expiry without a write is covered by the storefront's periodic reconciliation.
DO $$
DECLARE
    source text;
BEGIN
    FOREACH source IN ARRAY ARRAY[
        'location_stock', 'ops_commerce_acknowledgements', 'product_group_variants',
        'product_groups', 'sku_categories', 'skus', 'stock_reservation_changes'
    ] LOOP
        EXECUTE format(
            'CREATE CONSTRAINT TRIGGER firstout_catalogue_changed
             AFTER INSERT OR UPDATE OR DELETE ON public.%I
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
             EXECUTE FUNCTION public.mark_storefront_catalogue_changed()', source);
    END LOOP;
END;
$$;

CREATE CONSTRAINT TRIGGER firstout_catalogue_changed
    AFTER INSERT OR UPDATE OF vat_rate OR DELETE ON public.team_settings
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    EXECUTE FUNCTION public.mark_storefront_catalogue_changed();

CREATE CONSTRAINT TRIGGER firstout_catalogue_changed
    AFTER UPDATE OF storefront_curated_catalogue ON public.teams
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (OLD.storefront_curated_catalogue IS DISTINCT FROM NEW.storefront_curated_catalogue)
    EXECUTE FUNCTION public.mark_storefront_catalogue_changed();
