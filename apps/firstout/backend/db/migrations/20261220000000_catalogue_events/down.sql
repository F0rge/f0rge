-- Roll back the image and leave pending invalidations intact (P-020).
DO $$ BEGIN RAISE EXCEPTION 'Cannot discard pending storefront catalogue events'; END $$;
